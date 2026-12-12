//! Cargo's `target/` cloned for a new worktree. Cargo keys its units by
//! paths relative to the workspace, so a clone at another path is fresh,
//! once two things are set right: the sources' modification times (see
//! [`super::match_mtimes`]), and build scripts that watch an absolute path of
//! the source checkout (a `rerun-if-changed` of its `.git/HEAD`), which would
//! go on watching the source's and keep what they wrote for it.
//!
//! Which units those are is read from cargo's fingerprints, whose layout is
//! cargo's own and changes: `build/<package>/<hash>/fingerprint/` since
//! 1.9x, `.fingerprint/<package>-<hash>/` before. A layout seen as neither
//! keeps nothing cloned.

use std::path::{Path, PathBuf};

use super::NoClone;

/// What was cloned.
#[derive(Debug, Default)]
pub struct Cloned {
    pub profiles: Vec<String>,
    /// Files cloned, where they are cloned one by one.
    pub files: usize,
    /// Sources given the source's modification time.
    pub times: usize,
    /// Build scripts that will run again.
    pub scripts: usize,
}

/// The profiles cloned: the dev profile's folder. Release and other
/// targets' builds are rarer and large.
pub const PROFILES: &[&str] = &["debug"];

/// Not cloned: rustc's incremental caches. The first build in the clone
/// compiles again what it would serve (the crates whose build script runs
/// again, as the checkout's path is in their debug info), and they are a
/// quarter of the files.
const LEFT_OUT: &[&str] = &["incremental"];

/// Clones `source`'s `target/<profile>` folders into the checkout `dest`,
/// which has none.
pub fn clone_target(source: &Path, dest: &Path, git: &dyn super::Git) -> Result<Cloned, NoClone> {
    let from = source.join("target");
    let to = dest.join("target");
    let profiles: Vec<&str> = PROFILES.iter().copied().filter(|p| from.join(p).is_dir()).collect();
    if profiles.is_empty() {
        return Err(NoClone::NothingBuilt);
    }
    if profiles.iter().any(|p| to.join(p).exists()) {
        return Err(NoClone::Present);
    }
    super::probe(&from, dest)?;
    let made = !to.exists();
    if made {
        make_target_dir(&from, &to)?;
    }
    let mut cloned = Cloned::default();
    let watched = watched_roots(source, git);
    for profile in profiles {
        let into = to.join(profile);
        cloned.files += super::clone_tree(&from.join(profile), &into, LEFT_OUT)?;
        match scrub(&into, &watched) {
            Ok(scripts) => cloned.scripts += scripts,
            Err(err) => {
                let _ = std::fs::remove_dir_all(&into);
                if made {
                    let _ = std::fs::remove_dir_all(&to);
                }
                return Err(err);
            }
        }
        cloned.profiles.push(profile.to_string());
    }
    cloned.times = super::match_mtimes(source, dest, git)?;
    Ok(cloned)
}

/// `target/` as cargo makes it: a cache folder, kept out of backups. Cargo
/// marks only one it makes itself.
fn make_target_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir(to)?;
    let tag = from.join("CACHEDIR.TAG");
    if tag.is_file() {
        std::fs::copy(&tag, to.join("CACHEDIR.TAG"))?;
    }
    #[cfg(target_os = "macos")]
    copy_backup_exclusion(from, to);
    Ok(())
}

#[cfg(target_os = "macos")]
fn copy_backup_exclusion(from: &Path, to: &Path) {
    use std::os::unix::ffi::OsStrExt as _;
    let cstr = |p: &Path| std::ffi::CString::new(p.as_os_str().as_bytes()).ok();
    let (Some(from), Some(to)) = (cstr(from), cstr(to)) else { return };
    let name = c"com.apple.metadata:com_apple_backup_excludeItem";
    let mut value = [0u8; 256];
    // SAFETY: valid C strings, a buffer of the length given.
    unsafe {
        let len = libc::getxattr(from.as_ptr(), name.as_ptr(), value.as_mut_ptr().cast(), value.len(), 0, 0);
        if let Ok(len) = usize::try_from(len) {
            libc::setxattr(to.as_ptr(), name.as_ptr(), value.as_ptr().cast(), len, 0, 0);
        }
    }
}

