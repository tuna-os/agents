//! The main window and the setup window.
//!
//! The main window is the chat ([`Chat`]): an `AdwNavigationSplitView` that
//! collapses to one pane below 600sp. `--prompt` reaches it through its
//! `win.open-prompt` action ([`open_prompt`]).

use std::rc::Rc;

use adw::prelude::*;
use gtk::{gio, glib};

use crate::chat::Chat;
use crate::{AccountsPage, DefaultAgentPage, SetupWidget, Toaster};

fn main_menu() -> gio::Menu {
    let menu = gio::Menu::new();
    let window = gio::Menu::new();
    window.append(Some("_New Window"), Some("app.new-window"));
    menu.append_section(None, &window);
    let section = gio::Menu::new();
    section.append(Some("_Preferences"), Some("win.preferences('')"));
    section.append(Some("_Keyboard Shortcuts"), Some("win.show-help-overlay"));
    section.append(Some("_About Agents"), Some("app.about"));
    menu.append_section(None, &section);
    menu
}

/// Builds a main window.
pub fn build(app: &adw::Application) -> adw::ApplicationWindow {
    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title("Agents")
        .default_width(960)
        .default_height(680)
        .width_request(360)
        .height_request(294)
        .build();
    let chat = Chat::new(&window, main_menu().upcast_ref());
    if let Some(split) = window.content() {
        let breakpoint = adw::Breakpoint::new(
            adw::BreakpointCondition::parse("max-width: 600sp")
                .expect("the breakpoint condition is valid"),
        );
        breakpoint.add_setter(&split, "collapsed", Some(&true.to_value()));
        window.add_breakpoint(breakpoint);
    }
    let preferences = gio::ActionEntry::builder("preferences")
        .parameter_type(Some(glib::VariantTy::STRING))
        .activate(|window: &adw::ApplicationWindow, _, page| {
            let page = page.and_then(glib::Variant::get::<String>);
            show_preferences(window, page.as_deref().filter(|page| !page.is_empty()));
        })
        .build();
    window.add_action_entries([preferences]);
    window.set_help_overlay(Some(&crate::shortcuts::window()));
    // The window keeps its chat for as long as it lives.
    window.connect_destroy(move |_| {
        let _ = &chat;
    });
    window
}

/// Whether `window` is a main (chat) window rather than the setup window.
pub fn is_main(window: &adw::ApplicationWindow) -> bool {
    window.lookup_action("open-prompt").is_some()
}

/// Opens a new conversation in `window` with `prompt` in the composer.
pub fn open_prompt(window: &adw::ApplicationWindow, prompt: &str) {
    WidgetExt::activate_action(window, "win.open-prompt", Some(&prompt.to_variant()))
        .unwrap_or_else(|err| tracing::warn!(%err, "open-prompt"));
}

fn show_preferences(window: &adw::ApplicationWindow, page: Option<&str>) {
    let dialog = adw::PreferencesDialog::new();
    let target = dialog.clone();
    let toaster: Toaster = Rc::new(move |message: &str| target.add_toast(adw::Toast::new(message)));
    let accounts = AccountsPage::new(Rc::clone(&toaster));
    accounts.widget().set_name(Some("accounts"));
    let default_agent = DefaultAgentPage::new(toaster);
    default_agent.widget().set_name(Some("default-agent"));
    dialog.add(accounts.widget());
    dialog.add(default_agent.widget());
    if let Some(page) = page {
        dialog.set_visible_page_name(page);
    }
    // The page objects own the pages' state; keep them as long as the dialog.
    let keep = (accounts, default_agent);
    dialog.connect_closed(move |_| {
        let _ = &keep;
    });
    dialog.present(Some(window));
}

/// Opens the setup window.
pub fn present_setup(app: &adw::Application) {
    let overlay = adw::ToastOverlay::new();
    let target = overlay.clone();
    let toaster: Toaster = Rc::new(move |message: &str| target.add_toast(adw::Toast::new(message)));
    let setup = SetupWidget::new(toaster);
    overlay.set_child(Some(setup.widget()));

    let done = gtk::Button::builder()
        .label("Done")
        .css_classes(["suggested-action"])
        .action_name("window.close")
        .build();
    let header = adw::HeaderBar::new();
    header.pack_end(&done);
    let view = adw::ToolbarView::new();
    view.add_top_bar(&header);
    view.set_content(Some(&overlay));
    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title("Set Up Agents")
        .default_width(600)
        .default_height(720)
        .width_request(360)
        .height_request(294)
        .content(&view)
        .build();
    let keep = setup;
    window.connect_destroy(move |_| {
        let _ = &keep;
    });
    window.present();
}
