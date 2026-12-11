//! The branches of the repository: listed, opened, deleted.

use super::*;

/// Local and remote branches, for picking what to diff against.
/// A branch of the repository, here or on a remote, for the list one is
/// chosen from.
#[derive(Clone, Debug, PartialEq)]
pub struct BranchRow {
    /// `fix-login`, `origin/fix-login`.
    pub name: String,
    pub remote: bool,
    /// All of it is in the branch work starts from.
    pub merged: bool,
    pub when: String,
    pub subject: String,
    /// The worktree it is checked out in: a task has it.
    pub held: Option<PathBuf>,
    /// Commits it has that the branch work starts from has not; none when
    /// git is too old to tell.
    pub ahead: Option<u32>,
    /// What is changed and not committed in the worktree that holds it.
    pub changed: Vec<String>,
    /// That worktree is one an agent made for itself (a Claude Code subagent's).
    pub agent: bool,
    /// What that agent was asked to do, when it can be told.
    pub about: Option<String>,
}

pub fn branch_rows(root: &Path) -> Vec<BranchRow> {
    branch_rows_of(root, true)
}

/// As `branch_rows`; without `detail`, nothing of the worktrees that hold
/// them (`changed`, `agent`, `about`): a `git status` each.
pub fn branch_rows_of(root: &Path, detail: bool) -> Vec<BranchRow> {
    let base = base_ref(root).unwrap_or_else(|| "HEAD".into());
    let listed = |merged: bool| {
        let mut args = vec!["for-each-ref", "--sort=-committerdate", "--format=%(refname)%1f%(refname:short)%1f%(committerdate:relative)%1f%(subject)"];
        if merged {
            args.extend(["--merged", base.as_str()]);
        }
        args.extend(["refs/heads", "refs/remotes"]);
        git(root, &args).unwrap_or_default()
    };
    let merged: std::collections::HashSet<String> = listed(true).lines().filter_map(|line| line.split('\x1f').next().map(str::to_string)).collect();
    let all = worktrees(root);
    let paths: Vec<PathBuf> = all.iter().map(|w| w.path.clone()).collect();
    let held: std::collections::HashMap<String, PathBuf> = all.into_iter().map(|w| (w.branch, w.path)).collect();
    // One call for all of them; git before 2.41 has no ahead-behind and tells nothing.
    let ahead: std::collections::HashMap<String, u32> = git(root, &["for-each-ref", &format!("--format=%(refname)%1f%(ahead-behind:{base})"), "refs/heads", "refs/remotes"])
        .unwrap_or_default()
        .lines()
        .filter_map(|line| {
            let (name, counts) = line.split_once('\x1f')?;
            Some((name.to_string(), counts.split_whitespace().next()?.parse().ok()?))
        })
        .collect();
    let changed = |path: &Path| -> Vec<String> {
        git(path, &["status", "--porcelain"]).unwrap_or_default().lines().filter_map(|l| l.get(3..)).map(|p| p.rsplit(" -> ").next().unwrap_or(p).to_string()).collect()
    };
    let mut rows: Vec<BranchRow> = listed(false)
        .lines()
        .filter_map(|line| {
            let mut parts = line.split('\x1f');
            let (full, name) = (parts.next()?, parts.next()?.to_string());
            let remote = full.starts_with("refs/remotes/");
            // The branch work starts from is not one to tidy away, nor the remote's pointer to it.
            if name.ends_with("/HEAD") || name == "origin" || name == base || base.strip_prefix("origin/") == Some(name.as_str()) {
                return None;
            }
            let held = (!remote).then(|| held.get(&name).cloned()).flatten();
            let from = held.as_deref().filter(|_| detail).and_then(|path| crate::workspace::side::made_by_agent(path, &paths));
            Some(BranchRow {
                merged: merged.contains(full),
                ahead: ahead.get(full).copied(),
                changed: Vec::new(),
                agent: from.is_some(),
                about: held.as_deref().zip(from).and_then(|(path, from)| crate::workspace::side::subagent(path, from.as_deref().or(paths.first().map(PathBuf::as_path))?)?.about),
                held,
                when: parts.next()?.to_string(),
                subject: parts.next().unwrap_or_default().to_string(),
                name,
                remote,
            })
        })
        .collect();
    if detail {
        // A few at a time: each worktree's status is a process of its own.
        let mut pending: Vec<&mut BranchRow> = rows.iter_mut().filter(|r| r.held.is_some()).collect();
        for chunk in pending.chunks_mut(8) {
            std::thread::scope(|scope| {
                for row in chunk.iter_mut() {
                    scope.spawn(|| row.changed = row.held.as_deref().map(changed).unwrap_or_default());
                }
            });
        }
    }
    rows
}