/// The folders a build script of `source` may watch that belong to that
/// checkout alone: the checkout and its own git folder, also as the system
/// names them (macOS's /tmp is /private/tmp).
fn watched_roots(source: &Path, git: &dyn super::Git) -> Vec<PathBuf> {
    let mut roots = vec![source.to_path_buf()];
    if let Ok(out) = git.look(source, &["rev-parse", "--absolute-git-dir"])
        && let Some(dir) = super::path_of(String::from_utf8_lossy(&out).trim().as_bytes())
    {
        roots.push(dir);
    }
    let canonical: Vec<PathBuf> = roots.iter().filter_map(|r| r.canonicalize().ok()).collect();
    roots.extend(canonical);
    roots.dedup();
    roots
}

/// A build-script run's fingerprint, and whether it watches a path under
/// one of `roots`.
#[derive(Debug, PartialEq)]
pub struct ScriptRun {
    /// The fingerprint's folder: removed, the script runs again.
    pub dir: PathBuf,
    pub watches_roots: bool,
    /// What the script printed last time. Removed too: cargo would take its
    /// fingerprint from it before the script runs, and build the crate a
    /// second time at the next build.
    pub output: Option<PathBuf>,
}

/// The fingerprints in a profile folder: every unit's count, and the
/// build-script runs among them. `Err` when the folder has none in a layout
/// known here though it holds builds.
pub fn fingerprints(profile: &Path, roots: &[PathBuf]) -> Result<(usize, Vec<ScriptRun>), NoClone> {
    let mut units = 0;
    let mut runs = Vec::new();
    for dir in fingerprint_dirs(profile) {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            if !name.ends_with(".json") {
                continue;
            }
            units += 1;
            if name.starts_with("run-build-script-") {
                let (watches_roots, output) = read_run(&entry.path(), roots);
                let output = output.zip(profile.parent()).map(|(o, target)| target.join(o));
                runs.push(ScriptRun { dir: dir.clone(), watches_roots, output });
            }
        }
    }
    if units == 0 && (profile.join("build").is_dir() || profile.join("deps").is_dir()) {
        return Err(NoClone::UnknownLayout(format!("no fingerprints in {}", profile.display())));
    }
    Ok((units, runs))
}

/// The folders of each unit's fingerprint, in either layout.
fn fingerprint_dirs(profile: &Path) -> Vec<PathBuf> {
    let children = |dir: &Path| -> Vec<PathBuf> {
        std::fs::read_dir(dir)
            .map(|d| d.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.path()).collect())
            .unwrap_or_default()
    };
    let mut dirs = children(&profile.join(".fingerprint"));
    for package in children(&profile.join("build")) {
        for unit in children(&package) {
            let fingerprint = unit.join("fingerprint");
            if fingerprint.is_dir() {
                dirs.push(fingerprint);
            }
        }
    }
    dirs
}

/// Whether a build-script run's fingerprint watches a path under `roots`
/// (one that cannot be read is taken to), and where its output is, relative
/// to the target folder.
fn read_run(json: &Path, roots: &[PathBuf]) -> (bool, Option<PathBuf>) {
    let Ok(text) = std::fs::read(json) else { return (true, None) };
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(&text) else { return (true, None) };
    let Some(local) = value.get("local").and_then(|l| l.as_array()) else { return (true, None) };
    let rerun: Vec<&serde_json::Value> = local.iter().filter_map(|l| l.get("RerunIfChanged")).collect();
    let output = rerun.iter().find_map(|r| r.get("output")?.as_str()).map(PathBuf::from).filter(|o| o.is_relative());
    let watches = rerun.iter().filter_map(|r| r.get("paths")?.as_array()).flatten().any(|p| {
        p.as_str().map(Path::new).is_some_and(|p| p.is_absolute() && roots.iter().any(|r| p.starts_with(r)))
    });
    (watches, output)
}

/// Drops the fingerprints of build-script runs that watch the source
/// checkout's own paths, so they run once more in the clone. Gives how many.
fn scrub(profile: &Path, roots: &[PathBuf]) -> Result<usize, NoClone> {
    let (_, runs) = fingerprints(profile, roots)?;
    let mut dropped = 0;
    for run in runs.into_iter().filter(|r| r.watches_roots) {
        if let Some(output) = &run.output {
            let _ = std::fs::remove_file(output);
        }
        std::fs::remove_dir_all(&run.dir)?;
        dropped += 1;
    }
    Ok(dropped)
}

#[cfg(test)]
mod tests;
