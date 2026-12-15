//! The main window and the setup window.
//!
//! The main window is a placeholder until the chat lands
//! (tuna-os/agents#3): it points at sign-in and the default agent, and
//! shows a prompt passed with `--prompt` so the hand-off from the desktop
//! can be tested end to end.

use std::rc::Rc;

use adw::prelude::*;
use gtk::{gio, glib};

use crate::{AccountsPage, DefaultAgentPage, SetupWidget, Toaster};

const PLACEHOLDER: &str = "Chat with your agent here in a coming version. For now, sign in \
                           to a model provider and choose the desktop’s default agent.";

fn main_menu() -> gio::Menu {
    let menu = gio::Menu::new();
    let section = gio::Menu::new();
    section.append(Some("_Preferences"), Some("win.preferences('')"));
    section.append(Some("_About Agents"), Some("app.about"));
    menu.append_section(None, &section);
    menu
}

/// Builds a main window.
pub fn build(app: &adw::Application) -> adw::ApplicationWindow {
    let status = adw::StatusPage::builder()
        .icon_name(crate::APP_ID)
        .title("Agents")
        .description(PLACEHOLDER)
        .build();
    let buttons = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(12)
        .halign(gtk::Align::Center)
        .build();
    let sign_in = gtk::Button::builder()
        .label("Sign In to a Provider…")
        .action_name("win.preferences")
        .action_target(&"accounts".to_variant())
        .css_classes(["suggested-action", "pill"])
        .build();
    let choose = gtk::Button::builder()
        .label("Choose Default Agent…")
        .action_name("win.preferences")
        .action_target(&"default-agent".to_variant())
        .css_classes(["pill"])
        .build();
    buttons.append(&sign_in);
    buttons.append(&choose);
    status.set_child(Some(&buttons));

    let menu = gtk::MenuButton::builder()
        .icon_name("open-menu-symbolic")
        .tooltip_text("Main Menu")
        .menu_model(&main_menu())
        .primary(true)
        .build();
    let header = adw::HeaderBar::new();
    header.pack_end(&menu);
    let view = adw::ToolbarView::new();
    view.add_top_bar(&header);
    view.set_content(Some(&status));

    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title("Agents")
        .default_width(720)
        .default_height(600)
        .width_request(360)
        .height_request(294)
        .content(&view)
        .build();
    let preferences = gio::ActionEntry::builder("preferences")
        .parameter_type(Some(glib::VariantTy::STRING))
        .activate(|window: &adw::ApplicationWindow, _, page| {
            let page = page.and_then(glib::Variant::get::<String>);
            show_preferences(window, page.as_deref().filter(|page| !page.is_empty()));
        })
        .build();
    window.add_action_entries([preferences]);
    window
}

/// Shows a prompt the window was opened on. Until the chat exists, it is
/// only shown.
pub fn set_prompt(window: &adw::ApplicationWindow, prompt: &str) {
    let status = window
        .content()
        .and_downcast::<adw::ToolbarView>()
        .and_then(|view| view.content())
        .and_downcast::<adw::StatusPage>();
    if let Some(status) = status {
        status.set_description(Some(&format!(
            "Chat arrives in a coming version, so this prompt cannot be answered yet: “{prompt}”"
        )));
    }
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
