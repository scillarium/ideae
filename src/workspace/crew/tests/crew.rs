use super::{Answer, Request, Workspace};
use crate::agent::HookEvent;
use crate::state;
use std::path::Path;
use crate::state::{ProjectState, State, TaskState};

/// A task's agent asks another agent of its project and gets its answer;
/// proposes a task, which the user allows (made out of view, its agent
/// told) or declines; a question's agent and an agent so started start
/// none.
///
/// `cargo test -- --ignored agents_start_agents` after changing crew.rs.
#[gpui_kit::test]
#[ignore]
fn agents_start_agents(cx: &mut gpui_kit::TestAppContext) {
    use crate::agents::Profile;
    use gpui_kit::{AppContext as _, Bounds, Point, WindowBounds, WindowOptions, px, size};
    use std::os::unix::fs::PermissionsExt as _;
    let _one = crate::workspace::variants::tests::ONE_WINDOW.lock().unwrap_or_else(|e| e.into_inner());
    cx.executor().allow_parking();
    let dir = std::env::temp_dir().join(format!("ideae-crew-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("bin")).unwrap();
    assert!(std::process::Command::new("sh").arg("-ec").arg("git init -q -b main repo; cd repo; git config user.email t@t; git config user.name t; echo one > f.txt; git add f.txt; git commit -qm base").current_dir(&dir).status().unwrap().success());
    let repo = dir.join("repo").canonicalize().unwrap();
    // Claude Code's stand-in: what it was told goes to a file, then it waits.
    let claude = dir.join("bin").join("claude");
    std::fs::write(&claude, "#!/bin/sh\n[ \"$1\" = -p ] && exit 0\nexec cat > \"$PWD/.told-$IDEAE_AGENT\"\n").unwrap();
    std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();
    // SAFETY: set before anything of the app reads them.
    unsafe {
        std::env::set_var("IDEAE_STATE", dir.join("state.json"));
        std::env::set_var("IDEAE_NO_DAEMON", "1");
    }
    let main = TaskState { record: crate::state::TaskRecord { path: repo.clone(), main: true, ..Default::default() }, ..Default::default() };
    let saved = State { projects: vec![ProjectState { path: repo.clone(), tasks: vec![main], ..Default::default() }], ..Default::default() };
    std::fs::write(dir.join("state.json"), serde_json::to_string(&saved).unwrap()).unwrap();
    let mut settings = state::Settings { notifications: false, pr_status: false, agents_start_agents: true, ..Default::default() };
    settings.agents = vec![Profile { command: claude.display().to_string(), ..Profile::claude_code() }];
    state::set_settings(settings);
    cx.update(|cx| {
        gpui_kit::init(cx);
        gpui_cn::init(cx);
        crate::theme::init(cx);
    });
    let (handle, workspace) = cx.update(|cx| {
        let bounds = Bounds { origin: Point::default(), size: size(px(1300.), px(800.)) };
        let options = WindowOptions { window_bounds: Some(WindowBounds::Windowed(bounds)), ..Default::default() };
        gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| Workspace::new(Vec::new(), None, None, window, cx))).expect("a test window")
    });
    let step = |cx: &mut gpui_kit::TestAppContext, act: &mut dyn FnMut(&mut Workspace, &mut gpui_kit::Window, &mut gpui_kit::Context<Workspace>)| {
        cx.update_window(handle.into(), |_, window, cx| workspace.update(cx, |w, cx| act(w, window, cx))).unwrap();
        cx.run_until_parked();
    };
    let wait = |cx: &mut gpui_kit::TestAppContext, what: &str, done: &mut dyn FnMut(&mut gpui_kit::TestAppContext) -> bool| {
        for _ in 0..1500 {
            cx.run_until_parked();
            if done(cx) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
            cx.executor().advance_clock(std::time::Duration::from_millis(100));
        }
        panic!("waited in vain for {what}");
    };
    // A tool called as the MCP server would, its answer waited for.
    let call = |cx: &mut gpui_kit::TestAppContext, root: &Path, agent: Option<&str>, tool: &str, args: serde_json::Value| -> Answer {
        let (tx, rx) = async_channel::bounded(1);
        let request = Request { root: root.to_path_buf(), token: String::new(), tool: tool.into(), args, agent: agent.map(str::to_string) };
        step(cx, &mut |w, window, cx| w.on_mcp(request.clone(), tx.clone(), window, cx));
        let mut got = None;
        wait(cx, tool, &mut |_| {
            got = rx.try_recv().ok();
            got.is_some()
        });
        got.unwrap()
    };
    // What Claude Code says when it is up, which its prompt waits for.
    let up = |cx: &mut gpui_kit::TestAppContext, task: &Path, agent: Option<&str>| {
        let event = HookEvent { task: task.to_path_buf(), agent: agent.map(str::to_string), event: "SessionStart".into(), message: None, kind: None, file: None, said: None, replayed: None, session: None, guessed: false, sub: Default::default(), worktree: None, call: None, plan: None };
        step(cx, &mut |w, window, cx| w.on_hook(event.clone(), window, cx));
    };
    let id_in = |a: &Answer| a.text.split("id ").nth(1).and_then(|s| s.split(|c: char| !c.is_ascii_digit()).next()).and_then(|n| n.parse::<u64>().ok()).expect("an id");

    step(cx, &mut |w, window, cx| w.create_task(0, "Fix login".into(), String::new(), vec![String::new()], Vec::new(), window, cx));
    let mut parent = None;
    wait(cx, "the task", &mut |cx| {
        parent = workspace.update(cx, |w, _| w.projects[0].tasks.iter().find(|t| !t.main && t.live.busy.is_none() && t.live.view.is_some()).map(|t| t.path.clone()));
        parent.is_some()
    });
    let parent = parent.unwrap();

    // A question: started at once, out of view; its answer when its turn ends.
    let asked = call(cx, &parent, None, "ask_agent", serde_json::json!({ "question": "Where is the login form?" }));
    assert!(!asked.error, "{}", asked.text);
    let q = id_in(&asked);
    wait(cx, "the question's agent", &mut |_| repo.join(".told-q-1").exists());
    up(cx, &repo, Some("q-1"));
    wait(cx, "the question's agent told", &mut |_| std::fs::read_to_string(repo.join(".told-q-1")).is_ok_and(|t| t.contains("Where is the login form?")));
    assert_eq!(workspace.update(cx, |w, _| w.active.clone()), Some(parent.clone()), "what you look at stays");
    let early = call(cx, &parent, None, "wait_for", serde_json::json!({ "id": q, "timeout_seconds": 1 }));
    assert!(early.text.starts_with("Still at it"), "{}", early.text);
    let said = HookEvent { task: repo.clone(), agent: Some("q-1".into()), event: "Stop".into(), message: None, kind: None, file: None, said: Some("In src/login.rs.".into()), replayed: None, session: None, guessed: false, sub: Default::default(), worktree: None, call: None, plan: None };
    step(cx, &mut |w, window, cx| w.on_hook(said.clone(), window, cx));
    let answer = call(cx, &parent, None, "wait_for", serde_json::json!({ "id": q }));
    assert_eq!(answer.text, "In src/login.rs.");
    workspace.update(cx, |w, _| {
        let asked = w.projects[0].tasks.iter().find(|t| t.main).and_then(|t| t.questions.iter().find(|q| q.id == 1)).unwrap();
        assert!(asked.asked_by.as_deref() == Some(parent.as_path()) && !asked.unread, "the agent's to read, not yours");
    });
    // As after a restart: the ids from the state, its answer the one kept.
    workspace.update(cx, |w, _| w.crew = super::Crew::from_records(&w.crew.records()));
    assert_eq!(call(cx, &parent, None, "wait_for", serde_json::json!({ "id": q, "timeout_seconds": 1 })).text, "In src/login.rs.");
    // A question's agent shares the main thread's folder: it is refused all of them.
    let theirs = call(cx, &repo, Some("q-1"), "wait_for", serde_json::json!({ "id": q }));
    assert!(theirs.error, "{}", theirs.text);
    // Not another's: a question's agent starts none.
    let refused = call(cx, &repo, Some("q-1"), "ask_agent", serde_json::json!({ "question": "x" }));
    assert!(refused.error && refused.text.contains("question's agent"), "{}", refused.text);
    let foreign = call(cx, &repo, None, "wait_for", serde_json::json!({ "id": q }));
    assert!(foreign.error, "an id of another task's agent: {}", foreign.text);

    // A task: the user is asked; declined, it is said.
    let proposed = call(cx, &parent, None, "start_task", serde_json::json!({ "title": "Try another way", "prompt": "Do it with a form." }));
    let declined = id_in(&proposed) as u32;
    assert_eq!(workspace.update(cx, |w, _| w.proposals().len()), 1, "it waits in Needs you");
    cx.update_window(handle.into(), |_, window, cx| {
        use gpui_kit::test::TestWindowExt as _;
        window.render_frame(cx);
        assert!(window.try_find(gpui_kit::SharedString::from(format!("proposal-{declined}"))).is_some(), "its row, with Start and Decline");
    })
    .unwrap();
    // The sidebar narrowed to a rail has it too.
    workspace.update(cx, |w, _| w.sidebar.sidebar_rail = true);
    cx.update_window(handle.into(), |_, window, cx| {
        use gpui_kit::test::TestWindowExt as _;
        window.render_frame(cx);
        assert!(window.try_find(gpui_kit::SharedString::from(format!("rail-proposal-{declined}"))).is_some(), "on the rail");
    })
    .unwrap();
    workspace.update(cx, |w, _| w.sidebar.sidebar_rail = false);
    step(cx, &mut |w, window, cx| w.answer_proposal(declined, false, window, cx));
    assert_eq!(call(cx, &parent, None, "wait_for", serde_json::json!({ "id": declined })).text, "The user declined it.");
    // Allowed: made out of view, its agent sent the prompt, marked whose.
    let proposed = call(cx, &parent, None, "start_task", serde_json::json!({ "title": "Try another way", "prompt": "Do it with a form." }));
    let allowed = id_in(&proposed) as u32;
    step(cx, &mut |w, window, cx| w.answer_proposal(allowed, true, window, cx));
    let mut child = None;
    wait(cx, "the task made", &mut |cx| {
        child = workspace.update(cx, |w, _| w.projects[0].tasks.iter().find(|t| t.spawned_by.as_deref() == Some(parent.as_path()) && t.live.busy.is_none() && t.live.view.is_some()).map(|t| t.path.clone()));
        child.is_some()
    });
    let child = child.unwrap();
    wait(cx, "its agent", &mut |_| child.join(".told-").exists());
    up(cx, &child, None);
    wait(cx, "its agent told", &mut |_| std::fs::read_to_string(child.join(".told-")).is_ok_and(|t| t.contains("Do it with a form.")));
    assert_eq!(workspace.update(cx, |w, _| w.active.clone()), Some(parent.clone()), "what you look at stays");
    // Its work, as the agent that asked for it reads it.
    std::fs::write(child.join("form.txt"), "a form\n").unwrap();
    let changes = call(cx, &parent, None, "agent_changes", serde_json::json!({ "id": allowed }));
    assert!(!changes.error && changes.text.contains("Commits:\nnone") && changes.text.contains("form.txt"), "{}", changes.text);
    // Kept in the state: after a restart the same ids are known.
    workspace.update(cx, |w, _| {
        let again = super::Crew::from_records(&w.crew.records());
        assert_eq!(again.records(), w.crew.records());
        assert_eq!(again.records().len(), 3);
    });
    let more = call(cx, &child, None, "start_task", serde_json::json!({ "title": "More", "prompt": "x" }));
    assert!(more.error && more.text.contains("started by another agent"), "{}", more.text);
    // Turned off in Settings: refused, even to an agent whose server still lists the tools.
    state::set_settings(state::Settings { agents_start_agents: false, ..state::settings() });
    let off = call(cx, &parent, None, "ask_agent", serde_json::json!({ "question": "x" }));
    assert!(off.error && off.text.contains("not allowed"), "{}", off.text);
    assert!(workspace.update(cx, |w, cx| w.snapshot(cx).projects[0].tasks.iter().any(|t| t.spawned_by.as_deref() == Some(parent.as_path()))), "kept in the state");

    step(cx, &mut |w, _, cx| {
        for view in w.views() {
            view.update(cx, |t, cx| t.shut_down_at_quit(cx));
        }
    });
    let _ = std::fs::remove_dir_all(&dir);
}
