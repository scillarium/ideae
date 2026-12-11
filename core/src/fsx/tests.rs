use super::*;

fn dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ideae-fsx-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

#[test]
fn a_file_is_written_whole_and_its_folder_made() {
    let dir = dir("whole");
    let file = dir.join("a/b.json");
    write_atomic(&file, b"one").unwrap();
    write_atomic(&file, b"two").unwrap();
    assert_eq!(std::fs::read(&file).unwrap(), b"two");
    let left: Vec<_> = std::fs::read_dir(dir.join("a")).unwrap().flatten().map(|e| e.file_name()).collect();
    assert_eq!(left, vec![std::ffi::OsString::from("b.json")], "no part is left beside it");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn writes_at_once_never_share_a_part() {
    let dir = dir("many");
    let file = dir.join("one.json");
    let threads: Vec<_> = (0..8)
        .map(|n| {
            let file = file.clone();
            std::thread::spawn(move || {
                for _ in 0..50 {
                    write_atomic(&file, format!("writer {n}").repeat(200).as_bytes()).unwrap();
                }
            })
        })
        .collect();
    for t in threads {
        t.join().unwrap();
    }
    let text = std::fs::read_to_string(&file).unwrap();
    let n: String = text.chars().take(8).collect();
    assert_eq!(text, n.repeat(200), "one writer's whole text");
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn a_private_file_is_its_owner_s_and_a_script_runs() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = dir("mode");
    let key = dir.join("key");
    write_atomic_as(&key, b"k", Mode::Private).unwrap();
    assert_eq!(std::fs::metadata(&key).unwrap().permissions().mode() & 0o777, 0o600);
    let script = dir.join("run.sh");
    write_atomic_as(&script, b"#!/bin/sh\n", Mode::Exec).unwrap();
    assert_eq!(std::fs::metadata(&script).unwrap().permissions().mode() & 0o777, 0o755);
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700)).unwrap();
    write_atomic_as(&script, b"#!/bin/sh\ntrue\n", Mode::Like).unwrap();
    assert_eq!(std::fs::metadata(&script).unwrap().permissions().mode() & 0o777, 0o700);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_unreadable_file_is_set_aside() {
    let dir = dir("aside");
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("state.json");
    std::fs::write(&file, "{").unwrap();
    set_aside(&file, "bad");
    assert!(!file.exists());
    assert_eq!(std::fs::read_to_string(dir.join("state.json.bad")).unwrap(), "{");
    let _ = std::fs::remove_dir_all(&dir);
}
