//! Build folders of one checkout given to another copy-on-write, so a new
//! task's first build starts warm: a clone shares its blocks with the source
//! until either side writes. Where the volume cannot clone (ext4, NTFS,
//! another volume) nothing is copied and the caller is told why: a full copy
//! of gigabytes would cost more than the build it saves.
//!
//! macOS clones a whole tree in one `clonefile`; Linux (btrfs, XFS,
//! bcachefs) and Windows (ReFS, Dev Drive) clone file by file.

pub mod cargo;

use std::collections::HashMap;
use std::ffi::OsStr;
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Why nothing was cloned.
#[derive(Debug)]
pub enum NoClone {
    /// The source and the task are on different volumes.
    OtherVolume,
    /// The filesystem has no copy-on-write clone (ext4, NTFS, an old ZFS…).
    Filesystem(io::Error),
    /// No checkout of the project has a build to clone.
    NothingBuilt,
    /// The task has the folder already.
    Present,
    /// A build folder laid out as this version does not know: cloning it
    /// could reuse what must be built again.
    UnknownLayout(String),
    Failed(io::Error),
}

impl fmt::Display for NoClone {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NoClone::OtherVolume => f.write_str("the task's folder is on another volume than its project's builds"),
            NoClone::Filesystem(err) => write!(f, "this disk cannot clone files ({err})"),
            NoClone::NothingBuilt => f.write_str("no checkout of the project has been built yet"),
            NoClone::Present => f.write_str("the task has it already"),
            NoClone::UnknownLayout(what) => write!(f, "the build folder is not laid out as expected: {what}"),
            NoClone::Failed(err) => write!(f, "cloning failed: {err}"),
        }
    }
}

impl From<io::Error> for NoClone {
    fn from(err: io::Error) -> Self {
        NoClone::Failed(err)
    }
}

/// Whether a file of `from` can be cloned into `to` (both existing
/// folders): a small file is tried, and both copies removed.
pub fn probe(from: &Path, to: &Path) -> Result<(), NoClone> {
    // Variants clone at once: each probe its own file.
    static PROBES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = PROBES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let name = format!(".ideae-clone-probe-{}-{n}", std::process::id());
    let (source, dest) = (from.join(&name), to.join(&name));
    std::fs::write(&source, b"probe")?;
    let _ = std::fs::remove_file(&dest);
    let tried = reflink_copy::reflink(&source, &dest);
    let _ = std::fs::remove_file(&source);
    let _ = std::fs::remove_file(&dest);
    tried.map_err(why_not)
}

fn why_not(err: io::Error) -> NoClone {
    if err.kind() == io::ErrorKind::CrossesDevices {
        return NoClone::OtherVolume;
    }
    #[cfg(unix)]
    if err.raw_os_error() == Some(libc::EXDEV) {
        return NoClone::OtherVolume;
    }
    #[cfg(windows)]
    {
        // ERROR_NOT_SAME_DEVICE
        if err.raw_os_error() == Some(17) {
            return NoClone::OtherVolume;
        }
    }
    NoClone::Filesystem(err)
}

/// Clones the folder `from` as `to`, which must not exist, leaving out its
/// entries named in `except`: its files, folders and symbolic links (as
/// links), each file with its permissions and modification time. On an
/// error what was made is removed. Gives the number of files cloned (on
/// macOS, where a tree is one call, of entries).
pub fn clone_tree(from: &Path, to: &Path, except: &[&str]) -> io::Result<usize> {
    if std::fs::symlink_metadata(to).is_ok() {
        return Err(io::Error::new(io::ErrorKind::AlreadyExists, format!("{} exists", to.display())));
    }
    let done = clone_tree_inner(from, to, except);
    if done.is_err() {
        let _ = std::fs::remove_dir_all(to);
    }
    done
}

#[cfg(target_os = "macos")]
fn clone_tree_inner(from: &Path, to: &Path, except: &[&str]) -> io::Result<usize> {
    if except.is_empty() {
        reflink_copy::reflink(from, to)?;
        return Ok(1);
    }
    std::fs::create_dir(to)?;
    let mut entries = 0;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let name = entry.file_name();
        if except.iter().any(|e| name == OsStr::new(e)) {
            continue;
        }
        // clonefile follows a link it is given, though not those in a tree.
        if entry.file_type()?.is_symlink() {
            copy_link(&entry.path(), &to.join(&name))?;
        } else {
            reflink_copy::reflink(entry.path(), to.join(&name))?;
        }
        entries += 1;
    }
    Ok(entries)
}

