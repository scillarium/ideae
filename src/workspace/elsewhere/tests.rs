use super::super::Workspace;
use crate::state::{self, ProjectState, State};
use ideae_core::store::{Op, Task};
use std::path::Path;

/// A start that finds an older build's state.json and a store another
/// window changed since: the window opens (the store's tasks) and says so.
#[gpui_kit::test]
fn a_start_that_finds_both_changed_opens_and_tells(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::{AppContext as _, Bounds, Point, WindowBounds, WindowOptions, px, size};
    let _one = crate::workspace::variants::tests::ONE_WINDOW.lock().unwrap_or_else(|e| e.into_inner());
    let dir = crate::testing::fresh("both-changed");
    // SAFETY: set before anything of the app reads them, under the lock the tests that set them share.
    unsafe {
        std::env::set_var("IDEAE_STATE", dir.join("state.json"));
        std::env::set_var("IDEAE_NO_DAEMON", "1");
    }
    let p = dir.join("p");
    let main = state::TaskState { record: crate::state::TaskRecord { path: p.clone(), branch: "main".into(), main: true, title: "Older's".into(), ..Default::default() }, ..Default::default() };
    let saved = State { projects: vec![ProjectState { path: p.clone(), tasks: vec![main], ..Default::default() }], ..Default::default() };
    std::fs::write(dir.join("state.json"), serde_json::to_string(&saved).unwrap()).unwrap();
    let mut machine = ideae_core::store::migrate::from_state(&serde_json::to_value(&saved).unwrap()).unwrap();
    machine.projects[0].tasks[0].title = "Another window's".into();
    (machine.rev, machine.mirrored) = (5, 4);
    ideae_core::store::file::save(&dir, &machine).unwrap();
    cx.update(|cx| {
        gpui_kit::init(cx);
        gpui_cn::init(cx);
        crate::theme::init(cx);
    });
    let (_handle, workspace) = cx.update(|cx| {
        let bounds = Bounds { origin: Point::default(), size: size(px(1300.), px(800.)) };
        let options = WindowOptions { window_bounds: Some(WindowBounds::Windowed(bounds)), ..Default::default() };
        gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| Workspace::new(Vec::new(), Some(None), None, window, cx))).expect("a test window")
    });
    cx.run_until_parked();
    workspace.update(cx, |w, _| assert_eq!(w.projects[0].tasks[0].title, "Another window's", "the store's"));
    assert!(std::fs::read_dir(&dir).unwrap().flatten().any(|e| e.file_name().to_string_lossy().starts_with("state.json.not-merged-")));
    // SAFETY: as above.
    unsafe {
        std::env::remove_var("IDEAE_STATE");
        std::env::remove_var("IDEAE_NO_DAEMON");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Another window renames, stars, adds and archives tasks: this one
/// shows it, and its own change after takes none of it back.
#[gpui_kit::test]
fn what_another_window_changed_shows_here(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::{AppContext as _, Bounds, Point, WindowBounds, WindowOptions, px, size};
    let _one = crate::workspace::variants::tests::ONE_WINDOW.lock().unwrap_or_else(|e| e.into_inner());
    let dir = crate::testing::fresh("elsewhere");
    // SAFETY: set before anything of the app reads them, under the lock the tests that set them share.
    unsafe {
        std::env::set_var("IDEAE_STATE", dir.join("state.json"));
        std::env::set_var("IDEAE_NO_DAEMON", "1");
    }
    let p = dir.join("p");
    let task = |name: &str, slot: u32| state::TaskState { record: crate::state::TaskRecord { path: dir.join(name), branch: name.into(), title: name.to_uppercase(), port_slot: slot, ..Default::default() }, ..Default::default() };
    let main = state::TaskState { record: crate::state::TaskRecord { path: p.clone(), branch: "main".into(), main: true, ..Default::default() }, ..Default::default() };
    let saved = State { projects: vec![ProjectState { path: p.clone(), tasks: vec![main, task("a", 1), task("b", 2)], ..Default::default() }], ..Default::default() };
    std::fs::write(dir.join("state.json"), serde_json::to_string(&saved).unwrap()).unwrap();
    cx.update(|cx| {
        gpui_kit::init(cx);
        gpui_cn::init(cx);
        crate::theme::init(cx);
    });
    let (handle, workspace) = cx.update(|cx| {
        let bounds = Bounds { origin: Point::default(), size: size(px(1300.), px(800.)) };
        let options = WindowOptions { window_bounds: Some(WindowBounds::Windowed(bounds)), ..Default::default() };
        gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| Workspace::new(Vec::new(), Some(None), None, window, cx))).expect("a test window")
    });
    cx.run_until_parked();
    let at = |name: &str| dir.join(name);
    let (a, b) = (at("a"), at("b"));
    // What this run has of a and nothing saves: its subagents' state.
    workspace.update(cx, |w, _| {
        let live = &mut w.entry_mut(&a).unwrap().live;
        live.waiting.push((crate::task::Who::Main, Some("still at it".into())));
        live.children_gone.insert("child-1".into());
        live.child_plans.push(("plan".into(), std::time::Instant::now()));
    });
    // The other window: a renamed and given a review note, b archived, c made.
    crate::machine::as_another_window(|store| {
        let id = |store: &ideae_core::store::Store, path: &Path| store.task_at(path).unwrap().id;
        let fields = |v: serde_json::Value| v.as_object().unwrap().clone();
        let (ia, ib) = (id(store, &a), id(store, &b));
        store.apply(2, Op::SetTask { id: ia, fields: fields(serde_json::json!({ "title": "A by two", "work": { "review": [{ "text": "look", "line": 1 }] } })) }).unwrap();
        store.apply(2, Op::DeleteTask { id: ib }).unwrap();
        let c = Task { path: at("c"), branch: "c".into(), title: "C".into(), ..Default::default() };
        store.apply(2, Op::CreateTask { project: p.clone(), task: c, after: Some(ia) }).unwrap();
    });
    cx.update_window(handle.into(), |_, window, cx| {
        workspace.update(cx, |w, cx| {
            let machine = crate::machine::fetch().unwrap();
            assert!(!w.take_in_store(machine, window, cx));
        })
    })
    .unwrap();
    cx.run_until_parked();
    workspace.update(cx, |w, _| {
        let titles: Vec<_> = w.projects[0].tasks.iter().filter(|t| !t.main).map(|t| t.title.clone()).collect();
        assert_eq!(titles, ["A by two", "C"], "renamed, archived and made elsewhere, in the store's order");
        let a = w.projects[0].tasks.iter().find(|t| t.path == at("a")).unwrap();
        assert_eq!(a.session.review.first().map(|n| n.text.as_str()), Some("look"));
        assert_eq!(a.live.waiting.len(), 1, "an agent waiting on its subagents still is");
        assert!(a.live.children_gone.contains("child-1"));
        assert_eq!(a.live.child_plans.len(), 1);
    });
    // This window's own change: the other's stay.
    workspace.update(cx, |w, cx| {
        w.entry_mut(&at("a")).unwrap().note = "mine".into();
        w.save(cx);
    });
    let machine = crate::machine::fetch().unwrap();
    let a = machine.projects[0].tasks.iter().find(|t| t.path == at("a")).unwrap();
    assert_eq!((a.title.as_str(), a.note.as_str()), ("A by two", "mine"));
    assert!(machine.projects[0].tasks.iter().all(|t| t.path != at("b")), "not brought back");
    assert!(machine.projects[0].tasks.iter().any(|t| t.path == at("c")));
    // Another change there, and this window saves before it has fetched it: it takes it back no more.
    crate::machine::as_another_window(|store| {
        let id = store.task_at(&at("a")).unwrap().id;
        store.apply(2, Op::SetTask { id, fields: serde_json::json!({ "title": "A again by two" }).as_object().unwrap().clone() }).unwrap();
    });
    workspace.update(cx, |w, cx| {
        w.entry_mut(&at("a")).unwrap().starred = true;
        w.save(cx);
    });
    let machine = crate::machine::fetch().unwrap();
    let a = machine.projects[0].tasks.iter().find(|t| t.path == at("a")).unwrap();
    assert_eq!((a.title.as_str(), a.starred), ("A again by two", true), "its own change in, the other's kept");
    // A store fetched before this window's own sync is not taken in: it would take that back.
    let old = crate::machine::fetch().unwrap();
    workspace.update(cx, |w, cx| {
        w.entry_mut(&at("a")).unwrap().note = "newer".into();
        w.save(cx);
    });
    cx.update_window(handle.into(), |_, window, cx| workspace.update(cx, |w, cx| assert!(w.take_in_store(old, window, cx), "stale: fetched again"))).unwrap();
    workspace.update(cx, |w, _| assert_eq!(w.entry_mut(&at("a")).unwrap().note, "newer"));
    // A task busy without a view (a remote one connecting) is left out of the snapshot, not deleted.
    workspace.update(cx, |w, cx| {
        w.entry_mut(&at("c")).unwrap().live.busy = Some("connecting…".into());
        w.save(cx);
    });
    assert!(crate::machine::fetch().unwrap().projects[0].tasks.iter().any(|t| t.path == at("c")), "kept while busy");
    workspace.update(cx, |w, _| w.entry_mut(&at("c")).unwrap().live.busy = None);
    // A task this window made with a slot another has: the store gives another, and the window takes it in.
    crate::machine::as_another_window(|store| {
        let taken = Task { path: at("d"), branch: "d".into(), port_slot: 7, ..Default::default() };
        store.apply(2, Op::CreateTask { project: p.clone(), task: taken, after: None }).unwrap();
    });
    workspace.update(cx, |w, cx| {
        let mut e = super::super::TaskEntry::of_saved(&state::TaskState { record: crate::state::TaskRecord { path: at("e"), branch: "e".into(), port_slot: 7, ..Default::default() }, ..Default::default() });
        e.title = "E".into();
        w.projects[0].tasks.push(e);
        w.save(cx);
    });
    for _ in 0..50 {
        cx.run_until_parked();
        if workspace.update(cx, |w, _| w.entry_mut(&at("e")).is_some_and(|e| e.port_slot != 7)) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    workspace.update(cx, |w, _| {
        assert_ne!(w.entry_mut(&at("e")).unwrap().port_slot, 7, "the store's slot, not one another task has");
        assert!(w.entry_mut(&at("d")).is_some(), "and the other's task with it");
    });
    // SAFETY: as above.
    unsafe {
        std::env::remove_var("IDEAE_STATE");
        std::env::remove_var("IDEAE_NO_DAEMON");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Every field of a project the store shares (not a window's own) is taken in when another window
/// changes it: one added to `ProjectState` fails here until `take_in_changes` has its arm.
#[test]
fn a_project_s_shared_fields_are_all_taken_from_another_window() {
    let full = ProjectState {
        path: "/w/p".into(),
        space: Some("Work".into()),
        space_id: Some("s1".into()),
        settings: crate::layers::Overrides { base: Some("develop".into()), ..Default::default() },
        collapsed: true,
        tasks: vec![state::TaskState::default()],
        check: "make test".into(),
        check_auto: true,
        verdicts: Default::default(),
        stale_verdicts: vec!["g".into()],
        own: Some(Default::default()),
        trusted: [("k".to_string(), true)].into(),
        hints_off: vec!["h".into()],
        agent: Some("claude".into()),
        base: "develop".into(),
        worktrees: "/w".into(),
        lsp_off: true,
        pr_off: true,
        check_to_agent: 1,
        made_by_agents: [("/w/x".into(), "/w/p".into())].into(),
    };
    let json = serde_json::to_value(&full).unwrap();
    let window = ideae_core::store::migrate::PROJECT_WINDOW;
    let mut shared: Vec<&str> = json.as_object().unwrap().keys().map(String::as_str).filter(|k| !window.contains(k) && !["path", "tasks"].contains(k)).collect();
    shared.sort_unstable();
    // The arms of `take_in_changes`' match on a project's fields.
    assert_eq!(shared, ["check", "check_auto", "hints_off", "made_by_agents", "own", "settings", "stale_verdicts", "trusted", "verdicts"]);
}
