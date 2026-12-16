//! The wire types of omp's RPC mode that this crate understands.
//!
//! omp writes one JSON object per line on stdout. Every frame has a `type`;
//! the ones a host must act on are `ready` (once, at startup), `response`
//! (correlated with a command by `id`) and `extension_ui_request` (dialogs
//! and fire-and-forget presentation updates). Everything else is an agent or
//! session event, passed through untouched as [`Frame::Event`] so the chat
//! frontend can read it without this crate having to model it first.
//!
//! The reference is omp's `docs/rpc.md`; the fixtures under
//! `tests/fixtures/` are transcripts captured from omp 19.6.1.

use serde::Deserialize;
use serde_json::Value;

/// The protocol version this client speaks. omp starts every connection in
/// v1; v2 (chunked oversized frames) is opt-in and not negotiated here, which
/// is fine for sign-in and model listing, whose frames are small.
pub const PROTOCOL_VERSION: u32 = 1;

/// The `ready` frame omp writes before it reads any command.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Ready {
    /// The protocol the connection starts in.
    pub protocol_version: u32,
    /// Every version the server could switch to.
    #[serde(default)]
    pub supported_protocol_versions: Vec<u32>,
    /// The largest physical stdout frame, newline included.
    #[serde(default)]
    pub max_frame_bytes: Option<u64>,
}

/// A command's result, as omp reports it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Response {
    /// The id of the command this answers. Absent for `parse` failures.
    #[serde(default)]
    pub id: Option<String>,
    /// The command's `type`, or `parse` for a line omp could not read.
    pub command: String,
    /// Whether the command succeeded.
    pub success: bool,
    /// The payload of a success.
    #[serde(default)]
    pub data: Option<Value>,
    /// The message of a failure.
    #[serde(default)]
    pub error: Option<String>,
    /// A machine-readable failure code, when the command has one.
    #[serde(default)]
    pub code: Option<String>,
}

/// A request from omp's extension UI sub-protocol.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UiRequest {
    /// Ask for a line of text. Answer with [`UiAnswer::Value`] or
    /// [`UiAnswer::Cancelled`].
    Input {
        /// The request id the answer must echo.
        id: String,
        /// The question.
        title: String,
        /// Example text for the entry.
        placeholder: Option<String>,
        /// How long omp waits, in milliseconds.
        timeout_ms: Option<u64>,
    },
    /// Ask yes or no. Answer with [`UiAnswer::Confirmed`].
    Confirm {
        /// The request id the answer must echo.
        id: String,
        /// The question's title.
        title: String,
        /// The question.
        message: Option<String>,
    },
    /// Ask to pick one of `options`. Answer with [`UiAnswer::Value`].
    Select {
        /// The request id the answer must echo.
        id: String,
        /// The question.
        title: String,
        /// The labels to choose from.
        options: Vec<String>,
    },
    /// Open `url` in the browser. Fire-and-forget.
    OpenUrl {
        /// The page to open.
        url: String,
        /// A short loopback redirect to the same page, the better thing to
        /// copy because it survives truncation.
        launch_url: Option<String>,
        /// What the user should do there.
        instructions: Option<String>,
    },
    /// Show a progress message. Fire-and-forget.
    Notify {
        /// The message.
        message: String,
        /// `info`, `warning` or `error`.
        kind: Option<String>,
    },
    /// omp gave up on an earlier dialog (timeout or abort): close it.
    Cancel {
        /// The id of the dialog to close.
        target_id: String,
    },
    /// Any other method (`editor`, `ask`, `setWidget`, `setStatus`, …).
    /// Dialog methods among them must still be answered or cancelled.
    Other {
        /// The request id.
        id: String,
        /// The method name.
        method: String,
        /// The whole frame.
        frame: Value,
    },
}

impl UiRequest {
    /// Whether omp waits for an answer to this request.
    #[must_use]
    pub fn needs_answer(&self) -> bool {
        match self {
            Self::Input { .. } | Self::Confirm { .. } | Self::Select { .. } => true,
            Self::OpenUrl { .. } | Self::Notify { .. } | Self::Cancel { .. } => false,
            Self::Other { method, .. } => matches!(method.as_str(), "editor" | "ask"),
        }
    }

    /// The id an answer to this request echoes, for those that take one.
    #[must_use]
    pub fn id(&self) -> Option<&str> {
        match self {
            Self::Input { id, .. }
            | Self::Confirm { id, .. }
            | Self::Select { id, .. }
            | Self::Other { id, .. } => Some(id),
            Self::OpenUrl { .. } | Self::Notify { .. } | Self::Cancel { .. } => None,
        }
    }

