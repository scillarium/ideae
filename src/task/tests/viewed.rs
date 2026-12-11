use super::{DiffScope, TabKind, TaskView};
use crate::state::{ProjectState, State};
use gpui_kit::{AppContext as _, Bounds, Entity, Point, TestAppContext, WindowBounds, WindowOptions, px, size};
use crate::workspace::Workspace;
use gpui_kit::test::TestWindowExt as _;

/// Reviewing a branch: its files have Viewed in its own diff, marked by
/// that diff and apart from the uncommitted changes; a new commit to one
/// unmarks it.
/// By commit: the branch's own commits since its base, oldest first, each
/// its own diff; viewed marks kept by commit; the one shown kept by its
/// hash when a new commit comes; History lined where they end.
#[gpui_kit::test]
fn a_branch_is_read_by_commit(cx: &mut TestAppContext) {
    let _one = crate::workspace::variants::tests::ONE_WINDOW.lock().unwrap_or_else(|e| e.into_inner());
    cx.executor().allow_parking();
    let dir = std::env::temp_dir().join(format!("ideae-by-commit-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let sh = |script: &str| assert!(std::process::Command::new("bash").arg("-ec").arg(script).current_dir(&dir).status().unwrap().success(), "{script}");
    sh("git init -q --bare -b main remote.git
            git clone -q remote.git repo 2>/dev/null; cd repo; git config user.email t@t; git config user.name t
            echo one > f.txt; git add f.txt; git commit -qm base; git push -q origin main 2>/dev/null
            git checkout -q -b DEV-8; echo a > a.txt; git add a.txt; git commit -qm 'Add a'
            printf 'bü\\nb2\\n' > b.txt; git add b.txt; git commit -qm 'Add b' -m 'Why b: ünïcode reasons'");
    let repo = dir.join("repo").canonicalize().unwrap();
    // SAFETY: set before anything of the app reads them, one window at a time.
    unsafe {
        std::env::set_var("IDEAE_STATE", dir.join("state.json"));
        std::env::set_var("IDEAE_NO_DAEMON", "1");
    }
    let saved = State { projects: vec![ProjectState { path: repo.clone(), ..Default::default() }], ..Default::default() };
    std::fs::write(dir.join("state.json"), serde_json::to_string(&saved).unwrap()).unwrap();
    crate::state::set_settings(crate::state::Settings { notifications: false, pr_status: false, ..Default::default() });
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
    cx.update_window(handle.into(), |_, window, cx| workspace.update(cx, |w, cx| w.open_main(0, window, cx))).unwrap();
    cx.run_until_parked();
    let task: Entity<TaskView> = workspace.update(cx, |w, _| w.active_view().expect("the checkout in view"));
    cx.update_window(handle.into(), |_, window, cx| task.update(cx, |t, cx| t.show_tab(|k| matches!(k, TabKind::Changes), window, cx))).unwrap();
    let wait = |cx: &mut TestAppContext, what: &str, done: &dyn Fn(&mut TestAppContext) -> bool| {
        for _ in 0..1000 {
            cx.run_until_parked();
            if done(cx) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
            cx.executor().advance_clock(std::time::Duration::from_millis(10));
        }
        panic!("waited in vain for {what}");
    };
    let subjects = |cx: &mut TestAppContext| task.read_with(cx, |t, _| t.steps_view.branch_commits.list.iter().map(|c| c.subject.clone()).collect::<Vec<_>>());
    wait(cx, "the branch's commits", &|cx| subjects(cx).len() == 2);
    assert_eq!(subjects(cx), ["Add a", "Add b"], "its own alone, oldest first");
    let changes = task.read_with(cx, |t, _| t.changes.clone());
    let shown = |cx: &mut TestAppContext| cx.update(|cx| changes.read(cx).diff.read(cx).files().iter().map(|f| f.path().to_string()).collect::<Vec<_>>());
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("scope-commit", cx);
    })
    .unwrap();
    wait(cx, "the first commit's diff", &|cx| shown(cx) == ["a.txt"]);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("changes-commit-head").is_some(), "its head over the diff");
        window.click("viewed-a.txt", cx);
    })
    .unwrap();
    wait(cx, "a.txt viewed in it", &|cx| task.read_with(cx, |t, _| t.viewed_in(DiffScope::Commit, "a.txt")));
    let first = task.read_with(cx, |t, _| t.steps_view.branch_commits.list[0].hash.clone());
    assert!(task.read_with(cx, |t, _| t.steps_view.branch_commits.done.contains(&first)), "all its files viewed: the commit is");
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("commit-viewed").is_some(), "said in its head");
        window.click("commit-next", cx);
    })
    .unwrap();
    wait(cx, "the second commit's diff", &|cx| shown(cx) == ["b.txt"]);
    let body = task.read_with(cx, |t, _| t.steps_view.branch_commits.body.as_ref().map(|(_, lines)| lines.join("\n")));
    assert_eq!(body.as_deref(), Some("Why b: ünïcode reasons"), "its message past the subject");
    let note = cx.update(|cx| {
        let range = gpui_kit::component::diff::DiffLineRange::new("b.txt", gpui_kit::component::diff::DiffSide::Modified, 1, 1);
        changes.read(cx).note_for(&range, cx)
    });
    assert!(note.commit.ends_with(" Add b"), "a note made By commit is of it");
    assert_eq!(note.code, "bü", "its lines from the commit's diff, not from disk");
    cx.update(|cx| changes.update(cx, |c, cx| c.step_piece(false, cx)));
    wait(cx, "`[`: the first again", &|cx| shown(cx) == ["a.txt"]);
    cx.update(|cx| changes.update(cx, |c, cx| c.step_piece(true, cx)));
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("commit-prev", cx);
    })
    .unwrap();
    wait(cx, "the first one again", &|cx| shown(cx) == ["a.txt"]);
    assert!(task.read_with(cx, |t, _| t.viewed_in(DiffScope::Commit, "a.txt")), "still viewed there");

    // A new commit: the one read stays the one shown.
    sh("cd repo; echo c > c.txt; git add c.txt; git commit -qm 'Add c'");
    task.read_with(cx, |t, _| { let _ = t.refresh_tx.try_send(()); });
    wait(cx, "three commits", &|cx| subjects(cx).len() == 3);
    cx.run_until_parked();
    assert_eq!(changes.read_with(cx, |c, _| c.commit), 0);
    assert_eq!(shown(cx), ["a.txt"]);

    // History: a line over the base, and a commit of its own sent to Changes.
    cx.update_window(handle.into(), |_, window, cx| {
        task.update(cx, |t, cx| t.show_tab(|k| matches!(k, TabKind::History), window, cx));
    })
    .unwrap();
    let history = task.read_with(cx, |t, _| t.history.clone());
    wait(cx, "History's line over the base", &|cx| history.read_with(cx, |h, _| h.edge) == Some(3));
    let second = task.read_with(cx, |t, _| t.steps_view.branch_commits.list[1].hash.clone());
    cx.update_window(handle.into(), |_, window, cx| task.update(cx, |t, cx| t.review_commit(&second, window, cx))).unwrap();
    wait(cx, "the second commit in Changes", &|cx| shown(cx) == ["b.txt"]);

    task.update(cx, |t, cx| t.shut_down(cx));
    cx.update_window(handle.into(), |_, window, _| window.remove_window()).ok();
    let _ = std::fs::remove_dir_all(&dir);
}

