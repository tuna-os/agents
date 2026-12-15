//! A client for Oh My Pi's RPC mode: `omp --mode rpc` speaks one JSON
//! object per line on stdin and stdout.
//!
//! [`Client`] owns one omp process. It correlates commands with their
//! responses by `id`, hands everything else to [`Client::events`], and
//! fails what is pending with [`Error::Exited`] when the process dies. The
//! typed calls cover what sign-in and model choice need
//! (`get_login_providers`, `login`, `get_logout_accounts`, `logout`,
//! `get_available_models`); [`Client::request`] sends any other command, so
//! the chat frontend can build on the same connection type.
//!
//! The crate does not know about GTK, Flatpak or any async runtime: the
//! process I/O runs on threads of its own and the futures it returns need
//! no reactor, so glib's main context can poll them directly.

mod client;
mod error;
mod launcher;
pub mod protocol;

pub use client::{Client, Event, Options};
pub use error::{Error, ExitInfo};
pub use launcher::{Launcher, RPC_ARGS};
pub use protocol::{Account, LogoutResult, Model, Provider, Ready, UiAnswer, UiRequest};
