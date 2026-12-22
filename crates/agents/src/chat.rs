//! The chat: one omp session at a time, in a split view whose sidebar lists
//! the saved sessions.
//!
//! [`Chat`] owns a chat omp ([`omp::connect_chat`]) and folds its events into
//! a [`Transcript`], rendering each changed item with [`crate::render`].
//! omp's questions (tool approvals included) become dialogs through
//! [`Dialogs`]. The window reaches the chat through its actions:
//! `win.new-chat`, `win.send`, `win.abort`, `win.model` (stateful, the
//! model's `provider/id`), `win.open-session` and `win.open-prompt`.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use adw::prelude::*;
use agents_chat::{Change, Transcript};
use gtk::{gio, glib};
use omp_rpc::{AgentEvent, Client, Error, Event, Model, SessionInfo, sessions};

use crate::dialogs::Dialogs;
use crate::{omp, render};

/// How many saved sessions the sidebar lists.
const SESSIONS: usize = 50;
/// How close to the end the transcript must be scrolled to follow a reply.
const FOLLOW_SLACK: f64 = 48.0;
const NEW_CHAT: &str = "New Chat";

struct Inner {
    window: glib::WeakRef<adw::ApplicationWindow>,
    toasts: adw::ToastOverlay,
    stack: gtk::Stack,
    problem: adw::StatusPage,
    get_omp: gtk::Button,
    composer_bar: gtk::Widget,
    banner: adw::Banner,
    items: gtk::Box,
    widgets: RefCell<Vec<gtk::Widget>>,
    follow: Cell<bool>,
    composer: gtk::TextView,
    send: gtk::Button,
    stop: gtk::Button,
    model_button: gtk::MenuButton,
    models: RefCell<HashMap<String, Model>>,
    content: adw::NavigationPage,
    split: adw::NavigationSplitView,
    session_list: gtk::ListBox,
    session_stack: gtk::Stack,
    session_ids: RefCell<Vec<String>>,
    current_session: RefCell<Option<String>>,
    client: RefCell<Option<Client>>,
    transcript: RefCell<Transcript>,
    dialogs: Rc<Dialogs>,
    sending: Cell<bool>,
}

/// The chat in one window.
#[derive(Clone)]
pub struct Chat {
    inner: Rc<Inner>,
}

impl std::fmt::Debug for Chat {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Chat").finish_non_exhaustive()
    }
}

fn with(weak: &Weak<Inner>, f: impl FnOnce(Chat)) {
    if let Some(inner) = weak.upgrade() {
        f(Chat { inner });
    }
}

impl Chat {
    /// Builds the chat for `window`, puts its split view in the window's
    /// content and starts omp.
    pub fn new(window: &adw::ApplicationWindow, menu: &gio::MenuModel) -> Self {
        let parts = crate::chat_view::build(menu);
        let this = Self {
            inner: Rc::new(Inner {
                window: window.downgrade(),
                toasts: parts.toasts,
                stack: parts.stack,
                problem: parts.problem,
                get_omp: parts.get_omp,
                composer_bar: parts.composer_bar,
                banner: parts.banner,
                items: parts.items,
                widgets: RefCell::default(),
                follow: Cell::new(true),
                composer: parts.composer,
                send: parts.send,
                stop: parts.stop,
                model_button: parts.model_button,
                models: RefCell::default(),
                content: parts.content,
                split: parts.split,
                session_list: parts.session_list,
                session_stack: parts.session_stack,
                session_ids: RefCell::default(),
                current_session: RefCell::default(),
                client: RefCell::default(),
                transcript: RefCell::default(),
                dialogs: Rc::default(),
                sending: Cell::new(false),
            }),
        };
        window.set_content(Some(&this.inner.split));
        this.add_actions(window);
        this.connect_widgets(&parts.retry, &parts.scroller);
        this.set_streaming(false);
        this.update_actions();
        this.connect();
        this.refresh_sessions();
        this
    }

    fn weak(&self) -> Weak<Inner> {
        Rc::downgrade(&self.inner)
    }

