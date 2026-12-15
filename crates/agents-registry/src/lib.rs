//! The coding agents TunaOS knows, and the rules of the default-agent
//! setting.
//!
//! The ids are shared with Tuna Desktop (`org.tuna.shell default-agent`,
//! tuna-desktop#1912) and Compass (compass#532): do not rename one. There
//! are two kinds. Desktop apps are Flatpaks from FlatPark, offered whether
//! or not they are installed (an uninstalled one shows Install, which opens
//! the software centre). CLI agents run in a terminal and are offered only
//! when they are on the host's `PATH`. The default is no agent, and with no
//! agent every agent feature of the desktop stays off.
//!
//! Nothing here touches the host or GSettings: the app gathers an
//! [`Availability`] and a [`Backend`] choice and this crate decides.

#![deny(missing_docs)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

/// What kind of program an agent is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A desktop app, a Flatpak.
    App {
        /// Its Flatpak app id, also its desktop file's name.
        app_id: &'static str,
        /// Whether `--prompt "<text>"` opens it on a prompt. Only Agents
        /// does; for the others the prompt is copied to the clipboard.
        takes_prompt: bool,
    },
    /// A command-line agent, run in a terminal with the prompt as its first
    /// positional argument.
    Cli {
        /// The program name looked up on `PATH`.
        program: &'static str,
    },
}

/// One agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Agent {
    /// The id stored in `default-agent`.
    pub id: &'static str,
    /// The name shown for it.
    pub name: &'static str,
    /// What it is.
    pub kind: Kind,
}

impl Agent {
    /// The Flatpak app id, for a desktop app.
    #[must_use]
    pub const fn app_id(&self) -> Option<&'static str> {
        match self.kind {
            Kind::App { app_id, .. } => Some(app_id),
            Kind::Cli { .. } => None,
        }
    }

    /// The program, for a CLI agent.
    #[must_use]
    pub const fn program(&self) -> Option<&'static str> {
        match self.kind {
            Kind::App { .. } => None,
            Kind::Cli { program } => Some(program),
        }
    }

    /// Whether this is Agents itself, the recommended choice.
    #[must_use]
    pub fn is_recommended(&self) -> bool {
        self.id == AGENTS_ID
    }

    /// The URI that opens the software centre at this app.
    #[must_use]
    pub fn install_uri(&self) -> Option<String> {
        self.app_id().map(|id| format!("appstream://{id}"))
    }
}

/// The id of this app in the registry.
pub const AGENTS_ID: &str = "agents";
/// This app's id, as a Flatpak and as a GApplication.
pub const AGENTS_APP_ID: &str = "org.tunaos.Agents";

const fn app(id: &'static str, name: &'static str, app_id: &'static str, prompt: bool) -> Agent {
    Agent {
        id,
        name,
        kind: Kind::App {
            app_id,
            takes_prompt: prompt,
        },
    }
}

const fn cli(id: &'static str, name: &'static str) -> Agent {
    Agent {
        id,
        name,
        kind: Kind::Cli { program: id },
    }
}

/// Every agent, in the order they are offered: desktop apps first, Agents
/// at their head, then CLI agents.
pub const AGENTS: &[Agent] = &[
    app(AGENTS_ID, "Agents", AGENTS_APP_ID, true),
    app(
        "claude-desktop",
        "Claude",
        "com.anthropic.ClaudeDesktop",
        false,
    ),
    app(
        "codex-desktop",
        "ChatGPT / Codex",
        "com.openai.ChatGPT",
        false,
    ),
    app(
        "antigravity",
        "Antigravity",
        "com.google.Antigravity",
        false,
    ),
    cli("omp", "Oh My Pi"),
    cli("claude", "Claude Code"),
    cli("codex", "Codex"),
    cli("gemini", "Gemini CLI"),
    cli("opencode", "OpenCode"),
    cli("copilot", "GitHub Copilot CLI"),
    cli("agy", "Antigravity CLI"),
    cli("crush", "Crush"),
    cli("grok", "Grok"),
    cli("pi", "Pi"),
];

/// The agent with this id.
#[must_use]
pub fn find(id: &str) -> Option<&'static Agent> {
    AGENTS.iter().find(|agent| agent.id == id)
}

