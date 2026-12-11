use super::*;
use std::io::Read as _;

#[test]
fn the_machine_is_kept_up_while_an_agent_works() {
    let now = Some(Duration::from_secs(3));
    assert!(at_work_of(&[("/w/a", true)], &[("/w/a#agent", false, None)]), "a terminal agent's turn under way");
    assert!(!at_work_of(&[("/w/a", false)], &[("/w/a#agent", false, now)]), "its turn over, its terminal printing");
    assert!(!at_work_of(&[("/w/a", true)], &[("/w/b#agent", false, None)]), "a report of a task with no session left");
    assert!(at_work_of(&[], &[("/w/a#acp", true, now)]), "a chat agent's host writing");
    assert!(!at_work_of(&[], &[("/w/a#acp", true, Some(AT_WORK_FOR))]), "one quiet a while");
    assert!(!at_work_of(&[], &[("/w/a#shell", false, now)]), "a dev server's log is no agent");
}

#[test]
fn a_window_at_work_is_one_heard() {
    assert!(!at_work(false, false, Duration::ZERO), "only said hello: a build asking what this is");
    assert!(at_work(true, false, Duration::from_secs(3600)), "one here, on its socket, that does not ping");
    assert!(at_work(true, true, Duration::from_secs(6)));
    assert!(!at_work(true, true, QUIET), "its pings stopped: a link gone sshd has not noticed");
}

#[test]
fn a_report_without_words_keeps_those_that_still_hold() {
    let hook = |event: &str, kind: Option<&str>, message: Option<&str>| Hook {
        task: "/w/t".into(),
        sub: Default::default(),
        event: event.into(),
        message: message.map(Into::into),
        kind: kind.map(Into::into),
        file: None,
        session: None,
        worktree: None,
        said: Some("x".into()),
        agent: None,
        call: None,
        plan: None,
        at: 0,
    };
    let (stop, tool) = (hook("Stop", None, None), hook("PreToolUse", None, Some("Running ls")));
    // A question's agent is kept apart from the task's own.
    let asked = Hook { agent: Some("q-2".into()), ..stop.clone() };
    assert_eq!((stop.key().as_str(), asked.key().as_str()), ("/w/t", "/w/t#q-2"));
    let idle = hook("Notification", Some("idle_prompt"), Some("Claude is waiting for your input"));
    let asks = hook("Notification", Some("permission_prompt"), Some("Claude needs your permission to use Bash"));
    assert!(carries(&stop, &idle), "the reminder after a turn");
    assert!(carries(&tool, &asks), "the question about a tool call");
    assert!(!carries(&tool, &idle), "a turn cut short said nothing to keep");
    assert!(!carries(&stop, &asks), "a turn's words are no question");
    assert!(!carries(&stop, &hook("UserPromptSubmit", None, None)));
}

