//! Branches left on `origin` after their pull request was merged: which
//! ones can go without losing anything, and deleting them. GitHub keeps
//! the merged PR and its commits; only the branch goes.

use std::{
    collections::{HashMap, HashSet},
    path::Path,
};

use serde_json::Value;

/// A remote branch whose PR was merged, safe to delete.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergedBranch {
    pub branch: String,
    pub number: u64,
    pub title: String,
    /// `2026-11-17`.
    pub merged: String,
}

/// A PR as `gh pr list` tells of it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ListedPr {
    pub head: String,
    /// The head commit as it was merged: a squash or rebase merge leaves
    /// the branch's commits out of the default branch, this one says they
    /// are what was merged.
    pub head_oid: String,
    pub number: u64,
    pub title: String,
    /// ISO 8601, as GitHub gives it; empty for one not merged.
    pub merged_at: String,
    /// "owner/name" of the repository its head is in, lowercase.
    pub head_repo: Option<String>,
    pub cross: bool,
}

/// A branch of `origin` as the remote-tracking refs have it.
#[derive(Clone, Debug, PartialEq)]
pub struct RemoteBranch {
    pub name: String,
    pub tip: String,
    /// Its tip's committer time, seconds since 1970.
    pub time: u64,
    /// Its tip is in the default branch.
    pub in_default: bool,
}

pub fn parse_prs(json: &str) -> Vec<ListedPr> {
    let Ok(Value::Array(prs)) = serde_json::from_str::<Value>(json) else { return Vec::new() };
    prs.iter()
        .filter_map(|v| {
            let owner = v["headRepositoryOwner"]["login"].as_str();
            let name = v["headRepository"]["name"].as_str();
            Some(ListedPr {
                head: v["headRefName"].as_str()?.to_string(),
                head_oid: v["headRefOid"].as_str().unwrap_or_default().to_string(),
                number: v["number"].as_u64()?,
                title: v["title"].as_str().unwrap_or_default().to_string(),
                merged_at: v["mergedAt"].as_str().unwrap_or_default().to_string(),
                head_repo: owner.zip(name).map(|(o, n)| format!("{o}/{n}").to_lowercase()),
                cross: v["isCrossRepository"].as_bool().unwrap_or(false),
            })
        })
        .collect()
}

/// "owner/name" of a GitHub remote's URL, lowercase: `git@github.com:o/r.git`,
/// `https://github.com/o/r`, `ssh://git@host/o/r.git`.
pub fn owner_repo(url: &str) -> Option<String> {
    let url = url.trim().trim_end_matches('/');
    let path = match url.split_once("://") {
        Some((_, rest)) => rest.split_once('/')?.1,
        None => url.split_once(':').filter(|(host, _)| !host.contains('/') && host.len() > 1)?.1,
    };
    let path = path.trim_end_matches(".git");
    let mut parts = path.rsplit('/');
    let (name, owner) = (parts.next()?, parts.next()?);
    (!name.is_empty() && !owner.is_empty()).then(|| format!("{owner}/{name}").to_lowercase())
}

/// Whether the PR's head is a branch of `origin`: its repository is
/// origin's, or, when origin's is not known, the PR is not from a fork.
fn of_origin(pr: &ListedPr, origin: Option<&str>) -> bool {
    match (origin, &pr.head_repo) {
        (Some(origin), Some(head)) => origin == head,
        _ => !pr.cross,
    }
}

