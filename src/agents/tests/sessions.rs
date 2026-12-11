use super::*;

#[test]
fn the_same_agent_with_the_same_store_shares_sessions() {
    let chat = Profile { kind: Kind::Claude, acp: true, ..Default::default() };
    let term = Profile { kind: Kind::Claude, ..Default::default() };
    assert!(shares_sessions(&chat, &term));
    let other = Profile { kind: Kind::Claude, env: [("CLAUDE_CONFIG_DIR".to_string(), "/elsewhere".to_string())].into(), ..Default::default() };
    assert!(!shares_sessions(&chat, &other), "another account's sessions");
    assert!(!shares_sessions(&chat, &Profile { kind: Kind::OpenCode, ..Default::default() }));
    assert!(!shares_sessions(&Profile { kind: Kind::Codex, ..Default::default() }, &Profile { kind: Kind::Codex, acp: true, ..Default::default() }), "not known to");
}
