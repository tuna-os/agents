//! The sign-in dialog: one provider, one omp process.
//!
//! omp drives the flow. It sends the authorization page (opened at once in
//! the browser, through the OpenURI portal inside the Flatpak), progress
//! messages, and sometimes a prompt: the code from the redirect page, or an
//! API key. omp has no command that stops a sign-in, so each dialog starts
//! its own omp and closing the dialog closes it, which omp treats as a
//! cancellation.
//!
//! Every prompt is answered in a password entry with a reveal button: what
//! omp asks for during sign-in (authorization codes, API keys) is a secret
//! whether or not it is marked as one. Prompts omp marks `secret` it
//! refuses over RPC altogether, as it does for providers whose sign-in needs
//! its terminal UI (GitHub Copilot in omp 19.6); for those the dialog offers
//! `omp login <provider>` in the user's terminal.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gio, glib};
use omp_rpc::{Client, Error, Event, Provider, UiAnswer, UiRequest};

use crate::{Toaster, omp};

struct State {
    dialog: adw::Dialog,
    provider: Provider,
    client: RefCell<Option<Client>>,
    closed: Cell<bool>,
    opened_browser: Cell<bool>,
    url: RefCell<Option<String>>,
    prompt_id: RefCell<Option<String>>,
    spinner: gtk::Spinner,
    status: gtk::Label,
    browser: adw::PreferencesGroup,
    prompt: adw::PreferencesGroup,
    entry: adw::PasswordEntryRow,
    terminal: adw::PreferencesGroup,
    toaster: Toaster,
}

/// Opens the sign-in dialog for `provider` over `parent`. `on_done` runs
/// after a successful sign-in.
pub fn present(
    parent: &impl IsA<gtk::Widget>,
    provider: Provider,
    toaster: Toaster,
    on_done: impl Fn() + 'static,
) {
    let state = build(provider, toaster);
    state.dialog.present(Some(parent));
    let on_done: Rc<dyn Fn()> = Rc::new(on_done);
    glib::spawn_future_local(run(Rc::clone(&state), on_done));
}

fn build(provider: Provider, toaster: Toaster) -> Rc<State> {
    let title = gtk::Label::builder()
        .label(&provider.name)
        .wrap(true)
        .justify(gtk::Justification::Center)
        .css_classes(["title-2"])
        .build();
    let spinner = gtk::Spinner::builder().spinning(true).build();
    let status = gtk::Label::builder()
        .label("Starting Oh My Pi…")
        .wrap(true)
        .justify(gtk::Justification::Center)
        .css_classes(["dim-label"])
        .build();

    let browser = adw::PreferencesGroup::builder().visible(false).build();
    let open_row = adw::ActionRow::builder()
        .title("Sign-In Page")
        .subtitle("Opened in your browser")
        .build();
    let copy = gtk::Button::builder()
        .icon_name("edit-copy-symbolic")
        .tooltip_text("Copy Link")
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    let reopen = gtk::Button::builder()
        .label("Open Again")
        .valign(gtk::Align::Center)
        .build();
    open_row.add_suffix(&copy);
    open_row.add_suffix(&reopen);
    browser.add(&open_row);

    let prompt = adw::PreferencesGroup::builder().visible(false).build();
    let entry = adw::PasswordEntryRow::builder().title("Code").build();
    let submit = gtk::Button::builder()
        .label("Continue")
        .halign(gtk::Align::Center)
        .margin_top(12)
        .css_classes(["suggested-action", "pill"])
        .build();
    prompt.add(&entry);
    prompt.add(&submit);

    let terminal = adw::PreferencesGroup::builder().visible(false).build();
    let open_terminal = gtk::Button::builder()
        .label("Open in Terminal")
        .halign(gtk::Align::Center)
        .css_classes(["pill"])
        .build();
    terminal.add(&open_terminal);

    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(18)
        .margin_top(12)
        .margin_bottom(24)
        .margin_start(24)
        .margin_end(24)
        .build();
    for widget in [
        title.upcast_ref::<gtk::Widget>(),
        spinner.upcast_ref(),
        status.upcast_ref(),
        browser.upcast_ref(),
        prompt.upcast_ref(),
        terminal.upcast_ref(),
    ] {
        content.append(widget);
    }
    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::new());
    view.set_content(Some(&content));
    let dialog = adw::Dialog::builder()
        .title("Sign In")
        .content_width(420)
        .child(&view)
        .build();

    let state = Rc::new(State {
        dialog,
        provider,
        client: RefCell::default(),
        closed: Cell::new(false),
        opened_browser: Cell::new(false),
        url: RefCell::default(),
        prompt_id: RefCell::default(),
        spinner,
        status,
        browser,
        prompt,
        entry,
        terminal,
        toaster,
    });

    let weak = Rc::downgrade(&state);
    state.dialog.connect_closed(move |_| {
        if let Some(state) = weak.upgrade() {
            state.closed.set(true);
            if let Some(client) = state.client.borrow_mut().take() {
                client.close();
            }
        }
    });
    let weak = Rc::downgrade(&state);
    reopen.connect_clicked(move |_| {
        if let Some(state) = weak.upgrade() {
            state.open_browser();
        }
    });
    let weak = Rc::downgrade(&state);
    copy.connect_clicked(move |button| {
        if let Some(state) = weak.upgrade()
            && let Some(url) = state.url.borrow().as_deref()
        {
            button.clipboard().set_text(url);
            (state.toaster)("Link copied");
        }
    });
    let weak = Rc::downgrade(&state);
    let answer = move || {
        if let Some(state) = weak.upgrade() {
            state.answer();
        }
    };
    let answer = Rc::new(answer);
    let again = Rc::clone(&answer);
    state.entry.connect_entry_activated(move |_| again());
    submit.connect_clicked(move |_| answer());
    let weak = Rc::downgrade(&state);
    open_terminal.connect_clicked(move |_| {
        if let Some(state) = weak.upgrade() {
            let id = state.provider.id.clone();
            glib::spawn_future_local(async move {
                match omp::login_in_terminal(&id).await {
                    Ok(()) => {
                        state.dialog.close();
                    }
                    Err(message) => (state.toaster)(&message),
                }
            });
        }
    });
    state
}