/// Deletes a branch: here, or on its remote (`origin/x` is told to drop
/// `x`). One not merged goes only with `force`.
pub fn delete_branch(root: &Path, branch: &BranchRow, force: bool) -> Result<String, String> {
    if branch.remote {
        let (remote, name) = branch.name.split_once('/').ok_or("not a remote branch")?;
        git_said(root, &["push", remote, "--delete", name])?;
    } else {
        git_said(root, &["branch", if force { "-D" } else { "-d" }, &branch.name])?;
    }
    Ok(format!("Deleted {}", branch.name))
}

/// A worktree for a branch there is already, next to the repository
/// where a new task's would be: the app then shows it as a task. A remote
/// branch gets a local one that follows it.
pub fn branch_worktree(root: &Path, branch: &BranchRow, copy_env: bool) -> Result<PathBuf, String> {
    let repo = main_worktree(root).ok_or("not a git repository")?;
    let local = if branch.remote { branch.name.split_once('/').map_or(branch.name.as_str(), |(_, name)| name) } else { branch.name.as_str() };
    let dir = task_worktree_dir(&repo, local);
    if dir.exists() {
        return Err(format!("{} already exists", dir.display()));
    }
    let dir_s = dir.to_string_lossy().into_owned();
    let known = git(&repo, &["rev-parse", "--verify", "-q", &format!("refs/heads/{local}")]).is_some_and(|hash| !hash.trim().is_empty());
    if branch.remote && !known {
        git_ok(&repo, &["worktree", "add", "--track", "-b", local, &dir_s, &branch.name])?;
    } else {
        git_ok(&repo, &["worktree", "add", &dir_s, local])?;
    }
    if copy_env {
        copy_env_files(&repo, &dir);
    }
    Ok(dir)
}

/// A worktree on a colleague's request: its head fetched from where the
/// requests are (`upstream`, else `origin`) into a local branch of its
/// name, which a branch of that name here already is used as it is. One
/// of this repository's own branches follows it on origin; a fork's has
/// nothing to push to.
pub fn request_worktree(repo: &Path, kind: crate::integrations::Kind, number: u64, head: &str, cross: bool, copy_env: bool) -> Result<(PathBuf, String), String> {
    let remote = ["upstream", "origin"].into_iter().find(|r| git(repo, &["remote", "get-url", r]).is_some()).ok_or("no remote named origin or upstream")?;
    // The request's head as it is now, whatever a branch of its name here holds.
    let refspec = match kind {
        crate::integrations::Kind::GitLab => format!("refs/merge-requests/{number}/head"),
        _ => format!("refs/pull/{number}/head"),
    };
    // Into a ref of its own: FETCH_HEAD is any fetch's, one running beside this too.
    let fetched = format!("refs/ideae/request-{number}");
    git_ok(repo, &["fetch", "--quiet", remote, &format!("+{refspec}:{fetched}")])?;
    let tip = git(repo, &["rev-parse", "--verify", "-q", &fetched]).map(|h| h.trim().to_string()).filter(|h| !h.is_empty());
    let _ = git_ok(repo, &["update-ref", "-d", &fetched]);
    let tip = tip.ok_or("the request's head was not fetched")?;
    let has = |name: &str| git(repo, &["rev-parse", "--verify", "-q", &format!("refs/heads/{name}")]).is_some_and(|h| !h.trim().is_empty());
    // A branch here only behind the request's head is moved on to it; one of
    // other commits (an older copy, someone else's of that name) is left alone.
    let behind = |name: &str| git_ok(repo, &["merge-base", "--is-ancestor", &format!("refs/heads/{name}"), &tip]).is_ok();
    let own = format!("request-{number}");
    let named = !head.is_empty() && head != "main" && head != "master";
    let local = if named && (!has(head) || behind(head)) { head.to_string() } else { own.clone() };
    if has(&local) && !behind(&local) {
        return Err(format!("{local} here has commits the request does not: delete or rename it first"));
    }
    let dir = task_worktree_dir(repo, &local);
    if crate::hostfs::stat(&dir).is_ok() {
        return Err(format!("{} already exists", crate::hosts::there(&dir).display()));
    }
    git_ok(repo, &["branch", "-f", &local, &tip])?;
    let dir_s = crate::hosts::there(&dir).to_string_lossy().into_owned();
    git_ok(repo, &["worktree", "add", &dir_s, &local])?;
    if !cross && local == head && git_ok(repo, &["fetch", "--quiet", "origin", head]).is_ok() {
        let _ = git_ok(repo, &["branch", &format!("--set-upstream-to=origin/{head}"), &local]);
    }
    if copy_env {
        copy_env_files(repo, &dir);
    }
    Ok((dir, local))
}

