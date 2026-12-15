//! The client against `fake-omp` replaying transcripts of the real omp
//! (tests/fixtures; each says where it came from).

use std::path::PathBuf;
use std::time::Duration;

use futures_executor::block_on;
use omp_rpc::{Client, Error, Event, Launcher, Options, UiAnswer, UiRequest};

fn launcher(transcript: &str) -> Launcher {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(transcript);
    assert!(path.exists(), "{} is missing", path.display());
    // `env` sets the variable for the fake alone, so tests run in parallel.
    Launcher::new(
        "env",
        [
            format!("FAKE_OMP_TRANSCRIPT={}", path.display()),
            env!("CARGO_BIN_EXE_fake-omp").to_owned(),
        ],
    )
}

fn options() -> Options {
    Options {
        ready_timeout: Duration::from_secs(10),
        request_timeout: Duration::from_secs(10),
    }
}

fn connect(transcript: &str) -> Client {
    block_on(Client::connect(&launcher(transcript), options())).expect("fake omp starts")
}

/// The next event that is not presentation noise (`setWidget`, …).
fn next_event(client: &Client) -> Event {
    loop {
        let event = block_on(client.events().recv()).expect("event stream open");
        match &event {
            Event::Ui(UiRequest::Other { method, .. }) if method == "setWidget" => {}
            Event::Other(_) => {}
            _ => return event,
        }
    }
}

#[test]
fn handshake_then_providers() {
    let client = connect("handshake_providers.transcript");
    assert_eq!(client.ready().protocol_version, 1);
    assert_eq!(client.ready().supported_protocol_versions, [1, 2]);
    let providers = block_on(client.login_providers()).unwrap();
    assert_eq!(providers.len(), 7);
    let codex = providers.iter().find(|p| p.id == "openai-codex").unwrap();
    assert!(codex.authenticated && codex.available);
    let anthropic = providers.iter().find(|p| p.id == "anthropic").unwrap();
    assert_eq!(anthropic.name, "Anthropic (Claude Pro/Max)");
    assert!(!anthropic.authenticated);
}

#[test]
fn accounts_logout_and_unknown_commands() {
    let client = connect("accounts_logout.transcript");
    let accounts = block_on(client.accounts("openrouter")).unwrap();
    assert_eq!(accounts.len(), 1);
    assert_eq!(accounts[0].credential_id, 10);
    assert_eq!(accounts[0].kind.as_deref(), Some("api_key"));
    assert!(accounts[0].active);
    assert!(block_on(client.accounts("anthropic")).unwrap().is_empty());

    let unknown = block_on(client.request("bogus_cmd", serde_json::Value::Null)).unwrap_err();
    assert!(matches!(unknown, Error::TooOld { ref command } if command == "bogus_cmd"));
    assert!(unknown.is_missing_or_old());

    let gone = block_on(client.logout("anthropic", 999_999)).unwrap_err();
    assert!(
        matches!(gone, Error::Failed { ref message, .. } if message.contains("not stored")),
        "{gone:?}"
    );

    let oauth = block_on(client.accounts("openai-codex")).unwrap();
    assert_eq!(oauth[0].kind.as_deref(), Some("oauth"));
    assert_eq!(oauth[0].label, "user@example.com");
}

#[test]
fn models() {
    let client = connect("models.transcript");
    let models = block_on(client.available_models()).unwrap();
    assert_eq!(models.len(), 3);
    assert_eq!(models[0].qualified_id(), "openai-codex/gpt-5.6-luna");
    assert_eq!(models[0].name.as_deref(), Some("GPT-5.6 Luna"));
    assert!(models[0].raw.get("contextWindow").is_some());
}

