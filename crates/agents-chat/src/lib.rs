//! The chat's model, without GTK.
//!
//! The Agents window renders a [`Transcript`]: omp's agent events
//! ([`omp_rpc::AgentEvent`]) folded into user messages, replies and tool
//! calls. Replies are Markdown; [`markdown::blocks`] turns one into blocks a
//! label can show. Both are tested against transcripts recorded from omp
//! (`crates/omp-rpc/tests/fixtures/chat_*.transcript`).

pub mod markdown;
pub mod model_menu;
pub mod transcript;

pub use markdown::{Block, blocks};
pub use transcript::{Change, Item, ToolCall, ToolStatus, Transcript};
