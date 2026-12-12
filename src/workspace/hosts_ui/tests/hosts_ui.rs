use crate::workspace::Workspace;
use gpui_kit::{AppContext as _, Bounds, Point, TestAppContext, WindowBounds, WindowOptions, px, size};
use std::path::PathBuf;
use std::time::Duration;

/// A language server, as the stand-in `gopls` of the test below runs it
/// there: it answers hover with the file as it was named to it, tells a
/// problem of each file opened by the name it knows, and its pid.
#[test]
#[ignore]
fn stand_in_language_server() {
    use std::io::{BufRead as _, Read as _, Write as _};
    use std::os::fd::FromRawFd as _;
    if std::env::var_os("IDEAE_TEST_LSP").is_none() {
        return;
    }
    // SAFETY: descriptors 0 and 1 are this process's, used by nothing else here.
    let (input, mut output) = unsafe { (std::fs::File::from_raw_fd(0), std::fs::File::from_raw_fd(1)) };
    if let Ok(file) = std::env::var("IDEAE_TEST_LSP_PID") {
        let _ = std::fs::write(file, std::process::id().to_string());
    }
    let mut input = std::io::BufReader::new(input);
    let mut send = |message: serde_json::Value| {
        let body = message.to_string();
        let _ = write!(output, "Content-Length: {}\r\n\r\n{body}", body.len());
        let _ = output.flush();
    };
    loop {
        let mut length = 0;
        loop {
            let mut line = String::new();
            if input.read_line(&mut line).unwrap_or(0) == 0 {
                return;
            }
            let line = line.trim_end();
            if line.is_empty() {
                break;
            }
            if let Some(n) = line.strip_prefix("Content-Length:") {
                length = n.trim().parse().unwrap_or(0);
            }
        }
        let mut body = vec![0; length];
        if input.read_exact(&mut body).is_err() {
            return;
        }
        let message: serde_json::Value = serde_json::from_slice(&body).unwrap_or_default();
        let id = message["id"].clone();
        match message["method"].as_str().unwrap_or_default() {
            "initialize" => send(serde_json::json!({"jsonrpc": "2.0", "id": id, "result": {"capabilities": {"hoverProvider": true, "textDocumentSync": 1}, "processId": message["params"]["processId"]}})),
            "textDocument/didOpen" => {
                let uri = message["params"]["textDocument"]["uri"].clone();
                send(serde_json::json!({"jsonrpc": "2.0", "method": "textDocument/publishDiagnostics", "params": {"uri": uri, "diagnostics": [{"range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 1}}, "message": "seen there"}]}}));
            }
            "textDocument/hover" => {
                let named = format!("named {}", message["params"]["textDocument"]["uri"].as_str().unwrap_or_default());
                send(serde_json::json!({"jsonrpc": "2.0", "id": id, "result": {"contents": {"kind": "plaintext", "value": named}}}));
            }
            "shutdown" => send(serde_json::json!({"jsonrpc": "2.0", "id": id, "result": null})),
            "exit" => return,
            _ if !id.is_null() => send(serde_json::json!({"jsonrpc": "2.0", "id": id, "result": null})),
            _ => {}
        }
    }
}

/// A project on "another machine": this one, behind a stand-in ssh with
/// a home and a state of its own, its ideae-server put there from
/// target/debug. Its main thread's agent runs there, in the folder
/// there; a new task's worktree is made there and its agent runs in it;
/// Pause ends that agent there.
///
/// `cargo build && cargo test -- --ignored a_remote_project` after changing remote projects.
#[gpui_kit::test]
#[ignore]
fn a_remote_project_runs_its_agents_on_its_host(cx: &mut TestAppContext) {
    remote_project(cx, "box");
}

/// The same through a first host (`box>beyond`), as far as the link goes: the
/// window ssh's to it, and it ssh's on (its ssh the stand-in too): its install,
/// link, agents, changes and files. The rest goes through the same daemon.
#[gpui_kit::test]
#[ignore]
fn a_remote_project_through_another_host(cx: &mut TestAppContext) {
    remote_project(cx, "box>beyond");
}

fn remote_project(cx: &mut TestAppContext, host: &str) {
    let _one = crate::workspace::variants::tests::ONE_WINDOW.lock().unwrap_or_else(|e| e.into_inner());
    // A failure leaves nothing running "there": its daemon ends its agents.
    struct EndHosts;
    impl Drop for EndHosts {
        fn drop(&mut self) {
            for daemon in crate::daemon::client::remotes() {
                daemon.shutdown();
            }
        }
    }
    let _end = EndHosts;
    // The window listens on its MCP socket for this test alone, not those after it.
    struct EndMcp;
    impl Drop for EndMcp {
        fn drop(&mut self) {
            // SAFETY: under the lock the tests that set it share.
            unsafe { std::env::remove_var("IDEAE_TEST_MCP") };
        }
    }
    let _mcp = EndMcp;
    cx.executor().allow_parking();
    let dir = std::env::temp_dir().join(format!("ideae-remote-project-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (home, bins) = (dir.join("box-home"), dir.join("bins"));
    // Its home there by a short path, as a machine's is: a socket's path is 104 bytes at most.
    let short_home = PathBuf::from(format!("/tmp/ir{}", std::process::id()));
    for d in [&home, &bins] {
        std::fs::create_dir_all(d).unwrap();
    }
    // Its .ideae.toml sets its tasks up there, copies an ignored file into them and tears them down.
    let torn = dir.join("torn");
    let toml = format!("[task]\nsetup = [\"echo made > .made\"]\nteardown = [\"pwd > '{}'\"]\ncopy = [\".env.local\"]\n", torn.display());
    std::fs::create_dir_all(dir.join("repo")).unwrap();
    std::fs::write(dir.join("repo/.ideae.toml"), &toml).unwrap();
    std::fs::write(dir.join("repo/.gitignore"), ".made\n.env.local\n").unwrap();
    std::fs::write(dir.join("repo/.env.local"), "SECRET=1\n").unwrap();
    let script = "git init -q -b main repo; cd repo; git config user.email t@t; git config user.name t; echo one > f.txt; git add f.txt .ideae.toml .gitignore; git commit -qm base";
    assert!(std::process::Command::new("sh").arg("-ec").arg(script).current_dir(&dir).status().unwrap().success());
    let repo = dir.join("repo").canonicalize().unwrap();

    let server = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/debug/ideae-server");
    assert!(server.is_file(), "cargo build first: {}", server.display());
    let uname = String::from_utf8(std::process::Command::new("uname").arg("-sm").output().unwrap().stdout).unwrap();
    let name = match uname.split_whitespace().collect::<Vec<_>>()[..] {
        ["Darwin", "arm64"] => "aarch64-macos",
        ["Darwin", _] => "x86_64-macos",
        [_, "aarch64"] => "aarch64-linux",
        _ => "x86_64-linux",
    };
    std::fs::copy(&server, bins.join(format!("ideae-server-{name}"))).unwrap();
    // Claude Code as far as its hooks go: it runs the commands of its
    // --settings file there, with its session id and its last words.
    let claude = format!(
        r#"#!/bin/sh
while [ $# -gt 0 ]; do case "$1" in --settings) s="$2"; shift;; --session-id) id="$2"; shift;; esac; shift; done
exe=$(sed -n 's/.*"command": "\(.*\) --hook SessionStart".*/\1/p' "$s" | head -1)
pwd >> '{pwds}'
echo "$IDEAE_BROWSER_CDP" >> '{pwds}.cdp'
echo "{{\"session_id\":\"$id\"}}" | eval "$exe --hook SessionStart"
echo "{{\"session_id\":\"$id\",\"last_assistant_message\":\"All done here\"}}" | eval "$exe --hook Stop"
echo $$ >> '{pwds}.pids'
exec cat >> '{pwds}.told'
"#,
        pwds = dir.join("pwds").display()
    );
    std::fs::write(bins.join("claude"), claude).unwrap();
    // gopls as far as the test goes: the test binary run again (none is here, to be found first).
    let gopls_pid = dir.join("gopls.pid");
    std::fs::write(
        bins.join("gopls"),
        format!(
            "#!/bin/sh\nexec env IDEAE_TEST_LSP=1 IDEAE_TEST_LSP_PID='{}' '{}' --exact workspace::hosts_ui::tests::stand_in_language_server --ignored --nocapture --test-threads=1\n",
            gopls_pid.display(),
            std::env::current_exe().unwrap().display()
        ),
    )
    .unwrap();
    let _ = std::fs::remove_file(&short_home);
    std::os::unix::fs::symlink(&home, &short_home).unwrap();
    let ssh = dir.join("ssh");
    std::fs::write(
        &ssh,
        format!(
            "#!/bin/sh\n# A master connection's (-O forward, -O exit): here and there are one machine; a socket\n# forwarded (-R there:here) is a link to it.\no=; for a in \"$@\"; do if [ \"$o\" = -R ]; then case \"$a\" in /*:/*) mkdir -p \"$(dirname \"${{a%%:*}}\")\"; ln -sf \"${{a#*:}}\" \"${{a%%:*}}\";; esac; fi; o=\"$a\"; done\ncase \" $* \" in *\" -O \"*) exit 0;; esac\nwhile [ $# -gt 0 ] && [ \"$1\" != \"--\" ]; do shift; done; shift\nexport HOME='{}' IDEAE_STATE='{}' PATH='{}':\"$PATH\"\nunset XDG_RUNTIME_DIR\nexec sh -c \"$*\"\n",
            short_home.display(),
            dir.join("box-state").join("state.json").display(),
            bins.display()
        ),
    )
    .unwrap();
    // Through a first host: its own ssh, on its PATH, is the stand-in too.
    if crate::hosts::hop(host).1.is_some() {
        std::fs::copy(&ssh, bins.join("ssh")).unwrap();
    }
    use std::os::unix::fs::PermissionsExt as _;
    for program in [&ssh, &bins.join("claude"), &bins.join("gopls"), &bins.join("ssh")].into_iter().filter(|p| p.exists()) {
        std::fs::set_permissions(program, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let pwds = dir.join("pwds");
    // By its whole path: the shell there is a login shell, whose PATH may
    // find the user's own claude first.
    let agent = bins.join("claude").display().to_string();
    // SAFETY: set before anything of the app reads them.
    unsafe {
        std::env::set_var("IDEAE_STATE", dir.join("state.json"));
        std::env::set_var("IDEAE_NO_DAEMON", "1");
        std::env::set_var("IDEAE_SSH", ssh.display().to_string());
        std::env::set_var("IDEAE_SERVER_DIR", bins.display().to_string());
        // Its agents there ask the window through its MCP socket.
        std::env::set_var("IDEAE_TEST_MCP", "1");
    }
    // Its agents drive Chrome here: each starts once the port is reached (the stand-in ssh says so).
    crate::state::set_settings(crate::state::Settings { notifications: false, pr_status: false, remote_browser: true, send_new_prompt: true, ..Default::default() });
    cx.update(|cx| {
        gpui_kit::init(cx);
        gpui_cn::init(cx);
        crate::theme::init(cx);
    });
    // A daemon of an earlier build runs there already (daemons outlive windows): a copy,
    // another build by its file's time. It must hand over to this build's, or calls go unanswered.
    let older = bins.join("ideae-server-older");
    std::fs::copy(&server, &older).unwrap();
    let an_hour_ago = std::time::SystemTime::now() - Duration::from_secs(3600);
    std::fs::File::options().write(true).open(&older).unwrap().set_modified(an_hour_ago).unwrap();
    let mut old_daemon = std::process::Command::new(&older)
        .arg("--daemon")
        .env("HOME", &home)
        .env("IDEAE_STATE", dir.join("box-state").join("state.json"))
        .env("IDEAE_APP", crate::state::APP_ID)
        .env("PATH", format!("{}:{}", bins.display(), std::env::var("PATH").unwrap_or_default()))
        .env_remove("XDG_RUNTIME_DIR")
        .spawn()
        .unwrap();
    let url = format!("ssh://{host}{}", repo.display());
    // Only a link beyond a first host leaves a socket of its own on that host (the window's, reached through it).
    let ssh_dir = home.join(".ssh");
    let through = || std::fs::read_dir(&ssh_dir).into_iter().flatten().flatten().any(|e| e.file_name().to_string_lossy().ends_with("-mcp-via.sock"));
    let (handle, workspace) = crate::testing::open_window(cx, |cx| {
        let bounds = Bounds { origin: Point::default(), size: size(px(1300.), px(800.)) };
        let options = WindowOptions { window_bounds: Some(WindowBounds::Windowed(bounds)), ..Default::default() };
        {
            let (url, agent) = (url.clone(), agent.clone());
            gpui_kit::open_window(options, cx, move |window, cx| cx.new(|cx| Workspace::new(vec![PathBuf::from(&url)], Some(Some(agent)), None, window, cx)))
        }
    });
    let main = crate::hosts::join(host, &repo);
    // Its commands allowed, as the trust dialog would.
    let key = crate::project_config::trust_key(&crate::project_config::parse(&toml).unwrap().task).unwrap();
    workspace.update(cx, |w, _| {
        w.projects[0].trusted.insert(key, true);
    });
    let lines = || std::fs::read_to_string(&pwds).unwrap_or_default().lines().map(str::to_string).collect::<Vec<_>>();
    let until = |cx: &mut TestAppContext, what: &str, done: &dyn Fn(&mut TestAppContext) -> bool| {
        for _ in 0..600 {
            cx.run_until_parked();
            // The refresh's pause for more events is on the test's clock.
            cx.executor().advance_clock(Duration::from_millis(250));
            cx.run_until_parked();
            if done(cx) {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("{what}: ran {:?}", lines());
    };
    workspace.update(cx, |w, _| {
        assert_eq!(w.projects[0].path, main);
        assert_eq!(w.projects[0].name, "repo");
    });
    until(cx, "the main thread's agent ran there", &|_| !lines().is_empty());
    let cdp = std::fs::read_to_string(dir.join("pwds.cdp")).unwrap();
    assert!(cdp.lines().next().is_some_and(|l| l.starts_with("http://127.0.0.1:")), "started once its Chrome was reached, and told of it: {cdp:?}");
    assert_eq!(through(), crate::hosts::hop(host).1.is_some(), "reached through the first host only when named so");
    assert!(old_daemon.try_wait().unwrap().is_some(), "the earlier build's daemon handed over and went");
    assert_eq!(lines(), [repo.display().to_string()], "in the folder there");
    workspace.update(cx, |w, cx| {
        assert_eq!(w.active.as_deref(), Some(main.as_path()));
        assert!(w.entry_mut(&main).unwrap().live.view.as_ref().unwrap().read(cx).has_agent());
    });
    // Its hooks ran there and reached the window: the turn is done, its words are kept.
    let done = |cx: &mut TestAppContext| {
        workspace.update(cx, |w, cx| {
            let view = w.entry_mut(&main).unwrap().live.view.clone().unwrap();
            let view = view.read(cx);
            let agent = view.agent_of(crate::task::Who::Main).unwrap();
            agent.status == crate::agent::AgentStatus::Done && agent.said.as_ref().is_some_and(|s| s.whole.contains("All done here"))
        })
    };
    until(cx, "the agent's hooks reached the window", &|cx| done(cx));
    // The sidebar draws it, its host beside its name.
    use gpui_kit::test::TestWindowExt as _;
    cx.update_window(handle.into(), |_, window, cx| window.render_frame(cx)).unwrap();
    cx.update_window(handle.into(), |_, window, cx| workspace.update(cx, |w, cx| w.create_task(0, "Fix it".into(), "Mend the login form.".into(), Vec::new(), Vec::new(), window, cx))).unwrap();
    until(cx, "the task's agent ran in its worktree there", &|_| lines().len() == 2);
    let made_in = PathBuf::from(&lines()[1]);
    until(cx, "its setup ran there", &|_| made_in.join(".made").is_file());
    // Its prompt reaches it, though it started only once Chrome here was reached.
    until(cx, "the new task's prompt reached its agent there", &|_| std::fs::read_to_string(dir.join("pwds.told")).is_ok_and(|t| t.contains("Mend the login form.")));
    assert_eq!(std::fs::read_to_string(made_in.join(".env.local")).unwrap(), "SECRET=1\n", "[task] copy, there");
    // Its check's commands run there to their end: their code and output; a timeout ends them.
    let in_task = crate::hosts::join(host, &made_in);
    let never = std::sync::atomic::AtomicBool::new(false);
    let ran = crate::project_config::run(&["echo hi there; exit 3".into()], &in_task, &[], Duration::from_secs(20), &never);
    assert_eq!((ran.code, ran.output.trim()), (Some(3), "hi there"));
    let pids = dir.join("slow.pid");
    let ran = crate::project_config::run(&[format!("echo $$ > '{}'; sleep 30", pids.display())], &in_task, &[], Duration::from_millis(800), &never);
    assert!(ran.timed_out && ran.code.is_none());
    let pid = std::fs::read_to_string(&pids).unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while std::process::Command::new("kill").args(["-0", pid.trim()]).status().unwrap().success() {
        assert!(std::time::Instant::now() < deadline, "what ran out of time there ended");
        std::thread::sleep(Duration::from_millis(20));
    }
    let worktree = PathBuf::from(&lines()[1]);
    assert_eq!(worktree.parent(), Some(repo.with_file_name("repo.worktrees").as_path()));
    let branch = String::from_utf8(std::process::Command::new("git").args(["branch", "--show-current"]).current_dir(&worktree).output().unwrap().stdout).unwrap();
    let task = crate::hosts::join(host, &worktree);
    // Its agent's plan followed there: each step done kept as a tree in its repository there, for By step.
    let view = workspace.update(cx, |w, _| w.entry_mut(&task).and_then(|e| e.live.view.clone())).expect("the task open");
    let plan = |a: &str, b: &str| vec![("Add g".to_string(), a.to_string()), ("Then more".to_string(), b.to_string())];
    view.update(cx, |t, cx| t.plan_changed(plan("in_progress", "pending"), crate::task::steps::PlanFrom::Kept("todo"), cx));
    until(cx, "the plan's start taken there", &|cx| view.read_with(cx, |t, _| !t.steps.base.is_empty()));
    std::fs::write(worktree.join("g.txt"), "g\n").unwrap();
    view.update(cx, |t, cx| t.plan_changed(plan("completed", "in_progress"), crate::task::steps::PlanFrom::Kept("todo"), cx));
    until(cx, "a step kept there", &|cx| view.read_with(cx, |t, _| t.steps.done.len() == 1));
    let (base, step) = view.read_with(cx, |t, _| (t.steps.base.clone(), t.steps.done[0].tree.clone()));
    let diff = std::process::Command::new("git").args(["diff", "--name-only", &base, &step]).current_dir(&worktree).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&diff.stdout), "g.txt\n");
    // Its reviewer, asked for that step from the Plan panel, is an agent there, in its worktree, told the step.
    let ran = lines().len();
    let read = crate::task::reviewer::Read::Steps { from: base, to: step, texts: vec!["Add g".into()], first: 0 };
    view.update(cx, |t, cx| t.ask_review(read, true, cx));
    until(cx, "the step's reviewer ran there", &|_| lines().len() > ran);
    assert_eq!(lines().last().map(String::as_str), Some(worktree.to_str().unwrap()), "in the task's worktree there");
    until(cx, "the reviewer was told the step", &|_| std::fs::read_to_string(dir.join("pwds.told")).is_ok_and(|t| t.contains("ONE completed plan step") && t.contains("\"Add g\"")));
    std::fs::remove_file(worktree.join("g.txt")).unwrap();
    // Its work is that machine's: in its store there, keyed as it is there; state.json here has its tabs alone.
    let in_store = |cx: &mut TestAppContext| {
        workspace.update(cx, |w, cx| w.save(cx));
        let machine: ideae_core::store::Machine = std::fs::read(dir.join("box-state").join("machine.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        machine.projects.iter().flat_map(|p| &p.tasks).find(|t| t.path == worktree).map(|t| t.title.clone())
    };
    until(cx, "the task in its machine's store", &|cx| in_store(cx).as_deref() == Some("Fix it"));
    let here: crate::state::State = serde_json::from_slice(&std::fs::read(dir.join("state.json")).unwrap()).unwrap();
    let mirrored = here.projects.iter().flat_map(|p| &p.tasks).find(|t| t.path == task).expect("its tabs kept here");
    assert!(mirrored.title.is_empty() && mirrored.prompt.is_empty(), "nothing of its work here");
    // That machine's own window renames it there: shown here.
    let desk_change = |change: &dyn Fn(&mut ideae_core::store::Machine)| {
        use crate::daemon::proto::{self, Frame, Msg};
        let box_state = dir.join("box-state").join("state.json");
        let mut desk = std::os::unix::net::UnixStream::connect(proto::socket_for(Some(box_state.as_os_str()))).expect("the machine's daemon");
        proto::write_msg(&mut desk, &Msg::Hello { protocol: proto::PROTOCOL, version: crate::build_watch::build_id() }).unwrap();
        desk.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let call = |desk: &mut std::os::unix::net::UnixStream, call: proto::Call, body: &[u8]| -> Vec<u8> {
            proto::write_bytes(desk, proto::KIND_CALL, "d", &proto::pack(&call, body)).unwrap();
            loop {
                if let Ok(Frame::Bytes { kind: proto::KIND_REPLY, bytes, .. }) = proto::read_frame(desk) {
                    let (reply, body) = proto::unpack::<proto::Reply>(&bytes).unwrap();
                    assert_eq!(reply.error, None);
                    return body.to_vec();
                }
            }
        };
        let base: ideae_core::store::Machine = serde_json::from_slice(&call(&mut desk, proto::Call::StoreGet, b"")).unwrap();
        let mut wanted = base.clone();
        change(&mut wanted);
        call(&mut desk, proto::Call::StoreSync, &serde_json::to_vec(&serde_json::json!({ "base": base, "wanted": wanted })).unwrap());
    };
    let desk_rename = |path: &std::path::Path, title: &str| {
        desk_change(&|m| m.projects.iter_mut().flat_map(|p| &mut p.tasks).find(|t| t.path == path).unwrap().title = title.into());
    };
    desk_rename(&worktree, "Fixed at the desk");
    until(cx, "the desk's rename here", &|cx| workspace.update(cx, |w, _| w.entry_mut(&task).is_some_and(|t| t.title == "Fixed at the desk")));
    // A project made at that machine's desk: offered here, not put in the list.
    let other = dir.join("other");
    desk_change(&|m| {
        let task = ideae_core::store::Task { path: other.clone(), branch: "main".into(), main: true, title: "Other's main".into(), ..Default::default() };
        m.projects.push(ideae_core::store::Project { path: other.clone(), tasks: vec![task], ..Default::default() });
    });
    let other_here = crate::hosts::join(host, &other);
    let hop_host = crate::hosts::split(&task).unwrap().0;
    until(cx, "the machine's other project offered", &|cx| {
        workspace.update(cx, |w, _| w.hosts.more_elsewhere.get(&hop_host).is_some_and(|more| more.iter().any(|(p, name)| *p == other_here && name == "other")))
    });
    workspace.update(cx, |w, _| assert!(w.projects.iter().all(|p| p.path != other_here), "not in the list until shown"));
    cx.update_window(handle.into(), |_, window, cx| {
        use gpui_kit::test::TestWindowExt as _;
        window.render_frame(cx);
        assert!(window.try_find(gpui_kit::SharedString::from(format!("more-elsewhere-{hop_host}"))).is_some(), "its row in the sidebar");
    })
    .unwrap();
    cx.update_window(handle.into(), |_, window, cx| workspace.update(cx, |w, cx| w.show_elsewhere(&hop_host, std::slice::from_ref(&other_here), window, cx))).unwrap();
    workspace.update(cx, |w, _| {
        let p = w.projects.iter().find(|p| p.path == other_here).expect("shown");
        assert_eq!(p.tasks.iter().find(|t| t.main).map(|t| t.title.as_str()), Some("Other's main"), "with its tasks as the machine has them");
        assert!(!w.hosts.more_elsewhere.contains_key(&hop_host), "offered no more");
    });
    // Removed from the list here, as Remove does: it stays there, offered again.
    workspace.update(cx, |w, cx| {
        w.projects.retain(|p| p.path != other_here);
        w.find_more_elsewhere(&hop_host);
        w.save(cx);
    });
    workspace.update(cx, |w, _| assert!(w.hosts.more_elsewhere.get(&hop_host).is_some_and(|more| more.iter().any(|(p, _)| *p == other_here))));
    let kept: ideae_core::store::Machine = serde_json::from_slice(&std::fs::read(dir.join("box-state").join("machine.json")).unwrap()).unwrap();
    assert!(kept.projects.iter().any(|p| p.path == other), "still that machine's");
    workspace.update(cx, |w, _| {
        assert_eq!(w.active.as_deref(), Some(task.as_path()));
        assert_eq!(w.entry_mut(&task).unwrap().branch, branch.trim());
    });

    // Its first refresh done, which tells the daemon what to watch there.
    let view = workspace.update(cx, |w, _| w.entry_mut(&task).unwrap().live.view.clone().unwrap());
    until(cx, "the task's first refresh", &|cx| view.read_with(cx, |t, _| t.refreshed_once()));
    // Its changes, read there: a file changed and one new.
    std::fs::write(worktree.join("f.txt"), "two\n").unwrap();
    std::fs::write(worktree.join("g.txt"), "new\n").unwrap();
    // Told by its daemon's watcher there, well before the poll of a minute.
    let seen = |cx: &mut TestAppContext| {
        let names = view.read_with(cx, |t, _| t.changed_names());
        names.contains(&"f.txt".to_string()) && names.contains(&"g.txt".to_string())
    };
    let mut waited = Duration::ZERO;
    while !seen(cx) {
        assert!(waited < Duration::from_secs(20), "its changes were told by the watcher there");
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_millis(250));
        waited += Duration::from_millis(250);
        std::thread::sleep(Duration::from_millis(20));
    }
    // A file of it opens from there, and is saved there.
    let file = task.join("f.txt");
    cx.update_window(handle.into(), |_, window, cx| view.update(cx, |t, cx| t.open_file(file.clone(), 0, window, cx))).unwrap();
    until(cx, "the file came from there", &|cx| view.read_with(cx, |t, cx| t.open_text(&file, cx)).as_deref() == Some("two\n"));
    cx.update_window(handle.into(), |_, window, cx| view.update(cx, |t, cx| t.type_and_save(&file, "zero\n", window, cx))).unwrap();
    until(cx, "the file was saved there", &|_| std::fs::read_to_string(worktree.join("f.txt")).unwrap() == "zero\ntwo\n");
    // Its agents there ask the window (ideae's MCP server there, the window's socket reached
    // there), naming its files as they are there, and are told them so.
    let (program, args, env) = crate::mcp::server_for(&task).expect("its MCP server there");
    assert!(args == ["--mcp"] && program.contains("ideae-server"), "{program} {args:?}");
    let asked_path = worktree.join("f.txt").display().to_string();
    let input = [
        serde_json::json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} }),
        serde_json::json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": { "name": "open_files", "arguments": {} } }),
        serde_json::json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": { "name": "diagnostics", "arguments": { "path": asked_path } } }),
    ]
    .map(|m| m.to_string())
    .join("\n")
        + "\n";
    let at = task.clone();
    let asking = std::thread::spawn(move || {
        let env: Vec<(&str, &str)> = env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        crate::hostfs::run(&at, &program, &["--mcp"], &env, Some(input.as_bytes()))
    });
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while !asking.is_finished() {
        assert!(std::time::Instant::now() < deadline, "the agent there was answered");
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_millis(50));
        std::thread::sleep(Duration::from_millis(20));
    }
    let said = String::from_utf8_lossy(&asking.join().unwrap().unwrap().stdout).into_owned();
    assert!(said.contains("In front: f.txt"), "its open file, from the window: {said}");
    assert!(said.contains("\"id\":3") && !said.contains("not in this task's worktree") && !said.contains("ssh:/"), "a file named as it is there: {said}");

    // Through a first host, its own is the link: what follows goes through the same daemon and calls.
    if crate::hosts::hop(host).1.is_some() {
        drop(_end);
        let _ = std::fs::remove_file(&short_home);
        let _ = std::fs::remove_dir_all(&dir);
        return;
    }

    // A server it runs there: its port is told by its daemon, by the task's sessions.
    let port = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap().local_addr().unwrap().port();
    let daemon = crate::daemon::client::for_path(&task).unwrap();
    let serve = crate::daemon::proto::Spec { cwd: worktree.clone(), env: Vec::new(), input: None, program: vec!["python3".into(), "-m".into(), "http.server".into(), "--bind".into(), "127.0.0.1".into(), port.to_string()] };
    let _served = daemon.pipe(format!("{}#serve", task.display()), serve);
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while !crate::hostfs::listening(&task, None).iter().any(|l| l.port == port) {
        assert!(std::time::Instant::now() < deadline, "its server's port is told");
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(crate::hostfs::listening(&main, None).iter().all(|l| l.port != port), "another task's sessions are not its");
    daemon.kill(&format!("{}#serve", task.display()));

    // A chat agent of it: its host runs there (ideae-server --acp-host), its agent in the
    // folder there by the login shell there; the files it names are keyed here.
    let spec = crate::acp::wire::HostSpec {
        command: crate::acp::fake::command(),
        cwd: task.clone(),
        env: vec![(crate::acp::fake::ENV.into(), "1".into())],
        journal: Some(crate::acp::journal_path(&task)),
        ..Default::default()
    };
    let link = crate::acp::link::Link::open(format!("{}#acp", task.display()), spec);
    link.send(crate::acp::wire::ToHost::Prompt { text: "look".into(), files: Vec::new(), images: Vec::new() });
    let named = crate::hosts::join(host, &worktree.join("f.txt")).display().to_string();
    let mut heard = String::new();
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while !(heard.contains(&named) && heard.contains("Looked.")) {
        assert!(std::time::Instant::now() < deadline, "the agent there named its file as keyed here: {heard}");
        match link.events.try_recv() {
            Ok(msg) => heard.push_str(&serde_json::to_string(&msg).unwrap()),
            Err(_) => std::thread::sleep(Duration::from_millis(20)),
        }
    }
    assert!(!heard.contains(&format!("\"{}", worktree.join("f.txt").display())), "no path of there left as it is");
    link.stop();
    let chat = crate::acp::journal_path(&task);
    assert!(crate::hosts::is_remote(&chat) && crate::hostfs::stat(&chat).is_ok_and(|s| s.file), "its conversation is kept there: {}", chat.display());

    // A transcript there read as it grows (a subagent's): from where it was read to.
    std::fs::write(worktree.join("t.jsonl"), "a\nb\n").unwrap();
    let transcript = task.join("t.jsonl");
    assert_eq!(crate::hostfs::read_from(&transcript, 0).unwrap(), Some((4, b"a\nb\n".to_vec())));
    assert_eq!(crate::hostfs::read_from(&transcript, 2).unwrap(), Some((4, b"b\n".to_vec())));
    assert_eq!(crate::hostfs::read_from(&transcript, 4).unwrap(), None, "not grown: its length alone looked at");

    // Its language server runs there: found by the login shell there (the stand-in, and no
    // other), told and telling files by their names there, which here are its keys.
    let go = task.join("main.go");
    std::fs::write(worktree.join("main.go"), "package main\n").unwrap();
    assert_eq!(crate::lsp_remote::locate(&go, "gopls"), Some(bins.join("gopls")), "the stand-in, not a gopls of this machine");
    let servers = crate::lsp_share::TaskServers::default();
    let found = servers.server_for(&task, &go).expect("its server there");
    found.client.did_open(&go, "go", "package main\n").unwrap();
    let hover = found.client.hover(&crate::lsp::path_to_uri(&go), lsp_types::Position { line: 0, character: 0 }).unwrap().expect("hover");
    let named = serde_json::to_value(&hover.contents).unwrap()["value"].as_str().unwrap_or_default().to_string();
    assert_eq!(named, format!("named {}", crate::lsp::path_to_uri(&worktree.join("main.go"))), "named as it is there");
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while found.client.problems(&crate::lsp::path_to_uri(&go)).1.is_empty() {
        assert!(std::time::Instant::now() < deadline, "its problems are told of the file here");
        std::thread::sleep(Duration::from_millis(20));
    }
    let pid = std::fs::read_to_string(&gopls_pid).unwrap();
    drop(found);
    servers.clear();
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while std::process::Command::new("kill").args(["-0", pid.trim()]).status().unwrap().success() {
        assert!(std::time::Instant::now() < deadline, "its server there ended with it");
        std::thread::sleep(Duration::from_millis(20));
    }

    // Committed there, by the commit box.
    cx.update_window(handle.into(), |_, window, cx| view.update(cx, |t, cx| t.commit_for_test("Saved there", window, cx))).unwrap();
    let subject = || String::from_utf8(std::process::Command::new("git").args(["log", "-1", "--format=%s"]).current_dir(&worktree).output().unwrap().stdout).unwrap();
    until(cx, "committed there", &|_| subject().trim() == "Saved there");
    // Compared with a branch there, checked out in the main checkout: what it did since the task's base, with
    // what it has not committed yet; a snapshot of it made there (its index copied in its git folder there).
    std::fs::write(repo.join("h.txt"), "main's own\n").unwrap();
    cx.update_window(handle.into(), |_, window, cx| view.update(cx, |t, cx| t.compare_with("main".into(), None, window, cx))).unwrap();
    until(cx, "compared with main there", &|cx| view.read_with(cx, |t, _| t.tab_titles().iter().any(|title| title == "⇄ main")));
    let left: Vec<String> = std::fs::read_dir(repo.join(".git")).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with("ideae-index-")).collect();
    assert!(left.is_empty(), "the snapshot's index taken away: {left:?}");
    // gh, here with the user's sign-in, is told the repository its origin there names.
    let origin = std::process::Command::new("git").args(["remote", "add", "origin", "git@github.com:owner/repo.git"]).current_dir(&repo).status().unwrap();
    assert!(origin.success());
    let gh = crate::integrations::github::gh_for(&task).expect("a GitHub repository");
    let named = gh.get_envs().find(|(k, _)| *k == "GH_REPO").and_then(|(_, v)| v).map(|v| v.to_string_lossy().into_owned());
    assert_eq!(named.as_deref(), Some("github.com/owner/repo"));
    workspace.update(cx, |w, cx| assert!(crate::commands::InHand::of(w.entry_mut(&task).unwrap(), cx).remote));

    // Two tries at one task: their worktrees made there, from one commit, each with its agent.
    cx.update_window(handle.into(), |_, window, cx| {
        workspace.update(cx, |w, cx| w.create_task(0, "Try both".into(), String::new(), vec!["one way".into(), "another".into()], Vec::new(), window, cx))
    })
    .unwrap();
    let variants = |cx: &mut TestAppContext| workspace.update(cx, |w, _| w.projects[0].tasks.iter().filter(|t| !t.group.is_empty() && t.live.busy.is_none() && t.live.view.is_some()).map(|t| t.path.clone()).collect::<Vec<_>>());
    until(cx, "both variants made there and open", &|cx| variants(cx).len() == 2);
    for variant in variants(cx) {
        assert!(crate::hosts::is_remote(&variant) && crate::hosts::there(&variant).is_dir(), "{} there", variant.display());
    }
    until(cx, "their agents ran there", &|_| lines().iter().filter(|l| l.contains("try-both")).count() == 2);

    // A worktree made there by hand is a task here.
    let by_hand = repo.with_file_name("repo.worktrees").join("by-hand");
    let made = std::process::Command::new("git").args(["worktree", "add", "-q", "-b", "by-hand"]).arg(&by_hand).current_dir(&repo).status().unwrap();
    assert!(made.success());
    let by_hand = crate::hosts::join(host, &by_hand);
    cx.update_window(handle.into(), |_, window, cx| workspace.update(cx, |w, cx| w.sync_worktrees(window, cx))).unwrap();
    until(cx, "the worktree made there is listed", &|cx| workspace.update(cx, |w, _| w.entry_mut(&by_hand).is_some_and(|t| t.branch == "by-hand")));
    workspace.update(cx, |w, _| {
        let main = w.entry_mut(&main).unwrap();
        assert_eq!(main.branch, "main", "the main thread's branch, as read there");
    });

    // Added again by hand, through a link to it: the same project, keyed as git names it there.
    std::os::unix::fs::symlink(&repo, dir.join("link")).unwrap();
    std::fs::create_dir_all(dir.join("plain")).unwrap();
    cx.update_window(handle.into(), |_, window, cx| {
        workspace.update(cx, |w, cx| {
            w.switch(&task, window, cx);
            assert_eq!(w.active.as_deref(), Some(task.as_path()));
            w.check_remote_project(host.into(), dir.join("link").display().to_string(), None, window, cx);
            w.check_remote_project(host.into(), dir.join("plain").display().to_string(), None, window, cx);
        })
    })
    .unwrap();
    // Found there: its main thread comes into view.
    until(cx, "the link was found to be the project", &|cx| workspace.update(cx, |w, _| w.active.as_deref() == Some(main.as_path())));
    workspace.update(cx, |w, _| {
        assert_eq!(w.projects.len(), 1, "no second project for the link, none for a folder without git");
        assert_eq!(w.host_state(&main), Some((host.to_string(), super::HostState::Up)), "connected: nothing to say but its host");
    });
    // Its team's settings ([project] of .ideae.toml there) read again as soon as the file changes
    // there, as its main thread sees it: not at the next round, five minutes on.
    let main_view = workspace.update(cx, |w, _| w.entry_mut(&main).and_then(|e| e.live.view.clone())).expect("its main thread");
    until(cx, "its main thread saw its team's file", &|cx| main_view.read_with(cx, |t, _| t.team_file_seen()));
    let toml_path = dir.join("repo/.ideae.toml");
    let before = std::fs::read_to_string(&toml_path).unwrap();
    std::fs::write(&toml_path, format!("{before}\n[project]\nbase = \"develop\"\n")).unwrap();
    // Within seconds of the test's clock: its round for projects there is every five minutes.
    let read_again = |cx: &mut TestAppContext| workspace.update(cx, |w, _| w.projects.iter().find(|p| p.path == main).is_some_and(|p| p.values().base == "develop"));
    let mut soon = false;
    for _ in 0..200 {
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_millis(50));
        cx.run_until_parked();
        if read_again(cx) {
            soon = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(soon, "its team's layer read again as its file changed there");
    std::fs::write(&toml_path, before).unwrap();

    // The dialog to add another: its fields drawn, and Add with none of them filled says what is missing, in it.
    cx.update_window(handle.into(), |_, window, cx| {
        use gpui_kit::component::WindowExt as _;
        use gpui_kit::test::TestWindowExt as _;
        workspace.update(cx, |w, cx| w.add_remote_project_dialog(window, cx));
        window.render_frame(cx);
        window.click("add-remote-project", cx);
        window.render_frame(cx);
        assert!(window.try_find("add-remote-project").is_some(), "still open, saying what is missing");
        window.close_dialog(cx);
    })
    .unwrap();

    // Paused: its agent there ends.
    let pid = std::fs::read_to_string(format!("{}.pids", pwds.display())).unwrap().lines().nth(1).unwrap().trim().to_string();
    cx.update_window(handle.into(), |_, window, cx| workspace.update(cx, |w, cx| w.close_task(&task, window, cx))).unwrap();
    let gone = || !std::process::Command::new("kill").args(["-0", &pid]).status().unwrap().success();
    until(cx, "the paused task's agent ended", &|_| gone());

    // Archived: packed on its host with what is nowhere else (a commit there, a change not
    // committed), a stub here; its worktree goes there.
    std::fs::write(worktree.join("h.txt"), "kept\n").unwrap();
    cx.update_window(handle.into(), |_, window, cx| workspace.update(cx, |w, cx| w.archive_now(&task, None, window, cx))).unwrap();
    until(cx, "archived", &|cx| workspace.update(cx, |w, _| w.entry_mut(&task).is_none()));
    assert_eq!(std::fs::read_to_string(&torn).unwrap().trim(), worktree.display().to_string(), "torn down there, in it");
    assert!(!worktree.exists(), "its worktree is gone there");
    let root = workspace.update(cx, |w, _| w.archive_dir.clone());
    let listed = crate::archive::list(&root);
    let item = listed.iter().find(|a| a.meta.worktree == task).expect("listed here");
    assert!(crate::archive::is_stub(&item.file) && item.size > 0);
    assert_eq!(item.meta.uncommitted, ["h.txt"]);
    assert!(item.meta.unpushed.iter().any(|c| c.subject == "Saved there"));
    let kept = std::fs::read_dir(home.join(".local/share").join(crate::state::APP_ID).join("archive")).unwrap().flatten().flat_map(|d| std::fs::read_dir(d.path()).unwrap().flatten()).filter(|f| f.file_name().to_string_lossy().ends_with(".tar.gz")).count();
    assert_eq!(kept, 1, "the archive is there, not here");
    assert!(std::fs::read_dir(&root).unwrap().flatten().flat_map(|d| std::fs::read_dir(d.path()).unwrap().flatten()).all(|f| !f.file_name().to_string_lossy().ends_with(".tar.gz")));

    // Restored there, with its commit and its change.
    let plan = crate::archive::Plan { start: crate::archive::Start::Origin, branch: "fix-again".into(), commits: true, changes: true, profiles: Vec::new(), copy_env: false };
    let restored = crate::archive::restore(&main, &item.file, &item.meta, &plan).expect("restored there");
    let back = crate::hosts::there(&restored.path);
    assert!(crate::hostfs::stat(&chat).is_err(), "the archived task's conversation went with it");
    assert!(crate::hostfs::read_to_string(&crate::acp::journal_path(&restored.path)).is_ok_and(|j| j.contains("Looked.")), "and came back with its archive");
    assert_eq!((restored.commits.clone(), restored.changes.clone()), (crate::archive::Applied::Done, crate::archive::Applied::Done));
    assert_eq!(std::fs::read_to_string(back.join("h.txt")).unwrap(), "kept\n");
    let log = String::from_utf8(std::process::Command::new("git").args(["log", "-1", "--format=%s"]).current_dir(&back).output().unwrap().stdout).unwrap();
    assert_eq!(log.trim(), "Saved there");
    crate::archive::delete(&item.file).unwrap();
    assert!(!item.file.exists());

    // A start again: state.json here has no more of that machine's projects than the
    // window's own; their tasks come from its store once it is reached.
    desk_rename(&repo, "Main at the desk");
    workspace.update(cx, |w, cx| w.save(cx));
    cx.update_window(handle.into(), |_, window, _| window.remove_window()).unwrap();
    cx.run_until_parked();
    let (handle, workspace) = crate::testing::open_window(cx, |cx| {
        let bounds = gpui_kit::Bounds { origin: gpui_kit::Point::default(), size: gpui_kit::size(gpui_kit::px(1300.), gpui_kit::px(800.)) };
        let options = gpui_kit::WindowOptions { window_bounds: Some(gpui_kit::WindowBounds::Windowed(bounds)), ..Default::default() };
        let agent = agent.clone();
        gpui_kit::open_window(options, cx, move |window, cx| cx.new(|cx| Workspace::new(Vec::new(), Some(Some(agent)), None, window, cx)))
    });
    let _ = handle;
    until(cx, "the machine's own name of its main thread, after a start again", &|cx| workspace.update(cx, |w, _| w.entry_mut(&main).is_some_and(|t| t.title == "Main at the desk")));
    // Nothing started elsewhere than there: a window that lost its projects opens the folder it was started in.
    let canon_dir = dir.canonicalize().unwrap();
    assert!(lines().iter().all(|l| std::path::Path::new(l).starts_with(&canon_dir) || std::path::Path::new(l).starts_with(&dir)), "agents ran only there: {:?}", lines());

    drop(_end);
    let _ = std::fs::remove_file(&short_home);
    let _ = std::fs::remove_dir_all(&dir);
}