    fn from_frame(frame: Value) -> Option<Self> {
        let text = |key: &str| frame.get(key).and_then(Value::as_str).map(str::to_owned);
        let id = text("id").unwrap_or_default();
        let method = text("method")?;
        Some(match method.as_str() {
            "input" => Self::Input {
                id,
                title: text("title").unwrap_or_default(),
                placeholder: text("placeholder"),
                timeout_ms: frame.get("timeout").and_then(Value::as_u64),
            },
            "confirm" => Self::Confirm {
                id,
                title: text("title").unwrap_or_default(),
                message: text("message"),
            },
            "select" => Self::Select {
                id,
                title: text("title").unwrap_or_default(),
                options: frame
                    .get("options")
                    .and_then(Value::as_array)
                    .map(|options| {
                        options
                            .iter()
                            .filter_map(Value::as_str)
                            .map(str::to_owned)
                            .collect()
                    })
                    .unwrap_or_default(),
            },
            "open_url" => Self::OpenUrl {
                url: text("url")?,
                launch_url: text("launchUrl"),
                instructions: text("instructions"),
            },
            "notify" => Self::Notify {
                message: text("message").unwrap_or_default(),
                kind: text("notifyType"),
            },
            "cancel" => Self::Cancel {
                target_id: text("targetId")?,
            },
            _ => Self::Other { id, method, frame },
        })
    }
}

/// An answer to a [`UiRequest`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UiAnswer {
    /// Text for `input`, or a label for `select`.
    Value(String),
    /// An answer to `confirm`.
    Confirmed(bool),
    /// The user closed the dialog.
    Cancelled,
}

impl UiAnswer {
    pub(crate) fn to_frame(&self, id: &str) -> Value {
        match self {
            Self::Value(value) => {
                serde_json::json!({"type": "extension_ui_response", "id": id, "value": value})
            }
            Self::Confirmed(confirmed) => serde_json::json!({
                "type": "extension_ui_response", "id": id, "confirmed": confirmed
            }),
            Self::Cancelled => serde_json::json!({
                "type": "extension_ui_response", "id": id, "cancelled": true
            }),
        }
    }
}

/// One line of omp's stdout, classified.
#[derive(Debug, Clone, PartialEq)]
pub enum Frame {
    /// The startup frame.
    Ready(Ready),
    /// A command result.
    Response(Response),
    /// An extension UI request.
    Ui(UiRequest),
    /// Any other frame (agent and session events, `available_commands_update`,
    /// `config_warnings_changed`, …), untouched.
    Event(Value),
}

/// Why a line is not a frame.
#[derive(Debug, thiserror::Error)]
pub enum FrameError {
    /// The line is not a JSON object.
    #[error("not a JSON object: {0}")]
    Json(#[from] serde_json::Error),
    /// The object has no string `type`.
    #[error("frame has no type")]
    NoType,
}

impl Frame {
    /// Reads one stdout line.
    ///
    /// # Errors
    ///
    /// When the line is not a JSON object with a `type`, or a `ready` or
    /// `response` frame does not have that frame's shape.
    pub fn parse(line: &str) -> Result<Self, FrameError> {
        let value: Value = serde_json::from_str(line)?;
        let kind = value
            .get("type")
            .and_then(Value::as_str)
            .ok_or(FrameError::NoType)?;
        Ok(match kind {
            "ready" => Self::Ready(serde_json::from_value(value)?),
            "response" => Self::Response(serde_json::from_value(value)?),
            "extension_ui_request" => match UiRequest::from_frame(value.clone()) {
                Some(request) => Self::Ui(request),
                None => Self::Event(value),
            },
            _ => Self::Event(value),
        })
    }
}

/// A provider omp can sign in to (`get_login_providers`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Provider {
    /// The id `login` and `get_logout_accounts` take, e.g. `anthropic`.
    pub id: String,
    /// The display name, e.g. `Anthropic (Claude Pro/Max)`.
    pub name: String,
    /// Whether sign-in to it is possible on this machine.
    #[serde(default = "yes")]
    pub available: bool,
    /// Whether some credential already signs in to it.
    #[serde(default)]
    pub authenticated: bool,
}

const fn yes() -> bool {
    true
}

#[derive(Deserialize)]
pub(crate) struct Providers {
    pub providers: Vec<Provider>,
}

