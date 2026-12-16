//! A conversation as the window shows it, folded from omp's events.
//!
//! [`Transcript::apply`] takes each [`AgentEvent`] and says which
//! [`Item`]s changed, so the view rebuilds only those. Replies stream into
//! one [`Item::Assistant`] per message; each tool call is an [`Item::Tool`]
//! whose status follows `tool_execution_*`. [`Transcript::from_messages`]
//! builds the same items from a saved session's `get_messages`.

use std::collections::HashMap;

use omp_rpc::{AgentEvent, Content, Message, PromptStatus, Role};
use serde_json::Value;

/// Where a tool call is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolStatus {
    /// The model asked for it; it has not started (it may be waiting for
    /// approval).
    Requested,
    /// It is running.
    Running,
    /// It finished.
    Done,
    /// It failed or was denied.
    Failed,
}

/// A tool call.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolCall {
    /// omp's id for it.
    pub id: String,
    /// The tool (`bash`, `read`, `edit`, …).
    pub name: String,
    /// Its arguments.
    pub args: Value,
    /// Where it is.
    pub status: ToolStatus,
    /// Its output so far.
    pub output: String,
}

impl ToolCall {
    /// One line saying what the call does: its command, path, title, ….
    #[must_use]
    pub fn summary(&self) -> String {
        summary(&self.args)
    }
}

/// How long a summary may be, in characters.
const SUMMARY_CHARS: usize = 120;

/// One line saying what a tool call with these arguments does.
#[must_use]
pub fn summary(args: &Value) -> String {
    const KEYS: &[&str] = &[
        "command",
        "path",
        "file_path",
        "title",
        "pattern",
        "url",
        "query",
        "description",
    ];
    let text = KEYS
        .iter()
        .find_map(|key| args.get(*key).and_then(Value::as_str))
        .or_else(|| {
            args.as_object()
                .and_then(|args| args.values().find_map(Value::as_str))
        })
        .unwrap_or_default();
    let line = text.lines().next().unwrap_or_default().trim();
    if line.chars().count() > SUMMARY_CHARS {
        let cut: String = line.chars().take(SUMMARY_CHARS - 1).collect();
        format!("{cut}…")
    } else {
        line.to_owned()
    }
}

/// One thing in the conversation.
#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    /// What the user asked.
    User(String),
    /// A reply, Markdown. `error` is set when the model failed.
    Assistant {
        /// The Markdown so far.
        text: String,
        /// Why the reply failed, if it did.
        error: Option<String>,
    },
    /// A tool call.
    Tool(ToolCall),
    /// Something omp wants the user to know.
    Notice {
        /// Whether it is an error (else a warning or a remark).
        error: bool,
        /// The text.
        text: String,
    },
}

/// What [`Transcript::apply`] changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    /// An item was appended at this index.
    Added(usize),
    /// The item at this index changed.
    Updated(usize),
    /// Whether a reply is streaming changed.
    Streaming(bool),
}

/// A conversation.
#[derive(Debug, Default, Clone)]
pub struct Transcript {
    items: Vec<Item>,
    streaming: bool,
    /// Assistant messages by omp's message id.
    messages: HashMap<String, usize>,
    /// Tool calls by id.
    tools: HashMap<String, usize>,
}

impl Transcript {
    /// An empty conversation.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// A saved conversation, from `get_messages`.
    #[must_use]
    pub fn from_messages(messages: &[Message]) -> Self {
        let mut transcript = Self::new();
        for message in messages {
            transcript.add_message(None, message);
        }
        for item in &mut transcript.items {
            if let Item::Tool(call) = item
                && matches!(call.status, ToolStatus::Requested | ToolStatus::Running)
            {
                // Its result never made it into the session.
                call.status = ToolStatus::Failed;
            }
        }
        transcript
    }

    /// The items, oldest first.
    #[must_use]
    pub fn items(&self) -> &[Item] {
        &self.items
    }

    /// Whether a reply is streaming.
    #[must_use]
    pub fn is_streaming(&self) -> bool {
        self.streaming
    }