/// The branches that can go. A branch of `origin` goes when the latest
/// merged PR of its name has its head there, and its tip is that PR's
/// head as merged, or is in the default branch and no newer than the
/// merge; not when it is the default branch, a task's, or the head of a
/// PR still open.
pub fn select(merged: &[ListedPr], open: &[ListedPr], branches: &[RemoteBranch], default: &str, in_use: &HashSet<String>, origin: Option<&str>) -> Vec<MergedBranch> {
    let open: HashSet<&str> = open.iter().filter(|pr| of_origin(pr, origin)).map(|pr| pr.head.as_str()).collect();
    // Each branch's latest merged PR, found once: not every PR for every branch.
    let mut latest: HashMap<&str, &ListedPr> = HashMap::new();
    for pr in merged.iter().filter(|pr| !pr.merged_at.is_empty() && of_origin(pr, origin)) {
        let at = latest.entry(pr.head.as_str()).or_insert(pr);
        if pr.merged_at > at.merged_at {
            *at = pr;
        }
    }
    let mut out: Vec<MergedBranch> = branches
        .iter()
        .filter(|b| b.name != default && b.name != "HEAD" && !in_use.contains(&b.name) && !open.contains(b.name.as_str()))
        .filter_map(|b| {
            let pr = *latest.get(b.name.as_str())?;
            let as_merged = !pr.head_oid.is_empty() && pr.head_oid == b.tip;
            // Seconds of the two, as text: "2026-11-17T10:00:00".
            let tip_time = format!("{}.000Z", ideae_core::time::iso(b.time as i64));
            let not_newer = tip_time.get(..19) <= pr.merged_at.get(..19);
            (as_merged || (b.in_default && not_newer)).then(|| MergedBranch {
                branch: b.name.clone(),
                number: pr.number,
                title: pr.title.clone(),
                merged: pr.merged_at.get(..10).unwrap_or_default().to_string(),
            })
        })
        .collect();
    out.sort_by(|a, b| b.merged.cmp(&a.merged).then(a.branch.cmp(&b.branch)));
    out
}

/// The branches of your own merged requests in the project at `repo`,
/// `in_use` left out: the branches its tasks have checked out. A colleague's
/// branch is theirs to delete. Off the UI thread: asks its code host
/// (GitHub, GitLab), from here; git runs where the checkout is.
pub fn find(repo: &Path, in_use: &HashSet<String>) -> Vec<MergedBranch> {
    let git = |args: &[&str]| crate::git::git_ok(repo, args).ok();
    let Some(default) = crate::git::remote_default(repo) else { return Vec::new() };
    let Some(refs) = git(&["for-each-ref", "refs/remotes/origin", "--format=%(refname:strip=3)%00%(objectname)%00%(committerdate:unix)"]) else { return Vec::new() };
    if refs.lines().all(|line| line.starts_with("HEAD\0") || line.starts_with(&format!("{default}\0"))) {
        return Vec::new();
    }
    let Ok(host) = crate::integrations::code_host(repo) else { return Vec::new() };
    let Ok((merged, open)) = host.merged_and_open(repo) else { return Vec::new() };
    if merged.is_empty() {
        return Vec::new();
    }
    // No remote branch is the head of a merged PR: GitHub need not be asked more.
    let heads: HashSet<&str> = merged.iter().map(|pr| pr.head.as_str()).collect();
    if !refs.lines().any(|line| line.split('\0').next().is_some_and(|name| heads.contains(name))) {
        return Vec::new();
    }
    let in_default: HashSet<String> =
        git(&["for-each-ref", &format!("--merged=refs/remotes/origin/{default}"), "refs/remotes/origin", "--format=%(refname:strip=3)"]).unwrap_or_default().lines().map(str::to_string).collect();
    let branches: Vec<RemoteBranch> = refs
        .lines()
        .filter_map(|line| {
            let mut parts = line.split('\0');
            let name = parts.next()?.to_string();
            Some(RemoteBranch { in_default: in_default.contains(&name), tip: parts.next()?.to_string(), time: parts.next()?.trim().parse().ok()?, name })
        })
        .collect();
    let origin = git(&["remote", "get-url", "origin"]).and_then(|url| owner_repo(&url));
    select(&merged, &open, &branches, &default, in_use, origin.as_deref())
}

/// What a deletion did, branch by branch.
#[derive(Debug, Default, PartialEq)]
pub struct Deleted {
    pub deleted: Vec<String>,
    /// The branch and why not.
    pub failed: Vec<(String, String)>,
}