    fn add_actions(&self, window: &adw::ApplicationWindow) {
        let weak = self.weak();
        let new_chat = gio::SimpleAction::new("new-chat", None);
        new_chat.connect_activate(move |_, _| with(&weak, |chat| chat.new_chat(None)));
        let weak = self.weak();
        let send = gio::SimpleAction::new("send", None);
        send.connect_activate(move |_, _| with(&weak, |chat| chat.send()));
        let weak = self.weak();
        let abort = gio::SimpleAction::new("abort", None);
        abort.connect_activate(move |_, _| with(&weak, |chat| chat.abort()));
        let weak = self.weak();
        let model = gio::SimpleAction::new_stateful(
            "model",
            Some(glib::VariantTy::STRING),
            &"".to_variant(),
        );
        model.connect_change_state(move |_, value| {
            if let Some(id) = value.and_then(glib::Variant::get::<String>) {
                with(&weak, |chat| chat.choose_model(&id));
            }
        });
        let weak = self.weak();
        let open_session = gio::SimpleAction::new("open-session", Some(glib::VariantTy::STRING));
        open_session.connect_activate(move |_, value| {
            if let Some(id) = value.and_then(glib::Variant::get::<String>) {
                with(&weak, |chat| chat.open_session(id));
            }
        });
        let weak = self.weak();
        let open_prompt = gio::SimpleAction::new("open-prompt", Some(glib::VariantTy::STRING));
        open_prompt.connect_activate(move |_, value| {
            if let Some(prompt) = value.and_then(glib::Variant::get::<String>) {
                with(&weak, |chat| chat.open_prompt(prompt));
            }
        });
        for action in [new_chat, send, abort, model, open_session, open_prompt] {
            window.add_action(&action);
        }

        // Escape stops a reply; while nothing streams `win.abort` is disabled
        // and Escape passes on. On the conversation, because in a narrow
        // window the split view takes Escape as "back to the chats" before it
        // reaches the window. On the window too, for focus in the sidebar.
        for widget in [
            self.inner.content.child(),
            Some(window.clone().upcast::<gtk::Widget>()),
        ]
        .into_iter()
        .flatten()
        {
            let shortcuts = gtk::ShortcutController::new();
            shortcuts.set_propagation_phase(gtk::PropagationPhase::Bubble);
            shortcuts.add_shortcut(gtk::Shortcut::new(
                gtk::ShortcutTrigger::parse_string("Escape"),
                Some(gtk::NamedAction::new("win.abort")),
            ));
            widget.add_controller(shortcuts);
        }
    }

