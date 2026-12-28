//! Agents (`org.tunaos.Agents`), TunaOS's AI assistant.
//!
//! The main window is a chat over `omp --mode rpc` (tuna-os/agents#3):
//! streamed replies, tool calls and omp's approval dialogs, a model picker
//! and the saved sessions in a sidebar. Preferences sign in to model
//! providers through omp ([`AccountsPage`] and its sign-in dialog) and
//! choose the desktop's default agent ([`DefaultAgentPage`]);
//! [`SetupWidget`] puts both on one page for first-run setup. The command
//! line (`--prompt`, `--new-window`) is read by [`Request`].
//!
//! The widgets are plain structs over libadwaita widgets, not GObject
//! subclasses: each exposes its root with `widget()`. Decisions a test
//! should check live in `agents-registry`, `agents-host` and `omp-rpc`.

mod accounts;
mod application;
mod chat;
mod chat_view;
mod default_agent;
mod dialogs;
mod launch;
mod login;
mod model_picker;
mod omp;
mod render;
mod setup;
mod shortcuts;
mod window;

pub use accounts::AccountsPage;
pub use application::{APP_ID, run};
pub use default_agent::{DefaultAgentPage, DefaultAgentStore};
pub use launch::{Request, add_options};
pub use setup::SetupWidget;

/// Shows a short message to the user, in whatever toast overlay the widget
/// that calls it lives in.
pub type Toaster = std::rc::Rc<dyn Fn(&str)>;

/// Listeners for a value of type `T`.
type Callbacks<T> = std::cell::RefCell<Vec<Box<dyn Fn(&T)>>>;
