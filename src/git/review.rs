//! The upstream followed, review marks, fetches.

use super::*;

/// The branch's upstream fetched alone, quietly: what was pushed to it
/// since, for the branch bar to tell. None to fetch: nothing done. Asks for
/// no password and gives up after a minute, as the polls' fetches do.
pub fn fetch_upstream(root: &Path) -> Result<(), String> {
    let upstream = git(root, &["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{u}"]).map(|u| u.trim().to_string()).unwrap_or_default();
    let Some((remote, branch)) = upstream.split_once('/') else { return Ok(()) };
    let refspec = format!("+refs/heads/{branch}:refs/remotes/{remote}/{branch}");
    let args = ["fetch", "--quiet", "--no-auto-maintenance", remote, &refspec];
    if crate::hosts::is_remote(root) { git_ok(root, &args).map(|_| ()) } else { fetch_quietly(root, &args) }
}

/// The branch under review brought to what its upstream has now: as Pull
/// does, but after a force-push (its commits amended or dropped) moved onto
/// the upstream's where it has nothing of its own, HEAD having been the
/// upstream once; a rebase would bring the old commits back. What HEAD was
/// and is, short.
pub fn follow_upstream(root: &Path) -> Result<(String, String), String> {
    let at = |rev: &str| git_said(root, &["rev-parse", rev]).map(|h| h.trim().to_string());
    let short = |rev: &str| git_said(root, &["rev-parse", "--short", rev]).map(|h| h.trim().to_string());
    let old = short("HEAD")?;
    fetch_upstream(root)?;
    let ahead = git_said(root, &["rev-list", "--count", "@{u}..HEAD"])?.trim().parse::<u32>().unwrap_or(0);
    let head = at("HEAD")?;
    let was_theirs = ahead > 0 && git(root, &["log", "-g", "--format=%H", "@{u}"]).is_some_and(|log| log.lines().any(|line| line.trim() == head));
    if was_theirs {
        git_said(root, &["reset", "--keep", "@{u}"])?;
    } else {
        pull_safe(root)?;
    }
    Ok((old, short("HEAD")?))
}

/// The name a review's mark is kept under, as a chat's checkpoints are: a ref
/// of the repository (gc keeps its commit, from any of its worktrees), gone
/// with the task (`acp::forget_checkpoints`). The branch's name written so
/// that no two branches share it (`a/b`, `a-b`).
pub fn reviewed_thread(branch: &str) -> String {
    format!("reviewed-{}", branch.replace('%', "%25").replace('/', "%2F"))
}

/// The ref of the review of the branch the worktree is on; none detached.
pub(super) fn reviewed_ref(root: &Path) -> Result<Option<String>, String> {
    // `symbolic-ref -q` says a detached HEAD with an exit of 1 and nothing.
    let branch = git(root, &["symbolic-ref", "--short", "-q", "HEAD"]).ok_or("git did not answer")?;
    let branch = branch.trim();
    Ok((!branch.is_empty()).then(|| mark_ref(branch)))
}

pub(super) fn mark_ref(branch: &str) -> String {
    format!("refs/ideae/checkpoints/{}/mark", reviewed_thread(branch))
}

/// The commit a review was read to: None where it was never marked.
/// `git` says a ref missing with an exit of 1 and nothing.
pub(super) fn reviewed_mark(root: &Path) -> Result<Option<String>, String> {
    let Some(name) = reviewed_ref(root)? else { return Ok(None) };
    let mark = git(root, &["rev-parse", "-q", "--verify", &format!("{name}^{{commit}}")]).ok_or("git did not answer")?;
    Ok(Some(mark.trim().to_string()).filter(|mark| !mark.is_empty()))
}

/// What a review's branch got since it was read to: the commit marked, what
/// the diff is from (a commit or a tree), and the diff to HEAD. That is the
/// mark with what the branch took in from its base since (merged in, or
/// rebased onto) merged into it: that is not of the branch.
#[derive(Debug, PartialEq)]
pub struct SinceReview {
    pub mark: String,
    pub from: String,
    pub patch: String,
}

/// What came since the review was read to; None where it was never marked.
pub fn since_review(root: &Path, base: Option<&str>) -> Result<Option<SinceReview>, String> {
    let Some(mark) = reviewed_mark(root)? else { return Ok(None) };
    let from = with_taken_in(root, &mark, base);
    let mut args = vec!["diff", from.as_str(), "HEAD"];
    args.extend(diff_args());
    let patch = without_huge_files(git(root, &args).ok_or("git did not answer")?);
    Ok(Some(SinceReview { mark, from, patch }))
}

/// The commit `rev` names, None where there is none.
pub fn commit_of(root: &Path, rev: &str) -> Option<String> {
    if rev.starts_with('-') {
        return None;
    }
    git(root, &["rev-parse", "--verify", "-q", &format!("{rev}^{{commit}}")]).map(|hash| hash.trim().to_string()).filter(|hash| !hash.is_empty())
}

/// The most merges since the mark looked at, the latest: a branch merged into
/// that often is read as its line shows it.
pub(super) const MERGES_LOOKED_AT: usize = 12;

