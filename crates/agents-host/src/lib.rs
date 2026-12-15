//! The host, as Agents sees it.
//!
//! Agents ships as a Flatpak, but what it manages lives on the host: omp
//! and its credentials (`~/.omp`), the coding-agent CLIs on the host's
//! `PATH`, the installed Flatpaks, the terminal, and Tuna's GSettings.
//! [`HostRunner`] runs a program there: through `flatpak-spawn --host`
//! inside the sandbox (which needs `--talk-name=org.freedesktop.Flatpak`),
//! directly otherwise. Everything here blocks: call it off the main loop.
//!
//! The pure parts (probe output, `flatpak list` output, GVariant strings,
//! terminal choice) are separate functions so they can be tested without a
//! host.

#![deny(missing_docs)]

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Directories searched after the host's `PATH`, which in a session started
/// by a display manager often lacks them: per-user installs (`omp`'s
/// installer, pipx, npm prefixes) and Linuxbrew.
pub const EXTRA_PATH: &[&str] = &["$HOME/.local/bin", "/home/linuxbrew/.linuxbrew/bin"];

/// Terminals tried, in order, when neither `xdg-terminal-exec` nor GNOME's
/// terminal setting names one, with the arguments that precede the command.
pub const FALLBACK_TERMINALS: &[(&str, &[&str])] = &[
    ("ptyxis", &["--"]),
    ("kgx", &["--"]),
    ("gnome-terminal", &["--"]),
    ("ghostty", &["-e"]),
    ("foot", &[]),
];

/// Whether this process runs inside a Flatpak sandbox.
#[must_use]
pub fn is_sandboxed() -> bool {
    Path::new("/.flatpak-info").exists()
}

/// Runs programs on the host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HostRunner {
    sandboxed: bool,
}

impl Default for HostRunner {
    fn default() -> Self {
        Self::detect()
    }
}

impl HostRunner {
    /// The runner for where this process is.
    #[must_use]
    pub fn detect() -> Self {
        Self {
            sandboxed: is_sandboxed(),
        }
    }

    /// A runner that goes through `flatpak-spawn --host` or not.
    #[must_use]
    pub const fn new(sandboxed: bool) -> Self {
        Self { sandboxed }
    }

    /// Whether commands go through `flatpak-spawn`.
    #[must_use]
    pub const fn is_sandboxed(self) -> bool {
        self.sandboxed
    }

    /// What goes before a host program's name. `tied` adds `--watch-bus`,
    /// so the host process ends with this app: right for omp, wrong for a
    /// terminal the user keeps.
    #[must_use]
    pub fn prefix(self, tied: bool) -> Vec<String> {
        if !self.sandboxed {
            return Vec::new();
        }
        let mut prefix = vec!["flatpak-spawn".to_owned(), "--host".to_owned()];
        if tied {
            prefix.push("--watch-bus".to_owned());
        }
        prefix
    }

    /// A command that runs `program` with `args` on the host.
    pub fn command<I, A>(self, program: &str, args: I, tied: bool) -> Command
    where
        I: IntoIterator<Item = A>,
        A: AsRef<OsStr>,
    {
        let prefix = self.prefix(tied);
        let mut command = match prefix.split_first() {
            Some((first, rest)) => {
                let mut command = Command::new(first);
                command.args(rest).arg(program);
                command
            }
            None => Command::new(program),
        };
        command.args(args);
        command
    }

    fn output<I, A>(self, program: &str, args: I) -> io::Result<String>
    where
        I: IntoIterator<Item = A>,
        A: AsRef<OsStr>,
    {
        let output = self
            .command(program, args, true)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()?;
        if !output.status.success() {
            return Err(io::Error::other(format!(
                "{program} failed: {}",
                output.status
            )));
        }
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    }

    /// Where each of `programs` is on the host (its `PATH` plus
    /// [`EXTRA_PATH`]). Programs that are not found are absent.
    ///
    /// # Errors
    ///
    /// When `sh` cannot be run on the host.
    pub fn find_programs(self, programs: &[&str]) -> io::Result<BTreeMap<String, PathBuf>> {
        let mut args = vec!["-c".to_owned(), probe_script(), "sh".to_owned()];
        args.extend(programs.iter().map(|&name| name.to_owned()));
        let output = self
            .command("sh", &args, true)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()?;
        Ok(parse_probe(
            &String::from_utf8_lossy(&output.stdout),
            programs,
        ))
    }

    /// The app ids of the Flatpak apps installed on the host, user and
    /// system.
    ///
    /// # Errors
    ///
    /// When `flatpak` cannot be run on the host.
    pub fn installed_flatpaks(self) -> io::Result<BTreeSet<String>> {
        self.output("flatpak", ["list", "--app", "--columns=application"])
            .map(|text| parse_flatpak_list(&text))
    }