async fn run(state: Rc<State>, on_done: Rc<dyn Fn()>) {
    let client = match omp::connect().await {
        Ok(client) => client,
        Err(err) => return state.fail(&omp::describe(&err)),
    };
    if state.closed.get() {
        client.close();
        return;
    }
    state.client.replace(Some(client.clone()));
    state.status.set_label("Waiting for the sign-in page…");
    let login = client.login(&state.provider.id);

    let events = client.events();
    let pump = Rc::downgrade(&state);
    glib::spawn_future_local(async move {
        while let Ok(event) = events.recv().await {
            let Some(state) = pump.upgrade() else { break };
            state.handle(event);
        }
    });

    let result = login.await;
    client.close();
    if state.closed.get() {
        return;
    }
    match result {
        Ok(()) => {
            (state.toaster)(&format!("Signed in to {}", state.provider.name));
            state.dialog.close();
            on_done();
        }
        Err(Error::NeedsTerminal(_)) => {
            state.stop_spinner();
            state.prompt.set_visible(false);
            state.status.set_label(&format!(
                "{} can only be signed in to in the terminal.",
                state.provider.name
            ));
            state.terminal.set_visible(true);
        }
        Err(Error::Cancelled) => {}
        Err(err) => state.fail(&omp::describe(&err)),
    }
}

impl State {
    fn handle(&self, event: Event) {
        let Event::Ui(request) = event else { return };
        match request {
            UiRequest::OpenUrl {
                url, instructions, ..
            } => {
                self.url.replace(Some(url));
                self.browser.set_description(instructions.as_deref());
                self.browser.set_visible(true);
                self.status.set_label("Continue in your browser.");
                if !self.opened_browser.replace(true) {
                    self.open_browser();
                }
            }
            UiRequest::Notify { message, .. } => self.status.set_label(&message),
            UiRequest::Input {
                id,
                title,
                placeholder,
                ..
            } => {
                self.prompt_id.replace(Some(id));
                self.entry.set_title(title.trim_end_matches(':'));
                self.entry.set_text("");
                self.prompt.set_description(
                    placeholder
                        .map(|example| format!("For example: {example}"))
                        .as_deref(),
                );
                self.prompt.set_visible(true);
                self.entry.grab_focus();
            }
            UiRequest::Cancel { target_id } => {
                if self.prompt_id.borrow().as_deref() == Some(target_id.as_str()) {
                    self.prompt_id.replace(None);
                    self.prompt.set_visible(false);
                }
            }
            other if other.needs_answer() => {
                // Sign-in only asks for text; anything else is declined
                // rather than left hanging.
                tracing::warn!(?other, "declining a sign-in dialog this app does not show");
                if let (Some(client), Some(id)) = (self.client.borrow().as_ref(), other.id()) {
                    let _ = client.respond(id, &UiAnswer::Cancelled);
                }
            }
            _ => {}
        }
    }

    fn answer(&self) {
        let Some(id) = self.prompt_id.borrow_mut().take() else {
            return;
        };
        let text = self.entry.text().trim().to_owned();
        if let Some(client) = self.client.borrow().as_ref()
            && let Err(err) = client.respond(&id, &UiAnswer::Value(text))
        {
            return self.fail(&omp::describe(&err));
        }
        self.entry.set_text("");
        self.prompt.set_visible(false);
        self.status.set_label("Checking…");
    }

    fn open_browser(&self) {
        let Some(url) = self.url.borrow().clone() else {
            return;
        };
        let toaster = Rc::clone(&self.toaster);
        let window = self.dialog.root().and_downcast::<gtk::Window>();
        gtk::UriLauncher::new(&url).launch(
            window.as_ref(),
            gio::Cancellable::NONE,
            move |result| {
                if let Err(err) = result {
                    tracing::warn!(%err, "could not open the sign-in page");
                    toaster("The browser could not be opened. Copy the link instead.");
                }
            },
        );
    }

    fn stop_spinner(&self) {
        self.spinner.set_spinning(false);
        self.spinner.set_visible(false);
    }

    fn fail(&self, message: &str) {
        self.stop_spinner();
        self.prompt.set_visible(false);
        self.status.remove_css_class("dim-label");
        self.status.add_css_class("error");
        self.status.set_label(message);
    }
}