#[gpui_kit::test]
fn a_branch_s_files_are_marked_viewed_in_its_diff(cx: &mut TestAppContext) {
    let _one = crate::workspace::variants::tests::ONE_WINDOW.lock().unwrap_or_else(|e| e.into_inner());
    // The task watches its files on threads of their own.
    cx.executor().allow_parking();
    let dir = std::env::temp_dir().join(format!("ideae-branch-viewed-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let sh = |script: &str| assert!(std::process::Command::new("bash").arg("-ec").arg(script).current_dir(&dir).status().unwrap().success(), "{script}");
    sh("git init -q --bare -b main remote.git
            git clone -q remote.git repo 2>/dev/null; cd repo; git config user.email t@t; git config user.name t
            echo one > f.txt; git add f.txt; git commit -qm base; git push -q origin main 2>/dev/null
            git checkout -q -b DEV-7; echo two >> f.txt; git commit -qam theirs");
    let repo = dir.join("repo").canonicalize().unwrap();
    // SAFETY: set before anything of the app reads them, one window at a time.
    unsafe {
        std::env::set_var("IDEAE_STATE", dir.join("state.json"));
        std::env::set_var("IDEAE_NO_DAEMON", "1");
    }
    let saved = State { projects: vec![ProjectState { path: repo.clone(), ..Default::default() }], ..Default::default() };
    std::fs::write(dir.join("state.json"), serde_json::to_string(&saved).unwrap()).unwrap();
    crate::state::set_settings(crate::state::Settings { notifications: false, pr_status: false, ..Default::default() });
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
    cx.update_window(handle.into(), |_, window, cx| workspace.update(cx, |w, cx| w.open_main(0, window, cx))).unwrap();
    cx.run_until_parked();
    let task: Entity<TaskView> = workspace.update(cx, |w, _| w.active_view().expect("the checkout in view"));
    cx.update_window(handle.into(), |_, window, cx| task.update(cx, |t, cx| t.show_tab(|k| matches!(k, TabKind::Changes), window, cx))).unwrap();
    let wait = |cx: &mut TestAppContext, what: &str, done: &dyn Fn(&mut TestAppContext) -> bool| {
        for _ in 0..1000 {
            cx.run_until_parked();
            if done(cx) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
            cx.executor().advance_clock(std::time::Duration::from_millis(10));
        }
        panic!("waited in vain for {what}");
    };
    let branch_key = |cx: &mut TestAppContext| task.read_with(cx, |t, _| t.diffs.branch.keys.get("f.txt").copied());
    wait(cx, "the branch's diff", &|cx| branch_key(cx).is_some());
    let changes = task.read_with(cx, |t, _| t.changes.clone());
    cx.update(|cx| changes.update(cx, |c, cx| c.set_scope(DiffScope::Branch, cx)));
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("viewed-f.txt").is_some(), "Viewed in the branch's diff");
        window.click("viewed-f.txt", cx);
    })
    .unwrap();
    let viewed = |cx: &mut TestAppContext, scope: DiffScope| task.read_with(cx, |t, _| t.viewed_in(scope, "f.txt"));
    wait(cx, "f.txt viewed in the branch", &|cx| viewed(cx, DiffScope::Branch));
    assert!(!viewed(cx, DiffScope::Uncommitted) && task.read_with(cx, |t, _| t.seen.viewed.is_empty()), "apart from the uncommitted changes");

    let before = branch_key(cx);
    sh("cd repo; echo three >> f.txt; git commit -qam more");
    task.read_with(cx, |t, _| { let _ = t.refresh_tx.try_send(()); });
    wait(cx, "the branch's new diff", &|cx| branch_key(cx) != before);
    assert!(!viewed(cx, DiffScope::Branch), "changed since: not viewed any more");

    task.update(cx, |t, cx| t.shut_down(cx));
    cx.update_window(handle.into(), |_, window, _| window.remove_window()).ok();
    let _ = std::fs::remove_dir_all(&dir);
}

