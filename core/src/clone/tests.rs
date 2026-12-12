use super::*;
use std::time::Duration;

pub(crate) fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ideae-clone-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

pub(crate) fn run_git(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false", "-c", "init.defaultBranch=main"])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// A repository at `root/main` with `files` committed, and a worktree of
/// its commit at `root/task`.
pub(crate) fn repo_and_worktree(root: &Path, files: &[(&str, &str)]) -> (PathBuf, PathBuf) {
    let main = repo(root, files);
    (main.clone(), worktree(&main, root))
}

/// A repository at `root/main` with `files` committed.
pub(crate) fn repo(root: &Path, files: &[(&str, &str)]) -> PathBuf {
    let main = root.join("main");
    std::fs::create_dir_all(&main).unwrap();
    run_git(&main, &["init", "-q"]);
    for (path, text) in files {
        let path = main.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    run_git(&main, &["add", "-A"]);
    run_git(&main, &["commit", "-q", "-m", "first"]);
    main
}

/// A worktree of `main`'s commit at `root/task`, its files new.
pub(crate) fn worktree(main: &Path, root: &Path) -> PathBuf {
    let task = root.join("task");
    run_git(main, &["worktree", "add", "-q", "--detach", task.to_str().unwrap()]);
    task
}

fn mtime(path: &Path) -> SystemTime {
    std::fs::metadata(path).unwrap().modified().unwrap()
}

fn a_day_ago() -> SystemTime {
    SystemTime::now() - Duration::from_secs(86_400)
}

#[test]
fn unchanged_files_take_the_source_s_times_changed_ones_keep_theirs() {
    let root = temp("mtimes");
    let (main, task) = repo_and_worktree(
        &root,
        &[("same.rs", "a"), ("edited.rs", "b"), ("ünï/кот.rs", "c"), ("staged.rs", "d")],
    );
    let old = a_day_ago();
    for f in ["same.rs", "edited.rs", "ünï/кот.rs", "staged.rs"] {
        set_mtime(&main.join(f), old).unwrap();
    }
    run_git(&main, &["update-index", "-q", "--refresh"]);
    std::fs::write(main.join("edited.rs"), "b, edited in the source").unwrap();
    set_mtime(&main.join("edited.rs"), old).unwrap();
    std::fs::write(main.join("staged.rs"), "d, staged").unwrap();
    run_git(&main, &["add", "staged.rs"]);

    let given = match_mtimes(&main, &task, &Here).unwrap();

    assert_eq!(given, 2, "same.rs and the one with a non-ASCII path");
    assert_eq!(mtime(&task.join("same.rs")), old);
    assert_eq!(mtime(&task.join("ünï/кот.rs")), old);
    assert_ne!(mtime(&task.join("edited.rs")), old, "its source is not what git holds");
    assert_ne!(mtime(&task.join("staged.rs")), old, "another blob in the source's index");
    assert_eq!(run_git(&task, &["diff-files", "--name-only"]), "", "the task's index is refreshed");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn the_newest_build_at_the_base_is_chosen_else_the_main_checkout() {
    let at = |secs| Some(SystemTime::UNIX_EPOCH + Duration::from_secs(secs));
    let checkout = |path: &str, head: &str, main| Checkout { path: path.into(), head: head.into(), main };
    let list = vec![
        checkout("/p", "c1", true),
        checkout("/p.w/a", "c2", false),
        checkout("/p.w/b", "c2", false),
        checkout("/p.w/c", "c2", false),
        checkout("/p.w/new", "c2", false),
    ];
    let built = |p: &Path| match p.to_str() {
        Some("/p") => at(1),
        Some("/p.w/a") => at(5),
        Some("/p.w/b") => at(9),
        _ => None,
    };
    let pick = |base| choose_source(&list, base, Path::new("/p.w/new"), built).map(|c| c.path.clone());
    assert_eq!(pick("c2"), Some("/p.w/b".into()));
    assert_eq!(pick("c3"), Some("/p".into()), "none at the base: the main checkout");
    assert_eq!(pick(""), Some("/p".into()));
    let unbuilt_main = |p: &Path| if p == Path::new("/p") { None } else { built(p) };
    assert_eq!(choose_source(&list, "c3", Path::new("/p.w/new"), unbuilt_main), None);
}

#[test]
fn checkouts_are_listed_with_their_heads() {
    let root = temp("list");
    let (main, task) = repo_and_worktree(&root, &[("a", "a")]);
    let head = run_git(&main, &["rev-parse", "HEAD"]);
    let list = checkouts(&task, &Here).unwrap();
    let canonical = |p: &Path| p.canonicalize().unwrap();
    assert_eq!(list.len(), 2);
    assert!(list[0].main && !list[1].main);
    assert_eq!(canonical(&list[0].path), canonical(&main));
    assert_eq!(canonical(&list[1].path), canonical(&task));
    assert!(list.iter().all(|c| c.head == head));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_bare_repository_s_worktrees_are_none_of_them_main() {
    let root = temp("bare");
    let (main, _) = repo_and_worktree(&root, &[("a", "a")]);
    let bare = root.join("bare.git");
    run_git(&root, &["clone", "-q", "--bare", main.to_str().unwrap(), bare.to_str().unwrap()]);
    run_git(&bare, &["worktree", "add", "-q", "--detach", root.join("w").to_str().unwrap()]);
    let list = checkouts(&bare, &Here).unwrap();
    assert_eq!(list.len(), 1);
    assert!(!list[0].main);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_tree_is_cloned_with_its_times_and_links_where_the_disk_can() {
    let root = temp("tree");
    let from = root.join("from");
    std::fs::create_dir_all(from.join("deep/er")).unwrap();
    std::fs::write(from.join("deep/er/файл"), "x".repeat(10_000)).unwrap();
    std::fs::write(from.join("top"), "top").unwrap();
    std::fs::create_dir_all(from.join("left/out")).unwrap();
    std::fs::create_dir_all(from.join("deep/left")).unwrap();
    let old = a_day_ago();
    set_mtime(&from.join("deep/er/файл"), old).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink("top", from.join("link")).unwrap();
    if let Err(why) = probe(&from, &root) {
        eprintln!("not tried: {why}");
        return;
    }
    let to = root.join("to");
    clone_tree(&from, &to, &["left"]).unwrap();
    assert!(!to.join("left").exists());
    assert!(to.join("deep/left").is_dir(), "only at the top");
    assert_eq!(std::fs::read_to_string(to.join("deep/er/файл")).unwrap(), "x".repeat(10_000));
    assert_eq!(mtime(&to.join("deep/er/файл")), old);
    #[cfg(unix)]
    assert_eq!(std::fs::read_link(to.join("link")).unwrap(), Path::new("top"));
    std::fs::write(to.join("top"), "changed").unwrap();
    assert_eq!(std::fs::read_to_string(from.join("top")).unwrap(), "top", "a clone is its own");
    assert!(clone_tree(&from, &to, &[]).is_err(), "never into what is there");
    assert!(to.join("top").exists(), "what was there is left");
    let probes = std::fs::read_dir(&from).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with(".ideae-clone-probe")).count();
    assert_eq!(probes, 0, "the probe's file is gone");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn folders_that_hold_their_path_or_leave_the_checkout_are_refused() {
    let root = temp("refused");
    let (_, task) = repo_and_worktree(&root, &[("a", "a")]);
    let folders: Vec<String> = [".venv", "py/venv", ".next", "../elsewhere", "/abs", ""].map(String::from).to_vec();
    let told = clone_into(&task, &folders, &Here);
    assert_eq!(told.len(), folders.len());
    for t in &told {
        assert!(t.done.is_none() && t.skipped.is_some() && t.tell, "{t:?}");
        assert!(t.from.is_none(), "refused before a source is looked for: {t:?}");
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_folder_no_checkout_has_is_skipped_quietly() {
    let root = temp("unbuilt");
    let (_, task) = repo_and_worktree(&root, &[("a", "a")]);
    let told = clone_into(&task, &["node_modules".to_string()], &Here);
    assert!(!told[0].tell && told[0].done.is_none(), "{told:?}");
    let _ = std::fs::remove_dir_all(&root);
}

/// A folder other than cargo's comes whole, from the checkout at the
/// task's commit that wrote into it last rather than the main one.
#[test]
fn a_folder_comes_from_the_newest_checkout_at_the_task_s_commit() {
    let root = temp("folder");
    let main = repo(&root, &[(".gitignore", "node_modules/\n"), ("package.json", "{}")]);
    let older = root.join("older");
    run_git(&main, &["worktree", "add", "-q", "--detach", older.to_str().unwrap()]);
    for (dir, name) in [(&main, "main"), (&older, "older")] {
        std::fs::create_dir_all(dir.join("node_modules/pkg")).unwrap();
        std::fs::write(dir.join("node_modules/pkg/index.js"), name).unwrap();
    }
    for written in ["node_modules/pkg", "node_modules"] {
        set_mtime(&main.join(written), a_day_ago()).unwrap();
    }
    let task = worktree(&main, &root);
    if let Err(why) = probe(&older, &task) {
        eprintln!("not tried: {why}");
        return;
    }
    let told = clone_into(&task, &["node_modules".to_string()], &Here);
    assert!(told[0].done.is_some(), "{told:?}");
    let from = told[0].from.as_ref().unwrap().canonicalize().unwrap();
    assert_eq!(from, older.canonicalize().unwrap(), "both at the commit, the main one written into earlier");
    assert_eq!(std::fs::read_to_string(task.join("node_modules/pkg/index.js")).unwrap(), "older");
    let again = clone_into(&task, &["node_modules".to_string()], &Here);
    assert!(again[0].done.is_none() && !again[0].tell, "the task has it: {again:?}");
    let _ = std::fs::remove_dir_all(&root);
}
