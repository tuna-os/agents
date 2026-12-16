//! omp's saved sessions, listed from disk.
//!
//! omp's RPC mode opens sessions (`switch_session`, `open_session`) but has
//! no command that lists them, so the list is read where omp writes it:
//! `<agent dir>/sessions/<project>/<time>_<id>.jsonl`, the agent dir being
//! `$PI_CODING_AGENT_DIR` or `~/.omp/agent`. Each file starts with a `title`
//! record (padded, so omp can rewrite it in place) and the `session` header
//! (`id`, `cwd`); only the head of each file is read.
//!
//! Everything here blocks: call it off the main loop.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde_json::Value;

/// How much of each file is read to find its title and first prompt.
const HEAD_BYTES: u64 = 64 * 1024;

/// A saved session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionInfo {
    /// The session's id, which `switch_session` takes.
    pub id: String,
    /// The title omp gave it, if any yet.
    pub title: Option<String>,
    /// The first thing the user asked, if it is in the head of the file.
    pub first_prompt: Option<String>,
    /// The directory it ran in.
    pub cwd: Option<String>,
    /// The file.
    pub path: PathBuf,
    /// When the file last changed.
    pub modified: Option<SystemTime>,
}

impl SessionInfo {
    /// What to call it in a list: its title, else its first prompt's first
    /// line, else "Untitled Chat".
    #[must_use]
    pub fn display_title(&self) -> String {
        self.title
            .as_deref()
            .or(self.first_prompt.as_deref())
            .and_then(|text| text.lines().map(str::trim).find(|line| !line.is_empty()))
            .unwrap_or("Untitled Chat")
            .to_owned()
    }

    /// Reads a session from the head of its file. `None` when there is no
    /// `session` header, or nothing was ever asked in it.
    #[must_use]
    pub fn from_head(head: &str, path: PathBuf, modified: Option<SystemTime>) -> Option<Self> {
        let mut id = None;
        let mut cwd = None;
        let mut title = None;
        let mut first_prompt = None;
        // The last line of a cut head may be partial; it simply fails to parse.
        for line in head.lines() {
            let Ok(record) = serde_json::from_str::<Value>(line) else {
                continue;
            };
            let text = |key: &str| record.get(key).and_then(Value::as_str).map(str::to_owned);
            match record.get("type").and_then(Value::as_str) {
                Some("title") => title = text("title").filter(|t| !t.trim().is_empty()),
                Some("session") => {
                    id = text("id");
                    cwd = text("cwd");
                }
                Some("message") if first_prompt.is_none() => {
                    if let Some(message) =
                        record.get("message").and_then(crate::Message::from_value)
                        && message.role == crate::Role::User
                    {
                        first_prompt = Some(message.text()).filter(|t| !t.trim().is_empty());
                    }
                }
                _ => {}
            }
            if id.is_some() && title.is_some() && first_prompt.is_some() {
                break;
            }
        }
        if title.is_none() && first_prompt.is_none() {
            return None;
        }
        Some(Self {
            id: id?,
            title,
            first_prompt,
            cwd,
            path,
            modified,
        })
    }
}

/// Where omp keeps sessions for this user, from `PI_CODING_AGENT_DIR` and
/// `HOME`.
#[must_use]
pub fn default_dir() -> Option<PathBuf> {
    dir_from(
        std::env::var_os("PI_CODING_AGENT_DIR").map(PathBuf::from),
        std::env::var_os("HOME").map(PathBuf::from),
    )
}

fn dir_from(agent_dir: Option<PathBuf>, home: Option<PathBuf>) -> Option<PathBuf> {
    let agent_dir = agent_dir
        .filter(|dir| !dir.as_os_str().is_empty())
        .or_else(|| home.map(|home| home.join(".omp/agent")))?;
    Some(agent_dir.join("sessions"))
}

