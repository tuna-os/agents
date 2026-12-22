//! The chat's widgets, built once per window; [`crate::chat::Chat`] drives
//! them.
//!
//! An `AdwNavigationSplitView`: the sidebar lists saved chats, the content
//! is the conversation with a model picker as its title and the composer
//! at the bottom. Below 600sp the split view collapses to one pane (the
//! window's breakpoint, see [`crate::window`]).

use std::time::{SystemTime, UNIX_EPOCH};

use adw::prelude::*;
use gtk::{gio, glib};
use omp_rpc::SessionInfo;

use crate::omp;

/// The most a conversation's column grows, in pixels.
const COLUMN_WIDTH: i32 = 800;

/// The widgets [`build`] makes.
pub struct Parts {
    pub split: adw::NavigationSplitView,
    pub content: adw::NavigationPage,
    pub toasts: adw::ToastOverlay,
    pub stack: gtk::Stack,
    pub problem: adw::StatusPage,
    pub retry: gtk::Button,
    /// Opens the Oh My Pi website; shown while omp is not installed.
    pub get_omp: gtk::Button,
    pub composer_bar: gtk::Widget,
    pub banner: adw::Banner,
    pub scroller: gtk::ScrolledWindow,
    pub items: gtk::Box,
    pub composer: gtk::TextView,
    pub send: gtk::Button,
    pub stop: gtk::Button,
    pub model_button: gtk::MenuButton,
    pub session_list: gtk::ListBox,
    pub session_stack: gtk::Stack,
}

fn menu_button(menu: &gio::MenuModel) -> gtk::MenuButton {
    gtk::MenuButton::builder()
        .icon_name("open-menu-symbolic")
        .tooltip_text("Main Menu")
        .menu_model(menu)
        .primary(true)
        .build()
}

/// Builds the split view. `menu` is the main menu.
pub fn build(menu: &gio::MenuModel) -> Parts {
    let (sidebar, session_list, session_stack) = sidebar(menu);
    let conversation = conversation();
    let (composer_bar, composer, send, stop) = composer();

    let model_button = gtk::MenuButton::builder()
        .label("Loading Models…")
        .tooltip_text("Choose Model")
        .css_classes(["flat"])
        .build();
    let header = adw::HeaderBar::new();
    header.set_title_widget(Some(&model_button));
    let banner = adw::Banner::builder()
        .title("Sign in to a model provider to chat")
        .button_label("Sign In…")
        .action_name("win.preferences")
        .action_target(&"accounts".to_variant())
        .build();
    let toasts = adw::ToastOverlay::new();
    toasts.set_child(Some(&conversation.stack));
    let view = adw::ToolbarView::new();
    view.add_top_bar(&header);
    view.add_top_bar(&banner);
    view.set_content(Some(&toasts));
    view.add_bottom_bar(&composer_bar);
    let content = adw::NavigationPage::builder()
        .title("New Chat")
        .tag("chat")
        .child(&view)
        .build();

    let split = adw::NavigationSplitView::builder()
        .sidebar(&sidebar)
        .content(&content)
        .min_sidebar_width(220.0)
        .max_sidebar_width(300.0)
        .show_content(true)
        .build();

    Parts {
        split,
        content,
        toasts,
        stack: conversation.stack,
        problem: conversation.problem,
        retry: conversation.retry,
        get_omp: conversation.get_omp,
        composer_bar,
        banner,
        scroller: conversation.scroller,
        items: conversation.items,
        composer,
        send,
        stop,
        model_button,
        session_list,
        session_stack,
    }
}

fn sidebar(menu: &gio::MenuModel) -> (adw::NavigationPage, gtk::ListBox, gtk::Stack) {
    let new_chat = gtk::Button::builder()
        .icon_name("chat-message-new-symbolic")
        .tooltip_text("New Chat")
        .action_name("win.new-chat")
        .build();
    let header = adw::HeaderBar::new();
    header.pack_start(&new_chat);
    header.pack_end(&menu_button(menu));

    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::Single)
        .css_classes(["navigation-sidebar"])
        .build();
    list.update_property(&[gtk::accessible::Property::Label("Chats")]);
    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .child(&list)
        .build();
    let empty = adw::StatusPage::builder()
        .title("No Chats")
        .description("Chats you start are saved here")
        .css_classes(["compact"])
        .build();
    let stack = gtk::Stack::new();
    stack.add_named(&scroller, Some("list"));
    stack.add_named(&empty, Some("empty"));
    stack.set_visible_child_name("empty");

    let view = adw::ToolbarView::new();
    view.add_top_bar(&header);
    view.set_content(Some(&stack));
    let page = adw::NavigationPage::builder()
        .title("Chats")
        .tag("sessions")
        .child(&view)
        .build();
    (page, list, stack)
}

struct Conversation {
    stack: gtk::Stack,
    problem: adw::StatusPage,
    retry: gtk::Button,
    get_omp: gtk::Button,
    scroller: gtk::ScrolledWindow,
    items: gtk::Box,
}

