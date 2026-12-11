//! Who wrote each line, and when.

use super::*;

#[derive(Clone, Debug)]
pub struct BlameLine {
    pub hash: String,
    pub author: String,
    /// Unix seconds.
    pub time: i64,
    pub summary: String,
}

impl BlameLine {
    pub fn uncommitted(&self) -> bool {
        self.hash.bytes().all(|b| b == b'0')
    }
}

/// Who last changed each line (index 0 is line 1), by `git blame --porcelain`.
pub fn blame(root: &Path, file: &Path) -> Vec<Option<std::sync::Arc<BlameLine>>> {
    // Whitespace and line endings are no change of who wrote a line.
    let mut args = vec!["blame", "--porcelain", "-w"];
    // Commits that only reformatted, as GitHub's blame leaves them out.
    if crate::hostfs::stat(&root.join(".git-blame-ignore-revs")).is_ok_and(|s| s.file) {
        args.extend(["--ignore-revs-file", ".git-blame-ignore-revs"]);
    }
    // A remote task's file by its place in the worktree: its key is no path there.
    let file = if crate::hosts::is_remote(root) { file.strip_prefix(root).unwrap_or(file) } else { file };
    let file = file.to_string_lossy();
    args.extend(["--", &file]);
    let Some(out) = git(root, &args) else {
        return Vec::new();
    };
    // A commit is told once and shared by its lines: a file has thousands
    // of lines and a handful of commits.
    let mut index: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
    let mut commits: Vec<BlameLine> = Vec::new();
    let mut lines: Vec<Option<usize>> = Vec::new();
    let mut current: Option<(usize, usize)> = None;
    for line in out.lines() {
        if line.starts_with('\t') {
            if let Some((commit, final_line)) = current.take() {
                if final_line > 0 {
                    if lines.len() < final_line {
                        lines.resize(final_line, None);
                    }
                    lines[final_line - 1] = Some(commit);
                }
            }
            continue;
        }
        let mut parts = line.split(' ');
        let first = parts.next().unwrap_or_default();
        if first.len() == 40 && first.bytes().all(|b| b.is_ascii_hexdigit()) {
            let final_line = parts.nth(1).and_then(|n| n.parse().ok()).unwrap_or(0);
            let commit = *index.entry(first).or_insert_with(|| {
                commits.push(BlameLine { hash: first.to_string(), author: String::new(), time: 0, summary: String::new() });
                commits.len() - 1
            });
            current = Some((commit, final_line));
            continue;
        }
        let Some(entry) = current.and_then(|(commit, _)| commits.get_mut(commit)) else { continue };
        let rest = line.split_once(' ').map(|(_, r)| r).unwrap_or_default();
        match first {
            "author" => entry.author = rest.to_string(),
            "author-time" => entry.time = rest.parse().unwrap_or(0),
            "summary" => entry.summary = rest.to_string(),
            _ => {}
        }
    }
    let commits: Vec<std::sync::Arc<BlameLine>> = commits.into_iter().map(std::sync::Arc::new).collect();
    lines.into_iter().map(|commit| commit.map(|commit| commits[commit].clone())).collect()
}

/// One commit's list entry, for a commit outside the loaded history.
pub fn commit_info(root: &Path, hash: &str) -> Option<Commit> {
    let out = git(root, &["log", "-1", "--format=%H%x1f%h%x1f%an%x1f%at%x1f%s%x1f%P", hash])?;
    let mut fields = out.trim_end().split('\x1f');
    Some(Commit {
        hash: fields.next().filter(|h| !h.is_empty())?.to_string(),
        short: fields.next()?.to_string(),
        author: fields.next()?.to_string(),
        time: fields.next()?.trim().parse().unwrap_or(0),
        date: String::new(),
        subject: fields.next().unwrap_or_default().to_string(),
        refs: String::new(),
        merge: fields.next().is_some_and(|parents| parents.split_whitespace().count() > 1),
    }.dated())
}

/// "3 days ago" for a unix time.
pub fn ago(time: i64) -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    let secs = (now - time).max(0);
    let (n, unit) = match secs {
        s if s < 60 => return "just now".into(),
        s if s < 3600 => (s / 60, "minute"),
        s if s < 86400 => (s / 3600, "hour"),
        s if s < 86400 * 30 => (s / 86400, "day"),
        s if s < 86400 * 365 => (s / (86400 * 30), "month"),
        s => (s / (86400 * 365), "year"),
    };
    format!("{n} {unit}{} ago", if n == 1 { "" } else { "s" })
}
