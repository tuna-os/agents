use std::ffi::{OsStr, OsString};
use std::process::Command;

/// The arguments that start omp as an RPC server with no saved session.
///
/// `--no-extensions` keeps user extensions out of a process that only signs
/// in or lists models; the chat frontend builds its own [`Launcher`].
pub const RPC_ARGS: &[&str] = &["--mode", "rpc", "--no-session", "--no-extensions"];

/// How to start omp: a program and its arguments.
///
/// Inside the Flatpak the program is `flatpak-spawn` and omp is the host's,
/// so sign-in writes the same credentials the `omp` CLI uses (see
/// `agents_host::HostRunner`). Elsewhere it is omp itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launcher {
    program: OsString,
    args: Vec<OsString>,
}

impl Launcher {
    /// Runs `program` with `args`, nothing added.
    pub fn new<P, I, A>(program: P, args: I) -> Self
    where
        P: AsRef<OsStr>,
        I: IntoIterator<Item = A>,
        A: AsRef<OsStr>,
    {
        Self {
            program: program.as_ref().to_owned(),
            args: args
                .into_iter()
                .map(|arg| arg.as_ref().to_owned())
                .collect(),
        }
    }

    /// Runs the omp at `omp` in RPC mode ([`RPC_ARGS`]).
    pub fn rpc(omp: impl AsRef<OsStr>) -> Self {
        Self::new(omp, RPC_ARGS)
    }

    /// Runs `prefix` (such as `flatpak-spawn --host`) followed by omp in
    /// RPC mode.
    pub fn rpc_through<I, A>(prefix: I, omp: impl AsRef<OsStr>) -> Option<Self>
    where
        I: IntoIterator<Item = A>,
        A: AsRef<OsStr>,
    {
        let mut prefix = prefix.into_iter().map(|arg| arg.as_ref().to_owned());
        let program = prefix.next()?;
        let mut args: Vec<OsString> = prefix.collect();
        args.push(omp.as_ref().to_owned());
        args.extend(RPC_ARGS.iter().map(OsString::from));
        Some(Self { program, args })
    }

    /// The program that is started.
    #[must_use]
    pub fn program(&self) -> &OsStr {
        &self.program
    }

    /// Its arguments.
    #[must_use]
    pub fn args(&self) -> &[OsString] {
        &self.args
    }

    pub(crate) fn command(&self) -> Command {
        let mut command = Command::new(&self.program);
        command.args(&self.args);
        command
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rpc_through_puts_omp_after_the_prefix() {
        let launcher =
            Launcher::rpc_through(["flatpak-spawn", "--host"], "/home/u/.local/bin/omp").unwrap();
        assert_eq!(launcher.program(), "flatpak-spawn");
        let args: Vec<_> = launcher
            .args()
            .iter()
            .map(|a| a.to_str().unwrap())
            .collect();
        assert_eq!(
            args,
            [
                "--host",
                "/home/u/.local/bin/omp",
                "--mode",
                "rpc",
                "--no-session",
                "--no-extensions"
            ]
        );
        assert!(Launcher::rpc_through(Vec::<&str>::new(), "omp").is_none());
    }
}