/// The sessions under `dir` (one folder per project), newest first, at
/// most `limit`. A missing `dir` is an empty list; unreadable files are
/// skipped.
///
/// # Errors
///
/// When `dir` exists but cannot be read.
pub fn list(dir: &Path, limit: usize) -> std::io::Result<Vec<SessionInfo>> {
    let projects = match std::fs::read_dir(dir) {
        Ok(projects) => projects,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err),
    };
    let mut files: Vec<(Option<SystemTime>, PathBuf)> = projects
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|project| std::fs::read_dir(project.path()).ok())
        .flatten()
        .flatten()
        .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "jsonl"))
        .map(|entry| {
            let modified = entry.metadata().and_then(|meta| meta.modified()).ok();
            (modified, entry.path())
        })
        .collect();
    files.sort_by(|a, b| b.0.cmp(&a.0));
    let mut sessions = Vec::new();
    for (modified, path) in files {
        if sessions.len() == limit {
            break;
        }
        let Ok(file) = std::fs::File::open(&path) else {
            continue;
        };
        let mut head = Vec::new();
        if file.take(HEAD_BYTES).read_to_end(&mut head).is_err() {
            continue;
        }
        let head = String::from_utf8_lossy(&head);
        if let Some(session) = SessionInfo::from_head(&head, path, modified) {
            sessions.push(session);
        }
    }
    Ok(sessions)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: &str = r#"{"type":"title","v":1,"title":"Configure the printer","source":"auto","updatedAt":"2026-10-11T14:40:02.787Z","pad":"      "}
{"type":"session","version":3,"id":"01a12b34-c95d-7786-a43b-871838f8cc06","timestamp":"2026-10-11T13:44:02.141Z","cwd":"/home/user"}
{"type":"model_change","id":"f151f156","parentId":null,"timestamp":"2026-10-11T13:44:02.381Z","model":"openai-codex/gpt-6-luna"}
{"type":"message","id":"bb8c3256","parentId":"a902109a","timestamp":"2026-10-11T14:33:12.129Z","message":{"role":"user","content":[{"type":"text","text":"Why does my printer\nnot print?"}]}}
{"type":"message","id":"cut","message":{"role":"assis"#;

    #[test]
    fn title_and_header_from_the_head() {
        let session = SessionInfo::from_head(HEAD, "a.jsonl".into(), None).unwrap();
        assert_eq!(session.id, "01a12b34-c95d-7786-a43b-871838f8cc06");
        assert_eq!(session.title.as_deref(), Some("Configure the printer"));
        assert_eq!(session.cwd.as_deref(), Some("/home/user"));
        assert_eq!(
            session.first_prompt.as_deref(),
            Some("Why does my printer\nnot print?")
        );
        assert_eq!(session.display_title(), "Configure the printer");
    }

    #[test]
    fn untitled_sessions_use_the_first_prompt_and_empty_ones_are_skipped() {
        let untitled: String = HEAD.lines().skip(1).collect::<Vec<_>>().join("\n");
        let session = SessionInfo::from_head(&untitled, "b.jsonl".into(), None).unwrap();
        assert_eq!(session.display_title(), "Why does my printer");
        let empty: String = HEAD.lines().skip(1).take(2).collect::<Vec<_>>().join("\n");
        assert!(SessionInfo::from_head(&empty, "c.jsonl".into(), None).is_none());
    }

    #[test]
    fn the_agent_dir_comes_from_the_environment_or_home() {
        assert_eq!(
            dir_from(None, Some("/home/u".into())),
            Some(PathBuf::from("/home/u/.omp/agent/sessions"))
        );
        assert_eq!(
            dir_from(Some("/x".into()), Some("/home/u".into())),
            Some(PathBuf::from("/x/sessions"))
        );
        assert_eq!(dir_from(Some(PathBuf::new()), None), None);
    }

    #[test]
    fn lists_newest_first_across_projects() {
        let root = std::env::temp_dir().join(format!("omp-rpc-sessions-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for (project, name, title) in [
            ("-home-u", "old.jsonl", "Older"),
            ("-home-u-src", "new.jsonl", "Newer"),
        ] {
            std::fs::create_dir_all(root.join(project)).unwrap();
            let head = HEAD.replace("Configure the printer", title);
            std::fs::write(root.join(project).join(name), head).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        std::fs::write(root.join("-home-u/notes.txt"), "not a session").unwrap();
        std::fs::write(
            root.join("-home-u/empty.jsonl"),
            HEAD.lines().nth(1).unwrap(),
        )
        .unwrap();

        let sessions = list(&root, 10).unwrap();
        let titles: Vec<_> = sessions.iter().map(SessionInfo::display_title).collect();
        assert_eq!(titles, ["Newer", "Older"]);
        assert_eq!(list(&root, 1).unwrap().len(), 1);
        assert!(list(&root.join("missing"), 10).unwrap().is_empty());
        std::fs::remove_dir_all(&root).unwrap();
    }
}