#[test]
fn login_surfaces_the_url_and_relays_the_prompt() {
    let client = connect("login_oauth_prompt.transcript");
    let login = client.login("anthropic");

    let Event::Ui(UiRequest::OpenUrl {
        url, launch_url, ..
    }) = next_event(&client)
    else {
        panic!("the authorization URL comes first");
    };
    assert!(url.starts_with("https://claude.ai/oauth/authorize?"));
    assert_eq!(launch_url.as_deref(), Some("http://localhost:54545/launch"));

    let Event::Ui(UiRequest::Notify { message, .. }) = next_event(&client) else {
        panic!("then progress");
    };
    assert_eq!(message, "Waiting for you to finish in the browser…");

    let Event::Ui(prompt @ UiRequest::Input { .. }) = next_event(&client) else {
        panic!("then the code prompt");
    };
    client
        .respond(
            prompt.id().unwrap(),
            &UiAnswer::Value("not-a-real-code".into()),
        )
        .unwrap();

    let err = block_on(login).unwrap_err();
    assert!(
        matches!(err, Error::Failed { ref message, .. } if message.contains("invalid_grant")),
        "{err:?}"
    );
}

#[test]
fn login_succeeds() {
    let client = connect("login_success.transcript");
    let login = client.login("anthropic");
    block_on(login).unwrap();
    let mut saw_cancel = false;
    while let Ok(event) = client.events().try_recv() {
        if let Event::Ui(UiRequest::Cancel { target_id }) = event {
            assert_eq!(target_id, "u3");
            saw_cancel = true;
        }
    }
    assert!(saw_cancel, "omp withdraws the prompt it no longer needs");
}

#[test]
fn closing_cancels_a_login() {
    let client = connect("login_cancelled.transcript");
    let login = client.login("zai");
    loop {
        if let Event::Ui(UiRequest::Input { title, .. }) = next_event(&client) {
            assert_eq!(title, "Paste your Z.AI API key");
            break;
        }
    }
    client.close();
    assert!(matches!(block_on(login), Err(Error::Cancelled)));
    loop {
        if let Event::Exited(info) = next_event(&client) {
            assert_eq!(info.code, Some(0));
            break;
        }
    }
}

#[test]
fn providers_omp_will_not_sign_in_over_rpc() {
    let client = connect("login_needs_terminal.transcript");
    let err = block_on(client.login("github-copilot")).unwrap_err();
    let Error::NeedsTerminal(message) = err else {
        panic!("{err:?}");
    };
    assert!(message.contains("terminal UI"));
}

#[test]
fn too_old() {
    let client = connect("too_old.transcript");
    let err = block_on(client.login_providers()).unwrap_err();
    assert!(err.is_missing_or_old(), "{err:?}");
}

#[test]
fn process_death_fails_what_is_pending() {
    let client = connect("dies_mid_command.transcript");
    let err = block_on(client.login_providers()).unwrap_err();
    let Error::Exited(info) = err else {
        panic!("{err:?}");
    };
    assert_eq!(info.code, Some(3));
    assert!(info.stderr.contains("segmentation fault"), "{info:?}");
    assert!(
        info.to_string()
            .ends_with("segmentation fault in the provider registry")
    );
    // Later commands fail at once.
    assert!(matches!(
        block_on(client.login_providers()),
        Err(Error::Exited(_))
    ));
    assert!(matches!(next_event(&client), Event::Exited(_)));
}

#[test]
fn missing_omp() {
    let err = block_on(Client::connect(
        &launcher("not_installed.transcript"),
        options(),
    ))
    .unwrap_err();
    assert!(matches!(err, Error::NotFound), "{err:?}");
    let err = block_on(Client::connect(
        &Launcher::rpc("/nonexistent/omp"),
        options(),
    ))
    .unwrap_err();
    assert!(matches!(err, Error::NotFound), "{err:?}");
}

#[test]
fn no_ready_frame_times_out() {
    // `sleep` never writes a ready frame.
    let launcher = Launcher::new("sleep", ["5"]);
    let options = Options {
        ready_timeout: Duration::from_millis(200),
        ..options()
    };
    let err = block_on(Client::connect(&launcher, options)).unwrap_err();
    assert!(matches!(err, Error::NoReady), "{err:?}");
}

/// The demo transcript answers what the Accounts page asks, in its order.
#[test]
fn demo_accounts_page_replays() {
    let client = connect("demo_accounts_page.transcript");
    let providers = block_on(client.login_providers()).unwrap();
    for provider in providers.iter().filter(|p| p.authenticated) {
        assert!(!block_on(client.accounts(&provider.id)).unwrap().is_empty());
    }
}
