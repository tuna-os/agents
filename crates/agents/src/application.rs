use adw::prelude::*;
use gtk::{gio, glib};

use crate::launch::Request;
use crate::window;

/// This app's id.
pub const APP_ID: &str = agents_registry::AGENTS_APP_ID;
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Runs the app with the process's command line.
///
/// Options: `--prompt <text>` (the shared registry's way to open Agents on
/// a prompt), `--new-window`, `--setup` (first-run setup) and `--version`.
/// A second launch hands its command line to the running instance.
pub fn run() -> glib::ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn")),
        )
        .with_writer(std::io::stderr)
        .init();

    let app = adw::Application::builder()
        .application_id(APP_ID)
        .flags(gio::ApplicationFlags::HANDLES_COMMAND_LINE)
        .build();
    crate::launch::add_options(&app);
    app.connect_handle_local_options(|_, options| {
        if options.contains("version") {
            println!("Agents {VERSION}");
            return std::ops::ControlFlow::Break(glib::ExitCode::SUCCESS);
        }
        std::ops::ControlFlow::Continue(())
    });
    app.connect_startup(startup);
    app.connect_command_line(command_line);
    app.run()
}

fn startup(app: &adw::Application) {
    let quit = gio::ActionEntry::builder("quit")
        .activate(|app: &adw::Application, _, _| app.quit())
        .build();
    let about = gio::ActionEntry::builder("about")
        .activate(|app: &adw::Application, _, _| show_about(app))
        .build();
    let new_window = gio::ActionEntry::builder("new-window")
        .activate(|app: &adw::Application, _, _| window::build(app).present())
        .build();
    app.add_action_entries([quit, about, new_window]);
    app.set_accels_for_action("app.quit", &["<Control>q"]);
    app.set_accels_for_action("window.close", &["<Control>w"]);
    app.set_accels_for_action("win.preferences('')", &["<Control>comma"]);
    app.set_accels_for_action("win.new-chat", &["<Control>n"]);
    app.set_accels_for_action("app.new-window", &["<Control><Shift>n"]);
    app.set_accels_for_action("win.show-help-overlay", &["<Control>question"]);
}

fn command_line(
    app: &adw::Application,
    command_line: &gio::ApplicationCommandLine,
) -> glib::ExitCode {
    let request = Request::from_options(&command_line.options_dict());
    if request.setup {
        window::present_setup(app);
        return glib::ExitCode::SUCCESS;
    }
    let existing = app
        .active_window()
        .and_then(|window| window.downcast::<adw::ApplicationWindow>().ok())
        .filter(|window| !request.new_window && window::is_main(window));
    let window = existing.unwrap_or_else(|| window::build(app));
    window.present();
    if let Some(prompt) = request.prompt {
        window::open_prompt(&window, &prompt);
    }
    glib::ExitCode::SUCCESS
}

fn show_about(app: &adw::Application) {
    let about = adw::AboutDialog::builder()
        .application_name("Agents")
        .application_icon(APP_ID)
        .developer_name("TunaOS")
        .version(VERSION)
        .website("https://github.com/tuna-os/agents")
        .issue_url("https://github.com/tuna-os/agents/issues")
        .license_type(gtk::License::Gpl30Only)
        .comments("TunaOS’s AI assistant. Chats, sign-in and models come from Oh My Pi.")
        .build();
    about.present(app.active_window().as_ref());
}