/// Two windows at work on one daemon (two laptops on a server): the
/// one that quits (Exit) or prunes ends only what it alone shows; the
/// other's sessions, and the daemon, go on.
#[test]
#[ignore]
fn a_window_that_quits_leaves_another_s_sessions() {
    let _one = crate::tests::ONE.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("ideae-daemon-two-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // SAFETY: set before anything of this daemon reads it, under the lock the tests that set it share.
    unsafe { std::env::set_var("IDEAE_STATE", dir.join("state.json")) };
    let path = proto::socket_path();
    // The next test's state is its own, not this one's folder, gone.
    struct Unset;
    impl Drop for Unset {
        fn drop(&mut self) {
            // SAFETY: under the lock the tests that set it share.
            unsafe { std::env::remove_var("IDEAE_STATE") };
        }
    }
    let _unset = Unset;
    std::thread::spawn(|| run(false));
    let window = |opens: &[&str]| {
        let mut stream = (0..200)
            .find_map(|_| {
                std::thread::sleep(Duration::from_millis(20));
                UnixStream::connect(&path).ok()
            })
            .expect("the daemon listens");
        proto::write_msg(&mut stream, &Msg::Hello { protocol: proto::PROTOCOL, version: crate::build::id() }).unwrap();
        let Ok(Frame::Msg(Msg::Welcome { mut sessions, .. })) = proto::read_frame(&mut stream) else { panic!("no welcome") };
        sessions.sort();
        for id in opens {
            let spec = Spec { cwd: dir.clone(), env: Vec::new(), input: None, program: vec!["sleep".into(), "60".into()] };
            proto::write_msg(&mut stream, &Msg::Open { id: id.to_string(), spec, size: Size { cols: 80, rows: 24, cell_w: 8, cell_h: 16 } }).unwrap();
        }
        stream.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        (stream, sessions)
    };
    // Until a frame `want` takes comes, what else comes passed by.
    let until = |stream: &mut UnixStream, want: &dyn Fn(&Msg) -> bool| loop {
        match proto::read_frame(stream) {
            Ok(Frame::Msg(msg)) if want(&msg) => return msg,
            Ok(_) => {}
            Err(e) => panic!("{e}"),
        }
    };
    let running = || window(&[]).1;
    let (mut laptop, _) = window(&["mine", "both"]);
    until(&mut laptop, &|m| matches!(m, Msg::Opened { id } if id == "both"));
    let (mut other, _) = window(&["theirs", "both"]);
    until(&mut other, &|m| matches!(m, Msg::Opened { id } if id == "both"));

    // A window back after its tasks closed prunes: not what the other shows.
    proto::write_msg(&mut laptop, &Msg::Prune { keep: vec!["both".into()] }).unwrap();
    proto::write_msg(&mut laptop, &Msg::Ping).unwrap();
    until(&mut laptop, &|m| matches!(m, Msg::Pong));
    assert_eq!(running(), ["both", "theirs"].map(String::from), "pruned only its own");

    proto::write_msg(&mut laptop, &Msg::Open { id: "mine".into(), spec: Spec { cwd: dir.clone(), env: Vec::new(), input: None, program: vec!["sleep".into(), "60".into()] }, size: Size { cols: 80, rows: 24, cell_w: 8, cell_h: 16 } }).unwrap();
    until(&mut laptop, &|m| matches!(m, Msg::Opened { id } if id == "mine"));
    // Exit: the daemon stays for the other window, which sees its sessions go on.
    proto::write_msg(&mut laptop, &Msg::Shutdown).unwrap();
    until(&mut laptop, &|m| matches!(m, Msg::Stays));
    assert_eq!(running(), ["both", "theirs"].map(String::from), "ended only what it alone showed");
    proto::write_msg(&mut other, &Msg::Ping).unwrap();
    until(&mut other, &|m| matches!(m, Msg::Pong));

    // A window of another machine (it pings) opens a session and its link drops: the
    // desk's prune leaves it (its owner is another window), and that window's Exit
    // when it is back ends it and not the daemon (the desk's agents may be here).
    let far = |owner: &str| {
        let (mut w, _) = window(&[]);
        proto::write_msg(&mut w, &Msg::Owner { owner: owner.into() }).unwrap();
        proto::write_msg(&mut w, &Msg::Ping).unwrap();
        until(&mut w, &|m| matches!(m, Msg::Pong));
        w
    };
    let mut laptop = far("laptop");
    proto::write_msg(&mut laptop, &Msg::Open { id: "far".into(), spec: Spec { cwd: dir.clone(), env: Vec::new(), input: None, program: vec!["sleep".into(), "60".into()] }, size: Size { cols: 80, rows: 24, cell_w: 8, cell_h: 16 } }).unwrap();
    until(&mut laptop, &|m| matches!(m, Msg::Opened { id } if id == "far"));
    drop(laptop);
    let (mut desk, _) = window(&[]);
    proto::write_msg(&mut desk, &Msg::Owner { owner: "desk".into() }).unwrap();
    proto::write_msg(&mut desk, &Msg::Prune { keep: vec!["both".into(), "theirs".into()] }).unwrap();
    proto::write_msg(&mut desk, &Msg::Ping).unwrap();
    until(&mut desk, &|m| matches!(m, Msg::Pong));
    assert!(running().contains(&"far".to_string()), "another window's, left by the desk's prune");
    drop(desk);
    drop(other);
    let mut laptop = far("laptop");
    proto::write_msg(&mut laptop, &Msg::Shutdown).unwrap();
    until(&mut laptop, &|m| matches!(m, Msg::Stays));
    assert!(!running().contains(&"far".to_string()), "its own, ended by its Exit");
    assert!(running().contains(&"both".to_string()), "the daemon and the rest go on");

    // A build only asking what this daemon is counts for nothing: the last window at work ends it all.
    // (Not done here: the daemon of this test runs in the test's process.)
    let (mut end, _) = window(&[]);
    for id in ["both", "theirs"] {
        proto::write_msg(&mut end, &Msg::Kill { id: id.into() }).unwrap();
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Two windows on one daemon share its store: what one changes the
/// other is told of and fetches; one's change from an old base does not
/// take back the other's.
#[test]
#[ignore]
fn two_windows_share_the_store() {
    use crate::store::Machine;
    let _one = crate::tests::ONE.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("ideae-daemon-store-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // SAFETY: set before anything of this daemon reads it, under the lock the tests that set it share.
    unsafe { std::env::set_var("IDEAE_STATE", dir.join("state.json")) };
    struct Unset;
    impl Drop for Unset {
        fn drop(&mut self) {
            // SAFETY: as above.
            unsafe { std::env::remove_var("IDEAE_STATE") };
        }
    }
    let _unset = Unset;
    let path = proto::socket_path();
    std::thread::spawn(|| run(false));
    let window = || {
        let mut stream = (0..200)
            .find_map(|_| {
                std::thread::sleep(Duration::from_millis(20));
                UnixStream::connect(&path).ok()
            })
            .expect("the daemon listens");
        proto::write_msg(&mut stream, &Msg::Hello { protocol: proto::PROTOCOL, version: crate::build::id() }).unwrap();
        assert!(matches!(proto::read_frame(&mut stream), Ok(Frame::Msg(Msg::Welcome { .. }))));
        stream.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        stream
    };
    // A call, its answer's body; what else comes meanwhile kept for a look.
    let call = |stream: &mut UnixStream, call: proto::Call, body: &[u8], heard: &mut Vec<Msg>| -> Vec<u8> {
        proto::write_bytes(stream, proto::KIND_CALL, "c", &proto::pack(&call, body)).unwrap();
        loop {
            match proto::read_frame(stream).unwrap() {
                Frame::Bytes { kind: proto::KIND_REPLY, bytes, .. } => {
                    let (reply, body) = proto::unpack::<proto::Reply>(&bytes).unwrap();
                    assert_eq!(reply.error, None);
                    return body.to_vec();
                }
                Frame::Msg(msg) => heard.push(msg),
                _ => {}
            }
        }
    };
    let state = serde_json::json!({ "projects": [{ "path": "/p", "tasks": [
        { "path": "/p", "branch": "main", "main": true },
        { "path": "/w/a", "branch": "a", "title": "A", "port_slot": 1 },
        { "path": "/w/b", "branch": "b", "title": "B", "port_slot": 2 }
    ] }] });
    let open = proto::Call::StoreOpen { dir: dir.clone(), state_file: dir.join("state.json"), machine_rev: 0 };
    let opened = |body: Vec<u8>| -> Machine { serde_json::from_value(serde_json::from_slice::<serde_json::Value>(&body).unwrap()["machine"].clone()).unwrap() };
    // That machine's state.json, as its own ideae keeps it.
    std::fs::write(dir.join("state.json"), serde_json::to_vec(&state).unwrap()).unwrap();
    let (mut one, mut two, mut heard_one, mut heard_two) = (window(), window(), Vec::new(), Vec::new());
    // One from another machine (over ssh) brings no state: the machine's own is its store.
    let seen_one = opened(call(&mut one, proto::Call::StoreOpenHere, b"", &mut heard_one));
    assert_eq!(seen_one.projects[0].tasks.len(), 3, "made of the machine's state.json");
    // Its desktop's window, with that state.json: the same store.
    let seen_two = opened(call(&mut two, open.clone(), &serde_json::to_vec(&state).unwrap(), &mut heard_two));
    assert_eq!(seen_one, seen_two, "the second window gets the store the first made");
    assert!(dir.join("machine.json").exists());
    let edit = |base: &Machine, path: &str, set: &dyn Fn(&mut crate::store::Task)| {
        let mut m = base.clone();
        set(m.projects[0].tasks.iter_mut().find(|t| t.path == std::path::Path::new(path)).unwrap());
        m
    };
    let sync = |base: &Machine, wanted: &Machine| serde_json::to_vec(&serde_json::json!({ "base": base, "wanted": wanted, "mirrors": true })).unwrap();
    // One renames a; two, from the same base, stars b.
    let renamed = edit(&seen_one, "/w/a", &|t| t.title = "A by one".into());
    call(&mut one, proto::Call::StoreSync, &sync(&seen_one, &renamed), &mut heard_one);
    let starred = edit(&seen_two, "/w/b", &|t| t.starred = true);
    call(&mut two, proto::Call::StoreSync, &sync(&seen_two, &starred), &mut heard_two);
    assert!(heard_two.iter().any(|m| matches!(m, Msg::StoreChanged { .. })), "two was told of one's change: {heard_two:?}");
    assert!(!heard_one.iter().any(|m| matches!(m, Msg::StoreChanged { .. })), "not yet: one is told of two's on its next frame");
    let now: Machine = serde_json::from_slice(&call(&mut one, proto::Call::StoreGet, b"", &mut heard_one)).unwrap();
    assert!(heard_one.iter().any(|m| matches!(m, Msg::StoreChanged { .. })), "one was told of two's change");
    let task = |m: &Machine, path: &str| m.projects[0].tasks.iter().find(|t| t.path == std::path::Path::new(path)).cloned().unwrap();
    assert_eq!(task(&now, "/w/a").title, "A by one", "two's sync from the old base did not take one's rename back");
    assert!(task(&now, "/w/b").starred);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A program that prints without end, into a window that reads nothing:
/// what waits for the window stays a few megabytes, the program held
/// back through its pty.
#[test]
#[ignore]
fn a_window_that_does_not_read_holds_the_program_back() {
    let _one = crate::tests::ONE.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("ideae-daemon-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // SAFETY: set before anything of the daemon reads it.
    unsafe { std::env::set_var("IDEAE_STATE", dir.join("state.json")) };
    std::thread::spawn(|| run(false));
    let path = proto::socket_path();
    let mut stream = (0..200)
        .find_map(|_| {
            std::thread::sleep(Duration::from_millis(20));
            UnixStream::connect(&path).ok()
        })
        .expect("the daemon listens");
    proto::write_msg(&mut stream, &Msg::Hello { protocol: proto::PROTOCOL, version: crate::build::id() }).unwrap();
    assert!(matches!(proto::read_frame(&mut stream), Ok(Frame::Msg(Msg::Welcome { .. }))));
    let spec = Spec { cwd: dir.clone(), env: Vec::new(), input: Some("yes 0123456789012345678901234567890123456789\n".into()), program: Vec::new() };
    let size = Size { cols: 80, rows: 24, cell_w: 8, cell_h: 16 };
    proto::write_msg(&mut stream, &Msg::Open { id: "flood".into(), spec, size }).unwrap();

    stream.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    // A second of `yes` is hundreds of megabytes when nothing holds it back.
    std::thread::sleep(Duration::from_secs(1));
    // And a window that goes on taking nothing is let go of.
    std::thread::sleep(CLIENT_STALL + Duration::from_secs(2));
    let (mut waited, mut chunk, mut closed) = (0usize, vec![0u8; 1 << 16], false);
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => {
                closed = true;
                break;
            }
            // Without end when nothing holds the program back: fail, not hang.
            Ok(n) if waited > 16 * CLIENT_QUEUE_BYTES => panic!("{} bytes and more to come", waited + n),
            Ok(n) => waited += n,
            Err(_) => break,
        }
    }
    let most = MOST_QUEUED.load(std::sync::atomic::Ordering::Relaxed);
    assert!(most > 100_000 && most < 3 * CLIENT_QUEUE_BYTES, "{most} bytes waited for a window that read none");
    let _ = waited;
    assert!(closed, "the daemon closed the connection of a window that took nothing");

    // The program ran on; the window, back, finds it and what it printed last.
    let mut stream = UnixStream::connect(&path).unwrap();
    proto::write_msg(&mut stream, &Msg::Hello { protocol: proto::PROTOCOL, version: crate::build::id() }).unwrap();
    let Ok(Frame::Msg(Msg::Welcome { sessions, .. })) = proto::read_frame(&mut stream) else { panic!("no welcome") };
    assert_eq!(sessions, ["flood".to_string()]);
    let spec = Spec { cwd: dir.clone(), env: Vec::new(), input: None, program: Vec::new() };
    proto::write_msg(&mut stream, &Msg::Open { id: "flood".into(), spec, size }).unwrap();
    let replay = (0..50).find_map(|_| match proto::read_frame(&mut stream) {
        Ok(Frame::Bytes { kind: KIND_REPLAY, bytes, .. }) => Some(bytes),
        _ => None,
    });
    assert!(replay.is_some_and(|bytes| bytes.windows(10).any(|w| w == b"0123456789")), "the replay has what it printed");
    proto::write_msg(&mut stream, &Msg::Kill { id: "flood".into() }).unwrap();

    // The same for a program on pipes (an agent's host): held back
    // through its pipe, its window let go of, the program kept.
    MOST_QUEUED.store(0, std::sync::atomic::Ordering::Relaxed);
    let mut flooded = UnixStream::connect(&path).unwrap();
    proto::write_msg(&mut flooded, &Msg::Hello { protocol: proto::PROTOCOL, version: crate::build::id() }).unwrap();
    assert!(matches!(proto::read_frame(&mut flooded), Ok(Frame::Msg(Msg::Welcome { .. }))));
    let spec = Spec { cwd: dir.clone(), env: Vec::new(), input: None, program: vec!["yes".into(), "0123456789012345678901234567890123456789".into()] };
    proto::write_msg(&mut flooded, &Msg::Open { id: "pipe-flood".into(), spec, size }).unwrap();
    // Set while the daemon still holds the other end: macOS refuses it (EINVAL) on a socket that end has let go of, which is what is waited for here.
    flooded.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    std::thread::sleep(Duration::from_secs(1) + CLIENT_STALL + Duration::from_secs(2));
    let (mut waited, mut closed) = (0usize, false);
    loop {
        match flooded.read(&mut chunk) {
            Ok(0) => {
                closed = true;
                break;
            }
            Ok(n) if waited > 16 * CLIENT_QUEUE_BYTES => panic!("{} bytes and more to come from the pipe", waited + n),
            Ok(n) => waited += n,
            Err(_) => break,
        }
    }
    let most = MOST_QUEUED.load(std::sync::atomic::Ordering::Relaxed);
    assert!(most > 100_000 && most < 3 * CLIENT_QUEUE_BYTES, "{most} bytes of a pipe waited for a window that read none");
    assert!(closed, "the window that took nothing from a pipe was let go of");
    let mut stream = UnixStream::connect(&path).unwrap();
    proto::write_msg(&mut stream, &Msg::Hello { protocol: proto::PROTOCOL, version: crate::build::id() }).unwrap();
    let Ok(Frame::Msg(Msg::Welcome { sessions, .. })) = proto::read_frame(&mut stream) else { panic!("no welcome") };
    assert!(sessions.contains(&"pipe-flood".to_string()), "the program on pipes ran on: {sessions:?}");
    proto::write_msg(&mut stream, &Msg::Kill { id: "pipe-flood".into() }).unwrap();

    // Attached again at the size it has, a program is not told of one;
    // at another, it is told that one. Waited for by what it writes and
    // what the daemon answers, not by time: a loaded machine is slow.
    let sizes = dir.join("sizes");
    let lines = || std::fs::read_to_string(&sizes).unwrap_or_default().lines().map(str::to_string).collect::<Vec<_>>();
    let until = |done: &dyn Fn(&[String]) -> bool| {
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        while !done(&lines()) && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        lines()
    };
    // Not the interactive shell: with job control the signal goes to the foreground job alone.
    let input = format!("exec bash --norc -c \"trap 'stty size >> {0}' WINCH; echo ready > {0}; while :; do sleep 0.05; done\"\n", sizes.display());
    let spec = Spec { cwd: dir.clone(), env: Vec::new(), input: Some(input), program: Vec::new() };
    proto::write_msg(&mut stream, &Msg::Open { id: "sizes".into(), spec: spec.clone(), size }).unwrap();
    assert_eq!(until(&|l| !l.is_empty()), ["ready"], "the program set its trap");
    // Attached once the daemon has sent the replay: the open is done.
    let attach = |size: Size| {
        let mut again = UnixStream::connect(&path).unwrap();
        proto::write_msg(&mut again, &Msg::Hello { protocol: proto::PROTOCOL, version: crate::build::id() }).unwrap();
        proto::write_msg(&mut again, &Msg::Open { id: "sizes".into(), spec: spec.clone(), size }).unwrap();
        again.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        let replayed = (0..50).any(|_| matches!(proto::read_frame(&mut again), Ok(Frame::Bytes { kind: KIND_REPLAY, .. })));
        assert!(replayed, "attached");
        again
    };
    drop(attach(size));
    let mut again = attach(Size { cols: 120, rows: 40, ..size });
    assert_eq!(until(&|l| l.len() > 1), ["ready", "40 120"], "told the new size alone");
    proto::write_msg(&mut again, &Msg::Kill { id: "sizes".into() }).unwrap();
    std::thread::sleep(Duration::from_millis(200));
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_dir_all(&dir);
}