    /// Whether nothing has been said yet.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    fn push(&mut self, item: Item, changes: &mut Vec<Change>) -> usize {
        self.items.push(item);
        let index = self.items.len() - 1;
        changes.push(Change::Added(index));
        index
    }

    fn set_streaming(&mut self, streaming: bool, changes: &mut Vec<Change>) {
        if self.streaming != streaming {
            self.streaming = streaming;
            changes.push(Change::Streaming(streaming));
        }
    }

    /// The assistant item for a message, created on first use.
    fn assistant(&mut self, message_id: &str, changes: &mut Vec<Change>) -> usize {
        if let Some(index) = self.messages.get(message_id) {
            return *index;
        }
        let index = self.push(
            Item::Assistant {
                text: String::new(),
                error: None,
            },
            changes,
        );
        if !message_id.is_empty() {
            self.messages.insert(message_id.to_owned(), index);
        }
        index
    }

    fn tool(&mut self, id: &str, name: &str, args: &Value, changes: &mut Vec<Change>) -> usize {
        if let Some(index) = self.tools.get(id) {
            if let Some(Item::Tool(call)) = self.items.get_mut(*index)
                && call.args.is_null()
                && !args.is_null()
            {
                call.args = args.clone();
                changes.push(Change::Updated(*index));
            }
            return *index;
        }
        let index = self.push(
            Item::Tool(ToolCall {
                id: id.to_owned(),
                name: name.to_owned(),
                args: args.clone(),
                status: ToolStatus::Requested,
                output: String::new(),
            }),
            changes,
        );
        self.tools.insert(id.to_owned(), index);
        index
    }

    fn update_tool(&mut self, id: &str, changes: &mut Vec<Change>, f: impl FnOnce(&mut ToolCall)) {
        let index = self.tool(id, "", &Value::Null, changes);
        if let Some(Item::Tool(call)) = self.items.get_mut(index) {
            f(call);
            changes.push(Change::Updated(index));
        }
    }

    /// Adds a whole message: a user's, an assistant's with its tool calls,
    /// or a tool result.
    fn add_message(&mut self, message_id: Option<&str>, message: &Message) -> Vec<Change> {
        let mut changes = Vec::new();
        match message.role {
            Role::User => {
                let text = message.text();
                if !text.trim().is_empty() {
                    self.push(Item::User(text), &mut changes);
                }
            }
            Role::Assistant => {
                let text = message.text();
                let error = match message.stop_reason.as_deref() {
                    Some("error") => Some(
                        message
                            .error_message
                            .clone()
                            .unwrap_or_else(|| "The model reported an error.".to_owned()),
                    ),
                    _ => None,
                };
                let streamed = message_id.and_then(|id| self.messages.get(id).copied());
                if streamed.is_some() || !text.trim().is_empty() || error.is_some() {
                    let index = match (streamed, message_id) {
                        (Some(index), _) => index,
                        (None, Some(id)) => self.assistant(id, &mut changes),
                        (None, None) => self.assistant("", &mut changes),
                    };
                    if let Some(Item::Assistant {
                        text: old,
                        error: e,
                    }) = self.items.get_mut(index)
                        && (*old != text || *e != error)
                    {
                        *old = text;
                        *e = error;
                        changes.push(Change::Updated(index));
                    }
                }
                for part in &message.content {
                    if let Content::ToolCall {
                        id,
                        name,
                        arguments,
                    } = part
                    {
                        self.tool(id, name, arguments, &mut changes);
                    }
                }
            }
            Role::ToolResult => {
                if let Some(id) = &message.tool_call_id {
                    let output = message.text();
                    let failed = message.is_error;
                    let name = message.tool_name.clone().unwrap_or_default();
                    let index = self.tool(id, &name, &Value::Null, &mut changes);
                    if let Some(Item::Tool(call)) = self.items.get_mut(index) {
                        call.output = output;
                        call.status = if failed {
                            ToolStatus::Failed
                        } else {
                            ToolStatus::Done
                        };
                        changes.push(Change::Updated(index));
                    }
                }
            }
            Role::Other => {}
        }
        changes
    }

    /// Folds one event in.
    pub fn apply(&mut self, event: &AgentEvent) -> Vec<Change> {
        let mut changes = Vec::new();
        match event {
            AgentEvent::AgentStart => self.set_streaming(true, &mut changes),
            AgentEvent::AgentEnd => self.set_streaming(false, &mut changes),
            AgentEvent::MessageStart { message, .. } if message.role == Role::User => {
                // The user's own message is echoed at its start; it does not
                // change afterwards.
                changes = self.add_message(None, message);
                self.set_streaming(true, &mut changes);
            }
            AgentEvent::MessageStart { .. } => {}
            AgentEvent::TextDelta {
                message_id, delta, ..
            } => {
                let index = self.assistant(message_id, &mut changes);
                if let Some(Item::Assistant { text, .. }) = self.items.get_mut(index) {
                    text.push_str(delta);
                    changes.push(Change::Updated(index));
                }
            }
            AgentEvent::ToolCallEnd {
                id,
                name,
                arguments,
                ..
            } => {
                self.tool(id, name, arguments, &mut changes);
            }
            AgentEvent::MessageEnd {
                message_id,
                message,
            } if message.role != Role::User => {
                changes = self.add_message(Some(message_id), message);
            }
            AgentEvent::ToolStart { id, name, args } => {
                self.tool(id, name, args, &mut changes);
                self.update_tool(id, &mut changes, |call| {
                    call.status = ToolStatus::Running;
                });
            }
            AgentEvent::ToolUpdate { id, output } => {
                self.update_tool(id, &mut changes, |call| call.output.clone_from(output));
            }
            AgentEvent::ToolEnd {
                id,
                output,
                is_error,
            } => {
                self.update_tool(id, &mut changes, |call| {
                    call.output.clone_from(output);
                    call.status = if *is_error {
                        ToolStatus::Failed
                    } else {
                        ToolStatus::Done
                    };
                });
            }
            AgentEvent::PromptResult { status, .. } => {
                for item in &mut self.items {
                    if let Item::Tool(call) = item
                        && call.status == ToolStatus::Requested
                    {
                        call.status = ToolStatus::Failed;
                    }
                }
                match status {
                    PromptStatus::Completed => {}
                    PromptStatus::Aborted => {
                        self.push(
                            Item::Notice {
                                error: false,
                                text: "Stopped.".to_owned(),
                            },
                            &mut changes,
                        );
                    }
                    PromptStatus::Error(message) => {
                        self.push(
                            Item::Notice {
                                error: true,
                                text: message.clone(),
                            },
                            &mut changes,
                        );
                    }
                }
                self.set_streaming(false, &mut changes);
            }
            AgentEvent::Notice { level, message } if level == "warning" || level == "error" => {
                self.push(
                    Item::Notice {
                        error: level == "error",
                        text: message.clone(),
                    },
                    &mut changes,
                );
            }
            AgentEvent::MessageEnd { .. }
            | AgentEvent::ThinkingDelta { .. }
            | AgentEvent::Notice { .. }
            | AgentEvent::Other(_) => {}
        }
        changes
    }

    /// Notes that the connection to omp ended: nothing streams any more.
    pub fn stop(&mut self) -> Vec<Change> {
        let mut changes = Vec::new();
        self.set_streaming(false, &mut changes);
        changes
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn summaries_prefer_the_command_or_path() {
        assert_eq!(summary(&json!({"command": "ls -la\nmore"})), "ls -la");
        assert_eq!(
            summary(&json!({"path": "/etc/hosts", "limit": 3})),
            "/etc/hosts"
        );
        assert_eq!(summary(&json!({"op": "init"})), "init");
        assert_eq!(summary(&Value::Null), "");
        let long = "x".repeat(300);
        assert_eq!(summary(&json!({ "command": long })).chars().count(), 120);
    }
}
