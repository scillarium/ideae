//! Files written whole: into a part beside them, renamed into place, so a
//! reader never sees half of one and a crash leaves the one before.

use std::io::Write as _;
use std::path::{Path, PathBuf};

/// Whom a file written is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// As a new file is made here (the umask's).
    Default,
    /// Its owner alone (0600), from the first byte: a key or a password.
    Private,
    /// A script to run (0755).
    Exec,
    /// The mode of the file it replaces, if there is one.
    Like,
}

/// A part beside `path`, its own for each write: two processes, or two
/// threads, writing one file at once never rename each other's half.
pub fn part_beside(path: &Path) -> PathBuf {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    path.with_file_name(format!(".{name}.{}-{n}.part", std::process::id()))
}

/// `bytes` into `path` whole, its folder made if missing.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    write_atomic_as(path, bytes, Mode::Default)
}

/// [`write_atomic`] for whom `mode` says.
pub fn write_atomic_as(path: &Path, bytes: &[u8], mode: Mode) -> std::io::Result<()> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    let part = part_beside(path);
    let written = write_part(&part, path, bytes, mode).and_then(|()| std::fs::rename(&part, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    written
}

fn write_part(part: &Path, path: &Path, bytes: &[u8], mode: Mode) -> std::io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        match mode {
            Mode::Private => {
                options.mode(0o600);
            }
            Mode::Exec => {
                options.mode(0o755);
            }
            Mode::Default | Mode::Like => {}
        }
    }
    options.open(part)?.write_all(bytes)?;
    #[cfg(unix)]
    if mode == Mode::Exec {
        // The umask may have taken bits off.
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(part, std::fs::Permissions::from_mode(0o755))?;
    }
    if mode == Mode::Like {
        if let Ok(meta) = std::fs::metadata(path) {
            let _ = std::fs::set_permissions(part, meta.permissions());
        }
    }
    Ok(())
}

/// A file that could not be read, moved aside for a look (`state.json.bad`)
/// rather than written over by the next save.
pub fn set_aside(path: &Path, what: &str) {
    let mut aside = path.as_os_str().to_owned();
    aside.push(".");
    aside.push(what);
    let _ = std::fs::rename(path, PathBuf::from(aside));
}

#[cfg(test)]
mod tests {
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
}
