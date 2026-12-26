use crate::agent::HookEvent;
use crate::state::{self, Kept, ProjectState, State, TaskState};
use crate::task::Who;
use crate::workspace::Workspace;

/// What a task's agent makes, turn by turn, from its hooks to the rows under
/// it: a file changed again is of the new turn, one taken away stays away
/// until shown, a deleted one goes and comes back with its file, a pinned one
/// is above them; more than a few are listed by turn; folded, one row.
///
/// `cargo test -- --ignored results_are_listed_by_turn` after changing task/kept.rs or its rows.
#[gpui_kit::test]
#[ignore]
fn results_are_listed_by_turn(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::{AppContext as _, Bounds, Point, WindowBounds, WindowOptions, px, size};
    let _one = crate::workspace::variants::tests::ONE_WINDOW.lock().unwrap_or_else(|e| e.into_inner());
    cx.executor().allow_parking();
    let dir = std::env::temp_dir().join(format!("ideae-results-rows-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    assert!(std::process::Command::new("sh").arg("-ec").arg("git init -q -b main repo; cd repo; git config user.email t@t; git config user.name t; echo one > f.txt; git add f.txt; git commit -qm base").current_dir(&dir).status().unwrap().success());
    let repo = dir.join("repo").canonicalize().unwrap();
    let claude = dir.join("claude");
    crate::testing::script(&claude, "#!/bin/sh\n[ \"$1\" = -p ] && exit 0\nexec cat > /dev/null\n");
    // SAFETY: set before anything of the app reads them.
    unsafe {
        std::env::set_var("IDEAE_STATE", dir.join("state.json"));
        std::env::set_var("IDEAE_NO_DAEMON", "1");
    }
    let main = TaskState { record: state::TaskRecord { path: repo.clone(), main: true, ..Default::default() }, ..Default::default() };
    let saved = State { projects: vec![ProjectState { path: repo.clone(), tasks: vec![main], ..Default::default() }], ..Default::default() };
    std::fs::write(dir.join("state.json"), serde_json::to_string(&saved).unwrap()).unwrap();
    let profile = crate::agents::Profile { command: claude.display().to_string(), ..crate::agents::Profile::claude_code() };
    state::set_settings(state::Settings { notifications: false, pr_status: false, agents: vec![profile], ..Default::default() });
    cx.update(|cx| {
        gpui_kit::init(cx);
        gpui_cn::init(cx);
        crate::theme::init(cx);
    });
    let (handle, workspace) = crate::testing::open_window(cx, |cx| {
        let bounds = Bounds { origin: Point::default(), size: size(px(1300.), px(800.)) };
        let options = WindowOptions { window_bounds: Some(WindowBounds::Windowed(bounds)), ..Default::default() };
        gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| Workspace::new(Vec::new(), None, None, window, cx)))
    });
    let step = |cx: &mut gpui_kit::TestAppContext, act: &mut dyn FnMut(&mut Workspace, &mut gpui_kit::Window, &mut gpui_kit::Context<Workspace>)| {
        cx.update_window(handle.into(), |_, window, cx| workspace.update(cx, |w, cx| act(w, window, cx))).unwrap();
        cx.run_until_parked();
    };
    let wait = |cx: &mut gpui_kit::TestAppContext, what: &str, done: &mut dyn FnMut(&mut gpui_kit::TestAppContext) -> bool| {
        for _ in 0..1000 {
            cx.run_until_parked();
            if done(cx) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
            cx.executor().advance_clock(std::time::Duration::from_millis(100));
        }
        panic!("waited in vain for {what}");
    };
    let view = |w: &Workspace| w.projects[0].tasks[0].live.view.clone();
    let listed = |cx: &mut gpui_kit::TestAppContext| workspace.update(cx, |w, cx| w.projects[0].tasks[0].kept_listed(cx).into_iter().map(|(_, k)| k).collect::<Vec<Kept>>());
    let names = |cx: &mut gpui_kit::TestAppContext| listed(cx).iter().map(Kept::name).collect::<Vec<_>>();
    let shown = |cx: &mut gpui_kit::TestAppContext, id: String| {
        cx.update_window(handle.into(), |_, window, cx| {
            use gpui_kit::test::TestWindowExt as _;
            window.render_frame(cx);
            window.try_find(gpui_kit::SharedString::from(id)).is_some()
        })
        .unwrap()
    };
    let row = |name: &str| format!("kept-{}-.ideae/out/{name}", repo.display());
    let out = repo.join(".ideae/out");
    // A prompt heard of at `at`, what is done of it, its end.
    let turn = |cx: &mut gpui_kit::TestAppContext, at: u64, asked: &str, work: &dyn Fn()| {
        let hook = |event: &str| HookEvent { task: repo.clone(), event: event.into(), ..Default::default() };
        step(cx, &mut |w, window, cx| w.on_hook(hook("UserPromptSubmit"), window, cx));
        step(cx, &mut |w, _, cx| view(w).unwrap().update(cx, |t, cx| t.turn_begins(Some(asked), false, Some(at), cx)));
        std::thread::sleep(std::time::Duration::from_millis(5));
        work();
        step(cx, &mut |w, window, cx| w.on_hook(hook("Stop"), window, cx));
    };
    let write = |name: &str, text: &str| {
        std::fs::create_dir_all(out.join(name).parent().unwrap()).unwrap();
        std::fs::write(out.join(name), text).unwrap();
    };

    step(cx, &mut |w, window, cx| w.switch(&repo, window, cx));
    wait(cx, "the task's view", &mut |cx| workspace.update(cx, |w, _| view(w).is_some()));

    turn(cx, 100, "Why did it fall", &|| {
        write("plan.md", "one");
        write("a/shot.png", "a");
    });
    wait(cx, "the first turn's", &mut |cx| listed(cx).len() == 2);
    assert!(listed(cx).iter().all(|k| k.fresh && k.turn == 100 && k.asked == "Why did it fall"));
    assert!(shown(cx, format!("results-{}", repo.display())) && shown(cx, row("plan.md")), "listed open at first");

    // Changed again, the plan is of the second turn, and once.
    turn(cx, 200, "Take the shots", &|| {
        write("plan.md", "two");
        write("b/shot.png", "b");
    });
    wait(cx, "the second turn's", &mut |cx| listed(cx).len() == 3);
    let plan = |cx: &mut gpui_kit::TestAppContext| listed(cx).into_iter().find(|k| k.name() == "plan.md");
    assert_eq!(plan(cx).map(|k| (k.turn, k.past)), Some((200, vec![100])));
    assert_eq!(listed(cx).last().map(|k| k.turn), Some(100), "the turn before after it");

    // Looked at, it is new no longer.
    step(cx, &mut |w, window, cx| {
        let k = w.projects[0].tasks[0].kept_listed(cx).into_iter().find(|(_, k)| k.name() == "plan.md").unwrap().1;
        w.show_kept(&repo, &k, window, cx)
    });
    wait(cx, "the plan in front", &mut |cx| plan(cx).is_some_and(|k| !k.fresh));

    // Saved by the user between two turns: not the agent's doing. It goes on by itself: the same turn.
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(30);
    std::fs::File::options().write(true).open(out.join("a/shot.png")).unwrap().set_modified(old).unwrap();
    turn(cx, 250, "Explain", &|| write("why.md", "why"));
    wait(cx, "the answer's file", &mut |cx| listed(cx).len() == 4);
    let of = |cx: &mut gpui_kit::TestAppContext, path: &str| listed(cx).into_iter().find(|k| k.path.as_deref() == Some(&format!(".ideae/out/{path}"))).map(|k| k.turn);
    assert_eq!((of(cx, "a/shot.png"), of(cx, "why.md")), (Some(100), Some(250)));
    let hook = |event: &str| HookEvent { task: repo.clone(), event: event.into(), ..Default::default() };
    let on_its_own = HookEvent { sub: ideae_core::status::Sub { automatic: true, ..Default::default() }, ..hook("UserPromptSubmit") };
    step(cx, &mut |w, window, cx| w.on_hook(on_its_own.clone(), window, cx));
    write("later.md", "later");
    step(cx, &mut |w, window, cx| w.on_hook(hook("Stop"), window, cx));
    wait(cx, "what it made on its own", &mut |cx| of(cx, "later.md") == Some(250));
    // A question's agent shows a file: of its prompt, not of the task's agent's.
    step(cx, &mut |w, _, cx| view(w).unwrap().update(cx, |t, _| t.question_turn_begins(1, Some("Draw the map"), Some(260))));
    write("map.svg", "map");
    let (tx, rx) = async_channel::bounded(1);
    step(cx, &mut |w, window, cx| view(w).unwrap().update(cx, |t, cx| t.mcp_present(vec![".ideae/out/map.svg".into()], Who::Question(1), false, tx.clone(), window, cx)));
    wait(cx, "the question's answer", &mut |_| rx.try_recv().is_ok());
    assert_eq!(of(cx, "map.svg"), Some(260));
    // Renamed in the app: its row follows.
    std::fs::rename(out.join("map.svg"), out.join("plan-map.svg")).unwrap();
    step(cx, &mut |w, window, cx| view(w).unwrap().update(cx, |t, cx| t.rename_for_test(out.join("map.svg"), out.join("plan-map.svg"), window, cx)));
    assert_eq!(of(cx, "plan-map.svg"), Some(260));

    // Pinned: above, and so when it changes.
    let k = plan(cx).unwrap();
    step(cx, &mut |w, _, cx| w.pin_kept(&repo, &k, cx));
    assert_eq!(names(cx)[0], "plan.md");
    assert!(!listed(cx)[0].is_result());

    // Taken away, written again: not back. Shown by its agent: back.
    let shot = Kept { path: Some(".ideae/out/a/shot.png".into()), ..Default::default() };
    step(cx, &mut |w, _, cx| w.unkeep(&repo, &shot, cx));
    turn(cx, 300, "Again", &|| {
        write("a/shot.png", "again");
        write("c.md", "c");
    });
    wait(cx, "the third turn's", &mut |cx| names(cx).contains(&"c.md".to_string()));
    assert!(!listed(cx).iter().any(|k| k.path == shot.path), "taken away: not listed again");
    let (tx, rx) = async_channel::bounded(1);
    step(cx, &mut |w, _, cx| view(w).unwrap().update(cx, |t, cx| t.turn_begins(Some("Show me"), false, Some(350), cx)));
    step(cx, &mut |w, window, cx| view(w).unwrap().update(cx, |t, cx| t.mcp_present(vec![".ideae/out/a/shot.png".into()], Who::Main, false, tx.clone(), window, cx)));
    wait(cx, "the answer", &mut |_| rx.try_recv().is_ok());
    assert!(listed(cx).iter().any(|k| k.path == shot.path && k.shown), "shown: listed");

    // Deleted: gone at the turn's end; there again, back. A pinned one has no row meanwhile.
    turn(cx, 400, "Clean up", &|| {
        std::fs::remove_file(out.join("c.md")).unwrap();
        std::fs::remove_file(out.join("plan.md")).unwrap();
    });
    wait(cx, "the deleted gone", &mut |cx| !names(cx).iter().any(|n| n == "c.md" || n == "plan.md"));
    write("c.md", "c");
    write("plan.md", "three");
    step(cx, &mut |w, window, cx| view(w).unwrap().update(cx, |t, cx| t.set_visible(true, window, cx)));
    wait(cx, "both back", &mut |cx| names(cx)[0] == "plan.md" && names(cx).contains(&"c.md".to_string()));

    // More than a few: by turn, the last one open.
    turn(cx, 500, "Many", &|| (0..8).for_each(|n| write(&format!("n{n}.md"), "n")));
    wait(cx, "the many", &mut |cx| listed(cx).len() > 10);
    turn(cx, 600, "And two", &|| (0..2).for_each(|n| write(&format!("m{n}.md"), "m")));
    wait(cx, "the last turn's", &mut |cx| names(cx).contains(&"m1.md".to_string()));
    let head = |at: u64| format!("results-{at}-{}", repo.display());
    assert!(shown(cx, head(600)) && shown(cx, row("m0.md")), "the last turn open");
    assert!(shown(cx, head(500)) && !shown(cx, row("n0.md")), "the one before folded");
    step(cx, &mut |w, _, cx| view(w).unwrap().update(cx, |t, cx| t.fold_results(Some(500), true, cx)));
    assert!(shown(cx, row("n0.md")));
    // All folded: the pinned one stays; so it is saved.
    step(cx, &mut |w, _, cx| view(w).unwrap().update(cx, |t, cx| t.fold_results(None, false, cx)));
    assert!(!shown(cx, row("m0.md")) && !shown(cx, head(600)) && shown(cx, row("plan.md")));
    let session = workspace.update(cx, |w, cx| view(w).unwrap().read(cx).session(cx));
    assert_eq!((session.results_fold.open, session.results_fold.turns.get(&500)), (Some(false), Some(&true)));

    step(cx, &mut |w, window, cx| w.stop(&repo, window, cx));
    let _ = std::fs::remove_dir_all(&dir);
}
