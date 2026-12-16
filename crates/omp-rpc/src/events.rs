//! omp's agent and session events, typed.
//!
//! [`Event::Other`](crate::Event::Other) carries every frame that is not a
//! response or a UI request as JSON. [`AgentEvent::parse`] reads the ones a
//! chat renders; anything else stays [`AgentEvent::Other`] so a newer omp
//! adding events breaks nothing.
//!
//! The shapes come from omp 19.4–19.6 (`tests/fixtures/chat_*.transcript`
//! were captured from it): a run is `agent_start`, then per turn
//! `turn_start`, `message_start` / `message_update` / `message_end` for each
//! message, `tool_execution_*` for each tool call, `turn_end`; then
//! `agent_end` and a `prompt_result` naming the prompt it answers.

use serde::Deserialize;
use serde_json::Value;

/// Who wrote a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// The person.
    User,
    /// The model.
    Assistant,
    /// A tool's result.
    ToolResult,
    /// Anything else (`custom` messages omp injects, `bashExecution`, …).
    Other,
}

impl Role {
    fn from_str(role: &str) -> Self {
        match role {
            "user" => Self::User,
            "assistant" => Self::Assistant,
            "toolResult" => Self::ToolResult,
            _ => Self::Other,
        }
    }
}

/// One part of a message's content.
#[derive(Debug, Clone, PartialEq)]
pub enum Content {
    /// Text (Markdown for the assistant).
    Text(String),
    /// The model's reasoning.
    Thinking(String),
    /// A tool call the model makes.
    ToolCall {
        /// Its id, which the `tool_execution_*` events echo.
        id: String,
        /// The tool.
        name: String,
        /// Its arguments.
        arguments: Value,
    },
    /// An image or anything else.
    Other,
}

/// A message in a session: what `get_messages` lists and what
/// `message_end` carries.
#[derive(Debug, Clone, PartialEq)]
pub struct Message {
    /// Who wrote it.
    pub role: Role,
    /// Its content, in order.
    pub content: Vec<Content>,
    /// For a tool result: the call it answers.
    pub tool_call_id: Option<String>,
    /// For a tool result: the tool.
    pub tool_name: Option<String>,
    /// For a tool result: whether the tool failed.
    pub is_error: bool,
    /// For an assistant message: `stop`, `toolUse`, `error`, `aborted`, ….
    pub stop_reason: Option<String>,
    /// For an assistant message that failed: why.
    pub error_message: Option<String>,
}

impl Message {
    /// Reads a message object. `None` when it has no `role`.
    #[must_use]
    pub fn from_value(value: &Value) -> Option<Self> {
        let role = Role::from_str(value.get("role")?.as_str()?);
        let content = match value.get("content") {
            Some(Value::String(text)) => vec![Content::Text(text.clone())],
            Some(Value::Array(parts)) => parts.iter().map(content_from).collect(),
            _ => Vec::new(),
        };
        let text = |key: &str| value.get(key).and_then(Value::as_str).map(str::to_owned);
        Some(Self {
            role,
            content,
            tool_call_id: text("toolCallId"),
            tool_name: text("toolName"),
            is_error: value
                .get("isError")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            stop_reason: text("stopReason"),
            error_message: text("errorMessage"),
        })
    }

    /// The text parts, joined by blank lines.
    #[must_use]
    pub fn text(&self) -> String {
        let parts: Vec<&str> = self
            .content
            .iter()
            .filter_map(|part| match part {
                Content::Text(text) => Some(text.as_str()),
                _ => None,
            })
            .collect();
        parts.join("\n\n")
    }
}

fn content_from(part: &Value) -> Content {
    let text = |key: &str| {
        part.get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    match part.get("type").and_then(Value::as_str) {
        Some("text") => Content::Text(text("text")),
        Some("thinking") => Content::Thinking(text("thinking")),
        Some("toolCall") => Content::ToolCall {
            id: text("id"),
            name: text("name"),
            arguments: part.get("arguments").cloned().unwrap_or(Value::Null),
        },
        _ => Content::Other,
    }
}

/// How a prompt ended (`prompt_result`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PromptStatus {
    /// The agent finished.
    Completed,
    /// It was stopped.
    Aborted,
    /// It failed, with omp's message.
    Error(String),
}

