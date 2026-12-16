//! The command line: how the desktop opens Agents.
//!
//! `agents --prompt <text>` opens a new conversation with the prompt in the
//! composer; `--new-window` opens a fresh window; `--setup` the first-run
//! setup. Agents is single-instance through `GApplication`: a second launch
//! sends its command line over D-Bus to the running one, which reads it
//! with [`Request::from_options`] like its own. These names are a shared
//! contract with Tuna Desktop and Compass (see AGENTS.md).

use gtk::{gio, glib};

/// What one command line asks for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Request {
    /// A prompt to open a new conversation with. Blank prompts are `None`.
    pub prompt: Option<String>,
    /// Open a new window rather than reuse the active one.
    pub new_window: bool,
    /// Open first-run setup.
    pub setup: bool,
}

impl Request {
    /// Reads the options [`add_options`] declared.
    #[must_use]
    pub fn from_options(options: &glib::VariantDict) -> Self {
        Self {
            prompt: options
                .lookup::<String>("prompt")
                .ok()
                .flatten()
                .map(|prompt| prompt.trim().to_owned())
                .filter(|prompt| !prompt.is_empty()),
            new_window: options.contains("new-window"),
            setup: options.contains("setup"),
        }
    }
}

/// Declares `--prompt`, `--new-window`, `--setup` and `--version` on `app`.
pub fn add_options(app: &impl glib::object::IsA<gio::Application>) {
    use gio::prelude::ApplicationExt;
    app.add_main_option(
        "prompt",
        glib::Char::from(b'p'),
        glib::OptionFlags::NONE,
        glib::OptionArg::String,
        "Open a new conversation with this prompt",
        Some("TEXT"),
    );
    app.add_main_option(
        "new-window",
        glib::Char::from(0),
        glib::OptionFlags::NONE,
        glib::OptionArg::None,
        "Open a new window",
        None,
    );
    app.add_main_option(
        "setup",
        glib::Char::from(0),
        glib::OptionFlags::NONE,
        glib::OptionArg::None,
        "Choose the default agent and sign in, as on first run",
        None,
    );
    app.add_main_option(
        "version",
        glib::Char::from(0),
        glib::OptionFlags::NONE,
        glib::OptionArg::None,
        "Print the version and exit",
        None,
    );
}