#[cfg(not(target_os = "macos"))]
fn clone_tree_inner(from: &Path, to: &Path, except: &[&str]) -> io::Result<usize> {
    let mut files = 0;
    let mut stack = vec![(from.to_path_buf(), to.to_path_buf(), except)];
    std::fs::create_dir(to)?;
    while let Some((from, to, except)) = stack.pop() {
        for entry in std::fs::read_dir(&from)? {
            let entry = entry?;
            let name = entry.file_name();
            if except.iter().any(|e| name == OsStr::new(e)) {
                continue;
            }
            let kind = entry.file_type()?;
            let (source, dest) = (entry.path(), to.join(&name));
            if kind.is_dir() {
                std::fs::create_dir(&dest)?;
                stack.push((source, dest, &[]));
            } else if kind.is_symlink() {
                copy_link(&source, &dest)?;
            } else {
                reflink_copy::reflink(&source, &dest)?;
                set_mtime(&dest, entry.metadata()?.modified()?)?;
                files += 1;
            }
        }
    }
    Ok(files)
}

#[cfg(unix)]
fn copy_link(source: &Path, dest: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(std::fs::read_link(source)?, dest)
}

#[cfg(windows)]
fn copy_link(source: &Path, dest: &Path) -> io::Result<()> {
    let target = std::fs::read_link(source)?;
    if std::fs::metadata(source).is_ok_and(|m| m.is_dir()) {
        std::os::windows::fs::symlink_dir(target, dest)
    } else {
        std::os::windows::fs::symlink_file(target, dest)
    }
}

/// Sets a file's modification time, also of a file that is read-only.
pub(crate) fn set_mtime(path: &Path, time: SystemTime) -> io::Result<()> {
    #[cfg(windows)]
    let file = {
        use std::os::windows::fs::OpenOptionsExt as _;
        const FILE_WRITE_ATTRIBUTES: u32 = 0x100;
        std::fs::File::options().access_mode(FILE_WRITE_ATTRIBUTES).open(path)?
    };
    // The owner may set a file's times through a descriptor opened to read.
    #[cfg(not(windows))]
    let file = std::fs::File::open(path)?;
    file.set_modified(time)
}

/// Gives each tracked file of `dest` that git holds the same as `source`'s
/// (the same blob, unchanged in both checkouts) the modification time of
/// `source`'s. A new worktree's files are all as new as its checkout, so
/// tools that compare times with their outputs' (cargo, make) would build
/// them all again; with the source's times, what is the same stays fresh.
/// A file that differs keeps its time and is built again. Ends with the
/// index refreshed, as git would otherwise hash every file again at its next
/// status. Gives how many files were given a time.
pub fn match_mtimes(source: &Path, dest: &Path) -> io::Result<usize> {
    let theirs = index(source)?;
    let dirty: std::collections::HashSet<Vec<u8>> =
        changed(source)?.into_iter().chain(changed(dest)?).collect();
    let mut given = 0;
    for (path, blob) in index(dest)? {
        if dirty.contains(&path) || theirs.get(&path) != Some(&blob) {
            continue;
        }
        let Some(relative) = path_of(&path) else { continue };
        let Ok(meta) = std::fs::symlink_metadata(source.join(&relative)) else { continue };
        if !meta.is_file() {
            continue;
        }
        if set_mtime(&dest.join(&relative), meta.modified()?).is_ok() {
            given += 1;
        }
    }
    let _ = git(dest, &["update-index", "-q", "--refresh"]);
    Ok(given)
}

/// The regular files of a checkout's index, at stage 0: path → blob id.
fn index(root: &Path) -> io::Result<HashMap<Vec<u8>, Vec<u8>>> {
    let out = git(root, &["ls-files", "-s", "-z"])?;
    let mut files = HashMap::new();
    for record in out.split(|&b| b == 0).filter(|r| !r.is_empty()) {
        let Some(tab) = record.iter().position(|&b| b == b'\t') else { continue };
        let (head, path) = (&record[..tab], &record[tab + 1..]);
        let mut fields = head.split(|&b| b == b' ');
        let (Some(mode), Some(blob), Some(stage)) = (fields.next(), fields.next(), fields.next()) else { continue };
        if stage == b"0" && (mode == b"100644" || mode == b"100755") {
            files.insert(path.to_vec(), blob.to_vec());
        }
    }
    Ok(files)
}