/// An agent or session event a chat renders.
#[derive(Debug, Clone, PartialEq)]
pub enum AgentEvent {
    /// A run began.
    AgentStart,
    /// The run ended: nothing streams until the next prompt.
    AgentEnd,
    /// A message began. Its id groups the updates that follow.
    MessageStart {
        /// omp's id for it within the connection (`msg-3`).
        message_id: String,
        /// The message so far.
        message: Message,
    },
    /// More of an assistant message's text.
    TextDelta {
        /// The message.
        message_id: String,
        /// Which content part.
        content_index: usize,
        /// The new text.
        delta: String,
    },
    /// More of an assistant message's reasoning.
    ThinkingDelta {
        /// The message.
        message_id: String,
        /// The new text.
        delta: String,
    },
    /// The model finished writing a tool call (its arguments are whole).
    ToolCallEnd {
        /// The message.
        message_id: String,
        /// Its id.
        id: String,
        /// The tool.
        name: String,
        /// Its arguments.
        arguments: Value,
    },
    /// A message is complete.
    MessageEnd {
        /// The message.
        message_id: String,
        /// The whole message.
        message: Message,
    },
    /// A tool began running.
    ToolStart {
        /// The tool call's id.
        id: String,
        /// The tool.
        name: String,
        /// Its arguments.
        args: Value,
    },
    /// A running tool reported progress.
    ToolUpdate {
        /// The tool call's id.
        id: String,
        /// The text of its partial result.
        output: String,
    },
    /// A tool finished.
    ToolEnd {
        /// The tool call's id.
        id: String,
        /// The text of its result.
        output: String,
        /// Whether it failed (a denied approval included).
        is_error: bool,
    },
    /// The prompt with this command id is done.
    PromptResult {
        /// The `prompt` command's id.
        id: Option<String>,
        /// How it ended.
        status: PromptStatus,
    },
    /// Something to tell the user (`notice`).
    Notice {
        /// `info`, `warning` or `error`.
        level: String,
        /// The message.
        message: String,
    },
    /// Any other frame.
    Other(Value),
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ToolFrame {
    tool_call_id: String,
    #[serde(default)]
    tool_name: String,
    #[serde(default)]
    args: Value,
    #[serde(default)]
    result: Value,
    #[serde(default)]
    partial_result: Value,
    #[serde(default)]
    is_error: bool,
}

/// The text parts of a tool result (`{content: [{type: text, text}]}`).
#[must_use]
pub fn result_text(result: &Value) -> String {
    match result.get("content") {
        Some(Value::Array(parts)) => parts
            .iter()
            .filter_map(|part| part.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n"),
        Some(Value::String(text)) => text.clone(),
        _ => String::new(),
    }
}

impl AgentEvent {
    /// Reads one event frame.
    #[must_use]
    pub fn parse(frame: &Value) -> Self {
        Self::try_parse(frame).unwrap_or_else(|| Self::Other(frame.clone()))
    }

    fn try_parse(frame: &Value) -> Option<Self> {
        let kind = frame.get("type")?.as_str()?;
        let message_id = || {
            frame
                .get("messageId")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        let tool = || serde_json::from_value::<ToolFrame>(frame.clone()).ok();
        Some(match kind {
            "agent_start" => Self::AgentStart,
            "agent_end" => Self::AgentEnd,
            "message_start" => Self::MessageStart {
                message_id: message_id(),
                message: Message::from_value(frame.get("message")?)?,
            },
            "message_end" => Self::MessageEnd {
                message_id: message_id(),
                message: Message::from_value(frame.get("message")?)?,
            },
            "message_update" => {
                let update = frame.get("assistantMessageEvent")?;
                let delta = || {
                    update
                        .get("delta")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned()
                };
                match update.get("type")?.as_str()? {
                    "text_delta" => Self::TextDelta {
                        message_id: message_id(),
                        content_index: update
                            .get("contentIndex")
                            .and_then(Value::as_u64)
                            .and_then(|index| usize::try_from(index).ok())
                            .unwrap_or(0),
                        delta: delta(),
                    },
                    "thinking_delta" => Self::ThinkingDelta {
                        message_id: message_id(),
                        delta: delta(),
                    },
                    "toolcall_end" => {
                        let call = update.get("toolCall")?;
                        let Content::ToolCall {
                            id,
                            name,
                            arguments,
                        } = content_from(call)
                        else {
                            return None;
                        };
                        Self::ToolCallEnd {
                            message_id: message_id(),
                            id,
                            name,
                            arguments,
                        }
                    }
                    _ => return None,
                }
            }
            "tool_execution_start" => {
                let tool = tool()?;
                Self::ToolStart {
                    id: tool.tool_call_id,
                    name: tool.tool_name,
                    args: tool.args,
                }
            }
            "tool_execution_update" => {
                let tool = tool()?;
                Self::ToolUpdate {
                    id: tool.tool_call_id,
                    output: result_text(&tool.partial_result),
                }
            }
            "tool_execution_end" => {
                let tool = tool()?;
                let is_error = tool.is_error
                    || tool
                        .result
                        .get("isError")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                Self::ToolEnd {
                    id: tool.tool_call_id,
                    output: result_text(&tool.result),
                    is_error,
                }
            }
            "prompt_result" => Self::PromptResult {
                id: frame.get("id").and_then(Value::as_str).map(str::to_owned),
                status: match frame.get("status").and_then(Value::as_str) {
                    Some("aborted") => PromptStatus::Aborted,
                    Some("error") => PromptStatus::Error(
                        frame
                            .pointer("/error/message")
                            .and_then(Value::as_str)
                            .unwrap_or("The request failed.")
                            .to_owned(),
                    ),
                    _ => PromptStatus::Completed,
                },
            },
            "notice" => Self::Notice {
                level: frame
                    .get("level")
                    .and_then(Value::as_str)
                    .unwrap_or("info")
                    .to_owned(),
                message: frame.get("message")?.as_str()?.to_owned(),
            },
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn text_deltas_and_tool_ends() {
        let delta = AgentEvent::parse(&json!({
            "type": "message_update", "messageId": "msg-2",
            "assistantMessageEvent": {"type": "text_delta", "contentIndex": 0, "delta": "Hi", "partial": {}}
        }));
        assert_eq!(
            delta,
            AgentEvent::TextDelta {
                message_id: "msg-2".into(),
                content_index: 0,
                delta: "Hi".into()
            }
        );
        let end = AgentEvent::parse(&json!({
            "type": "tool_execution_end", "toolCallId": "c1", "toolName": "eval",
            "result": {"content": [{"type": "text", "text": "nope"}], "isError": true}, "isError": true
        }));
        assert_eq!(
            end,
            AgentEvent::ToolEnd {
                id: "c1".into(),
                output: "nope".into(),
                is_error: true
            }
        );
    }

    #[test]
    fn messages_with_string_or_array_content() {
        let user = Message::from_value(&json!({"role": "user", "content": "hello"})).unwrap();
        assert_eq!(user.role, Role::User);
        assert_eq!(user.text(), "hello");
        let assistant = Message::from_value(&json!({
            "role": "assistant",
            "content": [{"type": "thinking", "thinking": "hm"}, {"type": "text", "text": "Hi"},
                        {"type": "toolCall", "id": "c", "name": "read", "arguments": {"path": "."}}],
            "stopReason": "toolUse"
        }))
        .unwrap();
        assert_eq!(assistant.text(), "Hi");
        assert_eq!(assistant.content.len(), 3);
        assert_eq!(assistant.stop_reason.as_deref(), Some("toolUse"));
    }

    #[test]
    fn unknown_events_pass_through() {
        let frame = json!({"type": "queue_update", "steering": []});
        assert_eq!(AgentEvent::parse(&frame), AgentEvent::Other(frame));
        let result = AgentEvent::parse(&json!({
            "type": "prompt_result", "id": "p1", "status": "error", "error": {"message": "quota"}
        }));
        assert_eq!(
            result,
            AgentEvent::PromptResult {
                id: Some("p1".into()),
                status: PromptStatus::Error("quota".into())
            }
        );
    }
}