    /// A GSettings key as `gsettings get` prints it, read on the host,
    /// where Tuna's schemas are installed. `None` when the schema or key is
    /// not installed.
    #[must_use]
    pub fn gsettings_get(self, schema: &str, key: &str) -> Option<String> {
        self.output("gsettings", ["get", schema, key]).ok()
    }

    /// Whether a GSettings schema is installed on the host and has `key`.
    #[must_use]
    pub fn has_gsettings_key(self, schema: &str, key: &str) -> bool {
        self.output("gsettings", ["list-keys", schema])
            .is_ok_and(|keys| keys.lines().any(|line| line.trim() == key))
    }

    /// Sets a string GSettings key on the host.
    ///
    /// # Errors
    ///
    /// When `gsettings` fails, for example because the schema is missing.
    pub fn gsettings_set_string(self, schema: &str, key: &str, value: &str) -> io::Result<()> {
        self.output("gsettings", ["set", schema, key, &gvariant_string(value)])
            .map(drop)
    }

    /// The command that runs `command` in the user's terminal, chosen as
    /// [`terminal_command`] says.
    ///
    /// # Errors
    ///
    /// When no terminal is found.
    pub fn terminal_command(self, command: &[String]) -> io::Result<Vec<String>> {
        let mut names = vec!["xdg-terminal-exec"];
        names.extend(FALLBACK_TERMINALS.iter().map(|(name, _)| *name));
        let found = self.find_programs(&names)?;
        let schema = "org.gnome.desktop.default-applications.terminal";
        let gnome = self
            .gsettings_get(schema, "exec")
            .and_then(|exec| parse_gvariant_string(&exec))
            .map(|exec| {
                let exec_arg = self
                    .gsettings_get(schema, "exec-arg")
                    .and_then(|arg| parse_gvariant_string(&arg))
                    .unwrap_or_default();
                (exec, exec_arg)
            });
        terminal_command(&found, gnome.as_ref(), command)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no terminal was found"))
    }

    /// Opens the user's terminal on the host running `command`, and leaves
    /// it running.
    ///
    /// # Errors
    ///
    /// When no terminal is found or it cannot be started.
    pub fn run_in_terminal(self, command: &[String]) -> io::Result<()> {
        let argv = self.terminal_command(command)?;
        let (program, args) = argv
            .split_first()
            .ok_or_else(|| io::Error::other("empty terminal command"))?;
        let mut child = self
            .command(program, args, false)
            .stdin(Stdio::null())
            .spawn()?;
        // Reaped on a thread of its own, so it never lingers as a zombie.
        std::thread::spawn(move || child.wait());
        Ok(())
    }
}

/// The shell script [`HostRunner::find_programs`] runs: for each argument,
/// a `name<TAB>path` line when it is found.
#[must_use]
pub fn probe_script() -> String {
    let extra = EXTRA_PATH.join(":");
    format!(
        "PATH=\"$PATH:{extra}\"; for c in \"$@\"; do p=$(command -v -- \"$c\" 2>/dev/null) && \
         printf '%s\\t%s\\n' \"$c\" \"$p\"; done"
    )
}

/// Reads [`probe_script`]'s output, keeping only absolute paths for the
/// names that were asked for (so a shell alias or function never counts).
#[must_use]
pub fn parse_probe(output: &str, asked: &[&str]) -> BTreeMap<String, PathBuf> {
    output
        .lines()
        .filter_map(|line| line.split_once('\t'))
        .filter(|(name, path)| asked.contains(name) && path.starts_with('/'))
        .map(|(name, path)| (name.to_owned(), PathBuf::from(path)))
        .collect()
}

/// Reads `flatpak list --app --columns=application`.
#[must_use]
pub fn parse_flatpak_list(output: &str) -> BTreeSet<String> {
    output
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.contains(char::is_whitespace))
        .map(str::to_owned)
        .collect()
}

/// A string as `gsettings get` prints it in GVariant text form: `'claude'`,
/// or `"it's"` when it holds a single quote, with backslash escapes. `None`
/// for anything that is not a quoted string.
#[must_use]
pub fn parse_gvariant_string(text: &str) -> Option<String> {
    let text = text.trim();
    let quote = text.chars().next().filter(|c| matches!(c, '\'' | '"'))?;
    let inner = text.strip_prefix(quote)?.strip_suffix(quote)?;
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            out.push(chars.next()?);
        } else {
            out.push(c);
        }
    }
    Some(out)
}

