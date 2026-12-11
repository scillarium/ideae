//! A worktree's head and branch, what it has beyond its base, getting back on its own branch.

use super::*;

/// What a worktree has that `base` has not: commits, and whether anything
/// is not committed.
pub fn work_beyond(path: &Path, base: &str) -> (u32, bool) {
    let ahead = git(path, &["rev-list", "--count", &format!("{base}..HEAD"), "--"]).and_then(|n| n.trim().parse().ok()).unwrap_or(0);
    let dirty = git(path, &["status", "--porcelain"]).is_some_and(|s| !s.trim().is_empty());
    (ahead, dirty)
}

/// When the settings of the repository at `root` (its remotes among them)
/// were last written, and their size; None for a remote task's.
pub fn config_stamp(root: &Path) -> Stamp {
    if crate::hosts::is_remote(root) {
        return None;
    }
    let dir = git_dir_of(root)?;
    let common = std::fs::read_to_string(dir.join("commondir")).ok().map(|to| dir.join(to.trim())).unwrap_or(dir);
    stamp(&common.join("config"))
}

/// `work_beyond`, asked again when the worktree's index or HEAD or the
/// base's ref moved; else only now and then for what those miss (an edit
/// not staged): soon while it is clean, seldom once it is not, as getting
/// clean again takes a commit, a stash or a reset, which move them.
pub fn work_beyond_kept(path: &Path, base: &str) -> (u32, bool) {
    use std::{collections::HashMap, sync::Mutex, time::{Duration, Instant}};
    type Kept = (Vec<Stamp>, Instant, (u32, bool));
    static KEPT: Mutex<Option<HashMap<PathBuf, Kept>>> = Mutex::new(None);
    // Another machine's files are not stamped here.
    if crate::hosts::is_remote(path) {
        return work_beyond(path, base);
    }
    let key = git_dir_of(path).map(|dir| {
        let common = std::fs::read_to_string(dir.join("commondir")).ok().map(|to| dir.join(to.trim())).unwrap_or_else(|| dir.clone());
        let mut stamps = ["index", "HEAD", "logs/HEAD"].map(|name| stamp(&dir.join(name))).to_vec();
        stamps.extend([stamp(&common.join("packed-refs")), stamp(&common.join("refs/heads").join(base)), stamp(&common.join("logs/refs/heads").join(base))]);
        stamps
    });
    let kept = key.as_ref().filter(|key| key[0].is_some()).and_then(|key| {
        let all = KEPT.lock().unwrap_or_else(|e| e.into_inner());
        let (seen, at, found) = all.as_ref()?.get(path)?;
        let long = if found.1 { Duration::from_secs(600) } else { Duration::from_secs(120) };
        (seen == key && at.elapsed() < long).then_some(*found)
    });
    if let Some(found) = kept {
        return found;
    }
    let found = work_beyond(path, base);
    if let Some(key) = key {
        let mut all = KEPT.lock().unwrap_or_else(|e| e.into_inner());
        let all = all.get_or_insert_with(HashMap::new);
        if all.len() >= 256 {
            all.retain(|_, (_, at, _)| at.elapsed() < Duration::from_secs(600));
        }
        all.insert(path.to_path_buf(), (key, Instant::now(), found));
    }
    found
}

/// Every worktree of the repository containing `path`, main one first.
/// The branch of a folder git cannot read: `worktrees` gives it alone.
pub const NO_GIT: &str = "(no git)";

pub fn worktrees(path: &Path) -> Vec<Worktree> {
    let Some(out) = git(path, &["worktree", "list", "--porcelain"]) else {
        return vec![Worktree { path: path.to_path_buf(), branch: NO_GIT.into(), locked: None }];
    };
    let mut result = Vec::new();
    for block in out.split("\n\n") {
        let mut wt_path = None;
        let mut branch = String::from("(detached)");
        let mut locked = None;
        for line in block.lines() {
            if let Some(p) = line.strip_prefix("worktree ") {
                // On another machine: keyed as the window knows it.
                wt_path = Some(crate::hostfs::rekey(path, PathBuf::from(p)));
            } else if let Some(b) = line.strip_prefix("branch ") {
                branch = b.trim_start_matches("refs/heads/").to_string();
            } else if line == "locked" {
                locked = Some(String::new());
            } else if let Some(reason) = line.strip_prefix("locked ") {
                locked = Some(reason.trim_matches('"').to_string());
            } else if line == "bare" {
                wt_path = None;
            }
        }
        if let Some(path) = wt_path {
            result.push(Worktree { path, branch, locked });
        }
    }
    result
}

/// Where a task's worktree is when that is not on the branch the task owns:
/// another branch, no branch, or a git operation under way.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Head {
    /// The branch checked out, or being rebased; empty on none.
    pub branch: String,
    /// On no branch: the ref it is at (origin/main), else its short hash.
    pub at: String,
    /// "rebasing", "merging", "cherry-picking", "reverting", "bisecting".
    pub doing: Option<&'static str>,
}

impl Head {
    /// In words, against the task's own branch; None when it is on it.
    pub fn off(&self, own: &str) -> Option<String> {
        match (self.doing, self.branch.as_str()) {
            (Some(doing), b) if b.is_empty() || b == own => Some(doing.to_string()),
            (Some(doing), b) => Some(format!("{doing} {b}")),
            (None, "") => Some(format!("detached at {}", self.at)),
            (None, b) if b != own => Some(format!("on {b}")),
            _ => None,
        }
    }
}

