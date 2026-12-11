use super::*;
use gpui_kit::component::diff::{DiffFile, DiffFileStatus};

fn sh(dir: &Path, script: &str) {
    let ok = Command::new("bash").arg("-ec").arg(script).current_dir(dir).status().unwrap().success();
    assert!(ok, "{script}");
}

#[test]
fn status_tells_the_branch_the_states_and_the_untracked() {
    let out = "# branch.oid abc\0# branch.head task\0# branch.upstream origin/task\0# branch.ab +2 -1\0\
            1 .M N... 100644 100644 100644 aaa bbb src/a b.rs\0\
            1 A. N... 000000 100644 100644 000 bbb new.rs\0\
            1 .D N... 100644 100644 000000 aaa aaa gone.rs\0\
            2 R. N... 100644 100644 100644 aaa bbb R100 to here.rs\0from.rs\0\
            u UU N... 100644 100644 100644 100644 a b c both.rs\0\
            ? notes/todo.md\0! target/\0! .env\0";
    let status = parse_status(out);
    assert_eq!((status.info.head.as_str(), status.info.upstream.as_deref(), status.info.ahead, status.info.behind), ("task", Some("origin/task"), 2, 1));
    assert_eq!(status.oid, "abc");
    let state = |path: &str| status.states.get(path).map(|s| (s.staged, s.unstaged));
    assert_eq!(state("src/a b.rs"), Some((false, true)));
    assert_eq!(state("new.rs"), Some((true, false)));
    assert_eq!(state("to here.rs"), Some((true, false)));
    assert_eq!(state("both.rs"), Some((true, true)));
    assert_eq!(state("notes/todo.md"), Some((false, true)));
    assert_eq!((status.states.len(), status.untracked.as_slice()), (6, ["notes/todo.md".to_string()].as_slice()));
    let change = |path: &str| status.states.get(path).map(|s| s.change);
    assert_eq!(
        ["src/a b.rs", "new.rs", "to here.rs", "both.rs", "notes/todo.md", "gone.rs"].map(change),
        [Change::Modified, Change::Added, Change::Modified, Change::Conflict, Change::Untracked, Change::Deleted].map(Some)
    );
    assert_eq!(status.ignored, ["target/", ".env"]);
}