/// A stored credential (`get_logout_accounts`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    /// The id `logout` takes.
    pub credential_id: u64,
    /// The provider it signs in to.
    pub provider: String,
    /// A short name for it: an email address, or `API key #10`.
    pub label: String,
    /// A longer description.
    #[serde(default)]
    pub detail: Option<String>,
    /// `oauth` or `api_key`.
    #[serde(rename = "type", default)]
    pub kind: Option<String>,
    /// Whether the session may be using it.
    #[serde(default)]
    pub active: bool,
}

#[derive(Deserialize)]
pub(crate) struct Accounts {
    pub accounts: Vec<Account>,
}

/// What `logout` reports.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogoutResult {
    /// What still signs in to the provider (another credential, an
    /// environment variable or a config key), if anything.
    #[serde(default)]
    pub remaining_source: Option<String>,
}

/// A model omp can use (`get_available_models`). omp reports many more
/// fields; [`Model::raw`] keeps them.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Model {
    /// The model id within its provider.
    pub id: String,
    /// The display name.
    #[serde(default)]
    pub name: Option<String>,
    /// The provider id.
    pub provider: String,
    /// The context window, in tokens.
    #[serde(default)]
    pub context_window: Option<u64>,
    /// Whether it reasons before answering.
    #[serde(default)]
    pub reasoning: bool,
    /// The whole object omp sent.
    #[serde(skip)]
    pub raw: Value,
}

impl Model {
    /// `provider/id`, the form `--model` takes exactly.
    #[must_use]
    pub fn qualified_id(&self) -> String {
        format!("{}/{}", self.provider, self.id)
    }
}

/// The model a session uses, as `get_state` reports it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ModelRef {
    /// The model id within its provider.
    pub id: String,
    /// The provider id.
    pub provider: String,
    /// The display name.
    #[serde(default)]
    pub name: Option<String>,
}

/// A session's state (`get_state`). omp reports much more; this is what
/// the chat shows.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionState {
    /// The session's id, absent with `--no-session`.
    #[serde(default)]
    pub session_id: Option<String>,
    /// The model, absent when no provider is signed in.
    #[serde(default)]
    pub model: Option<ModelRef>,
    /// Whether a reply is streaming.
    #[serde(default)]
    pub is_streaming: bool,
    /// How many messages the session holds.
    #[serde(default)]
    pub message_count: u64,
}

pub(crate) fn models_from(data: Value) -> Result<Vec<Model>, serde_json::Error> {
    let list = data
        .get("models")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    list.into_iter()
        .map(|raw| {
            let mut model: Model = serde_json::from_value(raw.clone())?;
            model.raw = raw;
            Ok(model)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ready_frame_from_omp_19_6() {
        let frame = Frame::parse(
            r#"{"type":"ready","protocolVersion":1,"supportedProtocolVersions":[1,2],"maxFrameBytes":1048576,"maxReassembledFrameBytes":67108864,"supportsBashExcludeFromContext":true}"#,
        )
        .unwrap();
        assert_eq!(
            frame,
            Frame::Ready(Ready {
                protocol_version: 1,
                supported_protocol_versions: vec![1, 2],
                max_frame_bytes: Some(1_048_576),
            })
        );
    }

    #[test]
    fn fire_and_forget_requests_need_no_answer() {
        let Frame::Ui(widget) = Frame::parse(
            r#"{"type":"extension_ui_request","id":"x","method":"setWidget","widgetKey":"autoresearch"}"#,
        )
        .unwrap() else {
            panic!("not a UI request");
        };
        assert!(!widget.needs_answer());
        let Frame::Ui(input) = Frame::parse(
            r#"{"type":"extension_ui_request","id":"y","method":"input","title":"Paste your Z.AI API key","placeholder":"sk-...","timeout":600000}"#,
        )
        .unwrap() else {
            panic!("not a UI request");
        };
        assert!(input.needs_answer());
        assert_eq!(input.id(), Some("y"));
    }

    #[test]
    fn unknown_frames_pass_through() {
        let frame = Frame::parse(r#"{"type":"config_warnings_changed"}"#).unwrap();
        assert!(matches!(frame, Frame::Event(_)));
        assert!(Frame::parse("[]").is_err());
        assert!(Frame::parse("not json").is_err());
    }

    #[test]
    fn answers_have_the_documented_shape() {
        assert_eq!(
            UiAnswer::Cancelled.to_frame("a"),
            serde_json::json!({"type":"extension_ui_response","id":"a","cancelled":true})
        );
        assert_eq!(
            UiAnswer::Value("code".into()).to_frame("b"),
            serde_json::json!({"type":"extension_ui_response","id":"b","value":"code"})
        );
    }
}