fn conversation() -> Conversation {
    let spinner = gtk::Spinner::builder()
        .spinning(true)
        .width_request(32)
        .height_request(32)
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .build();
    spinner.update_property(&[gtk::accessible::Property::Label("Starting Oh My Pi")]);

    let welcome = adw::StatusPage::builder()
        .icon_name("chat-message-new-symbolic")
        .title("Start a Chat")
        .description(
            "Ask your agent anything. It can read the files in your home folder, and it asks \
             before it changes or runs anything.",
        )
        .build();

    let retry = gtk::Button::builder()
        .label("Try Again")
        .css_classes(["pill"])
        .build();
    let get_omp = gtk::Button::builder()
        .label("Get Oh My Pi")
        .tooltip_text(omp::WEBSITE)
        .css_classes(["pill", "suggested-action"])
        .build();
    get_omp.connect_clicked(omp::open_website);
    let buttons = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(12)
        .halign(gtk::Align::Center)
        .build();
    buttons.append(&get_omp);
    buttons.append(&retry);
    let problem = adw::StatusPage::builder()
        .icon_name("dialog-warning-symbolic")
        .child(&buttons)
        .build();

    let items = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(18)
        .margin_top(18)
        .margin_bottom(18)
        .margin_start(12)
        .margin_end(12)
        .build();
    let clamp = adw::Clamp::builder()
        .maximum_size(COLUMN_WIDTH)
        .tightening_threshold(COLUMN_WIDTH - 200)
        .child(&items)
        .build();
    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .child(&clamp)
        .build();

    let stack = gtk::Stack::builder()
        .transition_type(gtk::StackTransitionType::Crossfade)
        .build();
    stack.add_named(&spinner, Some("loading"));
    stack.add_named(&welcome, Some("welcome"));
    stack.add_named(&problem, Some("problem"));
    stack.add_named(&scroller, Some("chat"));
    Conversation {
        stack,
        problem,
        retry,
        get_omp,
        scroller,
        items,
    }
}

fn composer() -> (gtk::Widget, gtk::TextView, gtk::Button, gtk::Button) {
    let text = gtk::TextView::builder()
        .wrap_mode(gtk::WrapMode::WordChar)
        .accepts_tab(false)
        .top_margin(9)
        .bottom_margin(9)
        .left_margin(12)
        .right_margin(12)
        .build();
    text.update_property(&[gtk::accessible::Property::Label("Message")]);
    let placeholder = gtk::Label::builder()
        .label("Ask anything")
        .xalign(0.0)
        .valign(gtk::Align::Start)
        .margin_top(9)
        .margin_start(12)
        .can_target(false)
        .css_classes(["dim-label"])
        .build();
    let buffer = text.buffer();
    let hint = placeholder.clone();
    buffer.connect_changed(move |buffer| hint.set_visible(buffer.char_count() == 0));
    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .max_content_height(200)
        .hexpand(true)
        .child(&text)
        .build();
    let field = gtk::Overlay::builder()
        .child(&scroller)
        .css_classes(["card", "composer"])
        .overflow(gtk::Overflow::Hidden)
        .build();
    field.add_overlay(&placeholder);

    let send = gtk::Button::builder()
        .icon_name("go-up-symbolic")
        .tooltip_text("Send")
        .action_name("win.send")
        .valign(gtk::Align::End)
        .css_classes(["circular", "suggested-action"])
        .build();
    let stop = gtk::Button::builder()
        .icon_name("media-playback-stop-symbolic")
        .tooltip_text("Stop")
        .action_name("win.abort")
        .valign(gtk::Align::End)
        .css_classes(["circular"])
        .build();
    let row = gtk::Box::builder()
        .spacing(6)
        .margin_top(6)
        .margin_bottom(12)
        .margin_start(12)
        .margin_end(12)
        .build();
    row.append(&field);
    row.append(&send);
    row.append(&stop);
    let clamp = adw::Clamp::builder()
        .maximum_size(COLUMN_WIDTH)
        .tightening_threshold(COLUMN_WIDTH - 200)
        .child(&row)
        .build();
    (clamp.upcast(), text, send, stop)
}

/// A sidebar row for a saved session: its title, and when it last changed.
pub fn session_row(session: &SessionInfo) -> gtk::ListBoxRow {
    let row = adw::ActionRow::builder()
        .title(session.display_title())
        .use_markup(false)
        .title_lines(1)
        .build();
    if let Some(when) = session.modified.and_then(when) {
        row.set_subtitle(&when);
    }
    row.upcast()
}

fn when(time: SystemTime) -> Option<String> {
    let seconds = time.duration_since(UNIX_EPOCH).ok()?.as_secs();
    let then = glib::DateTime::from_unix_local(i64::try_from(seconds).ok()?).ok()?;
    let now = glib::DateTime::now_local().ok()?;
    let format = if then.ymd() == now.ymd() {
        "%H:%M"
    } else if then.year() == now.year() {
        "%e %b"
    } else {
        "%e %b %Y"
    };
    then.format(format).ok().map(|text| text.trim().to_owned())
}