/// The programs to look for on the host's `PATH`.
#[must_use]
pub fn cli_programs() -> Vec<&'static str> {
    AGENTS.iter().filter_map(Agent::program).collect()
}

/// What is installed, gathered from the host.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Availability {
    /// Installed Flatpak app ids.
    pub flatpaks: BTreeSet<String>,
    /// CLI programs found, and where.
    pub programs: BTreeMap<String, PathBuf>,
}

/// Whether an agent can be used now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    /// Ready to use.
    Installed,
    /// A desktop app that is not installed: offer Install.
    NotInstalled,
    /// A CLI agent that is not on `PATH`: not offered.
    Missing,
}

impl Availability {
    /// This agent's status. Agents itself is always installed: it is what
    /// is asking.
    #[must_use]
    pub fn status(&self, agent: &Agent) -> Status {
        match agent.kind {
            Kind::App { .. } if agent.id == AGENTS_ID => Status::Installed,
            Kind::App { app_id, .. } if self.flatpaks.contains(app_id) => Status::Installed,
            Kind::App { .. } => Status::NotInstalled,
            Kind::Cli { program } if self.programs.contains_key(program) => Status::Installed,
            Kind::Cli { .. } => Status::Missing,
        }
    }

    /// The agents to offer, in order, with their status: every desktop app,
    /// and the CLI agents that are installed. "None" is offered by the page
    /// itself, after these.
    #[must_use]
    pub fn choices(&self) -> Vec<(&'static Agent, Status)> {
        AGENTS
            .iter()
            .map(|agent| (agent, self.status(agent)))
            .filter(|(_, status)| *status != Status::Missing)
            .collect()
    }
}

/// The setting's value, read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Selection {
    /// No agent: every agent feature is off. The default.
    None,
    /// This agent.
    Agent(&'static Agent),
    /// An id this version does not know, written by something newer. Shown
    /// as no choice, and left alone until the user picks one.
    Unknown(String),
}

impl Selection {
    /// Reads a stored value.
    #[must_use]
    pub fn parse(value: &str) -> Self {
        match value.trim() {
            "" => Self::None,
            id => find(id).map_or_else(|| Self::Unknown(id.to_owned()), Self::Agent),
        }
    }

    /// The id it stores, `""` for none.
    #[must_use]
    pub fn id(&self) -> &str {
        match self {
            Self::None => "",
            Self::Agent(agent) => agent.id,
            Self::Unknown(id) => id,
        }
    }
}

/// Where `default-agent` is kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    /// Tuna Desktop's [`TUNA_SCHEMA`], on the host. Tuna's shell, crash
    /// handler and Compass read it.
    Tuna,
    /// This app's own [`OWN_SCHEMA`], on a desktop that is not Tuna.
    Own,
}

/// Tuna Desktop's settings schema.
pub const TUNA_SCHEMA: &str = "org.tuna.shell";
/// This app's settings schema.
pub const OWN_SCHEMA: &str = AGENTS_APP_ID;
/// The key, the same in both schemas.
pub const DEFAULT_AGENT_KEY: &str = "default-agent";

impl Backend {
    /// Tuna's key when the host has it, else this app's own.
    #[must_use]
    pub const fn resolve(tuna_has_key: bool) -> Self {
        if tuna_has_key { Self::Tuna } else { Self::Own }
    }

    /// The schema this backend writes.
    #[must_use]
    pub const fn schema(self) -> &'static str {
        match self {
            Self::Tuna => TUNA_SCHEMA,
            Self::Own => OWN_SCHEMA,
        }
    }
}

/// A value that may not be written.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0:?} is not an agent id")]
pub struct UnknownAgent(pub String);

/// Checks a value before it is written: `""` or a registry id, nothing
/// else, so a typo can never switch agent features on.
///
/// # Errors
///
/// When `id` is neither.
pub fn value_to_write(id: &str) -> Result<&'static str, UnknownAgent> {
    if id.is_empty() {
        return Ok("");
    }
    find(id)
        .map(|agent| agent.id)
        .ok_or_else(|| UnknownAgent(id.to_owned()))
}
