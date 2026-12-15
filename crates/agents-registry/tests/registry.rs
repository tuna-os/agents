use agents_registry::{
    AGENTS, Availability, Backend, Kind, Selection, Status, UnknownAgent, cli_programs, find,
    value_to_write,
};

/// The ids, names and app ids are TunaOS's shared registry
/// (tuna-desktop#1916); Tuna and Compass use the same strings.
#[test]
fn the_shared_registry() {
    let ids: Vec<_> = AGENTS.iter().map(|agent| agent.id).collect();
    assert_eq!(
        ids,
        [
            "agents",
            "claude-desktop",
            "codex-desktop",
            "antigravity",
            "omp",
            "claude",
            "codex",
            "gemini",
            "opencode",
            "copilot",
            "agy",
            "crush",
            "grok",
            "pi"
        ]
    );
    let apps: Vec<_> = AGENTS.iter().filter_map(|agent| agent.app_id()).collect();
    assert_eq!(
        apps,
        [
            "org.tunaos.Agents",
            "com.anthropic.ClaudeDesktop",
            "com.openai.ChatGPT",
            "com.google.Antigravity"
        ]
    );
    // Only Agents takes a prompt.
    let prompted: Vec<_> = AGENTS
        .iter()
        .filter(|agent| {
            matches!(
                agent.kind,
                Kind::App {
                    takes_prompt: true,
                    ..
                }
            )
        })
        .map(|agent| agent.id)
        .collect();
    assert_eq!(prompted, ["agents"]);
    // A CLI's program is its id.
    for agent in AGENTS {
        if let Some(program) = agent.program() {
            assert_eq!(program, agent.id);
        }
    }
    assert_eq!(cli_programs().len(), 10);
    assert!(find("agents").unwrap().is_recommended());
    assert!(!find("claude").unwrap().is_recommended());
}

#[test]
fn apps_are_always_offered_and_clis_only_when_found() {
    let mut available = Availability::default();
    let offered: Vec<_> = available
        .choices()
        .into_iter()
        .map(|(agent, status)| (agent.id, status))
        .collect();
    assert_eq!(
        offered,
        [
            ("agents", Status::Installed),
            ("claude-desktop", Status::NotInstalled),
            ("codex-desktop", Status::NotInstalled),
            ("antigravity", Status::NotInstalled),
        ]
    );

    available.flatpaks.insert("com.openai.ChatGPT".into());
    available
        .programs
        .insert("claude".into(), "/usr/bin/claude".into());
    available
        .programs
        .insert("omp".into(), "/home/u/.local/bin/omp".into());
    let offered: Vec<_> = available
        .choices()
        .into_iter()
        .map(|(agent, status)| (agent.id, status))
        .collect();
    assert_eq!(offered[2], ("codex-desktop", Status::Installed));
    assert_eq!(
        &offered[4..],
        [("omp", Status::Installed), ("claude", Status::Installed)]
    );
}

#[test]
fn install_opens_the_software_centre() {
    assert_eq!(
        find("claude-desktop").unwrap().install_uri().as_deref(),
        Some("appstream://com.anthropic.ClaudeDesktop")
    );
    assert_eq!(find("omp").unwrap().install_uri(), None);
}

#[test]
fn reading_the_setting() {
    assert_eq!(Selection::parse(""), Selection::None);
    assert_eq!(Selection::parse("  "), Selection::None);
    assert_eq!(
        Selection::parse("codex"),
        Selection::Agent(find("codex").unwrap())
    );
    assert_eq!(
        Selection::parse("future-agent"),
        Selection::Unknown("future-agent".into())
    );
    assert_eq!(Selection::parse("future-agent").id(), "future-agent");
    assert_eq!(Selection::None.id(), "");
}

/// Nothing but "" or a registry id is ever written, so no typo can turn
/// agent features on.
#[test]
fn writing_the_setting() {
    assert_eq!(value_to_write(""), Ok(""));
    assert_eq!(value_to_write("agents"), Ok("agents"));
    assert_eq!(value_to_write("Claude"), Err(UnknownAgent("Claude".into())));
    assert!(value_to_write("claude; rm -rf ~").is_err());
}

#[test]
fn tuna_wins_when_its_key_exists() {
    assert_eq!(Backend::resolve(true), Backend::Tuna);
    assert_eq!(Backend::resolve(true).schema(), "org.tuna.shell");
    assert_eq!(Backend::resolve(false), Backend::Own);
    assert_eq!(Backend::resolve(false).schema(), "org.tunaos.Agents");
}
