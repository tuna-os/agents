//! Agents (`org.tunaos.Agents`), TunaOS's AI assistant.
//!
//! This first slice signs in to model providers through omp
//! ([`AccountsPage`] and its sign-in dialog) and chooses the desktop's
//! default agent ([`DefaultAgentPage`]); [`SetupWidget`] puts both on one page for
//! first-run setup. The chat itself (tuna-os/agents#3) will build on the
//! same [`omp_rpc::Client`]; until then the main window is a placeholder.
//!
//! The widgets are plain structs over libadwaita widgets, not GObject
//! subclasses: each exposes its root with `widget()`. Decisions a test
//! should check live in `agents-registry`, `agents-host` and `omp-rpc`.

mod accounts;
mod application;
mod default_agent;
mod login;
mod omp;
mod setup;
mod window;

pub use accounts::AccountsPage;
pub use application::{APP_ID, run};
pub use default_agent::{DefaultAgentPage, DefaultAgentStore};
pub use setup::SetupWidget;

/// Shows a short message to the user, in whatever toast overlay the widget
/// that calls it lives in.
pub type Toaster = std::rc::Rc<dyn Fn(&str)>;

/// Listeners for a value of type `T`.
type Callbacks<T> = std::cell::RefCell<Vec<Box<dyn Fn(&T)>>>;
