#[test]
fn changes_are_read_by_file_with_both_sides() {
    let patch = "diff --git a/src/a.rs b/src/a.rs\n--- a/src/a.rs\n+++ b/src/a.rs\n@@ -3 +3,2 @@ fn a()\n-x\n+y\n+z\n@@ -10,2 +11,0 @@\n-p\n-q\n\
diff --git a/gone.rs b/gone.rs\n--- a/gone.rs\n+++ /dev/null\n@@ -1,2 +0,0 @@\n-a\n-b\n\
diff --git a/ünï code.rs b/ünï code.rs\n--- a/ünï code.rs\n+++ b/ünï code.rs\n@@ -0,0 +1 @@\n+new\n";
    let found = super::parse_line_changes(patch);
    assert_eq!(found["src/a.rs"], vec![[3, 1, 3, 2], [10, 2, 11, 0]]);
    assert_eq!(found["gone.rs"], vec![[1, 2, 0, 0]]);
    assert_eq!(found["ünï code.rs"], vec![[0, 0, 1, 1]]);
}

/// A file is opened whole within a bound (a generated file past it is not read), and a new one git does not know
/// yet is all of it, added.
#[test]
fn a_whole_file_within_bounds_new_ones_too() {
    let dir = std::env::temp_dir().join(format!("ideae-whole-file-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let git = |args: &[&str]| assert!(std::process::Command::new("git").args(args).current_dir(&dir).output().unwrap().status.success(), "{args:?}");
    git(&["init", "-q", "-b", "main"]);
    let lines: String = (1..=40).map(|n| format!("{n}\n")).collect();
    std::fs::write(dir.join("a.rs"), &lines).unwrap();
    std::fs::write(dir.join("big.json"), "[\n".repeat(600 * 1024)).unwrap();
    git(&["add", "."]);
    git(&["-c", "user.email=t@t", "-c", "user.name=t", "commit", "-qm", "base"]);
    std::fs::write(dir.join("a.rs"), lines.replacen("\n20\n", "\ntwenty\n", 1)).unwrap();
    // Large as it was committed, small now: the committed side's size is what is too large.
    std::fs::write(dir.join("big.json"), "]\n").unwrap();
    std::fs::write(dir.join("new.rs"), "one\ntwo\n").unwrap();
    let Some(super::Whole::Patch(patch)) = super::whole_file_patch(&dir, &["HEAD"], &["a.rs"]) else { panic!("a.rs whole") };
    assert!(patch.contains("\n 1\n") && patch.contains("\n 40\n") && patch.contains("+twenty"), "{patch}");
    assert!(matches!(super::whole_file_patch(&dir, &["HEAD"], &["big.json"]), Some(super::Whole::TooLarge(bytes)) if bytes > super::WHOLE_FILE_BYTES));
    let Some(super::Whole::Patch(patch)) = super::whole_file_patch(&dir, &["HEAD"], &["new.rs"]) else { panic!("new.rs whole") };
    assert!(patch.contains("+one\n+two\n"), "{patch}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// As git writes them: a name with a space, and one a glob would take for others; whatever the user's git is set
/// to show (no prefixes, mnemonic ones, a textconv driver); a renamed file by its new name.
#[test]
fn changes_are_read_as_git_writes_them() {
    let dir = std::env::temp_dir().join(format!("ideae-line-changes-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let git = |args: &[&str]| assert!(std::process::Command::new("git").args(args).current_dir(&dir).output().unwrap().status.success(), "{args:?}");
    git(&["init", "-q", "-b", "main"]);
    let lines: String = (1..=20).map(|n| format!("{n}\n")).collect();
    for name in ["a b.rs", "[x].rs", "x.rs", "two.rs"] {
        std::fs::write(dir.join(name), &lines).unwrap();
    }
    git(&["add", "."]);
    git(&["-c", "user.email=t@t", "-c", "user.name=t", "commit", "-qm", "base"]);
    let changed = lines.replacen("\n5\n", "\nfive\nand more\n", 1);
    for name in ["a b.rs", "x.rs"] {
        std::fs::write(dir.join(name), &changed).unwrap();
    }
    let found = super::line_changes(&dir, &["a b.rs".into(), "[x].rs".into()]);
    assert_eq!(found.get("a b.rs"), Some(&vec![[5, 1, 5, 2]]), "{found:?}");
    assert!(!found.contains_key("x.rs"), "[x].rs is a name, not a glob: {found:?}");
    // The user's own ways of showing a diff change nothing of it: prefixes, a textconv driver, near changes
    // joined into one hunk, a file an attribute calls binary.
    std::fs::write(dir.join("two.rs"), lines.replacen("\n5\n", "\nfive\n", 1).replacen("\n9\n", "\nnine\n", 1)).unwrap();
    std::fs::write(dir.join(".gitattributes"), "*.rs diff=first-gone\ntwo.rs -diff\n").unwrap();
    git(&["config", "diff.first-gone.textconv", "sed 1d"]);
    for (key, value) in [("diff.noprefix", "true"), ("diff.mnemonicPrefix", "true"), ("diff.interHunkContext", "5")] {
        git(&["config", key, value]);
        let found = super::line_changes(&dir, &["a b.rs".into(), "two.rs".into()]);
        assert_eq!(found.get("a b.rs"), Some(&vec![[5, 1, 5, 2]]), "{key}: {found:?}");
        assert_eq!(found.get("two.rs"), Some(&vec![[5, 1, 5, 1], [9, 1, 9, 1]]), "{key}: {found:?}");
        git(&["config", "--unset", key]);
    }
    // Renamed since the commit: by its new name, both names asked; found though git is set not to look.
    git(&["config", "diff.renames", "false"]);
    git(&["mv", "x.rs", "y.rs"]);
    let found = super::line_changes(&dir, &["x.rs".into(), "y.rs".into()]);
    assert_eq!(found.get("y.rs"), Some(&vec![[5, 1, 5, 2]]), "{found:?}");
    let _ = std::fs::remove_dir_all(&dir);
}
