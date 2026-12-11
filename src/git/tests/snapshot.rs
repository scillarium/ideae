use super::{discard, git_said, restore, snapshot};

#[test]
fn discard_then_restore_brings_back_worktree_and_index() {
    let root = std::env::temp_dir().join(format!("ideae-snap-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let git = |args: &[&str]| git_said(&root, args).unwrap();
    git(&["init", "-q"]);
    // Windows runners have core.autocrlf on, which would check out "one\r\n".
    git(&["config", "core.autocrlf", "false"]);
    std::fs::write(root.join("a.txt"), "one\n").unwrap();
    git(&["add", "a.txt"]);
    git(&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "init"]);
    std::fs::write(root.join("a.txt"), "staged\n").unwrap();
    git(&["add", "a.txt"]);
    std::fs::write(root.join("a.txt"), "worktree\n").unwrap();
    std::fs::write(root.join("new.txt"), "fresh\n").unwrap();
    let (a, new) = (snapshot(&root, "a.txt"), snapshot(&root, "new.txt"));
    discard(&root, "a.txt").unwrap();
    discard(&root, "new.txt").unwrap();
    assert_eq!(std::fs::read_to_string(root.join("a.txt")).unwrap(), "one\n");
    assert!(!root.join("new.txt").exists());
    restore(&root, &a).unwrap();
    restore(&root, &new).unwrap();
    assert_eq!(std::fs::read_to_string(root.join("a.txt")).unwrap(), "worktree\n");
    assert_eq!(git(&["show", ":a.txt"]), "staged");
    assert_eq!(std::fs::read_to_string(root.join("new.txt")).unwrap(), "fresh\n");
    std::fs::remove_dir_all(&root).unwrap();
}