/// Deletes `branches` from `origin` in one push, then drops the
/// remote-tracking refs of all branches gone from it. Off the UI thread.
pub fn delete(repo: &Path, branches: &[String]) -> Deleted {
    // Where the checkout is: here, or on its machine.
    let git = |args: &[&str]| crate::hostfs::run(repo, "git", args, &[("GIT_TERMINAL_PROMPT", "0")], None);
    // One branch gone from origin already fails the whole push: those
    // count as deleted, and are not asked for.
    let mut ls = vec!["ls-remote", "--heads", "origin"];
    ls.extend(branches.iter().map(String::as_str));
    let there: Option<HashSet<String>> = git(&ls).ok().filter(|o| o.success()).map(|o| {
        String::from_utf8_lossy(&o.stdout).lines().filter_map(|l| l.split_once("refs/heads/").map(|(_, b)| b.trim().to_string())).collect()
    });
    let (asked, gone): (Vec<String>, Vec<String>) = branches.iter().cloned().partition(|b| there.as_ref().is_none_or(|there| there.contains(b)));
    let mut done = Deleted { deleted: gone, failed: Vec::new() };
    if !asked.is_empty() {
        let push = |asked: &[String]| {
            let mut args = vec!["push", "--porcelain", "origin", "--delete"];
            args.extend(asked.iter().map(String::as_str));
            match git(&args) {
                Ok(out) => parse_push(&String::from_utf8_lossy(&out.stdout), &out.stderr, asked),
                Err(e) => Deleted { deleted: Vec::new(), failed: asked.iter().map(|b| (b.clone(), e.to_string())).collect() },
            }
        };
        let mut pushed = push(&asked);
        // A server that refuses the whole push for one protected branch:
        // the others once more, without it.
        let (protected, others): (Vec<_>, Vec<_>) = pushed.failed.iter().cloned().partition(|(_, why)| why.starts_with("protected"));
        if !protected.is_empty() && !others.is_empty() {
            let again = push(&others.into_iter().map(|(b, _)| b).collect::<Vec<_>>());
            pushed.deleted.extend(again.deleted);
            pushed.failed = protected.into_iter().chain(again.failed).collect();
        }
        done.deleted.extend(pushed.deleted);
        done.failed = pushed.failed;
    }
    let _ = crate::git::fetch_all(repo);
    done
}

/// `git push --porcelain` says per ref: "-\t:refs/heads/b\t[deleted]", or
/// "!\t:refs/heads/b\t[remote rejected] (reason)". A branch gone already
/// is told on stderr ("remote ref does not exist") and counts as deleted.
fn parse_push(stdout: &str, stderr: &str, asked: &[String]) -> Deleted {
    let mut done = Deleted::default();
    for line in stdout.lines() {
        let mut parts = line.split('\t');
        let (Some(flag), Some(refs), Some(summary)) = (parts.next(), parts.next(), parts.next()) else { continue };
        let Some(branch) = refs.rsplit(':').next().and_then(|r| r.strip_prefix("refs/heads/")) else { continue };
        if flag == "-" {
            done.deleted.push(branch.to_string());
        } else if flag == "!" {
            let reason = summary.split_once('(').map_or(summary, |(_, r)| r.trim_end_matches(')')).trim();
            let protected = reason.contains("protected");
            done.failed.push((branch.to_string(), if protected { format!("protected: {reason}") } else { reason.to_string() }));
        }
    }
    for branch in asked {
        if done.deleted.contains(branch) || done.failed.iter().any(|(b, _)| b == branch) {
            continue;
        }
        let gone = stderr.lines().any(|l| l.contains("remote ref does not exist") && l.contains(&format!("'{branch}'")));
        if gone {
            done.deleted.push(branch.clone());
        } else {
            let why = stderr.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("not deleted").trim().to_string();
            done.failed.push((branch.clone(), why));
        }
    }
    done
}

#[cfg(test)]
mod tests;