/// The branch to compare with: ▾ opens a list typed into at once, other
/// tasks' branches first; what is typed narrows it, Enter takes the one
/// found. The task keeps it, and gets it back while the branch is there.
#[gpui_kit::test]
fn a_base_is_found_by_typing_and_kept(cx: &mut TestAppContext) {
    let _one = crate::workspace::variants::tests::ONE_WINDOW.lock().unwrap_or_else(|e| e.into_inner());
    cx.executor().allow_parking();
    let dir = std::env::temp_dir().join(format!("ideae-pick-base-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let sh = |script: &str| assert!(std::process::Command::new("bash").arg("-ec").arg(script).current_dir(&dir).status().unwrap().success(), "{script}");
    sh("git init -q --bare -b main remote.git
            git clone -q remote.git repo 2>/dev/null; cd repo; git config user.email t@t; git config user.name t
            echo one > f.txt; git add f.txt; git commit -qm base; git push -q origin main 2>/dev/null
            git worktree add -q -b DEV-1 ../one; git worktree add -q -b DEV-2 ../two
            git checkout -q -b tenant/a; echo a > a.txt; git add .; GIT_COMMITTER_DATE=2030-01-01T00:00:00 git commit -qm a; git checkout -q main");
    let repo = dir.join("repo").canonicalize().unwrap();
    // SAFETY: set before anything of the app reads them, one window at a time.
    unsafe {
        std::env::set_var("IDEAE_STATE", dir.join("state.json"));
        std::env::set_var("IDEAE_NO_DAEMON", "1");
    }
    let saved = State { projects: vec![ProjectState { path: repo.clone(), ..Default::default() }], ..Default::default() };
    std::fs::write(dir.join("state.json"), serde_json::to_string(&saved).unwrap()).unwrap();
    crate::state::set_settings(crate::state::Settings { notifications: false, pr_status: false, ..Default::default() });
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
    cx.update_window(handle.into(), |_, window, cx| workspace.update(cx, |w, cx| w.open_main(0, window, cx))).unwrap();
    cx.run_until_parked();
    let task: Entity<TaskView> = workspace.update(cx, |w, _| w.active_view().expect("the checkout in view"));
    cx.update_window(handle.into(), |_, window, cx| task.update(cx, |t, cx| t.show_tab(|k| matches!(k, TabKind::Changes), window, cx))).unwrap();
    let wait = |cx: &mut TestAppContext, what: &str, done: &dyn Fn(&mut TestAppContext) -> bool| {
        for _ in 0..1000 {
            cx.run_until_parked();
            if done(cx) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
            cx.executor().advance_clock(std::time::Duration::from_millis(10));
        }
        panic!("waited in vain for {what}");
    };
    let changes = task.read_with(cx, |t, _| t.changes.clone());
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("pick-base-button", cx);
    })
    .unwrap();
    wait(cx, "the branches listed", &|cx| changes.read_with(cx, |c, _| !c.bases.0.is_empty()));
    let bases = changes.read_with(cx, |c, _| c.bases.clone());
    assert_eq!(bases.0, ["DEV-1", "DEV-2"], "other tasks' branches first");
    assert_eq!(bases.1.first().map(String::as_str), Some("tenant/a"), "then the rest, newest first");
    cx.update_window(handle.into(), |_, window, cx| {
        window.input("v-2", cx);
    })
    .unwrap();
    cx.run_until_parked();
    let pick = changes.read_with(cx, |c, _| c.base_pick.clone());
    assert_eq!(cx.update(|cx| pick.read(cx).query(cx)).as_ref(), "v-2", "typed into as it opens");
    cx.update_window(handle.into(), |_, window, cx| window.press("enter", cx)).unwrap();
    cx.run_until_parked();
    assert_eq!(task.read_with(cx, |t, _| t.picked_base()).as_deref(), Some("DEV-2"), "typed, narrowed to one, taken");
    assert!(changes.read_with(cx, |c, _| c.scope == DiffScope::Branch), "the branch's diff shown against it");
    assert_eq!(task.read_with(cx, |t, cx| t.session(cx).base).as_deref(), Some("DEV-2"), "kept with the task");

    // A session's base, while one is picked: the one picked stays.
    task.update(cx, |t, cx| t.restore_base("DEV-1".into(), cx));
    cx.run_until_parked();
    assert_eq!(task.read_with(cx, |t, _| t.picked_base()).as_deref(), Some("DEV-2"), "picked meanwhile, kept");
    // As a task restored, nothing picked yet.
    task.update(cx, |t, _| *t.base_override.lock().unwrap() = None);
    task.update(cx, |t, cx| t.restore_base("DEV-gone".into(), cx));
    cx.run_until_parked();
    assert_eq!(task.read_with(cx, |t, _| t.picked_base()), None, "a branch deleted since is not taken back");
    task.update(cx, |t, cx| t.restore_base("DEV-1".into(), cx));
    wait(cx, "DEV-1 back", &|cx| task.read_with(cx, |t, _| t.picked_base()).as_deref() == Some("DEV-1"));

    task.update(cx, |t, cx| t.shut_down(cx));
    cx.update_window(handle.into(), |_, window, _| window.remove_window()).ok();
    let _ = std::fs::remove_dir_all(&dir);
}