/// `value` in GVariant text form, for `gsettings set`.
#[must_use]
pub fn gvariant_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('\'');
    for c in value.chars() {
        if matches!(c, '\'' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('\'');
    out
}

/// Chooses how to run `command` in a terminal: `xdg-terminal-exec` when it
/// is installed, else GNOME's `default-applications.terminal` setting
/// (`exec` and `exec-arg`) when its program is installed, else the first of
/// [`FALLBACK_TERMINALS`]. `found` maps program names to their paths.
#[must_use]
pub fn terminal_command(
    found: &BTreeMap<String, PathBuf>,
    gnome: Option<&(String, String)>,
    command: &[String],
) -> Option<Vec<String>> {
    let with = |head: Vec<String>| {
        let mut argv = head;
        argv.extend(command.iter().cloned());
        argv
    };
    if found.contains_key("xdg-terminal-exec") {
        return Some(with(vec!["xdg-terminal-exec".to_owned()]));
    }
    if let Some((exec, exec_arg)) = gnome
        && !exec.is_empty()
        && (exec.starts_with('/') || found.contains_key(exec.as_str()))
    {
        let mut head = vec![exec.clone()];
        if !exec_arg.is_empty() {
            head.push(exec_arg.clone());
        }
        return Some(with(head));
    }
    FALLBACK_TERMINALS
        .iter()
        .find(|(name, _)| found.contains_key(*name))
        .map(|(name, args)| {
            let mut head = vec![(*name).to_owned()];
            head.extend(args.iter().map(|&arg| arg.to_owned()));
            with(head)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(names: &[&str]) -> BTreeMap<String, PathBuf> {
        names
            .iter()
            .map(|&name| (name.to_owned(), PathBuf::from(format!("/usr/bin/{name}"))))
            .collect()
    }

    fn argv(words: &[&str]) -> Vec<String> {
        words.iter().map(|&word| word.to_owned()).collect()
    }

    #[test]
    fn sandboxed_commands_go_through_flatpak_spawn() {
        let command = HostRunner::new(true).command("omp", ["--version"], true);
        assert_eq!(command.get_program(), "flatpak-spawn");
        let args: Vec<_> = command.get_args().collect();
        assert_eq!(args, ["--host", "--watch-bus", "omp", "--version"]);

        let command = HostRunner::new(true).command("kgx", ["--"], false);
        let args: Vec<_> = command.get_args().collect();
        assert_eq!(args, ["--host", "kgx", "--"]);

        let command = HostRunner::new(false).command("omp", ["--version"], true);
        assert_eq!(command.get_program(), "omp");
    }

    #[test]
    fn the_probe_keeps_absolute_paths_for_names_asked_for() {
        let output = "omp\t/home/u/.local/bin/omp\nll\tll\nclaude\t/usr/bin/claude\nnope\n";
        let found = parse_probe(output, &["omp", "ll", "codex"]);
        assert_eq!(found.len(), 1);
        assert_eq!(found["omp"], PathBuf::from("/home/u/.local/bin/omp"));
    }

    #[test]
    fn the_probe_script_finds_programs() {
        let script = probe_script();
        let output = Command::new("sh")
            .args(["-c", &script, "sh", "sh", "surely-not-a-program-xyz"])
            .output()
            .unwrap();
        let found = parse_probe(&String::from_utf8_lossy(&output.stdout), &["sh"]);
        assert!(found["sh"].is_absolute());
        assert_eq!(found.len(), 1);
    }

    #[test]
    fn flatpak_list() {
        let list = parse_flatpak_list("org.tunaos.Agents\ncom.anthropic.ClaudeDesktop\n\n");
        assert!(list.contains("org.tunaos.Agents"));
        assert_eq!(list.len(), 2);
    }

    #[test]
    fn gvariant_strings_round_trip() {
        for value in ["", "claude", "it's", r"back\slash", "\"quoted\""] {
            assert_eq!(
                parse_gvariant_string(&gvariant_string(value)).as_deref(),
                Some(value)
            );
        }
        assert_eq!(parse_gvariant_string("\"it's\"").as_deref(), Some("it's"));
        assert_eq!(parse_gvariant_string("@as []"), None);
    }

    #[test]
    fn terminal_preference_order() {
        let cmd = argv(&["omp", "login", "github-copilot"]);
        let gnome = ("kgx".to_owned(), "-e".to_owned());
        assert_eq!(
            terminal_command(&found(&["xdg-terminal-exec", "kgx"]), Some(&gnome), &cmd).unwrap(),
            argv(&["xdg-terminal-exec", "omp", "login", "github-copilot"])
        );
        assert_eq!(
            terminal_command(&found(&["kgx", "ptyxis"]), Some(&gnome), &cmd).unwrap(),
            argv(&["kgx", "-e", "omp", "login", "github-copilot"])
        );
        // A GNOME setting naming a terminal that is not installed is skipped.
        let missing = ("xterm".to_owned(), "-x".to_owned());
        assert_eq!(
            terminal_command(&found(&["foot", "ghostty"]), Some(&missing), &cmd).unwrap(),
            argv(&["ghostty", "-e", "omp", "login", "github-copilot"])
        );
        assert_eq!(terminal_command(&found(&[]), None, &cmd), None);
    }
}