/// The repository's own checkout on a branch the remote took in by a
/// squash: told, and switched with the branch gone; on one with work of
/// its own, moved to a worktree with what was not committed yet.
#[test]
fn the_main_checkout_off_its_default_branch() {
    let base = std::env::temp_dir().join(format!("ideae-off-default-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    sh(&base, "git init -q --bare -b main remote.git; git clone -q remote.git a 2>/dev/null; cd a
            git config user.email t@t; git config user.name t
            echo one > f.txt; git add .; git commit -qm base; git push -q origin main
            git checkout -qb old; echo two >> f.txt; git commit -qam two; echo three >> f.txt; git commit -qam three
            git checkout -q main; git merge -q --squash old; git commit -qm squashed; git push -q origin main
            git reset -q --hard HEAD~1; git checkout -q old");
    let root = base.join("a").canonicalize().unwrap();
    let read = refresh(&root, None, false, &mut Known::default());
    let off = read.info.off_default.clone().expect("off the default branch");
    assert_eq!(off, OffDefault { default: "main".into(), base: "origin/main".into(), contained: true });
    switch_to_default(&root, &off, "old").unwrap();
    let read = refresh(&root, None, false, &mut Known::default());
    assert_eq!((read.info.head.as_str(), read.info.off_default.is_none(), read.info.last_subject.as_str()), ("main", true, "squashed"));
    assert!(git(&root, &["rev-parse", "--verify", "-q", "refs/heads/old"]).is_none_or(|out| out.trim().is_empty()), "old is deleted");

    sh(&root, "git checkout -qb work; echo four >> f.txt; git commit -qam four; echo five >> f.txt; echo new > new.txt");
    let off = refresh(&root, None, false, &mut Known::default()).info.off_default.unwrap();
    assert!(!off.contained);
    let dir = move_to_task(&root, &off, "work", false).unwrap();
    assert_eq!(dir, task_worktree_dir(&root, "work"));
    let read = refresh(&root, None, false, &mut Known::default());
    assert!(read.info.head == "main" && read.states.is_empty(), "the checkout is on main and clean");
    let moved = refresh(&dir, None, false, &mut Known::default());
    assert_eq!((moved.info.head.as_str(), moved.info.off_default.is_none()), ("work", true), "a worktree of a task is not told");
    let f = std::fs::read_to_string(dir.join("f.txt")).unwrap();
    assert!(f.lines().map(str::trim).eq(["one", "two", "three", "four", "five"]) && dir.join("new.txt").exists(), "{f}");
    let _ = std::fs::remove_dir_all(&base);
    let _ = std::fs::remove_dir_all(dir.parent().unwrap());
}

/// A refresh of a real worktree: what it reads, and its patch of new
/// files against the one git makes itself.
#[test]
fn a_refresh_reads_the_worktree_as_git_shows_it() {
    let base = std::env::temp_dir().join(format!("ideae-refresh-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    sh(&base, "git init -q --bare -b main remote.git; git clone -q remote.git a 2>/dev/null; cd a
            git config user.email t@t; git config user.name t; mkdir src
            printf 'one\\ntwo\\n' > f.txt; echo x > src/staged.txt; git add .; git commit -qm base; git push -q origin main
            git checkout -qb task
            echo three >> f.txt; echo y >> src/staged.txt; git add src/staged.txt
            printf 'new\\nfile\\n' > 'new one.txt'; printf 'no newline' > src/tail.txt; : > empty.txt
            printf 'a\\0b' > data.bin; printf '#!/bin/sh\\n' > run.sh; chmod +x run.sh; ln -s f.txt link
            head -c 700000 /dev/zero | tr '\\0' 'x' > big.txt");
    let root = base.join("a").canonicalize().unwrap();
    let mut known = Known::default();
    let mut read = refresh(&root, None, false, &mut known);
    let Patches { working, branch, .. } = read.patches.take().unwrap();

    assert_eq!((read.info.head.as_str(), read.info.base.as_deref(), read.info.has_origin, read.info.ahead), ("task", Some("origin/main"), true, 0));
    assert!(!read.info.last_hash.is_empty() && read.info.last_subject == "base");
    assert!(read.files.contains(&"src/tail.txt".to_string()) && read.files.contains(&"f.txt".to_string()));
    assert!(read.watch.0.contains(&root) && read.watch.0.contains(&root.join("src")) && read.watch.0.contains(&root.join(".git")));
    assert_eq!(read.watch.1, vec![root.join(".git/refs")]);
    let state = |path: &str| read.states.get(path).map(|s| (s.staged, s.unstaged));
    assert_eq!((state("f.txt"), state("src/staged.txt"), state("new one.txt")), (Some((false, true)), Some((true, false)), Some((false, true))));
    assert_eq!((read.base.as_deref(), branch == working), (Some("origin/main"), true), "no commit of its own: one patch");
    assert_eq!(*read.files, files(&root), "the tracked files and the new ones of the status are all of them");

    // Nothing changed: git is not asked for the patches again, by a task in view or out of it.
    let again = refresh(&root, None, false, &mut known);
    assert!(again.patches.is_none() && again.files == read.files && again.info == read.info && again.states == read.states);
    assert!(Arc::ptr_eq(&again.files, &read.files) && Arc::ptr_eq(&again.watch.0, &read.watch.0), "no file came or went: the list is the one made before, not another like it");
    assert!(refresh(&root, None, true, &mut known).patches.is_none());
    // Out of view, nothing made yet: no patch, its files counted as the patch names them.
    let hidden = refresh(&root, None, true, &mut Known::default());
    assert!(hidden.patches.is_none() && hidden.light.map(|light| light.count) == Some(DiffFile::parse(&working).unwrap().len()));
    // The patches of the few files named to git and of all of them are the same.
    let named = changed_patch(&root, "", &["f.txt".to_string(), "src/staged.txt".to_string()], false);
    assert_eq!(named, tracked_patch(&root, "HEAD", false));
    // A changed file changes again, the status the same: asked.
    std::thread::sleep(std::time::Duration::from_millis(20));
    sh(&root, "echo four >> f.txt");
    let changed = refresh(&root, None, false, &mut known).patches.expect("another patch");
    assert!(changed.working.contains("+four") && changed.working != working);
    sh(&root, "printf 'one\\ntwo\\nthree\\n' > f.txt");
    let working = refresh(&root, None, false, &mut known).patches.unwrap().working;

    let ours = DiffFile::parse(&working).unwrap();
    // The same files as git makes them, one process each.
    let mut theirs = git(&root, &["diff", "HEAD"]).unwrap();
    for file in ["big.txt", "data.bin", "empty.txt", "link", "new one.txt", "run.sh", "src/tail.txt"] {
        theirs.push_str(&git(&root, &["diff", "--no-index", "--", "/dev/null", file]).unwrap());
    }
    let theirs = DiffFile::parse(&theirs).unwrap();
    let shape = |files: &[DiffFile]| {
        let mut all: Vec<_> = files.iter().map(|f| (f.path().to_string(), matches!(f.status(), DiffFileStatus::Added), f.additions(), f.deletions())).collect();
        all.sort();
        all
    };
    let (mut ours, theirs) = (shape(&ours), shape(&theirs));
    // Too large to show: named, where git gives all of it.
    let big = ours.iter_mut().find(|f| f.0 == "big.txt").unwrap();
    assert_eq!((big.1, big.2), (true, 0));
    big.2 = 1;
    assert_eq!(ours, theirs);
    assert!(working.len() < 10_000, "the large file is not in the patch");
    assert_eq!(first_changed_lines(&working).get("new one.txt"), Some(&1));

    // A renamed file, staged: named to git with where it was, it is a rename as in the whole diff.
    sh(&root, "git mv f.txt g.txt");
    let renamed = refresh(&root, None, false, &mut known).patches.unwrap().working;
    assert!(renamed.contains("rename from f.txt") && renamed.starts_with(&tracked_patch(&root, "HEAD", false)));
    sh(&root, "git mv g.txt f.txt");

    // A commit of its own: the branch's patch has it, the working one does not.
    sh(&root, "git commit -qm task");
    let mut read = refresh(&root, None, false, &mut known);
    assert_eq!((read.info.ahead, read.info.last_subject.as_str()), (1, "task"), "the commit is seen, what was known of the one before is not kept");
    let patches = read.patches.take().unwrap();
    let (working, branch) = (DiffFile::parse(&patches.working).unwrap(), DiffFile::parse(&patches.branch).unwrap());
    assert!(!working.iter().any(|f| f.path().as_ref() == "src/staged.txt") && branch.iter().any(|f| f.path().as_ref() == "src/staged.txt"));
    assert!(branch.iter().any(|f| f.path().as_ref() == "new one.txt"), "untracked files are in both");
    // Compared with a branch picked by hand.
    assert_eq!(refresh(&root, Some("main".into()), false, &mut known).base.as_deref(), Some("main"));
    // The base moves (a fetch): how far behind it is, is counted again.
    sh(&base, "git clone -q remote.git c 2>/dev/null; cd c; git config user.email t@t; git config user.name t; echo z > z.txt; git add z.txt; git commit -qm more; git push -q origin main");
    sh(&root, "git fetch -q");
    let read = refresh(&root, None, false, &mut known);
    assert_eq!((read.info.behind_base, read.info.base_conflicts.len()), (1, 0), "a file of its own: no conflict");
    // The base changes a line this branch changed too: told before a rebase is tried.
    sh(&base, "cd c; echo theirs > f.txt; git commit -qam clash; git push -q origin main");
    sh(&root, "echo ours > f.txt; git commit -qam ours; git fetch -q");
    let read = refresh(&root, None, false, &mut known);
    assert_eq!((read.info.behind_base, read.info.base_conflicts.clone()), (2, vec!["f.txt".to_string()]));
    // Its request goes into another branch (one from before the clash): a task's worktree is compared with that
    // one, no conflict; the main checkout keeps the default.
    sh(&root, "git push -q origin HEAD~1:refs/heads/production; git fetch -q; git worktree add -q -b DEV-9 ../w HEAD");
    known.base_hint = Some("production".into());
    assert_eq!(refresh(&root, None, false, &mut known).info.base.as_deref(), Some("origin/main"), "the main checkout's");
    let task = base.join("w").canonicalize().unwrap();
    let mut known = Known { base_hint: Some("production".into()), ..Known::default() };
    let read = refresh(&task, None, false, &mut known);
    assert_eq!((read.info.base.as_deref(), read.info.behind_base, read.info.base_conflicts.len()), (Some("origin/production"), 0, 0));
    assert_eq!(read.base.as_deref(), Some("origin/production"), "Changes' Branch against it too");
    known.base_hint = Some("gone".into());
    assert_eq!(refresh(&task, None, false, &mut known).info.base.as_deref(), Some("origin/main"), "one not here: the default");
    // Fetched later: found at the next refresh, not thirty later.
    known.base_hint = Some("later".into());
    assert_eq!(refresh(&task, None, false, &mut known).info.base.as_deref(), Some("origin/main"));
    sh(&root, "git push -q origin HEAD~1:refs/heads/later; git fetch -q");
    assert_eq!(refresh(&task, None, false, &mut known).info.base.as_deref(), Some("origin/later"), "found once fetched");
    let _ = std::fs::remove_dir_all(&base);
}
