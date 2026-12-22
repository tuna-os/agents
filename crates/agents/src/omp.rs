//! Finding omp, which signs in and lists models.
//!
//! Agents uses the host's omp, not a copy in the Flatpak: sign-in then
//! stores credentials where the `omp` CLI (and every agent built on it)
//! finds them, and omp updates itself as it always does. Inside the sandbox
//! it is started with `flatpak-spawn --host --watch-bus`, so it ends with
//! the app. `AGENTS_OMP` names another omp (or a stand-in) for development.
//! docs/adr/0001-host-omp.md records why.

use std::cell::RefCell;
use std::path::PathBuf;

use agents_host::HostRunner;
use gtk::{gio, prelude::*};
use omp_rpc::{Client, Error, Launcher, Options};

/// Where to get omp, and how to install it.
pub const WEBSITE: &str = "https://omp.sh";

/// Opens [`WEBSITE`] in the browser, from `widget`'s window.
pub fn open_website(widget: &impl IsA<gtk::Widget>) {
    let window = widget.root().and_downcast::<gtk::Window>();
    gtk::UriLauncher::new(WEBSITE).launch(window.as_ref(), gio::Cancellable::NONE, |result| {
        if let Err(err) = result {
            tracing::warn!(%err, "opening {WEBSITE}");
        }
    });
}

thread_local! {
    static OMP: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
}

/// Where omp is on the host, looked up once per run.
pub async fn path() -> Result<PathBuf, Error> {
    if let Some(path) = OMP.with_borrow(Clone::clone) {
        return Ok(path);
    }
    let host = HostRunner::detect();
    let path = match std::env::var_os("AGENTS_OMP") {
        Some(path) => PathBuf::from(path),
        None => {
            let found = gio::spawn_blocking(move || host.find_programs(&["omp"]))
                .await
                .map_err(|_| Error::NotFound)?
                .map_err(Error::Spawn)?;
            found.get("omp").cloned().ok_or(Error::NotFound)?
        }
    };
    tracing::debug!(path = %path.display(), "omp");
    OMP.with_borrow_mut(|slot| *slot = Some(path.clone()));
    Ok(path)
}

/// How to start omp in RPC mode.
pub async fn launcher() -> Result<Launcher, Error> {
    let path = path().await?;
    let host = HostRunner::detect();
    Ok(Launcher::rpc_through(host.prefix(true), &path).unwrap_or_else(|| Launcher::rpc(&path)))
}

/// A new omp for a chat window: sessions saved, the user's extensions
/// loaded, tools that write or run asking first ([`omp_rpc::CHAT_ARGS`]),
/// working in the home directory.
pub async fn connect_chat() -> Result<Client, Error> {
    let path = path().await?;
    let home = gtk::glib::home_dir();
    let launcher = Launcher::chat(HostRunner::detect().prefix(true), &path, &home);
    Client::connect(&launcher, Options::default()).await
}

/// A new connection to omp.
pub async fn connect() -> Result<Client, Error> {
    let launcher = launcher().await?;
    Client::connect(&launcher, Options::default()).await
}

/// What to tell the user about an error, in a sentence.
pub fn describe(error: &Error) -> String {
    match error {
        Error::NotFound => {
            "Oh My Pi (omp) is not installed. Install it, then try again.".to_owned()
        }
        Error::TooOld { .. } | Error::UnsupportedProtocol(_) => {
            "This version of Oh My Pi (omp) is too old. Update it with “omp update”, then try again."
                .to_owned()
        }
        Error::NoReady => "Oh My Pi (omp) did not start in time.".to_owned(),
        other => other.to_string(),
    }
}

/// `omp login <provider>`, for providers omp signs in to only in its
/// terminal UI. Runs in the user's terminal on the host.
pub async fn login_in_terminal(provider_id: &str) -> Result<(), String> {
    let omp = path().await.map_err(|err| describe(&err))?;
    let command = vec![
        omp.to_string_lossy().into_owned(),
        "login".to_owned(),
        provider_id.to_owned(),
    ];
    gio::spawn_blocking(move || HostRunner::detect().run_in_terminal(&command))
        .await
        .map_err(|_| "The terminal could not be opened.".to_owned())?
        .map_err(|err| format!("The terminal could not be opened: {err}"))
}
