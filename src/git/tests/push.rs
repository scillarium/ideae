use super::{RebaseError, head_pushed, keep_reason, pull_and_push, push, push_or_tell, push_overwrite, push_refused, git_said};
use std::path::{Path, PathBuf};

#[test]
fn pushed_is_on_the_upstream_or_the_base() {
    assert!(head_pushed(true, 0, true, 3), "in the upstream");
    assert!(!head_pushed(true, 1, true, 0), "a commit not pushed");
    assert!(!head_pushed(false, 0, true, 2), "never published");
    assert!(head_pushed(false, 0, true, 0), "a new branch at its base: that commit is the base's");
    assert!(!head_pushed(false, 0, false, 0), "no remote at all");
}

#[test]
fn refusals_told_from_other_failures() {
    let behind = "To ../remote.git\n ! [rejected]        feature -> feature (non-fast-forward)\nerror: failed to push some refs to '../remote.git'\nhint: Updates were rejected because the tip of your current branch is behind";
    let fetch_first = "To ../remote.git\n ! [rejected]        main -> main (fetch first)\nerror: failed to push some refs";
    let stale = " ! [rejected]        feature -> feature (stale info)\nerror: failed to push some refs";
    assert!(push_refused(behind) && push_refused(fetch_first) && push_refused(stale));
    let hook = " ! [remote rejected] feature -> feature (pre-receive hook declined)\nerror: failed to push some refs";
    let auth = "fatal: Authentication failed for 'https://example.com/repo.git/'";
    let protected = " ! [remote rejected] main -> main (protected branch hook declined)";
    assert!(!push_refused(hook) && !push_refused(auth) && !push_refused(protected));
}

#[test]
fn what_is_not_overwritten() {
    let mine = [("Me".to_string(), "me@example.com".to_string())];
    let theirs = [("Me".to_string(), "ME@example.com".to_string()), ("Other".to_string(), "other@example.com".to_string())];
    assert!(keep_reason("main", Some("develop"), &mine, Some("me@example.com")).is_some());
    assert!(keep_reason("develop", Some("develop"), &mine, Some("me@example.com")).is_some());
    assert_eq!(keep_reason("feature", Some("main"), &mine, Some("me@example.com")), None);
    assert_eq!(keep_reason("feature", Some("main"), &theirs, Some("me@example.com")).as_deref(), Some("the remote has commits by Other"));
}

fn git(dir: &Path, args: &[&str]) -> String {
    git_said(dir, args).unwrap_or_else(|e| panic!("git {args:?}: {e}"))
}

fn commit(dir: &Path, file: &str, text: &str, who: &str) {
    std::fs::write(dir.join(file), text).unwrap();
    git(dir, &["add", file]);
    git(dir, &["-c", &format!("user.name={who}"), "-c", &format!("user.email={who}@example.com"), "commit", "-qm", &format!("{file} by {who}")]);
}

/// A remote, a clone of it here and one elsewhere, both on `feature`.
fn two_clones(name: &str) -> (PathBuf, PathBuf, PathBuf) {
    let top = std::env::temp_dir().join(format!("ideae-push-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&top);
    std::fs::create_dir_all(&top).unwrap();
    let (here, there) = (top.join("here"), top.join("there"));
    git(&top, &["init", "-q", "--bare", "-b", "main", "remote.git"]);
    // As the clone is made: set after it, Windows' CRLF checkout looks changed.
    git(&top, &["clone", "-q", "-c", "core.autocrlf=false", "remote.git", "here"]);
    git(&here, &["config", "user.email", "me@example.com"]);
    git(&here, &["config", "user.name", "me"]);
    git(&here, &["checkout", "-qb", "main"]);
    commit(&here, "a.txt", "one\n", "me");
    git(&here, &["push", "-q", "-u", "origin", "main"]);
    git(&here, &["checkout", "-qb", "feature"]);
    commit(&here, "b.txt", "mine\n", "me");
    git(&here, &["push", "-q", "-u", "origin", "feature"]);
    git(&top, &["clone", "-q", "-c", "core.autocrlf=false", "-b", "feature", "remote.git", "there"]);
    (top, here, there)
}

#[test]
fn a_refused_push_is_pulled_and_pushed() {
    let (top, here, there) = two_clones("pull");
    commit(&there, "c.txt", "theirs\n", "other");
    git(&there, &["push", "-q"]);
    commit(&here, "d.txt", "more\n", "me");
    let Err(Ok(told)) = push_or_tell(&here, true) else { panic!("not told as diverged") };
    assert_eq!(told.target.tracking(), "origin/feature");
    assert_eq!(told.theirs.len(), 1);
    assert_eq!(told.keep.as_deref(), Some("the remote has commits by other"));
    assert!(push_overwrite(&here, &told).is_err(), "others' commits are not overwritten");
    pull_and_push(&here, true).unwrap();
    assert_eq!(git(&here, &["rev-parse", "HEAD"]), git(&here, &["rev-parse", "origin/feature"]));
    assert!(here.join("c.txt").exists());
    std::fs::remove_dir_all(&top).unwrap();
}

#[test]
fn a_conflict_leaves_the_branch_as_it_was() {
    let (top, here, there) = two_clones("conflict");
    commit(&there, "b.txt", "theirs\n", "me");
    git(&there, &["push", "-q"]);
    commit(&here, "b.txt", "mine again\n", "me");
    let before = git(&here, &["rev-parse", "HEAD"]);
    assert!(push(&here, true).is_err());
    match pull_and_push(&here, true) {
        Err(RebaseError::Conflicts(files)) => assert_eq!(files, ["b.txt"]),
        other => panic!("{other:?}"),
    }
    assert_eq!(git(&here, &["rev-parse", "HEAD"]), before);
    assert!(!here.join(".git/rebase-merge").exists() && !here.join(".git/rebase-apply").exists());
    std::fs::remove_dir_all(&top).unwrap();
}

#[test]
fn a_rebased_branch_of_ones_own_is_overwritten_with_a_lease() {
    let (top, here, there) = two_clones("overwrite");
    // Pushed from elsewhere by the same person, then this branch rewritten.
    commit(&there, "c.txt", "old try\n", "me");
    git(&there, &["push", "-q"]);
    git(&here, &["commit", "-q", "--amend", "-m", "b.txt, reworded"]);
    let Err(Ok(told)) = push_or_tell(&here, true) else { panic!("not told as diverged") };
    assert_eq!(told.keep, None);
    // The remote moves after it was shown: the lease keeps it.
    commit(&there, "e.txt", "later\n", "me");
    git(&there, &["push", "-q"]);
    assert!(push_overwrite(&here, &told).is_err(), "moved since it was shown");
    let Err(Ok(told)) = push_or_tell(&here, true) else { panic!("not told as diverged") };
    push_overwrite(&here, &told).unwrap();
    assert_eq!(git(&here, &["rev-parse", "HEAD"]), git(&top.join("remote.git"), &["rev-parse", "feature"]));
    std::fs::remove_dir_all(&top).unwrap();
}

#[test]
fn the_main_branch_is_not_overwritten() {
    let (top, here, there) = two_clones("main");
    git(&there, &["checkout", "-q", "main"]);
    commit(&there, "c.txt", "theirs\n", "me");
    git(&there, &["push", "-q"]);
    git(&here, &["checkout", "-q", "main"]);
    commit(&here, "d.txt", "mine\n", "me");
    let Err(Ok(told)) = push_or_tell(&here, true) else { panic!("not told as diverged") };
    assert!(told.keep.as_deref().is_some_and(|why| why.contains("main branch")));
    std::fs::remove_dir_all(&top).unwrap();
}
