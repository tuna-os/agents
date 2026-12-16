//! The transcript folded from omp's recorded and synthesized event streams
//! (crates/omp-rpc/tests/fixtures/chat_*.transcript): what the window
//! would show.

use std::path::PathBuf;

use agents_chat::{Block, Change, Item, ToolStatus, Transcript, blocks};
use omp_rpc::{AgentEvent, Message};
use serde_json::Value;

/// The frames omp writes in a transcript, minus responses and UI requests.
fn events(name: &str) -> Vec<AgentEvent> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../omp-rpc/tests/fixtures")
        .join(name);
    std::fs::read_to_string(&path)
        .unwrap_or_else(|err| panic!("{}: {err}", path.display()))
        .lines()
        .filter_map(|line| line.strip_prefix("<< "))
        .map(|frame| serde_json::from_str::<Value>(frame).unwrap())
        .filter(|frame| {
            !matches!(
                frame["type"].as_str(),
                Some("ready" | "response" | "extension_ui_request")
            )
        })
        .map(|frame| AgentEvent::parse(&frame))
        .collect()
}

fn fold(name: &str) -> (Transcript, Vec<Change>) {
    let mut transcript = Transcript::new();
    let mut changes = Vec::new();
    for event in events(name) {
        changes.extend(transcript.apply(&event));
    }
    (transcript, changes)
}

#[test]
fn recorded_reply_renders_text_then_a_failed_tool() {
    let (transcript, changes) = fold("chat_say_hi.transcript");
    let items = transcript.items();
    assert_eq!(items[0], Item::User("Say hi in three words.".into()));
    assert_eq!(
        items[1],
        Item::Assistant {
            text: "Hi there, friend.".into(),
            error: None
        }
    );
    // omp's injected custom message is not shown; the tool call is.
    let Item::Tool(call) = &items[2] else {
        panic!("{:?}", items[2]);
    };
    assert_eq!(call.name, "eval");
    assert_eq!(call.summary(), "Load eval helpers docs");
    assert_eq!(call.status, ToolStatus::Failed);
    assert!(call.output.starts_with("Cannot load help:// URL"));
    // Streaming started and stopped once each; every delta was an update.
    assert_eq!(
        changes
            .iter()
            .filter(|c| matches!(c, Change::Streaming(_)))
            .count(),
        2
    );
    assert!(!transcript.is_streaming());
    assert_eq!(
        blocks("Hi there, friend."),
        [Block::Paragraph("Hi there, friend.".into())]
    );
}

#[test]
fn denied_approval_marks_the_tool_failed() {
    let (transcript, _) = fold("chat_approval.transcript");
    let kinds: Vec<&str> = transcript
        .items()
        .iter()
        .map(|item| match item {
            Item::User(_) => "user",
            Item::Assistant { .. } => "assistant",
            Item::Tool(_) => "tool",
            Item::Notice { .. } => "notice",
        })
        .collect();
    assert_eq!(kinds, ["user", "assistant", "tool", "assistant"]);
    let Item::Tool(call) = &transcript.items()[2] else {
        unreachable!()
    };
    assert_eq!(call.summary(), "rm -rf build");
    assert_eq!(call.status, ToolStatus::Failed);
    assert_eq!(call.output, "Tool call denied by user: bash");
}

#[test]
fn streaming_is_visible_mid_reply_and_abort_leaves_a_notice() {
    let all = events("chat_abort.transcript");
    let mut transcript = Transcript::new();
    let mid = all
        .iter()
        .position(|e| matches!(e, AgentEvent::TextDelta { .. }))
        .unwrap();
    for event in &all[..=mid] {
        transcript.apply(event);
    }
    assert!(transcript.is_streaming());
    assert_eq!(
        transcript.items()[1],
        Item::Assistant {
            text: "Roses are".into(),
            error: None
        }
    );
    for event in &all[mid + 1..] {
        transcript.apply(event);
    }
    assert!(!transcript.is_streaming());
    assert_eq!(
        transcript.items().last(),
        Some(&Item::Notice {
            error: false,
            text: "Stopped.".into()
        })
    );
}

#[test]
fn a_saved_session_loads_from_get_messages() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../omp-rpc/tests/fixtures/chat_sessions.transcript");
    let text = std::fs::read_to_string(path).unwrap();
    let frame: Value = text
        .lines()
        .filter_map(|line| line.strip_prefix("<< "))
        .map(|frame| serde_json::from_str::<Value>(frame).unwrap())
        .find(|frame| frame["command"] == "get_messages")
        .unwrap();
    let messages: Vec<Message> = frame["data"]["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Message::from_value)
        .collect();
    let transcript = Transcript::from_messages(&messages);
    let items = transcript.items();
    assert_eq!(items.len(), 3);
    let Item::Tool(call) = &items[1] else {
        panic!("{:?}", items[1]);
    };
    assert_eq!(
        (call.status, call.output.as_str()),
        (ToolStatus::Done, "workstation")
    );
    let Item::Assistant { text, .. } = &items[2] else {
        panic!("{:?}", items[2]);
    };
    assert_eq!(
        blocks(text),
        [Block::Paragraph("It says <b>workstation</b>.".into())]
    );
}

#[test]
fn demo_reply_reads_then_is_denied_then_answers() {
    let (transcript, _) = fold("demo_chat.transcript");
    let items = transcript.items();
    assert_eq!(items.len(), 5, "{items:#?}");
    assert!(matches!(&items[0], Item::User(text) if text.starts_with("Clean up")));
    let Item::Tool(read) = &items[2] else {
        panic!("{:?}", items[2])
    };
    assert_eq!(
        (read.name.as_str(), read.status),
        ("read", ToolStatus::Done)
    );
    let Item::Tool(bash) = &items[3] else {
        panic!("{:?}", items[3])
    };
    assert_eq!(
        (bash.name.as_str(), bash.status),
        ("bash", ToolStatus::Failed)
    );
    let Item::Assistant { text, error: None } = &items[4] else {
        panic!("{:?}", items[4])
    };
    assert!(blocks(text).contains(&Block::Heading {
        level: 2,
        markup: "README.md".into()
    }));
    assert!(!transcript.is_streaming());
}
