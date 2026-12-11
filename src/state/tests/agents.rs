use super::*;

/// A diff's tint is kept within its range; a state from before has
/// it as strong as it was.
#[test]
fn a_diff_s_tint_stays_in_its_range() {
    let mut set: Settings = serde_json::from_str(r#"{"diff_fill":90}"#).unwrap();
    set.normalize();
    assert_eq!(set.diff_fill, DIFF_FILL.2);
    assert_eq!(serde_json::from_str::<Settings>("{}").unwrap().diff_fill, 12);
}

#[test]
fn a_fresh_install_runs_claude_code() {
    let s = Settings::default();
    assert_eq!(s.agents, [crate::agents::Profile::claude_code()]);
    assert_eq!((s.default_profile().map(|p| p.name.as_str()), s.quick_profile().map(|p| p.id.as_str())), (Some("Claude Code"), Some("claude")));
    assert!(!s.several_agents());
    let mut empty: State = serde_json::from_str("{}").unwrap();
    empty.settings.normalize();
    assert_eq!(empty.settings, Settings::default());
}

#[test]
fn the_agent_command_of_before_becomes_the_default_profile() {
    let mut old: Settings = serde_json::from_str(r#"{"agent":"claude --model opus"}"#).unwrap();
    old.normalize();
    assert_eq!(old.agents.len(), 1);
    assert_eq!((old.agents[0].kind, old.agents[0].command.as_str(), old.default_agent.as_str()), (crate::agents::Kind::Claude, "claude --model opus", "claude"));
    let mut other: Settings = serde_json::from_str(r#"{"agent":"aider --yes"}"#).unwrap();
    other.normalize();
    assert_eq!((other.agents[0].kind, other.agents[0].name.as_str(), other.agent.as_str()), (crate::agents::Kind::Generic, "aider", "aider --yes"));
    // A plain shell stays one.
    let mut shell: Settings = serde_json::from_str(r#"{"agent":""}"#).unwrap();
    shell.normalize();
    assert!(shell.agents.is_empty() && shell.default_profile().is_none());
}

#[test]
fn profiles_and_sessions_are_kept() {
    let mut s = Settings::default();
    let codex = crate::agents::Profile { id: "codex".into(), name: "Codex".into(), kind: crate::agents::Kind::Codex, command: "codex".into(), ..Default::default() };
    s.agents.push(codex);
    s.default_agent = "codex".into();
    s.quick_agent = "gone".into();
    s.normalize();
    assert_eq!((s.agent.as_str(), s.quick_agent.as_str()), ("codex", ""), "the older field follows the default; a missing quick one is the default");
    let task = TaskState {
        record: crate::state::TaskRecord {
            agent: "codex".into(),
            sessions: vec![AgentSession { profile: "claude".into(), id: Some("u-1".into()), started: 5 }, AgentSession { profile: "codex".into(), id: None, started: 9 }],
            ..Default::default()
        },
        ..Default::default()
    };
    let state = State { settings: s, projects: vec![ProjectState { agent: Some("codex".into()), tasks: vec![task], ..Default::default() }], ..Default::default() };
    let mut back: State = serde_json::from_str(&serde_json::to_string(&state).unwrap()).unwrap();
    assert!(back.settings.is_chosen("default_agent"), "what is not as by default is written, so chosen");
    back.settings.chosen.clear();
    assert!(back == state);
    // What an older state has not: none of it.
    let old: TaskState = serde_json::from_str(r#"{"path":"/w/t"}"#).unwrap();
    assert!(old.sessions.is_empty() && old.agent.is_empty());
}