    fn connect_widgets(&self, retry: &gtk::Button, scroller: &gtk::ScrolledWindow) {
        let weak = self.weak();
        retry.connect_clicked(move |_| with(&weak, |chat| chat.connect()));

        // Enter sends; Shift+Enter is a new line.
        let keys = gtk::EventControllerKey::new();
        let weak = self.weak();
        keys.connect_key_pressed(move |_, key, _, modifiers| {
            let enter = matches!(key, gtk::gdk::Key::Return | gtk::gdk::Key::KP_Enter);
            if enter && !modifiers.contains(gtk::gdk::ModifierType::SHIFT_MASK) {
                with(&weak, |chat| chat.send());
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        self.inner.composer.add_controller(keys);
        let weak = self.weak();
        self.inner
            .composer
            .buffer()
            .connect_changed(move |_| with(&weak, |chat| chat.update_actions()));

        let weak = self.weak();
        self.inner
            .session_list
            .connect_row_activated(move |_, row| {
                let index = usize::try_from(row.index()).unwrap_or(usize::MAX);
                with(&weak, |chat| {
                    let id = chat.inner.session_ids.borrow().get(index).cloned();
                    if let Some(id) = id {
                        chat.open_session(id);
                    }
                });
            });

        // Follow a streaming reply while the view is at its end.
        let adjustment = scroller.vadjustment();
        let weak = self.weak();
        adjustment.connect_value_changed(move |adj| {
            with(&weak, |chat| {
                let end = adj.upper() - adj.page_size();
                chat.inner.follow.set(adj.value() >= end - FOLLOW_SLACK);
            });
        });
        let weak = self.weak();
        adjustment.connect_upper_notify(move |adj| {
            with(&weak, |chat| {
                if chat.inner.follow.get() {
                    adj.set_value(adj.upper() - adj.page_size());
                }
            });
        });
    }

    fn client(&self) -> Option<Client> {
        self.inner.client.borrow().clone()
    }

    fn toast(&self, message: &str) {
        self.inner.toasts.add_toast(adw::Toast::new(message));
    }

    fn action(&self, name: &str) -> Option<gio::SimpleAction> {
        self.inner
            .window
            .upgrade()?
            .lookup_action(name)
            .and_downcast::<gio::SimpleAction>()
    }

    /// Lets the user send a message or start a chat only when that works.
    fn update_actions(&self) {
        let connected = self.inner.client.borrow().is_some();
        let has_text = !self.composer_text().trim().is_empty();
        if let Some(send) = self.action("send") {
            send.set_enabled(connected && has_text && !self.inner.sending.get());
        }
        if let Some(new_chat) = self.action("new-chat") {
            new_chat.set_enabled(connected);
        }
    }

    /// Shows what went wrong instead of the conversation. The composer and
    /// the model picker hide: they do nothing without omp.
    fn show_problem(&self, title: &str, description: &str) {
        self.inner
            .problem
            .set_icon_name(Some("dialog-warning-symbolic"));
        self.inner.get_omp.set_visible(false);
        self.inner.composer_bar.set_visible(false);
        self.inner.model_button.set_visible(false);
        self.inner.problem.set_title(title);
        self.inner.problem.set_description(Some(description));
        self.inner.stack.set_visible_child_name("problem");
        self.inner.composer.set_sensitive(false);
        self.update_actions();
    }

    fn show_conversation(&self) {
        let empty = self.inner.transcript.borrow().is_empty();
        self.inner
            .stack
            .set_visible_child_name(if empty { "welcome" } else { "chat" });
        self.inner.composer.set_sensitive(true);
        self.update_actions();
    }

    /// Starts omp, then reads the session's state and the models.
    fn connect(&self) {
        self.inner.stack.set_visible_child_name("loading");
        self.inner.composer_bar.set_visible(true);
        self.inner.composer.set_sensitive(false);
        self.inner.model_button.set_visible(true);
        self.inner.model_button.set_sensitive(false);
        self.inner.model_button.set_label("Loading Models…");
        if let Some(old) = self.inner.client.take() {
            old.close();
        }
        let weak = self.weak();
        glib::spawn_future_local(async move {
            let result = omp::connect_chat().await;
            let Some(inner) = weak.upgrade() else { return };
            let chat = Chat { inner };
            match result {
                Ok(client) => {
                    chat.inner.client.replace(Some(client.clone()));
                    chat.listen(&client);
                    chat.load(&client).await;
                    chat.show_conversation();
                    chat.inner.composer.grab_focus();
                }
                Err(Error::NotFound) => {
                    chat.show_problem(
                        "Install Oh My Pi to Chat",
                        "Agents works through Oh My Pi (omp), a separate free program. Its \
                         website shows how to install it. Come back here when it is installed.",
                    );
                    chat.inner.get_omp.set_visible(true);
                    chat.inner
                        .problem
                        .set_icon_name(Some("folder-download-symbolic"));
                }
                Err(err) => chat.show_problem("Oh My Pi Did Not Start", &omp::describe(&err)),
            }
        });
    }

    /// Reads the session's state and the models, in that order.
    async fn load(&self, client: &Client) {
        match client.state().await {
            Ok(state) => {
                self.inner.current_session.replace(state.session_id);
                self.select_current_session();
                if let Some(model) = state.model {
                    let id = format!("{}/{}", model.provider, model.id);
                    self.set_model_label(model.name.as_deref().unwrap_or(&model.id), &id);
                }
            }
            Err(err) => tracing::warn!(%err, "get_state"),
        }
        match client.available_models().await {
            Ok(models) => self.set_models(models),
            Err(err) => {
                tracing::warn!(%err, "get_available_models");
                self.set_models(Vec::new());
            }
        }
    }

    fn set_model_label(&self, label: &str, id: &str) {
        self.inner.model_button.set_label(label);
        if let Some(action) = self.action("model") {
            action.set_state(&id.to_variant());
        }
    }

    fn set_models(&self, models: Vec<Model>) {
        let menu = gio::Menu::new();
        let mut section: Option<(String, gio::Menu)> = None;
        let mut by_id = HashMap::new();
        for model in models {
            if section.as_ref().is_none_or(|(p, _)| *p != model.provider) {
                if let Some((provider, items)) = section.take() {
                    menu.append_section(Some(&provider), &items);
                }
                section = Some((model.provider.clone(), gio::Menu::new()));
            }
            let id = model.qualified_id();
            let item = gio::MenuItem::new(Some(model.name.as_deref().unwrap_or(&model.id)), None);
            item.set_action_and_target_value(Some("win.model"), Some(&id.to_variant()));
            if let Some((_, items)) = &section {
                items.append_item(&item);
            }
            by_id.insert(id, model);
        }
        if let Some((provider, items)) = section {
            menu.append_section(Some(&provider), &items);
        }
        let none = by_id.is_empty();
        self.inner.models.replace(by_id);
        self.inner.model_button.set_menu_model(Some(&menu));
        self.inner.model_button.set_sensitive(!none);
        self.inner.banner.set_revealed(none);
        if none {
            self.inner.model_button.set_label("No Models");
        }
    }

    fn choose_model(&self, id: &str) {
        let Some(model) = self.inner.models.borrow().get(id).cloned() else {
            return;
        };
        let Some(client) = self.client() else { return };
        let weak = self.weak();
        let id = id.to_owned();
        glib::spawn_future_local(async move {
            let result = client.set_model(&model.provider, &model.id).await;
            with(&weak, |chat| match result {
                Ok(()) => chat.set_model_label(model.name.as_deref().unwrap_or(&model.id), &id),
                Err(err) => chat.toast(&format!("The model could not be changed: {err}")),
            });
        });
    }

    /// Hands every event of `client` to the window until omp exits.
    fn listen(&self, client: &Client) {
        let events = client.events();
        let weak = self.weak();
        let client = client.clone();
        glib::spawn_future_local(async move {
            while let Ok(event) = events.recv().await {
                let Some(inner) = weak.upgrade() else { return };
                let chat = Chat { inner };
                let current = chat.client().is_some_and(|c| same(&c, &client));
                if !current {
                    return;
                }
                match event {
                    Event::Ui(request) => chat.ask(request, &client),
                    Event::Other(frame) => {
                        let changes = chat
                            .inner
                            .transcript
                            .borrow_mut()
                            .apply(&AgentEvent::parse(&frame));
                        chat.render(&changes);
                    }
                    Event::Exited(info) => {
                        tracing::warn!(?info, "omp exited");
                        chat.inner.dialogs.close_all();
                        let changes = chat.inner.transcript.borrow_mut().stop();
                        chat.render(&changes);
                        chat.inner.client.replace(None);
                        chat.show_problem(
                            "Oh My Pi Stopped",
                            "The connection to Oh My Pi (omp) ended. Your chats are saved.",
                        );
                    }
                }
            }
        });
    }

    fn ask(&self, request: omp_rpc::UiRequest, client: &Client) {
        let Some(window) = self.inner.window.upgrade() else {
            return;
        };
        let toasts = self.inner.toasts.clone();
        self.inner
            .dialogs
            .handle(request, client, &window, &move |toast| {
                toasts.add_toast(toast)
            });
    }

    fn render(&self, changes: &[Change]) {
        let transcript = self.inner.transcript.borrow();
        let mut widgets = self.inner.widgets.borrow_mut();
        for change in changes {
            match *change {
                Change::Added(index) => {
                    if let Some(item) = transcript.items().get(index) {
                        let widget = render::item(item);
                        self.inner.items.append(&widget);
                        widgets.push(widget);
                    }
                }
                Change::Updated(index) => {
                    if let (Some(item), Some(old)) =
                        (transcript.items().get(index), widgets.get_mut(index))
                    {
                        let widget = render::item(item);
                        self.inner.items.insert_child_after(&widget, Some(old));
                        self.inner.items.remove(old);
                        *old = widget;
                    }
                }
                Change::Streaming(streaming) => self.set_streaming(streaming),
            }
        }
        let empty = transcript.is_empty();
        drop(widgets);
        drop(transcript);
        if !empty && self.inner.stack.visible_child_name().as_deref() == Some("welcome") {
            self.inner.stack.set_visible_child_name("chat");
        }
    }

    /// Rebuilds every item, after a switch to another session.
    fn render_all(&self) {
        for widget in self.inner.widgets.take() {
            self.inner.items.remove(&widget);
        }
        let count = self.inner.transcript.borrow().items().len();
        let changes: Vec<Change> = (0..count).map(Change::Added).collect();
        self.inner.follow.set(true);
        self.render(&changes);
        let streaming = self.inner.transcript.borrow().is_streaming();
        self.set_streaming(streaming);
        self.show_conversation();
    }

    fn set_streaming(&self, streaming: bool) {
        self.inner.send.set_visible(!streaming);
        self.inner.stop.set_visible(streaming);
        if let Some(abort) = self.action("abort") {
            abort.set_enabled(streaming);
        }
        if !streaming {
            self.refresh_sessions();
        }
    }

    fn composer_text(&self) -> String {
        let buffer = self.inner.composer.buffer();
        buffer
            .text(&buffer.start_iter(), &buffer.end_iter(), false)
            .to_string()
    }

    fn send(&self) {
        let text = self.composer_text();
        let text = text.trim();
        if text.is_empty()
            || self.inner.sending.get()
            || self.inner.transcript.borrow().is_streaming()
        {
            return;
        }
        let Some(client) = self.client() else { return };
        self.inner.sending.set(true);
        self.inner.composer.buffer().set_text("");
        self.inner.follow.set(true);
        let prompt = text.to_owned();
        let weak = self.weak();
        glib::spawn_future_local(async move {
            let result = client.prompt(&prompt).await;
            with(&weak, |chat| {
                chat.inner.sending.set(false);
                if let Err(err) = result {
                    chat.inner.composer.buffer().set_text(&prompt);
                    chat.toast(&format!("The message could not be sent: {err}"));
                }
                chat.update_actions();
            });
        });
    }

    fn abort(&self) {
        let Some(client) = self.client() else { return };
        let weak = self.weak();
        glib::spawn_future_local(async move {
            if let Err(err) = client.abort().await {
                with(&weak, |chat| {
                    chat.toast(&format!("The reply could not be stopped: {err}"))
                });
            }
        });
    }

    /// Starts a new session, then puts `prompt` (if any) in the composer.
    fn new_chat(&self, prompt: Option<String>) {
        let Some(client) = self.client() else {
            if let Some(prompt) = prompt {
                self.inner.composer.buffer().set_text(&prompt);
            }
            return;
        };
        let weak = self.weak();
        glib::spawn_future_local(async move {
            if with_chat(&weak, |chat| chat.inner.transcript.borrow().is_streaming()) == Some(true)
            {
                let _ = client.abort().await;
            }
            let result = client.new_session().await;
            let state = match result {
                Ok(()) => client.state().await.ok(),
                Err(_) => None,
            };
            with(&weak, |chat| {
                match result {
                    Ok(()) => {
                        chat.inner.transcript.replace(Transcript::new());
                        chat.inner
                            .current_session
                            .replace(state.and_then(|state| state.session_id));
                        chat.inner.content.set_title(NEW_CHAT);
                        chat.render_all();
                        chat.inner.split.set_show_content(true);
                    }
                    Err(Error::Cancelled) => {
                        chat.toast("An extension kept the current chat open.");
                    }
                    Err(err) => chat.toast(&format!("A new chat could not be started: {err}")),
                }
                if let Some(prompt) = prompt {
                    chat.inner.composer.buffer().set_text(&prompt);
                }
                chat.select_current_session();
                chat.inner.composer.grab_focus();
            });
        });
    }

    /// A prompt from the command line: a new conversation, the prompt in
    /// the composer for the user to send. An empty chat is reused.
    fn open_prompt(&self, prompt: String) {
        let fresh = self.inner.transcript.borrow().is_empty();
        if fresh {
            self.inner.composer.buffer().set_text(&prompt);
            self.inner.split.set_show_content(true);
            self.inner.composer.grab_focus();
        } else {
            self.new_chat(Some(prompt));
        }
    }

    fn open_session(&self, id: String) {
        if self.inner.current_session.borrow().as_deref() == Some(id.as_str()) {
            self.inner.split.set_show_content(true);
            return;
        }
        let Some(client) = self.client() else { return };
        let title = self
            .inner
            .session_list
            .selected_row()
            .and_downcast::<adw::ActionRow>()
            .map(|row| row.title().to_string());
        let weak = self.weak();
        glib::spawn_future_local(async move {
            let result = match client.switch_session(&id).await {
                Ok(()) => client.messages().await,
                Err(err) => Err(err),
            };
            with(&weak, |chat| match result {
                Ok(messages) => {
                    chat.inner
                        .transcript
                        .replace(Transcript::from_messages(&messages));
                    chat.inner.current_session.replace(Some(id));
                    chat.inner
                        .content
                        .set_title(title.as_deref().unwrap_or(NEW_CHAT));
                    chat.render_all();
                    chat.inner.split.set_show_content(true);
                }
                Err(err) => {
                    chat.select_current_session();
                    chat.toast(&format!("The chat could not be opened: {err}"));
                }
            });
        });
    }

    /// Lists the saved sessions again, off the main loop.
    fn refresh_sessions(&self) {
        let weak = self.weak();
        glib::spawn_future_local(async move {
            let listed = gio::spawn_blocking(|| {
                sessions::default_dir()
                    .map(|dir| sessions::list(&dir, SESSIONS))
                    .unwrap_or_else(|| Ok(Vec::new()))
            })
            .await;
            let list = match listed {
                Ok(Ok(list)) => list,
                Ok(Err(err)) => {
                    tracing::warn!(%err, "listing sessions");
                    Vec::new()
                }
                Err(_) => Vec::new(),
            };
            with(&weak, |chat| chat.set_sessions(&list));
        });
    }

    fn set_sessions(&self, list: &[SessionInfo]) {
        let box_ = &self.inner.session_list;
        box_.remove_all();
        for session in list {
            box_.append(&crate::chat_view::session_row(session));
        }
        self.inner
            .session_ids
            .replace(list.iter().map(|s| s.id.clone()).collect());
        self.inner
            .session_stack
            .set_visible_child_name(if list.is_empty() { "empty" } else { "list" });
        self.select_current_session();
    }

    fn select_current_session(&self) {
        let current = self.inner.current_session.borrow().clone();
        let index = current.and_then(|id| {
            self.inner
                .session_ids
                .borrow()
                .iter()
                .position(|s| *s == id)
        });
        let row = index
            .and_then(|i| i32::try_from(i).ok())
            .and_then(|i| self.inner.session_list.row_at_index(i));
        match row {
            Some(row) => self.inner.session_list.select_row(Some(&row)),
            None => self.inner.session_list.unselect_all(),
        }
    }
}

fn with_chat<T>(weak: &Weak<Inner>, f: impl FnOnce(Chat) -> T) -> Option<T> {
    weak.upgrade().map(|inner| f(Chat { inner }))
}

/// Whether two clients share one connection.
fn same(a: &Client, b: &Client) -> bool {
    a.events().same_channel(&b.events())
}
