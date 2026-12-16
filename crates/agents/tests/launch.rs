//! The command line the desktop opens Agents with (`--prompt`,
//! `--new-window`), parsed by GApplication as the running instance parses a
//! second launch's.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Mutex, PoisonError};

use agents::Request;
use gtk::gio;
use gtk::prelude::*;

/// What `args` ask for, read the way the app's `command-line` handler does.
fn parse(args: &[&str]) -> Request {
    // GApplication's option parsing is not safe on parallel threads.
    static SERIAL: Mutex<()> = Mutex::new(());
    let _serial = SERIAL.lock().unwrap_or_else(PoisonError::into_inner);
    // NON_UNIQUE: no D-Bus needed; the options are parsed the same way.
    let app = gio::Application::new(
        Some("org.tunaos.Agents.Test"),
        gio::ApplicationFlags::HANDLES_COMMAND_LINE | gio::ApplicationFlags::NON_UNIQUE,
    );
    agents::add_options(&app);
    let seen = Rc::new(RefCell::new(None));
    let slot = Rc::clone(&seen);
    app.connect_command_line(move |_, command_line| {
        slot.replace(Some(Request::from_options(&command_line.options_dict())));
        gtk::glib::ExitCode::SUCCESS
    });
    let mut argv = vec!["agents"];
    argv.extend_from_slice(args);
    assert_eq!(app.run_with_args(&argv), gtk::glib::ExitCode::SUCCESS);
    seen.take().expect("the command line was handled")
}

#[test]
fn prompt_opens_a_conversation_in_the_existing_window() {
    let request = parse(&["--prompt", "  Why did nautilus crash?  "]);
    assert_eq!(request.prompt.as_deref(), Some("Why did nautilus crash?"));
    assert!(!request.new_window);
    assert!(!request.setup);
}

#[test]
fn short_prompt_and_new_window() {
    let request = parse(&["-p", "hello", "--new-window"]);
    assert_eq!(request.prompt.as_deref(), Some("hello"));
    assert!(request.new_window);
}

#[test]
fn blank_prompt_is_no_prompt() {
    assert_eq!(parse(&["--prompt", "   "]), Request::default());
    assert_eq!(parse(&[]), Request::default());
}

#[test]
fn setup() {
    assert!(parse(&["--setup"]).setup);
}