/// `mark` with what the branch took in from `base` since merged into it: the
/// commit of the base it now starts from (merged in, or rebased onto) and
/// those of the base its own line merged since. The base's are those on its
/// own line (first parents), not a branch it merged; and not one holding the
/// branch's own work after the mark or HEAD itself (the request merged,
/// fast-forwarded): then what the base got later shows as the branch's.
/// Another branch merged in is the branch's, as its request shows it. The
/// tree git's merge writes, on no branch (gc takes it); `mark` itself where
/// nothing was taken in, there is no base, or git merges only in a worktree
/// (before 2.38). A conflict stays in it as git leaves it in a file, its
/// resolution then shown as what changed.
pub(super) fn with_taken_in(root: &Path, mark: &str, base: Option<&str>) -> String {
    let Some(base) = base.filter(|base| !base.starts_with('-')) else { return mark.to_string() };
    let is_ancestor = |older: &str, newer: &str| git_said(root, &["merge-base", "--is-ancestor", older, newer]).is_ok();
    let lines = |out: Option<String>| out.map(|out| out.lines().map(str::to_string).filter(|line| !line.is_empty()).collect::<Vec<_>>()).unwrap_or_default();
    // The base's own line since the mark: what it got, not what it merged.
    let of_base: std::collections::HashSet<String> = lines(git(root, &["rev-list", "--first-parent", base, &format!("^{mark}")])).into_iter().collect();
    if of_base.is_empty() {
        return mark.to_string();
    }
    let on_its_line = is_ancestor(mark, "HEAD");
    let since = format!("{mark}..HEAD");
    // The branch's first commit after the mark: a commit holding it holds the branch's own work.
    let first_own = if on_its_line { lines(git(root, &["rev-list", "--first-parent", "--reverse", &since])).into_iter().next() } else { None };
    let mut taken: Vec<String> = fork_of(root, base).into_iter().collect();
    if on_its_line {
        let merges = lines(git(root, &["rev-list", "--first-parent", "--merges", "--parents", &since]));
        taken.extend(merges.iter().take(MERGES_LOOKED_AT).flat_map(|line| line.split_whitespace().skip(2).map(str::to_string)));
    }
    taken.retain(|commit| of_base.contains(commit) && !is_ancestor("HEAD", commit) && !first_own.as_deref().is_some_and(|own| is_ancestor(own, commit)));
    taken.dedup();
    // The latest of them: one holds another as the base moved on.
    if taken.len() > 1 {
        let mut args = vec!["merge-base", "--independent"];
        args.extend(taken.iter().map(String::as_str));
        let independent = lines(git(root, &args));
        if !independent.is_empty() {
            taken = independent;
        }
    }
    let (mut from, last) = (mark.to_string(), taken.len());
    for (n, commit) in taken.into_iter().enumerate() {
        // Exit 1 is a conflict, its tree written all the same.
        let Some(tree) = lines(git(root, &["merge-tree", "--write-tree", &from, &commit])).into_iter().next() else { break };
        // A diff is from a tree as well: a commit of git's own only for a merge after it, which needs one.
        if n + 1 == last {
            return tree;
        }
        let made = ["-c", "user.name=ideae", "-c", "user.email=ideae", "commit-tree", &tree, "-p", &from, "-p", &commit, "-m", "since review"];
        let Some(merged) = lines(git(root, &made)).into_iter().next() else { break };
        from = merged;
    }
    from
}

/// A review's mark following its branch to its new name.
pub fn rename_review_mark(root: &Path, old: &str, new: &str) {
    let (old, new) = (mark_ref(old), mark_ref(new));
    if old != new
        && let Some(commit) = commit_of(root, &old)
        && git(root, &["update-ref", &new, &commit]).is_some()
    {
        let _ = git(root, &["update-ref", "-d", &old]);
    }
}

/// The base a task is compared with (`origin/main`, a request's) as origin has it now, on its host for a
/// remote one.
pub fn fetch_named_base(root: &Path, base: &str) -> Result<(), String> {
    let name = base.trim().trim_start_matches("origin/");
    if name.is_empty() || name.starts_with('-') {
        return Ok(());
    }
    let refspec = format!("+refs/heads/{name}:refs/remotes/origin/{name}");
    let args = ["fetch", "--quiet", "--no-auto-maintenance", "origin", &refspec];
    if crate::hosts::is_remote(root) { git_ok(root, &args).map(|_| ()) } else { fetch_quietly(root, &args) }
}

/// Marks the review of the worktree's branch read to `rev`; `if_none`: only
/// where it was never marked.
pub fn mark_reviewed(root: &Path, rev: &str, if_none: bool) -> Result<(), String> {
    let name = reviewed_ref(root)?.ok_or("no branch to mark")?;
    if if_none && reviewed_mark(root)?.is_some() {
        return Ok(());
    }
    let commit = git_said(root, &["rev-parse", "--verify", &format!("{rev}^{{commit}}")])?.trim().to_string();
    git_said(root, &["update-ref", &name, &commit]).map(|_| ())
}

pub fn fetch(root: &Path) -> Result<String, String> {
    git_said(root, &["fetch", "--prune"]).map(|out| if out.is_empty() { "Fetched".into() } else { out })
}
