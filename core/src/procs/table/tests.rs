use super::*;

#[test]
fn a_stat_line_is_read_past_a_name_with_parentheses() {
    let line = "4242 (my (odd) prog) S 17 4242 4242 34816 4242 4194304 1 0 0 0 7 3 0 0 20 0 1 0 98765 1000 250 18446744073709551615";
    let stat = parse_stat(line).unwrap();
    assert_eq!(stat.name, "my (odd) prog");
    assert_eq!((stat.state, stat.ppid, stat.pgrp, stat.session), ('S', 17, 4242, 4242));
    assert_eq!((stat.ticks, stat.start, stat.rss_pages), (10, 98765, 250));
    assert!(!stat.zombie());
    assert!(parse_stat("4242 (x) Z 1 1 1").unwrap().zombie());
    assert_eq!(parse_stat("nothing"), None);
}

#[test]
fn the_tcp_table_is_read_by_its_columns() {
    let text = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n   \
                0: 0100007F:1F90 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 31337 1 0 100 0 0 10 0\n   \
                1: 0100007F:C350 0100007F:1F90 01 00000000:00000000 00:00000000 00000000  1000        0 31338 1 0 100 0 0 10 0\n";
    let sockets = parse_sockets(text);
    assert_eq!(sockets.len(), 2);
    assert!(sockets[0].listens() && sockets[0].port() == Some(8080) && sockets[0].inode == "31337" && sockets[0].uid == "1000");
    assert!(!sockets[1].listens());
    assert_eq!(sockets[1].remote, "0100007F:1F90");
}

#[cfg(unix)]
#[test]
fn a_tree_is_ended_to_its_last_process() {
    use std::io::BufRead as _;
    // A shell that starts a sleep in the background and tells its pid: the grandchild a plain kill leaves.
    let mut child = std::process::Command::new("/bin/sh")
        .args(["-c", "sleep 300 & echo $!; wait"])
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    std::io::BufReader::new(child.stdout.take().unwrap()).read_line(&mut line).unwrap();
    let grandchild: i32 = line.trim().parse().unwrap();
    assert!(running(grandchild));
    assert!(descendants(child.id() as i32).contains(&grandchild));
    end_tree(child.id());
    let _ = child.wait();
    let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while running(grandchild) && std::time::Instant::now() < until {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(!running(grandchild), "the background sleep ended with its shell");
}
