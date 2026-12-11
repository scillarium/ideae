use super::{PresentingState, ProjectState, State, TaskState};
use std::path::{Path, PathBuf};

/// With the window closed, a task is told of as the window was left:
/// of the space in it, and not left out of a presentation.
#[test]
fn what_is_out_of_the_window_is_not_told_of() {
    let task = |path: &str| TaskState { record: crate::state::TaskRecord { path: path.into(), ..Default::default() }, ..Default::default() };
    let project = |space: Option<&str>, path: &str| ProjectState { space: space.map(str::to_string), tasks: vec![task(path)], ..Default::default() };
    let space = |name: &str| crate::workspace::spaces::Space { name: name.into(), ..Default::default() };
    let mut state = State { spaces: vec![space("Work"), space("Home")], projects: vec![project(Some("Work"), "/w/a"), project(Some("Home"), "/h/b"), project(None, "/n/c")], ..Default::default() };
    state.normalize_layers();
    let told = |state: &State| ["/w/a", "/h/b", "/n/c", "/elsewhere"].map(|path| state.tells_of(Path::new(path)));
    assert_eq!(told(&state), [true, true, true, true], "all of them in the window");
    state.space_id = state.spaces.iter().find(|s| s.name == "Work").map(|s| s.id.clone());
    assert_eq!(told(&state), [true, false, true, true], "one sorted into no space is in every one");
    state.presenting = Some(PresentingState { kept: vec![PathBuf::from("/n/c")], since: 0 });
    assert_eq!(told(&state), [false, false, true, false], "and of those, the ones chosen to present");
}
