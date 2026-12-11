//! Work put away with git stash.

use super::*;

/// Work put away with `git stash`. The repository has one list of it,
/// whichever worktree it was put away in.
#[derive(Clone, Debug, PartialEq)]
pub struct Stash {
    /// `stash@{0}`.
    pub name: String,
    /// "On main: before the pull".
    pub what: String,
    /// "2 hours ago".
    pub when: String,
    /// Its commit: the name is a place in the list, which every worktree
    /// of the repository adds to and takes from.
    pub id: String,
}

/// Where a stash is in the list now: an action is for the one that was
/// shown, not for whatever has its place since.
pub(super) fn stash_now(root: &Path, stash: &Stash) -> Result<String, String> {
    stashes(root).into_iter().find(|now| now.id == stash.id).map(|now| now.name).ok_or_else(|| format!("{} ({}) is no longer in the list", stash.name, stash.what))
}

pub fn stashes(root: &Path) -> Vec<Stash> {
    let list = git(root, &["stash", "list", "--format=%gd%x1f%gs%x1f%cr%x1f%H"]).unwrap_or_default();
    list.lines()
        .filter_map(|line| {
            let mut parts = line.split('\x1f');
            Some(Stash { name: parts.next()?.to_string(), what: parts.next()?.to_string(), when: parts.next()?.to_string(), id: parts.next()?.to_string() })
        })
        .collect()
}

/// Puts away everything not committed, files git does not know of too.
pub fn stash(root: &Path, message: &str) -> Result<String, String> {
    let mut args = vec!["stash", "push", "--include-untracked"];
    if !message.is_empty() {
        args.extend(["-m", message]);
    }
    git_said(root, &args).map(|_| "Put away: it is under Stashes".to_string())
}

/// Brings a stash back into the worktree; with `drop` it leaves the list
/// when that went without a conflict. On a conflict it stays.
pub fn stash_apply(root: &Path, stash: &Stash, drop: bool) -> Result<String, String> {
    let name = &stash_now(root, stash)?;
    // Not tried when it would not go in: a stash applied halfway leaves its conflict in the files.
    if let Some(files) = merge_conflicts(root, Some(&format!("{name}^1")), name).filter(|files| !files.is_empty()) {
        return Err(format!("would conflict in {} (the stash is kept)", files.join(", ")));
    }
    git_said(root, &["stash", "apply", name]).map_err(|error| {
        let first = error.lines().find(|line| line.starts_with("error") || line.contains("CONFLICT")).unwrap_or(error.lines().next().unwrap_or_default());
        format!("{first} (the stash is kept)")
    })?;
    if drop {
        git_said(root, &["stash", "drop", name])?;
    }
    Ok(format!("Brought back {name}"))
}

pub fn stash_drop(root: &Path, stash: &Stash) -> Result<String, String> {
    let name = &stash_now(root, stash)?;
    git_said(root, &["stash", "drop", name]).map(|_| format!("Dropped {name}"))
}

/// What a stash holds, as a patch against the commit it was made on.
pub fn stash_patch(root: &Path, name: &str) -> String {
    let mut args = vec!["stash", "show", "-p", "--include-untracked"];
    if ignore_whitespace() {
        args.extend(["--ignore-all-space", "--ignore-blank-lines"]);
    }
    args.push(name);
    git(root, &args).unwrap_or_default()
}
