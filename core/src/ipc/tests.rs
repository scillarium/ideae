use super::*;
use std::io::BufRead as _;

#[test]
fn a_line_comes_through_and_a_stranger_is_not_heard() {
    let socket = std::env::temp_dir().join(format!("ideae-ipc-{}.sock", std::process::id()));
    let (address, incoming) = listen(&socket, Some("0123456789abcdef".into())).unwrap();
    let heard = std::thread::spawn(move || {
        let mut lines = Vec::new();
        for stream in incoming.take(1) {
            lines.extend(std::io::BufReader::new(stream).lines().map_while(Result::ok));
        }
        lines
    });
    if cfg!(windows) {
        // Without the token: dropped, and the next one is heard.
        let plain = address.split_once('/').map(|(at, _)| at.to_string()).unwrap();
        assert!(send_line(&plain, "not heard"));
    }
    assert!(send_line(&address, "hello"));
    assert_eq!(heard.join().unwrap(), vec!["hello".to_string()]);
    let _ = std::fs::remove_file(&socket);
}
