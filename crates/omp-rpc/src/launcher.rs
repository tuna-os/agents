use std::ffi::{OsStr, OsString};
use std::process::Command;

/// The arguments that start omp as an RPC server with no saved session.
///
/// `--no-extensions` keeps user extensions out of a process that only signs
/// in or lists models; the chat frontend builds its own [`Launcher`].
pub const RPC_ARGS: &[&str] = &["--mode", "rpc", "--no-session", "--no-extensions"];

/// The arguments that start omp as the chat's RPC server: sessions are
/// saved (so they can be resumed), the user's extensions load, the home
/// directory is accepted as the working directory (omp would otherwise move
/// to a temporary one), and every tool that writes or runs something asks
/// first (`always-ask`; read-only tools run without asking), whatever
/// `tools.approvalMode` says, since omp's default is `yolo`.
pub const CHAT_ARGS: &[&str] = &[
    "--mode",
    "rpc",
    "--allow-home",
    "--approval-mode",
    "always-ask",
];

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

    /// Runs `prefix` (empty outside the sandbox) and the omp at `omp` as the
    /// chat's server ([`CHAT_ARGS`]) in `cwd`.
    pub fn chat<I, A>(prefix: I, omp: impl AsRef<OsStr>, cwd: impl AsRef<OsStr>) -> Self
    where
        I: IntoIterator<Item = A>,
        A: AsRef<OsStr>,
    {
        let mut words: Vec<OsString> = prefix
            .into_iter()
            .map(|arg| arg.as_ref().to_owned())
            .collect();
        words.push(omp.as_ref().to_owned());
        words.extend(CHAT_ARGS.iter().map(OsString::from));
        words.push("--cwd".into());
        words.push(cwd.as_ref().to_owned());
        let program = words.remove(0);
        Self {
            program,
            args: words,
        }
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

    #[test]
    fn chat_saves_sessions_and_asks_before_writing() {
        let launcher = Launcher::chat(["flatpak-spawn", "--host"], "/b/omp", "/home/u");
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
                "/b/omp",
                "--mode",
                "rpc",
                "--allow-home",
                "--approval-mode",
                "always-ask",
                "--cwd",
                "/home/u"
            ]
        );
        assert!(!args.contains(&"--no-session"));
        let direct = Launcher::chat(Vec::<&str>::new(), "omp", "/home/u");
        assert_eq!(direct.program(), "omp");
        assert_eq!(direct.args()[0], "--mode");
    }
}
