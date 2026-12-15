use std::fmt;

/// How the omp process ended.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ExitInfo {
    /// The exit code, absent when a signal ended it.
    pub code: Option<i32>,
    /// The last lines omp wrote on stderr, for a diagnosis.
    pub stderr: String,
}

impl fmt::Display for ExitInfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.code {
            Some(code) => write!(f, "exit code {code}")?,
            None => write!(f, "killed by a signal")?,
        }
        if let Some(line) = self
            .stderr
            .lines()
            .rev()
            .find(|line| !line.trim().is_empty())
        {
            write!(f, ": {line}")?;
        }
        Ok(())
    }
}

/// Everything that can go wrong talking to omp.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// omp is not installed where the launcher looked.
    #[error("omp is not installed")]
    NotFound,
    /// The process could not be started.
    #[error("could not start omp: {0}")]
    Spawn(#[source] std::io::Error),
    /// omp ended before answering.
    #[error("omp stopped ({0})")]
    Exited(ExitInfo),
    /// omp did not write its `ready` frame in time.
    #[error("omp did not start in time")]
    NoReady,
    /// omp speaks a protocol this client does not.
    #[error("omp speaks RPC protocol {0}, which this app does not support")]
    UnsupportedProtocol(u32),
    /// omp does not know the command: it predates it.
    #[error("this version of omp is too old (it has no {command} command)")]
    TooOld {
        /// The command it did not know.
        command: String,
    },
    /// omp could not run this sign-in over RPC; it needs its terminal UI.
    #[error("{0}")]
    NeedsTerminal(String),
    /// The sign-in ended because this side stopped it.
    #[error("sign-in was cancelled")]
    Cancelled,
    /// The command failed.
    #[error("{message}")]
    Failed {
        /// The command.
        command: String,
        /// omp's message.
        message: String,
        /// omp's machine-readable code, if any.
        code: Option<String>,
    },
    /// No answer in time.
    #[error("omp did not answer {command} in time")]
    Timeout {
        /// The command.
        command: String,
    },
    /// The command's payload was not the documented shape.
    #[error("omp's answer to {command} was not understood: {source}")]
    Decode {
        /// The command.
        command: String,
        /// What did not parse.
        #[source]
        source: serde_json::Error,
    },
    /// Writing to omp failed: it has most likely just exited.
    #[error("could not write to omp: {0}")]
    Write(#[source] std::io::Error),
}

impl Error {
    /// Whether retrying with an installed or newer omp is the fix, so the
    /// UI should say so rather than show the message.
    #[must_use]
    pub fn is_missing_or_old(&self) -> bool {
        matches!(
            self,
            Self::NotFound | Self::TooOld { .. } | Self::UnsupportedProtocol(_)
        )
    }

    pub(crate) fn from_failure(command: &str, message: String, code: Option<String>) -> Self {
        // omp's failures carry no code for these, so the messages are the
        // contract; tests/fixtures holds the transcripts they come from.
        if message.starts_with("Unknown command") {
            Self::TooOld {
                command: command.to_owned(),
            }
        } else if command == "login" && message.contains("not supported in RPC mode") {
            Self::NeedsTerminal(message)
        } else if command == "login"
            && message.contains("RPC client disconnected before extension UI response")
        {
            Self::Cancelled
        } else {
            Self::Failed {
                command: command.to_owned(),
                message,
                code,
            }
        }
    }
}
