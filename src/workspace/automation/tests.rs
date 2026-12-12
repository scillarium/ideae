use crate::state::{ProjectState, State};
use crate::workspace::Workspace;
use gpui_kit::{AppContext as _, Bounds, Point, TestAppContext, WindowBounds, WindowOptions, px, size};
use std::time::Duration;

/// A task of a repository whose `.ideae.toml` sets it up, checks it and
/// tears it down: setup in a terminal, the check after each turn, the
/// teardown before the worktree goes.
#[gpui_kit::test]
#[ignore]
fn a_task_is_set_up_checked_and_torn_down(cx: &mut TestAppContext) {
    use crate::agent::HookEvent;
    let _one = crate::workspace::variants::tests::ONE_WINDOW.lock().unwrap_or_else(|e| e.into_inner());
    cx.executor().allow_parking();
    let dir = std::env::temp_dir().join(format!("ideae-setup-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("repo")).unwrap();
    let torn = dir.join("torn.txt");
    // The setup also leaves a process in a session of its own: no terminal
    // ends it, the task's end has to find it.
    let stray = if cfg!(target_os = "linux") { r#", "setsid sh -c 'echo $$ > stray.pid; exec sleep 300' </dev/null >/dev/null 2>&1 &""# } else { "" };
    let toml = format!(
        "[task]\nsetup = [\"echo made > setup.txt\"{stray}]\nteardown = [\"pwd > '{}'\"]\ncheck = \"test -f ok.txt || (echo no ok.txt; exit 1)\"\ncopy = [\".env\"]\n",
        torn.display()
    );
    std::fs::write(dir.join("repo/.ideae.toml"), &toml).unwrap();
    let script = "cd repo; git init -q -b main; git config user.email t@t; git config user.name t; echo .env > .gitignore; echo A=1 > .env; \
            git add .gitignore .ideae.toml; git commit -qm base";
    assert!(std::process::Command::new("sh").arg("-ec").arg(script).current_dir(&dir).status().unwrap().success());
    let repo = dir.join("repo").canonicalize().unwrap();
    // SAFETY: set before anything of the app reads them.
    unsafe {
        std::env::set_var("IDEAE_STATE", dir.join("state.json"));
        std::env::set_var("IDEAE_NO_DAEMON", "1");
    }
    // The file's commands were allowed before.
    let key = crate::project_config::trust_key(&crate::project_config::parse(&toml).unwrap().task).unwrap();
    let project = ProjectState { path: repo.clone(), trusted: [(key, true)].into(), check_to_agent: 2, ..Default::default() };
    let saved = State { projects: vec![project], ..Default::default() };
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
    let step = |cx: &mut TestAppContext, act: &mut dyn FnMut(&mut Workspace, &mut gpui_kit::Window, &mut gpui_kit::Context<Workspace>)| {
        cx.update_window(handle.into(), |_, window, cx| workspace.update(cx, |w, cx| act(w, window, cx))).unwrap();
        cx.run_until_parked();
    };
    // Terminals, checks and teardowns run on threads of their own; the
    // setup's terminal is looked at every second of the app's clock.
    // A ceiling of 30 s: a loaded machine (a parallel build) is slow to start the stray.
    let until = |cx: &mut TestAppContext, what: &str, done: &mut dyn FnMut(&mut TestAppContext) -> bool| {
        for _ in 0..3000 {
            if done(cx) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
            cx.executor().advance_clock(Duration::from_millis(250));
            cx.run_until_parked();
        }
        panic!("waited in vain for {what}");
    };
    let mark = |cx: &mut TestAppContext| {
        workspace.update(cx, |w, cx| {
            let marks = w.projects[0].tasks.iter().find(|t| !t.main).and_then(|t| Some(t.live.view.as_ref()?.read(cx).auto_marks(cx))).unwrap_or_default();
            marks.iter().map(|m| m.0).collect::<Vec<_>>().join(" ")
        })
    };

    step(cx, &mut |w, window, cx| w.create_task(0, "Fix login".into(), String::new(), vec![String::new()], Vec::new(), window, cx));
    let mut path = None;
    until(cx, "the worktree", &mut |cx| {
        path = workspace.update(cx, |w, _| w.projects[0].tasks.iter().find(|t| !t.main && t.live.busy.is_none() && t.live.view.is_some()).map(|t| t.path.clone()));
        path.is_some()
    });
    let path = path.unwrap();
    assert_eq!(std::fs::read_to_string(path.join(".env")).unwrap(), "A=1\n", "the ignored file it names is copied");
    until(cx, "the setup", &mut |cx| path.join("setup.txt").exists() && mark(cx).is_empty());
    let stray_pid = cfg!(target_os = "linux").then(|| {
        let file = path.join("stray.pid");
        let mut pid = None;
        until(cx, "the stray to start", &mut |_| {
            pid = std::fs::read_to_string(&file).ok().and_then(|p| p.trim().parse::<i32>().ok());
            pid.is_some()
        });
        pid.unwrap()
    });

    let hook = |event: &str| HookEvent { task: path.clone(), agent: None, event: event.into(), message: None, kind: None, file: None, said: None, replayed: None, session: None, guessed: false, sub: Default::default(), worktree: None, call: None, plan: None };
    let turn = |cx: &mut TestAppContext| {
        step(cx, &mut |w, window, cx| w.on_hook(hook("UserPromptSubmit"), window, cx));
        step(cx, &mut |w, window, cx| w.on_hook(hook("Stop"), window, cx));
    };
    let fixes = |cx: &mut TestAppContext| workspace.update(cx, |w, cx| w.projects[0].tasks.iter().find(|t| !t.main).and_then(|t| Some(t.live.view.as_ref()?.read(cx).check_fixes())).unwrap_or_default());
    turn(cx);
    until(cx, "the check to fail", &mut |cx| mark(cx) == "✗ check");
    // Failed, it goes back to the agent by itself: twice, as the file says, then no more.
    until(cx, "the failure to go to the agent", &mut |cx| fixes(cx) == 1);
    for (n, file) in [(2, "try.txt"), (3, "again.txt")] {
        std::fs::write(path.join(file), "").unwrap();
        turn(cx);
        until(cx, "the next failure", &mut |cx| fixes(cx) == n);
    }
    std::fs::write(path.join("ok.txt"), "").unwrap();
    turn(cx);
    until(cx, "the check to pass", &mut |cx| mark(cx) == "✓ check");
    assert_eq!(fixes(cx), 0, "a check that passes starts the count again");

    // A worktree its agent makes beside the repository, where nothing
    // else tells whose it is, folds under the task.
    // As the hook says it: the folder's links followed, as git lists it.
    let beside = dir.canonicalize().unwrap().join("repo-beside");
    let made = HookEvent { worktree: Some(beside.display().to_string()), ..hook("PreToolUse") };
    step(cx, &mut |w, window, cx| w.on_hook(made.clone(), window, cx));
    step(cx, &mut |w, window, cx| w.on_hook(hook("Stop"), window, cx));
    assert!(std::process::Command::new("git").args(["worktree", "add", "-q", "-b", "beside"]).arg(&beside).current_dir(&repo).status().unwrap().success());
    step(cx, &mut |w, window, cx| w.sync_worktrees(window, cx));
    until(cx, "the agent's worktree under its task", &mut |cx| {
        workspace.update(cx, |w, _| w.projects[0].tasks.iter().any(|t| t.path == beside && t.live.side.as_ref().is_some_and(|s| s.parent.as_ref() == Some(&path))))
    });
    assert!(std::process::Command::new("git").args(["worktree", "remove", "--force"]).arg(&beside).current_dir(&repo).status().unwrap().success());
    step(cx, &mut |w, window, cx| w.sync_worktrees(window, cx));
    until(cx, "it to be forgotten once removed", &mut |cx| {
        workspace.update(cx, |w, _| w.projects[0].made_by_agents.is_empty() && w.projects[0].tasks.iter().all(|t| t.path != beside))
    });

    step(cx, &mut |w, window, cx| w.archive_task(&path, window, cx));
    until(cx, "the task to go", &mut |cx| workspace.update(cx, |w, _| w.projects[0].tasks.iter().all(|t| t.main)));
    assert!(!path.exists(), "the worktree is gone");
    if let Some(pid) = stray_pid {
        // SAFETY: kill with signal 0 only asks whether it is there.
        let alive = || unsafe { libc::kill(pid, 0) } == 0 && ideae_core::procs::running(pid);
        until(cx, "what the task left behind to end", &mut |_| !alive());
    }
    let torn_in = std::fs::read_to_string(&torn).expect("the teardown ran");
    assert_eq!(std::path::Path::new(torn_in.trim()), path, "in the worktree, before it went");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A Rust project whose `.ideae.toml` names `target` to clone: a new task's
/// worktree gets the main checkout's build copy-on-write, fresh to cargo,
/// with no trust asked; where the disk cannot clone, the user is told once.
#[gpui_kit::test]
#[ignore]
fn a_new_task_s_build_is_cloned(cx: &mut TestAppContext) {
    let _one = crate::workspace::variants::tests::ONE_WINDOW.lock().unwrap_or_else(|e| e.into_inner());
    cx.executor().allow_parking();
    let dir = std::env::temp_dir().join(format!("ideae-clone-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("repo/src")).unwrap();
    let files = [
        (".ideae.toml", "[task]\nclone = [\"target\"]\n"),
        (".gitignore", "target/\n"),
        ("Cargo.toml", "[package]\nname = \"cloned\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
        ("src/main.rs", "fn main() {}\n"),
    ];
    for (name, text) in files {
        std::fs::write(dir.join("repo").join(name), text).unwrap();
    }
    let script = "cd repo; git init -q -b main; git config user.email t@t; git config user.name t; git add -A; git commit -qm base";
    assert!(std::process::Command::new("sh").arg("-ec").arg(script).current_dir(&dir).status().unwrap().success());
    let repo = dir.join("repo").canonicalize().unwrap();
    let cargo = |at: &std::path::Path| {
        let out = std::process::Command::new(std::env::var_os("CARGO").unwrap_or("cargo".into()))
            .args(["build", "-v", "--offline"])
            .env("CARGO_TERM_COLOR", "never")
            .env_remove("CARGO_TARGET_DIR")
            .env_remove("CARGO_BUILD_TARGET_DIR")
            .current_dir(at)
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stderr).into_owned()
    };
    cargo(&repo);
    // SAFETY: set before anything of the app reads them.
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
    // Asked in the background as create_task asks it, before the task is made.
    let clones = ideae_core::clone::probe(&repo.join("target"), &dir).is_ok();
    cx.update_window(handle.into(), |_, window, cx| workspace.update(cx, |w, cx| w.create_task(0, "Fix login".into(), String::new(), vec![String::new()], Vec::new(), window, cx))).unwrap();
    let mut path = None;
    for _ in 0..3000 {
        cx.run_until_parked();
        path = workspace.update(cx, |w, _| w.projects[0].tasks.iter().find(|t| !t.main && t.live.busy.is_none() && t.live.view.is_some()).map(|t| t.path.clone()));
        if path.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
        cx.executor().advance_clock(Duration::from_millis(250));
    }
    let path = path.expect("the task's worktree");
    if clones {
        assert!(path.join("target/debug").is_dir(), "the build is there");
        let built = cargo(&path);
        assert!(!built.contains("Compiling"), "nothing built again:\n{built}");
        assert_eq!(crate::project_config::clone_news(&repo), None, "nothing to tell");
    } else {
        eprintln!("this disk does not clone: what the user hears instead");
        assert!(!path.join("target").exists(), "no copy in its place");
        // Told already, by the window, once.
        assert_eq!(crate::project_config::clone_news(&repo), None);
    }
    let _ = std::fs::remove_dir_all(&dir);
}
