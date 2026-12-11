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
mod tests;