/// The git folder of a worktree: its `.git`, or where its `.git` file points.
pub(super) fn git_dir_of(worktree: &Path) -> Option<PathBuf> {
    let dot = worktree.join(".git");
    // Where the worktree's machine is (crate::hostfs).
    if crate::hostfs::stat(&dot).is_ok_and(|s| s.dir) {
        return Some(dot);
    }
    let text = crate::hostfs::read_to_string(&dot).ok()?;
    let dir = PathBuf::from(text.trim().strip_prefix("gitdir:")?.trim());
    Some(if dir.is_absolute() { crate::hostfs::rekey(worktree, dir) } else { worktree.join(dir) })
}

/// What a worktree's HEAD is on, `listed` being its branch as `git worktree
/// list` gave it ("(detached)" for none).
pub fn head_of(worktree: &Path, listed: &str) -> Head {
    let dir = git_dir_of(worktree);
    let has = |name: &str| dir.as_ref().is_some_and(|d| crate::hostfs::stat(&d.join(name)).is_ok());
    let rebasing = ["rebase-merge", "rebase-apply"].into_iter().find(|d| has(d));
    let doing = if rebasing.is_some() {
        Some("rebasing")
    } else if has("MERGE_HEAD") {
        Some("merging")
    } else if has("CHERRY_PICK_HEAD") {
        Some("cherry-picking")
    } else if has("REVERT_HEAD") {
        Some("reverting")
    } else if has("BISECT_LOG") {
        Some("bisecting")
    } else {
        None
    };
    let mut branch = if listed.starts_with('(') { String::new() } else { listed.to_string() };
    if let (Some(rebase), Some(dir)) = (rebasing, dir.as_ref()) {
        if let Ok(name) = crate::hostfs::read_to_string(&dir.join(rebase).join("head-name")) {
            branch = name.trim().trim_start_matches("refs/heads/").to_string();
        }
    }
    let at = if branch.is_empty() && doing.is_none() { described_head(worktree) } else { String::new() };
    Head { branch, at, doing }
}

/// A ref HEAD is at, a remote's first (origin/main), else its short hash.
pub(super) fn described_head(worktree: &Path) -> String {
    let names = git(worktree, &["for-each-ref", "--points-at", "HEAD", "--format=%(refname)", "refs/remotes", "refs/heads", "refs/tags"]).unwrap_or_default();
    ["refs/remotes/", "refs/heads/", "refs/tags/"]
        .iter()
        .find_map(|kind| names.lines().filter(|name| !name.ends_with("/HEAD")).find_map(|name| name.strip_prefix(kind)))
        .map(str::to_string)
        .or_else(|| git(worktree, &["rev-parse", "--short", "HEAD"]).map(|h| h.trim().to_string()))
        .unwrap_or_default()
}

pub(super) fn is_ancestor(root: &Path, older: &str, newer: &str) -> bool {
    git_ok(root, &["merge-base", "--is-ancestor", older, newer]).is_ok()
}

/// The branch `other`, checked out in a task's worktree, is that task's work
/// under another name: made since the task was (`since`, Unix seconds), from
/// its branch `own`, which it has all of unless it is gone (renamed).
pub fn grew_from(worktree: &Path, own: &str, other: &str, since: u64) -> bool {
    if since == 0 || own.is_empty() || other == own {
        return false;
    }
    if branch_exists(worktree, own) && !is_ancestor(worktree, own, other) {
        return false;
    }
    // The first line of its reflog is when it was made.
    let made = git(worktree, &["log", "-g", "--format=%ct", &format!("refs/heads/{other}")])
        .and_then(|out| out.lines().last().and_then(|l| l.trim().parse::<u64>().ok()));
    made.is_some_and(|made| made >= since)
}

/// Puts a task's worktree back on its branch `own`. With all of it here,
/// the branch is moved to where the worktree is; else the worktree goes to
/// it, and commits here on no other branch get a branch first.
pub fn back_on_branch(worktree: &Path, own: &str) -> Result<String, String> {
    if !branch_exists(worktree, own) {
        git_ok(worktree, &["switch", "-c", own])?;
        return Ok(format!("On {own} again, made here"));
    }
    if is_ancestor(worktree, own, "HEAD") {
        git_ok(worktree, &["switch", "-C", own])?;
        return Ok(format!("On {own} again, moved here"));
    }
    let loose: u32 = git(worktree, &["rev-list", "--count", "HEAD", "--not", "--branches", "--remotes"]).and_then(|n| n.trim().parse().ok()).unwrap_or(0);
    let mut kept = String::new();
    if loose > 0 {
        let name = std::iter::once(format!("{own}-here"))
            .chain((2..).map(|n| format!("{own}-here-{n}")))
            .find(|name| !branch_exists(worktree, name))
            .unwrap_or_else(|| format!("{own}-here"));
        git_ok(worktree, &["branch", &name])?;
        kept = format!("; the {loose} commit{} on no branch {} on {name}", if loose == 1 { "" } else { "s" }, if loose == 1 { "is" } else { "are" });
    }
    git_ok(worktree, &["switch", own])?;
    Ok(format!("On {own} again{kept}"))
}
