use super::*;

/// A server is ended with what it started.
#[test]
fn what_a_server_started_ends_with_it() {
    let dir = std::env::temp_dir().join(format!("ideae-lsp-group-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (script, pid_file) = (dir.join("server.sh"), dir.join("child.pid"));
    std::fs::write(&script, format!("sleep 300 &\necho $! > '{}'\ncat >/dev/null\n", pid_file.display())).unwrap();
    // Read by sh, not run itself: a file just written, run while another
    // test's fork still holds it open, fails with "Text file busy".
    let script_arg = script.to_string_lossy().into_owned();
    let client = LspClient::spawn("test-server", std::path::Path::new("/bin/sh"), &[script_arg.as_str()], &dir, Value::Null).unwrap();
    let started = std::time::Instant::now();
    let child = loop {
        match std::fs::read_to_string(&pid_file).ok().and_then(|pid| pid.trim().parse::<u32>().ok()) {
            Some(pid) => break pid,
            None if started.elapsed() > Duration::from_secs(10) => panic!("the server did not start"),
            None => thread::sleep(Duration::from_millis(20)),
        }
    };
    assert!(crate::procs::alive(child));
    client.shut_down();
    let ended = std::time::Instant::now();
    while crate::procs::alive(child) && ended.elapsed() < Duration::from_secs(5) {
        thread::sleep(Duration::from_millis(20));
    }
    assert!(!crate::procs::alive(child), "what the server started is left running");
    let _ = std::fs::remove_dir_all(&dir);
}

/// What the server is sent, read back from a `cat` in its place.
#[test]
fn the_server_is_written_to_in_order_and_only_the_newest_text() {
    let mut child = std::process::Command::new("cat").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let (out, outbox) = mpsc::channel();
    let named = |name: &str| json!({ "method": name });
    let change = |text: &str| Out::Change { uri: "file:///a".into(), message: json!({ "method": "change", "text": text }) };
    // All of it asked before a byte is written, the handshake in the middle.
    for message in [
        Out::Later(named("open")),
        change("one"),
        Out::Now(named("initialize")),
        change("two"),
        Out::Change { uri: "file:///b".into(), message: named("other") },
        Out::Ready,
        Out::Later(named("hover")),
        change("three"),
    ] {
        out.send(message).unwrap();
    }
    drop(out);
    write_loop(child.stdin.take().unwrap(), outbox);
    let mut written = String::new();
    child.stdout.take().unwrap().read_to_string(&mut written).unwrap();
    let _ = child.wait();
    let sent: Vec<String> = written
        .split("Content-Length: ")
        .filter_map(|part| part.split_once("\r\n\r\n"))
        .map(|(_, body)| {
            let message: Value = serde_json::from_str(body).unwrap();
            message["text"].as_str().or(message["method"].as_str()).unwrap().to_string()
        })
        .collect();
    // The handshake at once; then what waited, in the order asked. Of a
    // file's texts with nothing asked between them the newest; what is
    // asked comes after the text it was asked of.
    assert_eq!(sent, ["initialize", "open", "two", "other", "hover", "three"]);
}
