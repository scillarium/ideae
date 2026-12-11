use crate::state::{ProjectState, State};
use crate::workspace::Workspace;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, Bounds, Point, TestAppContext, WindowBounds, WindowOptions, px, size};

/// A branch of origin chosen in Review…: its prompt shown, and the task
/// made on it is a review, named after it.
#[gpui_kit::test]
fn a_branch_chosen_is_reviewed_in_a_task_of_its_own(cx: &mut TestAppContext) {
    let _one = crate::workspace::variants::tests::ONE_WINDOW.lock().unwrap_or_else(|e| e.into_inner());
    // The main thread's terminal runs on a thread of its own.
    cx.executor().allow_parking();
    let dir = std::env::temp_dir().join(format!("ideae-review-dialog-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let sh = |script: &str| assert!(std::process::Command::new("bash").arg("-ec").arg(script).current_dir(&dir).status().unwrap().success(), "{script}");
    sh("git init -q --bare -b main remote.git
            git clone -q remote.git theirs 2>/dev/null; cd theirs; git config user.email someone@else; git config user.name Someone
            echo one > f.txt; git add f.txt; git commit -qm base; git push -q origin main 2>/dev/null
            git checkout -q -b DEV-7_fix; echo x > t.txt; git add t.txt; git commit -qm theirs; git push -q origin DEV-7_fix 2>/dev/null
            cd ..; git clone -q remote.git repo 2>/dev/null; cd repo; git config user.email t@t; git config user.name t");
    let repo = dir.join("repo");
    // SAFETY: set before anything of the app reads them, one window at a time.
    unsafe {
        std::env::set_var("IDEAE_STATE", dir.join("state.json"));
        std::env::set_var("IDEAE_NO_DAEMON", "1");
    }
    let saved = State { projects: vec![ProjectState { path: repo.clone(), ..Default::default() }], ..Default::default() };
    std::fs::write(dir.join("state.json"), serde_json::to_string(&saved).unwrap()).unwrap();
    cx.update(|cx| {
        gpui_kit::init(cx);
        gpui_cn::init(cx);
        crate::theme::init(cx);
    });
    let (handle, workspace) = cx.update(|cx| {
        let bounds = Bounds { origin: Point::default(), size: size(px(1000.), px(800.)) };
        let options = WindowOptions { window_bounds: Some(WindowBounds::Windowed(bounds)), ..Default::default() };
        gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| Workspace::new(Vec::new(), Some(None), None, window, cx))).expect("a test window")
    });
    let wait = |cx: &mut TestAppContext, what: &str, done: &mut dyn FnMut(&mut TestAppContext) -> bool| {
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
    // From New task: its key has a branch on origin, said apart, with Review instead.
    cx.update_window(handle.into(), |_, window, cx| {
        workspace.update(cx, |w, cx| w.new_task_dialog(0, window, cx));
        window.render_frame(cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| window.input("DEV-7", cx)).unwrap();
    wait(cx, "what origin has of DEV-7", &mut |cx| {
        cx.update_window(handle.into(), |_, window, cx| {
            window.render_frame(cx);
            window.try_find("on-origin").is_some()
        })
        .unwrap()
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.click("review-instead", cx);
        window.render_frame(cx);
    })
    .unwrap();
    // origin's branches are read off the UI thread; main is no branch to review.
    wait(cx, "origin's branches", &mut |cx| {
        cx.update_window(handle.into(), |_, window, cx| {
            window.render_frame(cx);
            window.try_find(("review-row", 0usize)).is_some()
        })
        .unwrap()
    });
    let second = cx.update_window(handle.into(), |_, window, _| window.try_find(("review-row", 1usize)).is_some()).unwrap();
    assert!(!second, "DEV-7_fix alone: main is the base, and the filter is DEV-7");
    cx.update_window(handle.into(), |_, window, cx| {
        window.click(("review-row", 0usize), cx);
        window.render_frame(cx);
        window.click("review-start", cx);
    })
    .unwrap();
    // Its row is there at once, its worktree on the way: that is git's test
    // (a task's terminals do not run in this one).
    let made = workspace.update(cx, |w, _| w.projects[0].tasks.iter().filter(|t| !t.main).map(|t| (t.title.clone(), t.branch.clone(), t.review, t.prompt.clone())).collect::<Vec<_>>());
    assert_eq!(
        made,
        [("Review DEV-7_fix".to_string(), "DEV-7_fix".to_string(), true, format!("Review the branch DEV-7_fix against origin/main. Do not push.\n\n{}", super::REVIEW_METHOD))],
        "a review of the branch, its prompt as shown"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// How to review naming a skill: Review… offers it and has it called for what is chosen, on one line, where the
/// agent has it; one Claude Code may have built in is called as it stands, said; one another agent has not is
/// said, and ideae's method goes in its place.
#[gpui_kit::test]
fn a_review_skill_the_agent_has_is_how(cx: &mut TestAppContext) {
    let _one = crate::workspace::variants::tests::ONE_WINDOW.lock().unwrap_or_else(|e| e.into_inner());
    cx.executor().allow_parking();
    let dir = std::env::temp_dir().join(format!("ideae-review-skill-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let sh = |script: &str| assert!(std::process::Command::new("bash").arg("-ec").arg(script).current_dir(&dir).status().unwrap().success(), "{script}");
    sh("git init -q --bare -b main remote.git
            git clone -q remote.git theirs 2>/dev/null; cd theirs; git config user.email someone@else; git config user.name Someone
            echo one > f.txt; git add f.txt; git commit -qm base; git push -q origin main 2>/dev/null
            for n in 7 8 9; do git checkout -q -b DEV-${n}_fix main; echo $n > t.txt; git add t.txt; git commit -qm theirs; git push -q origin DEV-${n}_fix 2>/dev/null; done
            cd ..; git clone -q remote.git repo 2>/dev/null
            mkdir -p config/skills/team-review; printf -- '---\\nname: team-review\\ndescription: How the team reviews\\n---\\nThe steps.\\n' > config/skills/team-review/SKILL.md");
    let repo = dir.join("repo");
    // SAFETY: set before anything of the app reads them, one window at a time.
    unsafe {
        std::env::set_var("IDEAE_STATE", dir.join("state.json"));
        std::env::set_var("IDEAE_NO_DAEMON", "1");
    }
    let profile = |kind: crate::agents::Kind| crate::agents::Profile {
        id: "agent".into(),
        name: "Agent".into(),
        kind,
        env: [("CLAUDE_CONFIG_DIR".to_string(), dir.join("config").display().to_string())].into(),
        ..Default::default()
    };
    let settings = |how: &str, kind| crate::state::Settings { review_method: how.into(), agents: vec![profile(kind)], default_agent: "agent".into(), notifications: false, pr_status: false, ..Default::default() };
    let saved = State { projects: vec![ProjectState { path: repo.clone(), ..Default::default() }], ..Default::default() };
    std::fs::write(dir.join("state.json"), serde_json::to_string(&saved).unwrap()).unwrap();
    crate::state::set_settings(settings("skill:team-review", crate::agents::Kind::Claude));
    cx.update(|cx| {
        gpui_kit::init(cx);
        gpui_cn::init(cx);
        crate::theme::init(cx);
    });
    let (handle, workspace) = cx.update(|cx| {
        let bounds = Bounds { origin: Point::default(), size: size(px(1000.), px(800.)) };
        let options = WindowOptions { window_bounds: Some(WindowBounds::Windowed(bounds)), ..Default::default() };
        gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| Workspace::new(Vec::new(), Some(None), None, window, cx))).expect("a test window")
    });
    let wait = |cx: &mut TestAppContext, what: &str, done: &mut dyn FnMut(&mut TestAppContext) -> bool| {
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
    let shown = |cx: &mut TestAppContext, id: &'static str| {
        cx.update_window(handle.into(), |_, window, cx| {
            window.render_frame(cx);
            window.try_find(id).is_some()
        })
        .unwrap()
    };
    // Review… of DEV-n_fix as How to review says, for an agent of `kind`: the prompt its task is made with.
    let review = |cx: &mut TestAppContext, n: u32, how: &str, kind, note: &'static str| {
        crate::state::set_settings(settings(how, kind));
        workspace.update(cx, |w, cx| w.resolve_projects(cx));
        cx.update_window(handle.into(), |_, window, cx| workspace.update(cx, |w, cx| w.open_review_dialog(0, Some(format!("DEV-{n}")), window, cx))).unwrap();
        wait(cx, note, &mut |cx| shown(cx, note));
        wait(cx, "origin's branches", &mut |cx| {
            cx.update_window(handle.into(), |_, window, cx| {
                window.render_frame(cx);
                window.try_find(("review-row", 0usize)).is_some()
            })
            .unwrap()
        });
        cx.update_window(handle.into(), |_, window, cx| {
            window.click(("review-row", 0usize), cx);
            window.render_frame(cx);
            window.click("review-start", cx);
        })
        .unwrap();
        wait(cx, "the dialog gone", &mut |cx| !shown(cx, "review-start"));
        workspace.update(cx, |w, _| w.projects[0].tasks.iter().find(|t| t.branch == format!("DEV-{n}_fix")).map(|t| t.prompt.clone()).unwrap_or_default())
    };
    let asks = super::SKILL_ASKS;
    let prompt = review(cx, 7, "skill:team-review", crate::agents::Kind::Claude, "review-how-skill-0");
    assert_eq!(prompt, format!("/team-review Review the branch DEV-7_fix against origin/main. Do not push. {asks}"), "the skill called");
    let prompt = review(cx, 8, "skill:code-review", crate::agents::Kind::Claude, "review-skill-unlisted");
    assert_eq!(prompt, format!("/code-review Review the branch DEV-8_fix against origin/main. Do not push. {asks}"), "Claude Code's own, called as it stands");
    let prompt = review(cx, 9, "skill:absent Only the backend.", crate::agents::Kind::Codex, "review-skill-missing");
    assert_eq!(prompt, format!("Review the branch DEV-9_fix against origin/main. Do not push.\n\n{}\n\nOnly the backend.", super::REVIEW_METHOD), "ideae's in its place");
    crate::state::set_settings(crate::state::Settings::default());
    let _ = std::fs::remove_dir_all(&dir);
}
