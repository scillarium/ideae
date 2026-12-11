use super::{Read, ReviewWhen, review_prompt};
#[cfg(unix)]
use crate::state::{ProjectState, State};
#[cfg(unix)]
use crate::task::{DiffScope, TaskView, Who};
#[cfg(unix)]
use crate::workspace::Workspace;
#[cfg(unix)]
use gpui_kit::test::TestWindowExt as _;
#[cfg(unix)]
use gpui_kit::{AppContext as _, Bounds, Entity, Point, TestAppContext, WindowBounds, WindowOptions, px, size};

/// A plan of two steps followed in a real repository: each step's
/// diff By step in Changes; then its reviewer's answer: findings to
/// keep or drop, its verdict among the reviews, what it used counted.
#[cfg(unix)]
#[gpui_kit::test]
fn a_step_reads_by_itself_and_its_reviewer_s_findings_wait_to_be_kept(cx: &mut TestAppContext) {
    let _one = crate::workspace::variants::tests::ONE_WINDOW.lock().unwrap_or_else(|e| e.into_inner());
    cx.executor().allow_parking();
    let dir = std::env::temp_dir().join(format!("ideae-by-step-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let sh = |script: &str| assert!(std::process::Command::new("bash").arg("-ec").arg(script).current_dir(&dir).status().unwrap().success(), "{script}");
    sh("git init -q -b main repo; cd repo; git config user.email t@t; git config user.name t; echo one > f.txt; git add f.txt; git commit -qm base");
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
    let wait = |cx: &mut TestAppContext, what: &str, done: &dyn Fn(&mut TestAppContext) -> bool| {
        for _ in 0..1000 {
            cx.run_until_parked();
            if done(cx) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("{what}");
    };
    let plan = |a: &str, b: &str| vec![("Add a".to_string(), a.to_string()), ("Add b".to_string(), b.to_string())];
    let done = |cx: &mut TestAppContext| task.read_with(cx, |t, _| t.steps.done.len());
    task.update(cx, |t, cx| t.plan_changed(plan("in_progress", "pending"), crate::task::steps::PlanFrom::Kept("todo"), cx));
    wait(cx, "the plan's start taken", &|cx| task.read_with(cx, |t, _| !t.steps.base.is_empty()));
    std::fs::write(repo.join("a.txt"), "a\n").unwrap();
    task.update(cx, |t, cx| t.plan_changed(plan("completed", "in_progress"), crate::task::steps::PlanFrom::Kept("todo"), cx));
    wait(cx, "step one", &|cx| done(cx) == 1);
    std::fs::write(repo.join("b.txt"), "b\n").unwrap();
    task.update(cx, |t, cx| t.plan_changed(plan("completed", "completed"), crate::task::steps::PlanFrom::Kept("todo"), cx));
    wait(cx, "step two", &|cx| done(cx) == 2);

    // By step: the second step's own diff, b.txt alone, under its title.
    let changes = task.read_with(cx, |t, _| t.changes.clone());
    cx.update_window(handle.into(), |_, window, cx| task.update(cx, |t, cx| t.show_step(1, window, cx))).unwrap();
    let shown = |cx: &mut TestAppContext| changes.read_with(cx, |c, cx| c.diff.read(cx).files().iter().map(|f| f.path().to_string()).collect::<Vec<_>>());
    wait(cx, "step two's diff", &|cx| shown(cx) == vec!["b.txt".to_string()]);
    assert!(changes.read_with(cx, |c, _| c.scope == DiffScope::Step && c.step == 1));
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("changes-step-head").is_some(), "the step's title over its diff");
    })
    .unwrap();
    cx.update_window(handle.into(), |_, window, cx| task.update(cx, |t, cx| t.show_step(0, window, cx))).unwrap();
    wait(cx, "step one's diff", &|cx| shown(cx) == vec!["a.txt".to_string()]);

    // Its reviewer asked (question 7) and answering.
    task.update(cx, |t, cx| {
        t.reviewer.running = Some(super::Running { read: Read::Steps { from: "x".into(), to: "y".into(), texts: vec!["Add a".into()], first: 0 }, question: None, findings: 0 });
        assert_eq!(t.reviewer_asked(Some(7), cx), None, "no review before it to close");
    });
    let (answer, answered) = async_channel::bounded(1);
    let said = serde_json::json!({"verdict": "changes", "summary": "a is never read", "readingOrder": ["a.txt"], "findings": [{"path": "a.txt", "startLine": 1, "endLine": 1, "body": "BUG: a is never read\n\nNothing opens it."}]});
    cx.update_window(handle.into(), |_, window, cx| task.update(cx, |t, cx| t.mcp_findings(said, Who::Question(7), answer, window, cx))).unwrap();
    wait(cx, "the review's end", &|cx| task.read_with(cx, |t, _| !t.reviews.done.is_empty()));
    assert!(answered.try_recv().unwrap().text.contains("keep or drop"));
    let note = changes.read_with(cx, |c, _| c.review[0].clone());
    assert!(note.proposed && !note.open() && !note.reviewer.is_empty() && note.severity == "bug", "{note:?}");
    task.read_with(cx, |t, _| {
        let review = &t.reviews.done[0];
        assert_eq!((review.verdict.as_str(), review.findings, review.reading_order.clone()), ("changes", 1, vec!["a.txt".to_string()]));
        assert!(!t.reviewing());
    });
    changes.update(cx, |c, cx| c.keep_note(0, cx));
    assert!(changes.read_with(cx, |c, _| c.review[0].open()), "kept: it goes with the next Send");
    task.update(cx, |t, _| assert!(t.reviewer_used(7, Some(12_000), None) && !t.reviewer_used(8, Some(1), None)));
    let told = task.read_with(cx, |t, _| t.reviews_told()).unwrap();
    assert!(told.starts_with("Reviews: 1 run") && told.contains("12"), "{told}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_step_s_reviewer_is_told_the_step_its_diff_and_the_check() {
    let read = Read::Steps { from: "aaaaaaaaaaaaaaaa".into(), to: "bbbbbbbbbbbbbbbb".into(), texts: vec!["Add the migration".into()], first: 2 };
    let told = review_prompt(&read, "diff --git a/x b/x\n+one\n", "The project's check `cargo test` passed after it.");
    assert!(told.contains("ONE completed plan step") && told.contains("\"Add the migration\""), "{told}");
    assert!(told.contains("`git diff aaaaaaaaaaaa bbbbbbbbbbbb`") && told.contains("+one"));
    assert!(told.contains("cargo test") && told.contains("report_findings") && told.contains("readingOrder") && told.contains("BUG:"));
    assert!(told.contains("change no file"));
    assert_eq!(read.what(), "Step 3: Add the migration");
}

#[test]
fn a_long_diff_is_cut_where_its_text_allows() {
    let read = Read::Turn { from: "a".into(), to: "b".into(), step: Some("Ünïcode".into()) };
    let diff = "ж".repeat(super::DIFF_TOLD + 10);
    let told = review_prompt(&read, &diff, "");
    assert!(told.contains("read the rest with `git diff a b`") && told.contains("\"Ünïcode\""));
    assert!(told.matches('ж').count() == super::DIFF_TOLD);
}

#[test]
fn reviews_asked_meanwhile_are_read_as_one() {
    let step = |from: &str, to: &str, text: &str, first| Read::Steps { from: from.into(), to: to.into(), texts: vec![text.into()], first };
    assert_eq!(step("a", "b", "One", 0).with(step("b", "c", "Two", 1)), Read::Steps { from: "a".into(), to: "c".into(), texts: vec!["One".into(), "Two".into()], first: 0 });
    assert_eq!(step("a", "b", "One", 0).with(Read::Push), Read::Push);
    assert_eq!(Read::Steps { from: "a".into(), to: "c".into(), texts: vec!["One".into(), "Two".into()], first: 0 }.what(), "Steps 1–2");
    assert_eq!(ReviewWhen::of("push"), ReviewWhen::Push);
    assert_eq!(ReviewWhen::of(""), ReviewWhen::Off);
}