/// What the worktree can be compared with: branches, tags, the latest
/// commits. Each as git names it, and what it is.
pub fn refs(root: &Path) -> Vec<(String, String)> {
    let listed = |args: &[&str]| git(root, args).unwrap_or_default();
    let named = listed(&["for-each-ref", "--sort=-committerdate", "--format=%(refname)%1f%(refname:short)%1f%(committerdate:relative)%1f%(subject)", "refs/heads", "refs/remotes", "refs/tags"]);
    let mut found: Vec<(String, String)> = named
        .lines()
        .filter_map(|line| {
            let mut parts = line.split('\x1f');
            let (full, short, when, subject) = (parts.next()?, parts.next()?, parts.next()?, parts.next().unwrap_or_default());
            let kind = if full.starts_with("refs/tags") { "tag" } else if full.starts_with("refs/remotes") { "remote branch" } else { "branch" };
            (!short.ends_with("/HEAD") && short != "origin").then(|| (short.to_string(), format!("{kind} · {when} · {subject}")))
        })
        .collect();
    let commits = listed(&["log", "-60", "--format=%h%x1f%cr%x1f%s"]);
    found.extend(commits.lines().filter_map(|line| {
        let mut parts = line.split('\x1f');
        Some((parts.next()?.to_string(), format!("commit · {} · {}", parts.next()?, parts.next().unwrap_or_default())))
    }));
    found
}

/// The worktree against `rev`, all of it or the one file: what is here
/// that the commit, tag or branch does not have.
/// What a branch checked out in another worktree has done since it left
/// this one's HEAD, with what is not committed there yet (an agent's work in
/// progress): the patch and the commit it starts from. None for any other `rev`.
pub fn work_of(root: &Path, rev: &str, file: Option<&str>) -> Option<(String, String)> {
    let here = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let there = worktrees(root).into_iter().find(|w| w.branch == rev && w.path.canonicalize().unwrap_or_else(|_| w.path.clone()) != here)?;
    let now = worktree_snapshot(&there.path, true)?;
    let now = if now == "HEAD" { rev.to_string() } else { now };
    let base = git(root, &["merge-base", "HEAD", rev])?.trim().to_string();
    let mut args = vec!["diff", base.as_str(), now.as_str()];
    args.extend(diff_args());
    if let Some(file) = file {
        args.extend(["--", file]);
    }
    Some((git(root, &args)?, base))
}

/// Where the worktree's text of each of `paths` differs from HEAD's: each
/// change as `git diff -U0` heads it, [old start, old count, new start, new
/// count]. A file not changed is not in it.
pub fn line_changes(root: &Path, paths: &[String]) -> std::collections::HashMap<String, Vec<[u32; 4]>> {
    // The patch is parsed: its prefixes, its lines and its renames as asked, whatever the user's git shows; no
    // whitespace left out, the lines counted are the file's. After DIFF_ARGS' three lines around: the last counts.
    // Each change a hunk of its own (`diff.interHunkContext` would join near ones, the lines between taken for
    // changed), and a file an attribute calls binary read as text.
    let mut args = vec!["--literal-pathspecs", "diff"];
    args.extend_from_slice(DIFF_ARGS);
    args.extend(["-U0", "--inter-hunk-context=0", "--text", "HEAD", "--"]);
    args.extend(paths.iter().map(String::as_str));
    parse_line_changes(&git(root, &args).unwrap_or_default())
}

pub(super) fn parse_line_changes(patch: &str) -> std::collections::HashMap<String, Vec<[u32; 4]>> {
    let mut found: std::collections::HashMap<String, Vec<[u32; 4]>> = std::collections::HashMap::new();
    let (mut old_path, mut path) = (None::<&str>, None::<String>);
    for line in patch.lines() {
        // A name with a space ends with a tab there.
        if let Some(rest) = line.strip_prefix("--- ") {
            old_path = rest.trim_end_matches('\t').strip_prefix("a/");
        } else if let Some(rest) = line.strip_prefix("+++ ") {
            // A file removed here is named on the old side only.
            path = rest.trim_end_matches('\t').strip_prefix("b/").or(old_path).map(str::to_string);
        } else if let (Some(head), Some(path)) = (line.strip_prefix("@@ -"), &path) {
            let Some((ranges, _)) = head.split_once(" @@") else { continue };
            let Some((old, new)) = ranges.split_once(" +") else { continue };
            let range = |r: &str| -> Option<(u32, u32)> {
                match r.split_once(',') {
                    Some((start, count)) => Some((start.parse().ok()?, count.parse().ok()?)),
                    None => Some((r.parse().ok()?, 1)),
                }
            };
            if let (Some((a, b)), Some((c, d))) = (range(old), range(new)) {
                found.entry(path.clone()).or_default().push([a, b, c, d]);
            }
        }
    }
    found
}

pub fn diff_against(root: &Path, rev: &str, file: Option<&str>) -> String {
    let mut args = vec!["diff", rev];
    args.extend(diff_args());
    if let Some(file) = file {
        args.extend(["--", file]);
    }
    git(root, &args).unwrap_or_default()
}

pub fn branches(root: &Path) -> Vec<String> {
    git(root, &["for-each-ref", "--sort=-committerdate", "--format=%(refname:short)", "refs/heads", "refs/remotes"])
        .unwrap_or_default()
        .lines()
        .map(str::trim)
        .filter(|b| !b.is_empty() && !b.ends_with("/HEAD") && *b != "origin")
        .map(str::to_string)
        .collect()
}
