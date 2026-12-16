//! The chat's commands and events against `fake-omp` replaying
//! tests/fixtures/chat_*.transcript.

use std::path::PathBuf;
use std::time::Duration;

use futures_executor::block_on;
use omp_rpc::{
    AgentEvent, Client, Error, Event, Launcher, Options, PromptStatus, Role, UiAnswer, UiRequest,
};

fn connect(transcript: &str) -> Client {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(transcript);
    assert!(path.exists(), "{} is missing", path.display());
    let launcher = Launcher::new(
        "env",
        [
            format!("FAKE_OMP_TRANSCRIPT={}", path.display()),
            env!("CARGO_BIN_EXE_fake-omp").to_owned(),
        ],
    );
    let options = Options {
        ready_timeout: Duration::from_secs(10),
        request_timeout: Duration::from_secs(10),
    };
    block_on(Client::connect(&launcher, options)).expect("fake omp starts")
}

/// Events until `prompt_result`, answering the approval with `answer`.
fn run(client: &Client, answer: Option<&str>) -> (Vec<AgentEvent>, Vec<UiRequest>) {
    let mut events = Vec::new();
    let mut requests = Vec::new();
    loop {
        match block_on(client.events().recv()).expect("events") {
            Event::Ui(request) => {
                if request.needs_answer() {
                    let answer = answer.map_or(UiAnswer::Cancelled, |a| UiAnswer::Value(a.into()));
                    client.respond(request.id().unwrap(), &answer).unwrap();
                }
                requests.push(request);
            }
            Event::Other(frame) => {
                let event = AgentEvent::parse(&frame);
                let done = matches!(event, AgentEvent::PromptResult { .. });
                events.push(event);
                if done {
                    return (events, requests);
                }
            }
            Event::Exited(info) => panic!("omp exited: {info:?}"),
        }
    }
}

#[test]
fn a_recorded_reply_streams_and_completes() {
    let client = connect("chat_say_hi.transcript");
    let id = block_on(client.prompt("Say hi in three words.")).unwrap();
    let (events, _) = run(&client, None);
    let text: String = events
        .iter()
        .take_while(|e| !matches!(e, AgentEvent::MessageEnd { message, .. } if message.role == Role::Assistant))
        .filter_map(|e| match e {
            AgentEvent::TextDelta { delta, .. } => Some(delta.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(text, "Hi there, friend.");
    assert!(
        events
            .iter()
            .any(|e| matches!(e, AgentEvent::ToolStart { name, .. } if name == "eval"))
    );
    assert!(
        events
            .iter()
            .any(|e| matches!(e, AgentEvent::ToolEnd { is_error: true, .. }))
    );
    assert_eq!(
        events.last(),
        Some(&AgentEvent::PromptResult {
            id: Some(id),
            status: PromptStatus::Completed
        })
    );
}

#[test]
fn approval_is_a_select_and_the_answer_reaches_omp() {
    let client = connect("chat_approval.transcript");
    block_on(client.prompt("Clean up the build folder.")).unwrap();
    let (events, requests) = run(&client, Some("Deny"));
    let [UiRequest::Select { title, options, .. }] = requests.as_slice() else {
        panic!("one approval: {requests:?}");
    };
    assert!(title.contains("rm -rf build"));
    assert_eq!(options.last().map(String::as_str), Some("Deny"));
    assert!(events.iter().any(|e| matches!(
        e,
        AgentEvent::ToolEnd { output, is_error: true, .. } if output.contains("denied")
    )));
}

#[test]
fn abort_stops_a_streaming_reply() {
    let client = connect("chat_abort.transcript");
    block_on(client.prompt("Write a long poem.")).unwrap();
    loop {
        if let Event::Other(frame) = block_on(client.events().recv()).unwrap()
            && matches!(AgentEvent::parse(&frame), AgentEvent::TextDelta { .. })
        {
            break;
        }
    }
    block_on(client.abort()).unwrap();
    let (events, _) = run(&client, None);
    assert!(matches!(
        events.last(),
        Some(AgentEvent::PromptResult {
            status: PromptStatus::Aborted,
            ..
        })
    ));
}

#[test]
fn state_model_and_sessions() {
    let client = connect("chat_sessions.transcript");
    let state = block_on(client.state()).unwrap();
    assert_eq!(state.model.as_ref().unwrap().provider, "openai-codex");
    assert_eq!(state.model.unwrap().name.as_deref(), Some("GPT-6 Luna"));
    assert!(!state.is_streaming);
    block_on(client.set_model("openrouter", "anthropic/claude-haiku-4.5")).unwrap();
    block_on(client.switch_session("01a12b34-c95d-7786-a43b-871838f8cc06")).unwrap();
    let messages = block_on(client.messages()).unwrap();
    assert_eq!(messages.len(), 4);
    assert_eq!(messages[2].role, Role::ToolResult);
    assert_eq!(messages[3].text(), "It says **workstation**.");
    // An extension may veto a new session; a missing session fails.
    assert!(block_on(client.new_session()).is_err());
    let err = block_on(client.switch_session("00000000-0000-4000-8000-000000000000")).unwrap_err();
    assert!(
        matches!(err, Error::Failed { ref message, .. } if message.contains("not found")),
        "{err:?}"
    );
}
