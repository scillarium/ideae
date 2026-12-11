use super::{ProjectState, State};
use crate::layers::{OldFields, Overrides};

/// A project of an older version, as it read and wrote the state:
/// unknown fields dropped on the way.
#[derive(serde::Serialize, serde::Deserialize, Default, Debug, PartialEq)]
#[serde(default)]
struct OldProject {
    path: std::path::PathBuf,
    space: Option<String>,
    agent: Option<String>,
    base: String,
    worktrees: String,
    lsp_off: bool,
    pr_off: bool,
    check_to_agent: u32,
}

#[derive(serde::Serialize, serde::Deserialize, Default, Debug)]
#[serde(default)]
struct OldSpace {
    name: String,
    icon: String,
    color: u8,
}

#[derive(serde::Serialize, serde::Deserialize, Default, Debug)]
#[serde(default)]
struct OldState {
    spaces: Vec<OldSpace>,
    space: Option<String>,
    projects: Vec<OldProject>,
}

fn load(json: &str) -> State {
    let mut state: State = serde_json::from_str(json).unwrap();
    state.normalize_layers();
    state
}

/// What the window writes of a project: its layer, and the old fields from it.
fn written(p: &ProjectState) -> ProjectState {
    let old = OldFields::from_overrides(&p.settings);
    ProjectState { agent: old.agent, base: old.base, worktrees: old.worktrees, lsp_off: old.lsp_off, pr_off: old.pr_off, check_to_agent: old.check_to_agent, ..p.clone() }
}

#[test]
fn a_state_of_before_layers_is_read_and_an_older_version_reads_what_is_written() {
    let before = r#"{"spaces":[{"name":"Work","icon":"W","color":1}],"space":"Work",
            "projects":[{"path":"/w/api","space":"Work","agent":"codex","base":"develop","pr_off":true,"tasks":[]}]}"#;
    let state = load(before);
    let id = state.spaces[0].id.clone();
    assert!(!id.is_empty());
    assert_eq!((state.space_id.as_deref(), state.projects[0].space_id.as_deref()), (Some(id.as_str()), Some(id.as_str())));
    assert_eq!(
        state.projects[0].settings,
        Overrides { agent: Some("codex".into()), base: Some("develop".into()), pull_requests: Some(false), ..Default::default() }
    );

    // Written again, with a space's setting and a rename: an older version reads names and its own fields.
    let mut state = state;
    state.spaces[0].name = "Job".into();
    state.spaces[0].settings.agent = Some("claude".into());
    state.space = Some("Job".into());
    state.projects[0].space = Some("Job".into());
    state.projects[0].settings.language_servers = Some(false);
    state.projects[0] = written(&state.projects[0]);
    let json = serde_json::to_string(&state).unwrap();
    let old: OldState = serde_json::from_str(&json).unwrap();
    assert_eq!(old.space.as_deref(), Some("Job"));
    assert_eq!(
        old.projects[0],
        OldProject { path: "/w/api".into(), space: Some("Job".into()), agent: Some("codex".into()), base: "develop".into(), lsp_off: true, pr_off: true, ..Default::default() }
    );
    // And reads it back the same.
    let again = load(&json);
    assert_eq!((again.spaces[0].id.as_str(), again.projects[0].settings.clone()), (id.as_str(), state.projects[0].settings.clone()));

    // What the older version writes in turn: ids and layers gone, names kept; its changes are taken.
    let mut old = old;
    old.projects[0].pr_off = false;
    let back = load(&serde_json::to_string(&old).unwrap());
    assert_eq!(back.projects[0].space_id, back.space_id, "found by name again");
    assert_eq!(back.spaces[0].name, "Job");
    assert_eq!(back.projects[0].settings.pull_requests, None, "turned on again by the older version");
    assert_eq!(back.projects[0].settings.language_servers, Some(false));
}

#[test]
fn a_project_whose_space_id_is_gone_is_found_by_name() {
    let json = r#"{"spaces":[{"id":"s1","name":"Work"}],"projects":[{"path":"/a","space":"Work","space_id":"gone"},{"path":"/b","space":"Nowhere"}]}"#;
    let state = load(json);
    assert_eq!(state.projects[0].space_id.as_deref(), Some("s1"));
    assert_eq!(state.projects[1].space_id, None, "a space that is not there: in none");
}
