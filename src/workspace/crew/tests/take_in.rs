use super::{Child, Crew};
use crate::state;

#[test]
fn another_window_s_crew_does_not_take_this_one_s_back() {
    let rec = |id: u32, kind: &str| state::CrewRecord { id, parent: "/w/a".into(), kind: kind.into(), path: (kind == "task").then(|| "/w/t".into()), title: "T".into(), ..Default::default() };
    let before = vec![rec(1, "proposed"), rec(2, "proposed")];
    let mut crew = Crew::from_records(&before);
    // Allowed here, not yet brought: 1 is a task now. 3 is new here.
    crew.started.get_mut(&1).unwrap().child = Child::Task("/w/t".into());
    crew.add("/w/a".into(), Child::Proposed { title: "N".into(), prompt: String::new() }, Some(3));
    // Another window's: 2 declined there, 4 asked there; 1 as it was.
    let theirs = vec![rec(1, "proposed"), rec(2, "declined"), rec(4, "question")];
    crew.take_in(&theirs, &before);
    let now: std::collections::HashMap<u32, String> = crew.records().into_iter().map(|r| (r.id, r.kind)).collect();
    assert_eq!(now.get(&1).map(String::as_str), Some("task"), "its own change kept");
    assert_eq!(now.get(&2).map(String::as_str), Some("declined"), "theirs taken in");
    assert_eq!(now.get(&3).map(String::as_str), Some("proposed"), "its own new one kept");
    assert!(!now.contains_key(&4) || now.get(&4).map(String::as_str) == Some("question"));
}