/// Tracked files whose content may differ from the index (git's view by
/// their stat, which may also list files that are the same: those only lose
/// the fix-up).
fn changed(root: &Path) -> io::Result<Vec<Vec<u8>>> {
    let out = git(root, &["diff-files", "--name-only", "-z"])?;
    Ok(out.split(|&b| b == 0).filter(|p| !p.is_empty()).map(<[u8]>::to_vec).collect())
}

/// A path as git gives it (`-z`: as stored, in UTF-8 on Windows).
fn path_of(bytes: &[u8]) -> Option<PathBuf> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt as _;
        Some(PathBuf::from(OsStr::from_bytes(bytes)))
    }
    #[cfg(not(unix))]
    {
        std::str::from_utf8(bytes).ok().map(PathBuf::from)
    }
}

fn git(dir: &Path, args: &[&str]) -> io::Result<Vec<u8>> {
    let out = crate::procs::command("git")
        .args(args)
        .current_dir(dir)
        // Reads leave the other checkout's index as it is.
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdin(std::process::Stdio::null())
        .output()?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(io::Error::other(format!("git {}: {}", args.join(" "), err.trim())));
    }
    Ok(out.stdout)
}

/// A checkout of the project: its main one or a worktree.
#[derive(Clone, Debug, PartialEq)]
pub struct Checkout {
    pub path: PathBuf,
    /// Its HEAD's commit, empty when it has none.
    pub head: String,
    pub main: bool,
}

/// The checkouts of the repository `repo` is in.
pub fn checkouts(repo: &Path) -> io::Result<Vec<Checkout>> {
    let out = git(repo, &["worktree", "list", "--porcelain", "-z"])?;
    let mut list = Vec::new();
    let mut current: Option<Checkout> = None;
    // The first is the main one, or the bare repository that has none.
    let mut first = true;
    for field in out.split(|&b| b == 0) {
        if field.is_empty() {
            list.extend(current.take());
            continue;
        }
        if let Some(path) = field.strip_prefix(b"worktree ") {
            list.extend(current.take());
            let main = std::mem::replace(&mut first, false);
            let Some(path) = path_of(path) else { continue };
            current = Some(Checkout { path, head: String::new(), main });
        } else if let (Some(head), Some(checkout)) = (field.strip_prefix(b"HEAD "), current.as_mut()) {
            checkout.head = String::from_utf8_lossy(head).into_owned();
        } else if field == b"bare" {
            current = None;
        }
    }
    list.extend(current);
    Ok(list)
}

/// The checkout to clone builds from for a task at commit `base`: of those
/// at `base`, the one built last; else the main checkout, if built at all.
/// `built` tells when a checkout was last built, `None` for never;
/// `except` is the task's own.
pub fn choose_source<'a>(
    checkouts: &'a [Checkout],
    base: &str,
    except: &Path,
    built: impl Fn(&Path) -> Option<SystemTime>,
) -> Option<&'a Checkout> {
    let candidates: Vec<(&Checkout, SystemTime)> = checkouts
        .iter()
        .filter(|c| c.path != except)
        .filter_map(|c| built(&c.path).map(|at| (c, at)))
        .collect();
    candidates
        .iter()
        .filter(|(c, _)| !base.is_empty() && c.head == base)
        .max_by_key(|(_, at)| *at)
        .or_else(|| candidates.iter().find(|(c, _)| c.main))
        .map(|(c, _)| *c)
}

/// When `dir` was last written into: the newest of it and its entries (a
/// build relinks its programs at the top of its profile folder).
pub fn last_written(dir: &Path) -> Option<SystemTime> {
    let own = std::fs::metadata(dir).ok().filter(|m| m.is_dir())?.modified().ok()?;
    let entries = std::fs::read_dir(dir).ok()?;
    Some(
        entries
            .flatten()
            .filter_map(|e| e.metadata().ok()?.modified().ok())
            .fold(own, SystemTime::max),
    )
}

#[cfg(test)]
mod tests;
