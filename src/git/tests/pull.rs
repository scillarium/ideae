use super::{commit_worktree, history, replay_commit, HistoryQuery, RebaseError, branch_rows, branch_worktree, delete_branch, between, conflict_marked, diff_against, hunks, pull_conflicts, pull_safe, refresh, refs, stash, stash_apply, stash_drop, stash_patch, working_patch, Known};
use std::{path::Path, process::Command};

fn sh(dir: &Path, script: &str) {
    let ok = Command::new("bash").arg("-ec").arg(script).current_dir(dir).status().unwrap().success();
    assert!(ok, "{script}");
}

fn setup(name: &str) -> std::path::PathBuf {
    let base = std::env::temp_dir().join(format!("ideae-pull-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    sh(&base, "git init -q --bare -b main remote.git
            git clone -q remote.git a 2>/dev/null; cd a; git config user.email t@t; git config user.name t
            printf 'one\\ntwo\\nthree\\n' > f.txt; git add f.txt; git commit -qm base; git push -q origin main
            cd ..; git clone -q remote.git b; cd b; git config user.email t@t; git config user.name t");
    base
}

/// No repository is made of the home folder, a folder holding it or a disk, asked or not, the home as it is on
/// disk; one in another version control's folder only when asked. No git init is tried: none would be in a
/// real home if the refusal went.
#[test]
fn a_home_folder_is_no_repository() {
    let base = setup("init-refused");
    let home = base.join("real").join("me");
    std::fs::create_dir_all(&home).unwrap();
    std::os::unix::fs::symlink(base.join("real"), base.join("link")).unwrap();
    let refused = |root: &Path, home: &Path| super::refused_among(root, [home.to_path_buf()]);
    assert!(refused(&home, &home).is_some_and(|why| why.contains("your home folder,")));
    assert!(refused(&home, &base.join("link/me")).is_some(), "a home through a link");
    assert!(refused(&base.join("link/me"), &home).is_some(), "a root through a link");
    assert!(refused(&base.join("real"), &home).is_some_and(|why| why.contains("holding")));
    assert!(refused(&base.join("b"), &home).is_none() && refused(&home.join("work"), &home).is_none());
    assert!(refused(Path::new("/"), &home).is_some_and(|why| why.contains("disk's root")));
    let inside = base.join("b").join("sub");
    std::fs::create_dir_all(&inside).unwrap();
    assert!(super::init_refused(&inside).is_none() && !super::may_init(&inside), "by hand only");
    if let Some(home) = std::env::var_os("HOME").filter(|home| !home.is_empty()) {
        assert!(super::init_refused(Path::new(&home)).is_some() && !super::may_init(Path::new(&home)));
    }
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn a_folder_becomes_a_repository_tasks_can_start_from() {
    let dir = std::env::temp_dir().join(format!("ideae-adopt-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("plain/node_modules")).unwrap();
    std::fs::create_dir_all(dir.join("svn/.svn")).unwrap();
    sh(&dir, "echo 1 > plain/dump.sql; echo 2 > plain/node_modules/i.js");
    assert!(!super::adopt(&dir.join("svn")));
    assert!(!dir.join("svn/.git").exists());
    sh(&dir, "mkdir -p svn/inner p4/inner; echo P4PORT=x > p4/.p4config");
    for inside in ["svn/inner", "p4", "p4/inner"] {
        assert!(!super::adopt(&dir.join(inside)), "{inside}");
        assert!(!dir.join(inside).join(".git").exists(), "{inside}");
    }
    let plain = dir.join("plain");
    assert!(!super::adopt(&plain), "no commit yet, no worktree");
    assert!(super::is_repository(&plain));
    assert_eq!(super::git(&plain, &["ls-files"]).unwrap(), "");
    assert_eq!(super::git(&plain, &["status", "--porcelain"]).unwrap().trim(), "?? dump.sql");
    sh(&plain, "git add -A; git -c user.name=t -c user.email=t@t commit -qm first");
    assert!(super::adopt(&plain));
    let task = dir.join("task");
    super::git_ok(&plain, &["worktree", "add", "-q", "-b", "t", &task.to_string_lossy(), "HEAD"]).unwrap();
    assert!(task.join("dump.sql").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

/// A review's branch is fetched alone, for what a colleague pushed
/// since to show as behind; a branch following nothing is left alone.
#[test]
fn a_branch_s_upstream_is_fetched_alone() {
    let base = setup("fetch-upstream");
    let b = base.join("b");
    sh(&b, "cd ../a; git checkout -q -b DEV-1; echo x > x.txt; git add x.txt; git commit -qm one; git push -q origin DEV-1 2>/dev/null
            cd ../b; git fetch -q; git checkout -q --track origin/DEV-1
            cd ../a; echo y > y.txt; git add y.txt; git commit -qm two; git push -q origin DEV-1 2>/dev/null");
    let behind = || super::git(&b, &["rev-list", "--count", "HEAD..@{u}"]).map(|n| n.trim().to_string());
    assert_eq!(behind().as_deref(), Some("0"));
    super::fetch_upstream(&b).unwrap();
    assert_eq!(behind().as_deref(), Some("1"), "the colleague's new commit");
    sh(&b, "git checkout -q -b local");
    assert!(super::fetch_upstream(&b).is_ok(), "nothing to fetch");
    let _ = std::fs::remove_dir_all(&base);
}

/// A review brought up to its branch after the colleague amended and
/// force-pushed, or dropped a commit: on their commits as they are now,
/// none of the old ones back. Commits of your own are rebased as Pull does.
#[test]
fn a_review_follows_a_force_push() {
    let base = setup("follow-upstream");
    let b = base.join("b");
    let at = |rev: &str| super::git(&b, &["rev-parse", rev]).map(|h| h.trim().to_string());
    sh(&b, "cd ../a; git checkout -q -b DEV-2; echo x > x.txt; echo d > dbg.txt; git add .; git commit -qm one; git push -q origin DEV-2 2>/dev/null
            cd ../b; git fetch -q; git checkout -q --track origin/DEV-2
            cd ../a; echo y > x.txt; git rm -q dbg.txt; git commit -q --amend -am amended; git push -q -f origin DEV-2 2>/dev/null");
    let (old, new) = super::follow_upstream(&b).unwrap();
    assert_ne!(old, new);
    assert_eq!(at("HEAD"), at("@{u}"), "on the amended commit");
    assert!(!b.join("dbg.txt").exists() && std::fs::read_to_string(b.join("x.txt")).unwrap() == "y\n", "nothing of the old one back");
    // Yours on top: rebased onto what came, kept.
    sh(&b, "echo n > note.txt; git add note.txt; git commit -qm mine
            cd ../a; echo z > z.txt; git add z.txt; git commit -qm more; git push -q origin DEV-2 2>/dev/null");
    super::follow_upstream(&b).unwrap();
    assert!(b.join("note.txt").is_file() && b.join("z.txt").is_file(), "yours rebased onto theirs");
    assert_eq!(super::git(&b, &["rev-list", "--count", "@{u}..HEAD"]).map(|n| n.trim().to_string()).as_deref(), Some("1"));
    let _ = std::fs::remove_dir_all(&base);
}

/// A review read to a commit: what came since is the diff after it, the
/// mark the branch's, a ref of the repository, kept through a force-push
/// that dropped the commit and following a rename of the branch.
#[test]
fn a_review_is_read_to_its_mark() {
    let base = setup("since-review");
    let b = base.join("b");
    let at = |rev: &str| super::git(&b, &["rev-parse", rev]).map(|h| h.trim().to_string());
    let files = |patch: &str| patch.lines().filter_map(|l| l.strip_prefix("+++ b/")).map(str::to_string).collect::<Vec<_>>();
    let since_review = |root: &Path| super::since_review(root, Some("origin/main")).map(|since| since.map(|s| (s.mark, s.patch)));
    sh(&b, "cd ../a; git checkout -q -b DEV-5; echo one > one.txt; git add .; git commit -qm one; git push -q origin DEV-5 2>/dev/null
            cd ../b; git fetch -q; git checkout -q --track origin/DEV-5");
    assert_eq!(since_review(&b), Ok(None), "never marked");
    // Review again's: where there is none, the commit the branch was on.
    super::mark_reviewed(&b, "HEAD", true).unwrap();
    let read_to = at("HEAD");
    assert_eq!(since_review(&b).map(|since| since.map(|(mark, patch)| (Some(mark), patch.is_empty()))), Ok(Some((read_to.clone(), true))), "nothing new");
    sh(&b, "cd ../a; echo two > two.txt; git add .; git commit -qm two; git push -q origin DEV-5 2>/dev/null");
    super::follow_upstream(&b).unwrap();
    let (_, patch) = since_review(&b).unwrap().unwrap();
    assert_eq!(files(&patch), ["two.txt"], "what came, not the branch's first commit");
    // Marked only where it was not: Review again leaves a mark there is.
    super::mark_reviewed(&b, "HEAD", true).unwrap();
    assert_eq!(since_review(&b).unwrap().map(|(mark, _)| Some(mark)), Some(read_to.clone()));
    // The branch's: a worktree on no branch has none.
    sh(&b, "git worktree add -q ../w HEAD 2>/dev/null");
    assert_eq!(since_review(&base.join("w")), Ok(None), "the mark is the branch's");
    // Of the repository, not of the worktree: a gc from another one keeps its commit.
    assert!(super::git(&b, &["for-each-ref", "--format=%(refname)", "refs/ideae/checkpoints/reviewed-DEV-5/"]).is_some_and(|refs| refs.trim() == "refs/ideae/checkpoints/reviewed-DEV-5/mark"));
    // Each branch a name of its own: none shared by `a/b` and `a-b`.
    let names: std::collections::HashSet<String> = ["a/b", "a-b", "a%2Fb", "a%b"].into_iter().map(super::reviewed_thread).collect();
    assert_eq!(names.len(), 4);
    // Amended and force-pushed: the commit read to is kept, what changed since is told.
    sh(&b, "cd ../a; git reset -q --hard HEAD~1; echo ONE > one.txt; git commit -q --amend -am one; git push -q -f origin DEV-5 2>/dev/null");
    super::follow_upstream(&b).unwrap();
    let (mark, patch) = since_review(&b).unwrap().unwrap();
    assert_eq!((Some(mark), files(&patch)), (read_to, vec!["one.txt".to_string()]), "the old commit kept by the mark");
    super::mark_reviewed(&b, "HEAD", false).unwrap();
    assert!(since_review(&b).unwrap().is_some_and(|(mark, patch)| Some(mark) == at("HEAD") && patch.is_empty()), "read to here");
    // The branch renamed, its mark with it.
    sh(&b, "git branch -m DEV-5 DEV-5_renamed");
    assert_eq!(since_review(&b), Ok(None), "a name of its own");
    super::rename_review_mark(&b, "DEV-5", "DEV-5_renamed");
    assert_eq!(since_review(&b).unwrap().map(|(mark, _)| Some(mark)), Some(at("HEAD")), "followed");
    let _ = std::fs::remove_dir_all(&base);
}

/// A task's branch is compared with another task's first: those come
/// before the newer branches no task is on, its own and the checkout's
/// are not among them; a branch deleted is no commit any more.
#[test]
fn other_tasks_branches_come_first() {
    let base = setup("bases");
    let b = base.join("b");
    sh(&b, "git worktree add -q -b DEV-1 ../one; git worktree add -q -b DEV-2 ../two
            git branch tenant/old; git checkout -q -b tenant/new; echo n > n.txt; git add .; GIT_COMMITTER_DATE=2030-01-01T00:00:00 git commit -qm new; git checkout -q main");
    let (tasks, rest) = super::bases(&base.join("one"));
    assert_eq!(tasks, ["DEV-2"]);
    assert_eq!(rest.first().map(String::as_str), Some("tenant/new"), "the rest newest first: {rest:?}");
    assert!(rest.contains(&"DEV-1".to_string()) && rest.contains(&"main".to_string()) && rest.contains(&"origin/main".to_string()), "{rest:?}");
    assert!(super::is_commit(&b, "DEV-2"));
    sh(&b, "git worktree remove ../two; git branch -qD DEV-2");
    assert!(!super::is_commit(&b, "DEV-2"));
    // Typed so, an option: nothing asked of git.
    assert!(!super::is_commit(&b, "--independent") && super::fork_of(&b, "--independent").is_none() && super::fork_of(&b, "main").is_some());
    assert_eq!(super::bases(&base.join("one")).0, Vec::<String>::new());
    let _ = std::fs::remove_dir_all(&base);
}

/// What the branch's own line got after the mark is since, even merged in: a co-author's commit a merge-pull
/// brought, and all of it once the base holds the branch (the request merged).
#[test]
fn the_branch_s_own_merged_in_is_since() {
    let base = setup("since-own-merge");
    let b = base.join("b");
    let files = |patch: &str| patch.lines().filter_map(|l| l.strip_prefix("+++ b/")).map(str::to_string).collect::<Vec<_>>();
    let since = |b: &Path| files(&super::since_review(b, Some("origin/main")).unwrap().unwrap().patch);
    sh(&b, "git checkout -q -b DEV-7; echo mine > mine.txt; git add .; git commit -qm mine; git push -q -u origin DEV-7 2>/dev/null");
    super::mark_reviewed(&b, "HEAD", true).unwrap();
    sh(&b, "cd ../a; git fetch -q; git checkout -q --track origin/DEV-7; echo co > co.txt; git add .; git commit -qm co; git push -q origin DEV-7 2>/dev/null
            cd ../b; echo local > local.txt; git add .; git commit -qm local; git pull -q --no-rebase --no-edit origin DEV-7 2>/dev/null; git push -q origin DEV-7 2>/dev/null");
    assert_eq!(since(&b), ["co.txt", "local.txt"], "a merge-pull's: the branch's own");
    sh(&b, "cd ../a; git checkout -q main; git pull -q origin DEV-7 2>/dev/null; git push -q origin main 2>/dev/null; cd ../b; git fetch -q");
    assert_eq!(since(&b), ["co.txt", "local.txt"], "the base holding the branch");
    let _ = std::fs::remove_dir_all(&base);
}

/// Its request merged as it was read and the branch gone on, the base merged back in: what the base got since
/// is the base's.
#[test]
fn a_base_that_took_the_branch_at_the_mark_is_left_out() {
    let base = setup("since-taken-back");
    let b = base.join("b");
    let files = |patch: &str| patch.lines().filter_map(|l| l.strip_prefix("+++ b/")).map(str::to_string).collect::<Vec<_>>();
    sh(&b, "git checkout -q -b DEV-8; echo mine > mine.txt; git add .; git commit -qm mine; git push -q -u origin DEV-8 2>/dev/null");
    super::mark_reviewed(&b, "HEAD", true).unwrap();
    sh(&b, "cd ../a; git fetch -q; git merge -q --no-edit origin/DEV-8; echo later > later.txt; git add .; git commit -qm later; git push -q origin main 2>/dev/null
            cd ../b; echo next > next.txt; git add .; git commit -qm next; git fetch -q; git merge -q --no-edit origin/main");
    assert_eq!(files(&super::since_review(&b, Some("origin/main")).unwrap().unwrap().patch), ["next.txt"]);
    let _ = std::fs::remove_dir_all(&base);
}

/// What came since a review is the branch's own: what its base brought
/// (merged in or rebased onto) is not; another branch merged in is, and
/// how a conflict of a merge was resolved.
#[test]
fn what_a_branch_took_in_is_not_what_came_since() {
    let base = setup("since-taken-in");
    let b = base.join("b");
    let files = |patch: &str| patch.lines().filter_map(|l| l.strip_prefix("+++ b/")).map(str::to_string).collect::<Vec<_>>();
    let since = |b: &Path| files(&super::since_review(b, Some("origin/main")).unwrap().unwrap().patch);
    sh(&b, "git checkout -q -b DEV-6; echo mine > mine.txt; sed -i.bak 1s/one/ONE/ f.txt; rm f.txt.bak; git commit -qam f; git add .; git commit -qm mine");
    super::mark_reviewed(&b, "HEAD", true).unwrap();
    let mark = super::git(&b, &["rev-parse", "HEAD"]).unwrap().trim().to_string();
    sh(&b, "cd ../a; echo theirs > theirs.txt; git add .; git commit -qm theirs; git push -q origin main
            cd ../b; git fetch -q; git merge -q --no-edit origin/main; echo more >> mine.txt; git commit -qam more");
    assert_eq!(since(&b), ["mine.txt"], "main merged in is main's");
    // A file opened whole there is read from the same commit: main's lines are not the branch's either.
    let from = super::since_review(&b, Some("origin/main")).unwrap().unwrap().from;
    let whole = |from: &str| match super::whole_file_patch(&b, &[from, "HEAD"], &["theirs.txt"]) {
        Some(super::Whole::Patch(patch)) => patch,
        _ => panic!("theirs.txt whole"),
    };
    assert!(!whole(&from).contains("+theirs") && whole(&mark).contains("+theirs"));
    assert_eq!(super::git(&b, &["cat-file", "-t", &from]).unwrap().trim(), "tree", "no commit of git's own made for it");
    sh(&b, "git checkout -q -b other origin/main; echo other > other.txt; git add .; git commit -qm other; git checkout -q DEV-6; git merge -q --no-edit other");
    assert_eq!(since(&b), ["mine.txt", "other.txt"], "another branch merged in is the branch's, as its request shows it");
    assert_eq!(files(&super::since_review(&b, None).unwrap().unwrap().patch), ["mine.txt", "other.txt", "theirs.txt"], "no base: all of it after the mark");
    sh(&b, "cd ../a; sed -i.bak 1s/one/uno/ f.txt; rm f.txt.bak; git commit -qam uno; git push -q origin main
            cd ../b; git fetch -q; git merge -q --no-edit origin/main >/dev/null || true; printf 'ONE uno\\ntwo\\nthree\\n' > f.txt; git add f.txt; git commit -qm resolved");
    assert_eq!(since(&b), ["f.txt", "mine.txt", "other.txt"], "a conflict's resolution is the branch's");
    sh(&b, &format!("cd ../a; echo later > later.txt; git add .; git commit -qm later; git push -q origin main
            cd ../b; git fetch -q; git reset -q --hard {mark}; git rebase -q origin/main 2>/dev/null || (printf 'ONE uno\\ntwo\\nthree\\n' > f.txt; git add f.txt; GIT_EDITOR=true git rebase --continue >/dev/null)
            echo again >> mine.txt; git commit -qam again"));
    assert!(!super::git(&b, &["log", "--format=%H"]).unwrap().contains(&mark), "rebased: the mark is not of the branch any more");
    assert_eq!(since(&b), ["f.txt", "mine.txt"], "rebased onto main: main's files are not the branch's");
    // Taken into main as it is (fast-forward): its own are still there, main's of then with them.
    sh(&b, "git push -q origin HEAD:main 2>/dev/null; git fetch -q");
    assert!(since(&b).contains(&"mine.txt".to_string()), "not nothing");
    let _ = std::fs::remove_dir_all(&base);
}

/// A review is of a branch there is: one gone from origin (merged and
/// deleted since it was listed) makes no empty branch of its name.
#[test]
fn a_review_of_a_branch_gone_is_refused() {
    let base = setup("review-gone");
    let b = base.join("b");
    let refused = super::review_worktree(&b, "DEV-3_gone", false).unwrap_err();
    assert!(refused.contains("not on origin"), "{refused}");
    assert!(!super::branch_exists(&b, "DEV-3_gone"), "no branch made");
    sh(&b, "cd ../a; git checkout -q -b DEV-4; git push -q origin DEV-4 2>/dev/null");
    let (dir, told) = super::review_worktree(&b, "DEV-4", false).unwrap();
    assert!(dir.is_dir() && told.is_none(), "on origin's, as a review is: nothing to tell");
    let _ = std::fs::remove_dir_all(&base);
}

/// A new task whose branch origin has starts from it, not from the base:
/// a second branch of its name could be pushed only over it. Asked of
/// origin, not of what was fetched; a branch of the name here is taken.
#[test]
fn a_new_task_starts_on_origin_s_branch_of_its_name() {
    let base = setup("origin-branch");
    let b = base.join("b");
    let upstream = |dir: &Path| super::git(dir, &["rev-parse", "--abbrev-ref", "@{u}"]).map(|u| u.trim().to_string());
    // Pushed after b last fetched.
    sh(&b, "cd ../a; git checkout -q -b DEV-7; echo x > t.txt; git add t.txt; git -c user.name=Someone -c user.email=someone@else commit -qm theirs; git push -q origin DEV-7 2>/dev/null");
    let (task, told) = super::new_task_worktree(&b, "DEV-7", "", false).unwrap();
    assert!(task.join("t.txt").is_file(), "its commits");
    assert_eq!(upstream(&task).as_deref(), Some("origin/DEV-7"), "and follows it");
    assert!(told.is_some_and(|t| t.contains("on origin already")));
    let listed = super::origin_branches(&b);
    assert!(listed.iter().any(|r| r.name == "DEV-7" && r.author == "Someone") && listed.iter().all(|r| r.name != "HEAD"), "{listed:?}");

    let (fresh, told) = super::new_task_worktree(&b, "DEV-8", "", false).unwrap();
    assert_eq!((told, upstream(&fresh)), (None, None), "none there: a new branch from the base, as ever");

    // Here, behind origin's: brought up to it.
    sh(&b, "git branch DEV-9; cd ../a; git checkout -q -b DEV-9 main; echo y > u.txt; git add u.txt; git commit -qm more; git push -q origin DEV-9 2>/dev/null");
    let (behind, told) = super::new_task_worktree(&b, "DEV-9", "", false).unwrap();
    assert!(behind.join("u.txt").is_file() && told.is_some_and(|t| t.contains("up to date")));
    assert_eq!(upstream(&behind).as_deref(), Some("origin/DEV-9"));
    // Here with a commit of its own: as it was.
    sh(&b, "git checkout -q -b DEV-10 main; echo w > w.txt; git add w.txt; git commit -qm mine; git checkout -q main
            cd ../a; git checkout -q -b DEV-10 main; echo z > v.txt; git add v.txt; git commit -qm theirs; git push -q origin DEV-10 2>/dev/null");
    let (own, told) = super::new_task_worktree(&b, "DEV-10", "", false).unwrap();
    assert!(own.join("w.txt").is_file() && !own.join("v.txt").exists());
    assert!(told.is_some_and(|t| t.contains("a commit that origin's has not")));
    // Here alone, no task on it: taken as it is.
    sh(&b, "git branch DEV-11");
    let (left, told) = super::new_task_worktree(&b, "DEV-11", "", false).unwrap();
    assert_eq!(super::git(&left, &["branch", "--show-current"]).map(|b| b.trim().to_string()).as_deref(), Some("DEV-11"));
    assert!(told.is_some_and(|t| t.contains("with no task")));
    assert!(super::new_task_worktree(&b, "DEV-11", "", false).is_err_and(|why| why.contains("already exists")), "its worktree is there");
    // An origin that does not answer: given up, as last fetched.
    let started = std::time::Instant::now();
    let silent = super::Git::new(&b, &["-c", "protocol.ext.allow=always", "ls-remote", "ext::sleep 3"]).within(std::time::Duration::from_millis(300)).text();
    assert!(started.elapsed() < std::time::Duration::from_secs(2), "given up in time");
    assert!(silent.as_ref().is_err_and(|e| e.contains("no answer")), "{silent:?}");
    // A clone of one branch fetches no other: origin's is taken all the same.
    sh(&base, "git clone -q --single-branch remote.git c");
    let (single, told) = super::new_task_worktree(&base.join("c"), "DEV-7", "", false).unwrap();
    assert!(single.join("t.txt").is_file() && told.is_some_and(|t| t.contains("on origin already")), "single-branch clone");
    let _ = std::fs::remove_dir_all(&base);
}

/// origin asked as New Task opens: Create starts from what it said,
/// main fetched as origin has it, a branch of the title's name found,
/// and nothing asked again while the answer stands.
#[test]
fn origin_asked_ahead_answers_create() {
    let base = setup("origin-ahead");
    let b = base.join("b");
    let head = |dir: &Path, rev: &str| super::git(dir, &["rev-parse", rev]).map(|s| s.trim().to_string());
    sh(&b, "cd ../a; echo m > m.txt; git add m.txt; git commit -qm moved; git push -q origin main 2>/dev/null
            git checkout -q -b DEV-20; echo d > d.txt; git add d.txt; git commit -qm d; git push -q origin DEV-20 2>/dev/null");
    super::ask_origin(&b);
    let (task, told) = super::new_task_worktree(&b, "DEV-21", "", false).unwrap();
    assert!(told.is_none() && task.join("m.txt").is_file(), "from main as origin has it now");
    let (theirs, told) = super::new_task_worktree(&b, "DEV-20", "", false).unwrap();
    assert!(theirs.join("d.txt").is_file() && told.is_some_and(|t| t.contains("on origin already")));
    // Moved since it was asked: the answer stands, origin is not asked again.
    sh(&b, "cd ../a; git checkout -q main; echo n > n.txt; git add n.txt; git commit -qm again; git push -q origin main 2>/dev/null");
    let (later, _) = super::new_task_worktree(&b, "DEV-22", "", false).unwrap();
    assert!(!later.join("n.txt").exists(), "as origin said a moment ago");
    assert_ne!(head(&b, "origin/main"), head(&base.join("a"), "main"));
    // An answer longer than a pipe holds is read while git writes it.
    let big = "x".repeat(300_000);
    std::fs::write(b.join("big.txt"), &big).unwrap();
    let blob = super::git(&b, &["hash-object", "-w", "big.txt"]).unwrap();
    assert_eq!(super::Git::new(&b, &["cat-file", "-p", blob.trim()]).within(std::time::Duration::from_secs(5)).text().map(|o| o.len()), Ok(big.len()));
    // A fetch of all of origin is an answer as good.
    super::fetch_all(&b).unwrap();
    let (fetched, _) = super::new_task_worktree(&b, "DEV-23", "", false).unwrap();
    assert!(fetched.join("n.txt").is_file());
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn a_folder_without_git_lists_its_files() {
    let dir = std::env::temp_dir().join(format!("ideae-plain-folder-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    sh(&dir, "mkdir -p sub/empty .svn node_modules/pkg; echo 0 > .svn/entries; echo 6 > node_modules/pkg/i.js; echo 1 > dump.sql; echo 2 > sub/b.sql; echo 3 > .env; echo 4 > .DS_Store; echo skipped.log > .gitignore; echo 5 > skipped.log");
    let mut known = Known::default();
    let read = refresh(&dir, None, false, &mut known);
    assert!(!read.failed);
    assert_eq!(*read.files, [".env", ".gitignore", "dump.sql", "sub/b.sql"]);
    assert_eq!(read.ignored.as_deref().unwrap(), ["node_modules/"]);
    assert!(read.watch.0.contains(&dir.join("sub/empty")));
    assert!(!read.watch.0.iter().any(|watched| watched.starts_with(dir.join("node_modules"))));
    let again = refresh(&dir, None, false, &mut known);
    assert!(std::sync::Arc::ptr_eq(&read.files, &again.files));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn fast_forward_keeps_local_edits() {
    let base = setup("ff");
    sh(&base, "cd a; printf 'one\\ntwo\\nthree\\nfour\\n' > f.txt; git commit -qam up; git push -q origin main
            cd ../b; echo note > untracked.txt; printf 'ONE\\ntwo\\nthree\\n' > f.txt");
    assert_eq!(pull_conflicts(&base.join("b")), Some(Vec::new()), "the lines written here are not the ones that come");
    let out = pull_safe(&base.join("b")).unwrap();
    assert!(out.starts_with("Fast-forwarded"), "{out}");
    let text = std::fs::read_to_string(base.join("b/f.txt")).unwrap();
    assert_eq!(text, "ONE\ntwo\nthree\nfour\n");
    let _ = std::fs::remove_dir_all(&base);
}

/// What is only written, not committed, and what comes change the
/// same line: the pull is told beforehand and not tried, where a stash
/// coming back would have left its conflict in the file.
#[test]
fn a_pull_over_unsaved_work_it_would_break_is_not_tried() {
    let base = setup("unsaved");
    sh(&base, "cd a; printf 'one\\nTWO-remote\\nthree\\n' > f.txt; git commit -qam remote; git push -q origin main
            cd ../b; printf 'one\\nTWO-written\\nthree\\n' > f.txt; git fetch -q");
    let b = base.join("b");
    assert_eq!(pull_conflicts(&b), Some(vec!["f.txt".to_string()]));
    assert!(pull_safe(&b).unwrap_err().starts_with("would conflict in f.txt"));
    assert_eq!(std::fs::read_to_string(b.join("f.txt")).unwrap(), "one\nTWO-written\nthree\n", "as it was written");
    let stashes = Command::new("git").args(["stash", "list"]).current_dir(&b).output().unwrap().stdout;
    assert!(stashes.is_empty(), "nothing put away and left there");
    assert!(conflict_marked(&working_patch(&b)).is_empty());
    // The conflict as a stash would have left it is seen for what it is.
    std::fs::write(b.join("f.txt"), "one\n<<<<<<< Updated upstream\nTWO-remote\n=======\nTWO-written\n>>>>>>> Stashed changes\nthree\n").unwrap();
    assert_eq!(conflict_marked(&working_patch(&b)), [("f.txt".to_string(), 2)]);
    std::fs::write(b.join("f.txt"), "one\n    let marker = \"<<<<<<< \";\n>>>>>>> alone\nthree\n").unwrap();
    assert!(conflict_marked(&working_patch(&b)).is_empty(), "a marker in code, or one without its pair, is no conflict");
    let _ = std::fs::remove_dir_all(&base);
}

/// Two folders compared as they are: what differs is a patch git itself
/// applies, what is the same in both is not in it.
#[test]
fn two_worktrees_compare_file_by_file() {
    let base = setup("between");
    let (a, b) = (base.join("a"), base.join("b"));
    sh(&base, "cd a; printf 'one\\nTWO\\nthree\\n' > f.txt; echo same > s.txt; echo only-a > gone.txt
            cd ../b; echo same > s.txt; echo new > made.txt; printf '\\000\\001' > blob.bin");
    let files: Vec<String> = ["f.txt", "s.txt", "gone.txt", "made.txt", "blob.bin", "nowhere.txt"].map(String::from).to_vec();
    let patch = between(&a, &b, &files);
    assert!(!patch.contains("s.txt") && !patch.contains("nowhere.txt"), "the same in both, or in neither:\n{patch}");
    assert!(patch.contains("Binary files a/blob.bin and b/blob.bin differ"));
    assert_eq!(hunks(&patch).iter().map(|h| (h.path.as_str(), h.line)).collect::<Vec<_>>(), [("f.txt", 2)], "one change; whole files are no hunks");
    // Git takes it: a's files become b's.
    let text: String = patch.split_inclusive("diff --git ").filter(|part| !part.contains("blob.bin")).collect();
    std::fs::write(base.join("ab.patch"), text.trim_end_matches("diff --git ")).unwrap();
    sh(&a, "git apply ../ab.patch");
    assert_eq!(std::fs::read_to_string(a.join("f.txt")).unwrap(), "one\ntwo\nthree\n");
    assert!(!a.join("gone.txt").exists() && std::fs::read_to_string(a.join("made.txt")).unwrap() == "new\n");
    let _ = std::fs::remove_dir_all(&base);
}

/// With whitespace left out, two variants that differ by a reindent and
/// a blank line are the same, and a real change is all there is.
#[test]
fn variants_compared_without_whitespace() {
    let base = setup("between-ws");
    let (a, b) = (base.join("a"), base.join("b"));
    sh(&base, "cd a; printf 'fn f() {\\na();\\n}\\n' > same.rs; printf 'x\\ny\\n' > real.rs; printf '\\000\\001' > blob.bin
            cd ../b; printf 'fn f() {\\n    a();\\n\\n}\\n' > same.rs; printf '  x\\nY\\n' > real.rs; printf '\\000\\002' > blob.bin");
    let files: Vec<String> = ["same.rs", "real.rs", "blob.bin"].map(String::from).to_vec();
    super::IGNORE_WHITESPACE.set(true);
    let patch = between(&a, &b, &files);
    super::IGNORE_WHITESPACE.set(false);
    assert!(!patch.contains("same.rs"), "{patch}");
    assert!(patch.contains("diff --git a/real.rs b/real.rs") && patch.contains("-y") && patch.contains("+Y") && !patch.contains("-x"), "{patch}");
    assert!(patch.contains("Binary files a/blob.bin and b/blob.bin differ"), "{patch}");
    assert_eq!(gpui_kit::component::diff::DiffFile::parse(&patch).unwrap().len(), 2);
    let _ = std::fs::remove_dir_all(&base);
}

/// What Finder and Explorer leave in folders is not among the files, in
/// a folder git knows or one it ignores; a file of the project is.
#[test]
fn the_system_s_leavings_are_not_files_of_the_task() {
    let base = setup("junk");
    let b = base.join("b");
    sh(&b, "mkdir -p out src; touch .DS_Store src/.DS_Store src/._f.txt src/Thumbs.db out/.DS_Store out/a.o src/kept.txt; echo out/ > .gitignore");
    let read = refresh(&b, None, false, &mut Known::default());
    assert!(read.files.iter().all(|f| !super::is_junk(f)), "{:?}", read.files);
    assert!(read.files.iter().any(|f| f == "src/kept.txt"), "{:?}", read.files);
    assert!(read.ignored.iter().flatten().all(|f| !super::is_junk(f)), "{:?}", read.ignored);
    assert!(super::is_junk("a/b/desktop.ini") && super::is_junk(".Spotlight-V100/") && !super::is_junk("DS_Store.md") && !super::is_junk("src/main.rs"));
    let _ = std::fs::remove_dir_all(&base);
}

/// Work is put away, seen in the list and as a patch, and brought back;
/// one that would not go back in without a conflict stays in the list.
#[test]
fn work_is_put_away_and_brought_back() {
    let base = setup("stash");
    let b = base.join("b");
    assert!(refresh(&b, None, false, &mut Known::default()).stashes.is_empty());
    sh(&b, "printf 'one\\nTWO\\nthree\\n' > f.txt; echo note > new.txt");
    stash(&b, "before lunch").unwrap();
    assert_eq!(std::fs::read_to_string(b.join("f.txt")).unwrap(), "one\ntwo\nthree\n");
    assert!(!b.join("new.txt").exists(), "the file git did not know of went with it");
    let listed = refresh(&b, None, false, &mut Known::default()).stashes;
    assert_eq!(listed.iter().map(|s| (s.name.as_str(), s.what.as_str())).collect::<Vec<_>>(), [("stash@{0}", "On main: before lunch")]);
    let patch = stash_patch(&b, "stash@{0}");
    assert!(patch.contains("+TWO") && patch.contains("new.txt"), "{patch}");
    // The line it changed is changed again and committed: it cannot simply go back.
    sh(&b, "printf 'one\\n2\\nthree\\n' > f.txt; git commit -qam two");
    let put_away = listed[0].clone();
    let refused = stash_apply(&b, &put_away, true).unwrap_err();
    assert!(refused.ends_with("(the stash is kept)"), "{refused}");
    assert_eq!(refresh(&b, None, false, &mut Known::default()).stashes.len(), 1);
    assert!(refused.starts_with("would conflict in f.txt"), "{refused}");
    assert_eq!(std::fs::read_to_string(b.join("f.txt")).unwrap(), "one\n2\nthree\n", "and nothing was touched");
    sh(&b, "git reset -q --hard HEAD~1");
    // Another worktree put something away since: the one shown is one further down, and still the one brought back.
    sh(&b, "echo other > other.txt; git stash push -q --include-untracked -m other");
    stash_apply(&b, &put_away, true).unwrap();
    assert!(!b.join("other.txt").exists(), "not the one that has its place now");
    let other = refresh(&b, None, false, &mut Known::default()).stashes.remove(0);
    assert!(stash_drop(&b, &put_away).unwrap_err().contains("no longer in the list"));
    stash_drop(&b, &other).unwrap();
    assert_eq!(std::fs::read_to_string(b.join("f.txt")).unwrap(), "one\nTWO\nthree\n");
    assert!(b.join("new.txt").exists() && refresh(&b, None, false, &mut Known::default()).stashes.is_empty(), "back, and off the list");
    stash(&b, "").unwrap();
    let last = refresh(&b, None, false, &mut Known::default()).stashes.remove(0);
    stash_drop(&b, &last).unwrap();
    assert!(refresh(&b, None, false, &mut Known::default()).stashes.is_empty());
    let _ = std::fs::remove_dir_all(&base);
}

/// What there is to compare with is listed with what each is, and the
/// worktree is compared with any of it: all of it, or one file.
#[test]
fn the_worktree_compares_with_a_branch_a_tag_or_a_commit() {
    let base = setup("against");
    let b = base.join("b");
    sh(&b, "git tag v1; printf 'one\\ntwo\\nthree\\nfour\\n' > f.txt; echo other > g.txt; git add g.txt; git commit -qam four
            git branch side v1; printf 'one\\ntwo\\nthree\\nfour\\nfive\\n' > f.txt");
    let found = refs(&b);
    let what = |name: &str| found.iter().find(|(known, _)| known == name).map(|(_, what)| what.split(" · ").next().unwrap_or_default().to_string());
    assert_eq!((what("main"), what("side"), what("origin/main"), what("v1")), (Some("branch".into()), Some("branch".into()), Some("remote branch".into()), Some("tag".into())));
    assert!(found.iter().any(|(_, what)| what.starts_with("commit · ") && what.ends_with("four")), "{found:?}");
    let against_tag = diff_against(&b, "v1", None);
    assert!(against_tag.contains("+four") && against_tag.contains("+five") && against_tag.contains("g.txt"), "{against_tag}");
    let one_file = diff_against(&b, "side", Some("f.txt"));
    assert!(one_file.contains("+five") && !one_file.contains("g.txt"), "{one_file}");
    assert_eq!(diff_against(&b, "HEAD", Some("g.txt")), "", "as committed");
    let _ = std::fs::remove_dir_all(&base);
}

/// The branches are listed with what is known of each; one gets a
/// worktree of its own, a remote one a local branch that follows it;
/// one is deleted, here and on the remote, not merged only when told.
#[test]
fn branches_are_listed_opened_and_deleted() {
    let base = setup("branches");
    let b = base.join("b");
    sh(&b, "git branch done; git checkout -q -b wip; echo more >> f.txt; git commit -qam wip; git push -q -u origin wip 2>/dev/null
            git checkout -q main; cd ../a; git checkout -q -b theirs; echo x > t.txt; git add t.txt; git commit -qm theirs; git push -q origin theirs 2>/dev/null
            cd ../b; git fetch -q");
    let rows = branch_rows(&b);
    let row = |name: &str| rows.iter().find(|r| r.name == name).unwrap_or_else(|| panic!("{name} in {rows:?}")).clone();
    assert!(rows.iter().all(|r| r.name != "main" && r.name != "origin/main"), "not the branch work starts from: {rows:?}");
    assert!(row("done").merged && !row("wip").merged && row("origin/theirs").remote && row("wip").subject == "wip");
    assert_eq!(row("done").held, None);

    let opened = branch_worktree(&b, &row("origin/theirs"), false).unwrap();
    assert!(opened.join("t.txt").is_file(), "the remote branch, in a worktree of its own");
    let rows = branch_rows(&b);
    let theirs = rows.iter().find(|r| r.name == "theirs").expect("a local branch that follows it");
    assert_eq!(theirs.held.as_ref().map(|p| p.canonicalize().unwrap()), Some(opened.canonicalize().unwrap()));
    assert!(branch_worktree(&b, &row("origin/theirs"), false).is_err(), "not twice");

    delete_branch(&b, &row("done"), false).unwrap();
    assert!(delete_branch(&b, &row("wip"), false).is_ok(), "pushed: git lets it go");
    delete_branch(&b, &row("origin/wip"), false).unwrap();
    sh(&b, "git branch loose; git checkout -q loose; echo y >> f.txt; git commit -qam loose; git checkout -q main");
    let loose = branch_rows(&b).into_iter().find(|r| r.name == "loose").unwrap();
    assert!(!loose.merged && delete_branch(&b, &loose, false).is_err(), "what it holds would be lost");
    delete_branch(&b, &loose, true).unwrap();
    let left: Vec<String> = branch_rows(&b).into_iter().map(|r| r.name).collect();
    assert!(!left.iter().any(|n| ["done", "wip", "origin/wip", "loose"].contains(&n.as_str())), "{left:?}");
    let _ = std::fs::remove_dir_all(&base);
}

/// History is read of any branch and narrowed by message, author and
/// file; a commit of another branch is taken in, one is reverted, and
/// one that would conflict changes nothing and names the files.
#[test]
fn history_is_filtered_and_commits_are_picked_and_reverted() {
    let base = setup("history");
    let b = base.join("b");
    sh(&b, "git checkout -q -b side; echo s > side.txt; git add side.txt; git commit -qm 'Add the side file'
            printf 'one\\nSIDE\\nthree\\n' > f.txt; git -c user.name=ann commit -qam 'Change two on the side'; git tag v2
            git checkout -q main; printf 'one\\nMAIN\\nthree\\n' > f.txt; git commit -qam 'Change two on main'");
    let subjects = |typed: &str, rev: &str| history(&b, 50, &HistoryQuery::typed(rev, typed)).into_iter().map(|c| c.subject).collect::<Vec<_>>();
    assert_eq!(subjects("", ""), ["Change two on main", "base"]);
    assert_eq!(subjects("", "side"), ["Change two on the side", "Add the side file", "base"], "another branch's");
    assert_eq!(subjects("SIDE FILE", "side"), ["Add the side file"], "in the message, whatever the case");
    assert_eq!(subjects("@ann", "side"), ["Change two on the side"]);
    assert_eq!(subjects("file:side.txt", "side"), ["Add the side file"]);
    assert_eq!(subjects("change @ann file:f.txt", "side"), ["Change two on the side"], "all of them at once");
    let side = history(&b, 50, &HistoryQuery::typed("side", ""));
    assert_eq!((side[0].refs.as_str(), side[2].refs.as_str()), ("tag: v2, side", "origin/main"), "what points at each");

    assert!(replay_commit(&b, &side[1].hash, false).unwrap().starts_with("Picked"));
    assert!(b.join("side.txt").is_file() && subjects("", "")[0] == "Add the side file");
    let Err(RebaseError::Conflicts(files)) = replay_commit(&b, &side[0].hash, false) else { panic!("the same line changed on both") };
    assert_eq!(files, ["f.txt"]);
    assert_eq!(std::fs::read_to_string(b.join("f.txt")).unwrap(), "one\nMAIN\nthree\n", "nothing changed");
    assert!(git_clean(&b), "and no pick left halfway");
    let picked = history(&b, 1, &HistoryQuery::default())[0].hash.clone();
    assert!(replay_commit(&b, &picked, true).unwrap().starts_with("Reverted"));
    assert!(!b.join("side.txt").exists() && subjects("", "")[0].starts_with("Revert"));

    let made = commit_worktree(&b, &side[1].hash, false).unwrap();
    assert!(made.join("side.txt").is_file() && made.file_name().unwrap().to_string_lossy().starts_with("from-"), "a task of its own, at that commit");
    let _ = std::fs::remove_dir_all(&base);
}

fn git_clean(dir: &Path) -> bool {
    let state = Command::new("git").args(["status", "--porcelain"]).current_dir(dir).output().unwrap().stdout;
    state.is_empty()
}

#[test]
fn conflict_is_undone() {
    let base = setup("conflict");
    sh(&base, "cd a; printf 'one\\nTWO-remote\\nthree\\n' > f.txt; git commit -qam remote; git push -q origin main
            cd ../b; printf 'one\\nTWO-local\\nthree\\n' > f.txt; git commit -qam local; git fetch -q");
    let head_before = Command::new("git").args(["rev-parse", "HEAD"]).current_dir(base.join("b")).output().unwrap().stdout;
    assert_eq!(pull_conflicts(&base.join("b")), Some(vec!["f.txt".to_string()]));
    let err = pull_safe(&base.join("b")).unwrap_err();
    assert!(err.starts_with("would conflict in f.txt"), "{err}");
    let head_after = Command::new("git").args(["rev-parse", "HEAD"]).current_dir(base.join("b")).output().unwrap().stdout;
    assert_eq!(head_before, head_after);
    assert!(!base.join("b/.git/rebase-merge").exists());
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn rebase_without_conflict() {
    let base = setup("rebase");
    sh(&base, "cd a; printf 'one\\ntwo\\nthree\\nremote\\n' > f.txt; git commit -qam remote; git push -q origin main
            cd ../b; echo local > g.txt; git add g.txt; git commit -qm local");
    let out = pull_safe(&base.join("b")).unwrap();
    assert!(out.starts_with("Rebased"), "{out}");
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn fetch_base_brings_the_default_branch() {
    let base = setup("fetchbase");
    sh(&base, "cd a; echo later > h.txt; git add h.txt; git commit -qm later; git push -q origin main");
    let b = base.join("b");
    let before = super::git(&b, &["rev-parse", "origin/main"]).unwrap();
    super::fetch_base(&b).unwrap();
    let after = super::git(&b, &["rev-parse", "origin/main"]).unwrap();
    assert_ne!(before, after);
    assert_eq!(after, super::git(&base.join("a"), &["rev-parse", "HEAD"]).unwrap());
    let _ = std::fs::remove_dir_all(&base);
}

/// A file ignored by its path, its name or its extension, in .gitignore
/// or in info/exclude; once.
#[test]
fn a_file_is_ignored_where_it_is_said() {
    let pats = |path: &str, folder| super::ignore_patterns(path, folder).into_iter().map(|(_, p, _)| p).collect::<Vec<_>>();
    assert_eq!(pats(".DS_Store", false), [".DS_Store", "/.DS_Store"], "at the root too: every one first");
    assert_eq!(pats("src/.DS_Store", false), [".DS_Store", "/src/.DS_Store"]);
    assert_eq!(pats("logs/app.log", false), ["app.log", "/logs/app.log", "*.log"]);
    assert_eq!(pats("build", true), ["build/", "/build/"]);
    let root = std::env::temp_dir().join(format!("ideae-ignore-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    assert!(std::process::Command::new("git").args(["init", "-q"]).current_dir(&root).status().unwrap().success());
    std::fs::write(root.join(".gitignore"), "target").unwrap();
    super::ignore(&root, ".DS_Store", super::IgnoreIn::Shared).unwrap();
    super::ignore(&root, ".DS_Store", super::IgnoreIn::Shared).unwrap();
    assert_eq!(std::fs::read_to_string(root.join(".gitignore")).unwrap(), "target\n.DS_Store\n", "once, on a line of its own");
    super::ignore(&root, "*.log", super::IgnoreIn::Local).unwrap();
    assert!(std::fs::read_to_string(root.join(".git/info/exclude")).unwrap().lines().any(|l| l == "*.log"));
    let _ = std::fs::remove_dir_all(&root);
}

/// A project's tasks go beside it, or in the folder its settings name.
#[test]
fn a_project_s_worktrees_go_where_it_says() {
    let repo = std::path::Path::new("/nowhere/ideae-worktrees-test/app");
    assert_eq!(super::task_worktree_dir(repo, "fix/a"), std::path::Path::new("/nowhere/ideae-worktrees-test/app.worktrees/fix-a"));
    super::set_project_worktrees(repo, "/elsewhere/app-tasks");
    assert_eq!(super::task_worktree_dir(repo, "fix"), std::path::Path::new("/elsewhere/app-tasks/fix"));
    super::set_project_worktrees(repo, "");
    assert_eq!(super::task_worktrees(repo), super::worktrees_beside(repo));
    if let Some(home) = std::env::var_os("HOME") {
        assert_eq!(super::home_expanded("~/wt"), std::path::PathBuf::from(home).join("wt"));
    }
}

/// A project's base: origin's branch of that name, fetched; else as said.
#[test]
fn a_task_starts_from_the_project_s_base() {
    let base = std::env::temp_dir().join(format!("ideae-task-chosen-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let script = "git init -q --bare -b main origin.git; git init -q -b main repo; cd repo; git config user.email t@t; git config user.name t; \
            echo a > a; git add a; git commit -qm one; git remote add origin ../origin.git; git push -q origin main; \
            git checkout -q -b develop; echo b > a; git commit -qam two; git push -q origin develop; git checkout -q main; git branch -q -D develop; \
            git tag v1 main";
    assert!(std::process::Command::new("sh").arg("-ec").arg(script).current_dir(&base).status().unwrap().success());
    let repo = base.join("repo");
    let head = |at: &std::path::Path, rev: &str| super::git(at, &["rev-parse", rev]).unwrap();
    let task = super::create_task_worktree(&repo, "from-develop", "develop", false).unwrap();
    assert_eq!(head(&task, "HEAD"), head(&repo, "origin/develop"), "origin's develop, fetched");
    let tagged = super::create_task_worktree(&repo, "from-tag", "v1", false).unwrap();
    assert_eq!(head(&tagged, "HEAD"), head(&repo, "v1"), "a name origin has no branch of, as it is");
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn a_task_leaves_the_remote_branch_and_owns_only_its_commits() {
    let base = std::env::temp_dir().join(format!("ideae-task-base-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    // The remote added by hand: no origin/HEAD. main has commits not pushed.
    let script = "git init -q --bare -b main origin.git; git init -q -b main repo; cd repo; git config user.email t@t; git config user.name t; \
            echo a > a; git add a; git commit -qm one; git remote add origin ../origin.git; git push -q origin main; \
            for n in 2 3 4; do echo $n > a; git commit -qam $n; done";
    assert!(std::process::Command::new("sh").arg("-ec").arg(script).current_dir(&base).status().unwrap().success());
    let repo = base.join("repo");
    let task = super::create_task_worktree(&repo, "DEV-1_x", "", false).unwrap();
    let head = |at: &std::path::Path, rev: &str| super::git(at, &["rev-parse", rev]).unwrap();
    assert_eq!(head(&task, "HEAD"), head(&repo, "origin/main"), "from the remote's main, not the local one ahead of it");
    assert!(crate::archive::unpushed(&task).is_empty(), "nothing of its own to lose: main's commits not pushed are main's");
    std::fs::write(task.join("b"), "b").unwrap();
    assert!(std::process::Command::new("sh").arg("-ec").arg("git add b; git -c user.email=t@t -c user.name=t commit -qm own").current_dir(&task).status().unwrap().success());
    assert_eq!(crate::archive::unpushed(&task).len(), 1, "its own commit");
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn two_tasks_are_merged_as_they_are_for_their_conflicts() {
    let base = setup("clash");
    sh(&base, "cd a; printf '1\\n2\\n3\\n4\\n5\\n6\\n7\\n8\\n' > g.txt; git add g.txt; git commit -qm g
            git worktree add -q ../t1 -b t1; git worktree add -q ../t2 -b t2
            cd ../t2; sed -i.bak 1s/one/theirs/ f.txt; sed -i.bak 8s/8/eight/ g.txt; rm *.bak; git commit -qam t2
            cd ../t1; sed -i.bak 1s/one/mine/ f.txt; sed -i.bak 1s/1/first/ g.txt; rm *.bak; echo same > n.txt
            cd ../t2; echo other > n.txt");
    let (t1, t2) = (base.join("t1"), base.join("t2"));
    let files = std::sync::Arc::new(vec!["f.txt".to_string(), "g.txt".to_string(), "n.txt".to_string()]);
    let pairs = [(t1.clone(), t2.clone(), files)];
    let mut cache = super::ClashCache::default();
    // Not committed in t1, committed in t2; a new file in both, not followed by git.
    let found = cache.read(&pairs);
    assert_eq!(found[0].as_deref().map(Vec::as_slice), Some(&["f.txt".to_string(), "n.txt".to_string()][..]), "g.txt merges: its lines apart");
    let made = cache.made.get(&t1).cloned();
    let again = cache.read(&pairs);
    assert!(std::sync::Arc::ptr_eq(again[0].as_ref().unwrap(), found[0].as_ref().unwrap()), "nothing moved: merged once");
    assert_eq!(cache.made.get(&t1).cloned(), made, "nor written again");
    sh(&base, "cd t1; git checkout -q f.txt; echo other > n.txt");
    assert_eq!(cache.read(&pairs)[0].as_deref().map(Vec::len), Some(0), "the file put back: nothing in conflict");
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn touched_files_since_the_fork() {
    let base = setup("touched");
    sh(&base, "cd a; echo later > h.txt; git add h.txt; git commit -qm later; git push -q origin main
            cd ../b; git checkout -qb task; echo c > g.txt; echo x > Cargo.lock; git add .; git commit -qm task
            echo changed >> f.txt; echo new > n.txt; git fetch -q");
    let files: Vec<String> = super::touched_files(&base.join("b"), "origin/main").unwrap().into_iter().collect();
    assert_eq!(files, ["f.txt", "g.txt", "n.txt"]);
    // Kept for a task not loaded, read again once its index moved.
    let b = base.join("b");
    let mut kept = super::TouchedCache::default();
    let set = |names: &[&str]| names.iter().map(|name| name.to_string()).collect::<std::collections::BTreeSet<String>>();
    assert_eq!(kept.read(&[(b.clone(), b.clone(), None, false)]), [(set(&["f.txt", "g.txt", "n.txt"]), b.clone())]);
    sh(&base, "cd b; echo m > m.txt; git add n.txt");
    assert_eq!(kept.read(&[(b.clone(), b.clone(), None, false)]), [(set(&["f.txt", "g.txt", "m.txt", "n.txt"]), b.clone())]);
    // A base of its own, its request's branch, which has its commit already: what it changes since that.
    sh(&base, "cd b; git push -q origin HEAD:refs/heads/production; git fetch -q");
    assert_eq!(kept.read(&[(b.clone(), b.clone(), Some("production".into()), false)]), [(set(&["f.txt", "m.txt", "n.txt"]), b.clone())]);
    let gone = kept.read(&[(b.clone(), b.clone(), Some("gone".into()), false)]);
    assert_eq!(gone, [(set(&["f.txt", "g.txt", "m.txt", "n.txt"]), b.clone())], "one not there: the project's");
    // Out of view: counted from the status, no patch made, what is ignored not asked for.
    let mut known = Known::default();
    let hidden = super::refresh(&b, None, true, &mut known);
    let light = hidden.light.expect("counted");
    assert!(hidden.patches.is_none() && hidden.ignored.is_none());
    assert_eq!(light.count, 3);
    assert_eq!(light.touched.as_deref(), Some(&set(&["f.txt", "g.txt", "m.txt", "n.txt"])));
    // In view the patches are made; out of view again with nothing changed, they are what it holds.
    let shown = super::refresh(&b, None, false, &mut known);
    assert!(shown.patches.is_some() && shown.light.is_none() && shown.made_of == hidden.made_of);
    assert!(super::refresh(&b, None, true, &mut known).light.is_none());
    let _ = std::fs::remove_dir_all(&base);
}
