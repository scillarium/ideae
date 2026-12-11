use super::*;

fn sh(dir: &Path, script: &str) {
    let ok = Command::new("bash").arg("-ec").arg(script).current_dir(dir).status().unwrap().success();
    assert!(ok, "{script}");
}

fn out(dir: &Path, script: &str) -> String {
    String::from_utf8_lossy(&Command::new("bash").arg("-ec").arg(script).current_dir(dir).output().unwrap().stdout).into_owned()
}

fn repo(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ideae-edge-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    sh(&dir, "git init -q -b main .; git config user.email t@t; git config user.name t");
    dir.canonicalize().unwrap()
}

/// The last commit is undone: its changes staged again, the files as
/// they were, its message given back. Not another commit than the one
/// asked about, and not the first.
#[test]
fn the_last_commit_is_taken_back_with_its_changes_staged() {
    let dir = repo("undo");
    sh(&dir, "echo one > a.txt; git add a.txt; git commit -qm base; echo two >> a.txt; echo new > b.txt; git add -A; git commit -qm 'second thoughts' -m 'and why'; echo three >> a.txt");
    let (base, second) = (out(&dir, "git rev-parse --short HEAD~1").trim().to_string(), out(&dir, "git rev-parse --short HEAD").trim().to_string());
    assert_eq!(undo_commit(&dir, &base).unwrap_err(), "the last commit is another one now");
    let told = undo_commit(&dir, &second).unwrap();
    assert_eq!(told, format!("Undone {second}: its changes are staged again\nsecond thoughts\n\nand why"));
    assert_eq!(out(&dir, "git rev-parse --short HEAD").trim(), base);
    assert_eq!(out(&dir, "git diff --cached --name-only"), "a.txt\nb.txt\n", "what it changed is staged");
    assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "one\ntwo\nthree\n", "no file changed, nor what was not committed yet");
    assert!(undo_commit(&dir, &base).unwrap_err().starts_with("it is the first commit"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// One change of a file that is also renamed and made executable is
/// taken back, staged and unstaged alone: the name and the mode stay.
#[test]
fn a_change_of_a_renamed_file_alone() {
    let dir = repo("rename");
    sh(&dir, "seq 1 30 > old.txt; git add old.txt; git commit -qm base
            git mv old.txt new.txt; chmod +x new.txt; sed -i.bak -e 's/^2$/two/' -e 's/^28$/twenty-eight/' new.txt; rm new.txt.bak");
    let found = hunks(&working_patch(&dir));
    assert_eq!(found.iter().map(|h| h.path.as_str()).collect::<Vec<_>>(), ["new.txt", "new.txt"]);
    apply_hunk(&dir, &found[0].patch(), true, false).unwrap();
    assert!(!dir.join("old.txt").exists(), "the rename is not taken back with the line");
    assert_eq!(out(&dir, "sed -n 2p new.txt; test -x new.txt && echo x").trim(), "2\nx", "the line is, the mode is not");
    // The other one into the index and out again, the file there under its new name.
    let left = hunks(&working_patch(&dir));
    stage_change(&dir, &left[0], true).unwrap();
    assert!(out(&dir, "git diff --cached").contains("+twenty-eight"));
    stage_change(&dir, &left[0], false).unwrap();
    assert!(!out(&dir, "git diff --cached").contains("+twenty-eight") && out(&dir, "git status --short").starts_with("R"), "unstaged, still renamed");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Names git would quote, a file that is not UTF-8, a repository of its
/// own in a directory, and a user whose git shows diffs their own way.
#[test]
fn names_encodings_and_the_users_own_git_settings() {
    let dir = repo("names");
    sh(&dir, "seq 1 9 > 'é.rs'; seq 1 9 > 'sp ace.rs'; seq 1 9 > ok.txt; printf 'caf\\xe9\\nline\\n' > latin.txt; git add .; git commit -qm base
            for f in 'é.rs' 'sp ace.rs' ok.txt; do sed -i.bak 's/^5$/five/' \"$f\"; rm \"$f.bak\"; done; printf 'caf\\xe9\\nmore\\n' > latin.txt
            mkdir nested; git init -q nested; echo x > nested/x.txt
            git config diff.noprefix true; git config diff.mnemonicPrefix true; git config color.ui always; git config diff.context 0");
    let read = refresh(&dir, None, false, &mut Known::default());
    assert!(!read.files.iter().any(|file| file.starts_with("nested")), "another repository's directory is no file of this one");
    let patches = read.patches.unwrap();
    // The Latin-1 file is shown, lossy, and the others with it.
    for name in ["é.rs", "sp ace.rs", "ok.txt", "latin.txt"] {
        assert!(patches.working.contains(&format!("+++ b/{name}")), "{name} in the patch");
    }
    let found = hunks(&patches.working);
    let mut paths: Vec<&str> = found.iter().map(|h| h.path.as_str()).collect();
    paths.sort();
    assert_eq!(paths, ["ok.txt", "sp ace.rs", "é.rs"], "a change of each, none of the file that would not apply");
    let lines = first_changed_lines(&patches.working);
    assert!(lines.contains_key("é.rs") && lines.contains_key("sp ace.rs"), "{lines:?}");
    for hunk in &found {
        stage_change(&dir, hunk, true).unwrap_or_else(|e| panic!("staging {}: {e}", hunk.path));
    }
    let staged = hunks(&refresh(&dir, None, false, &mut Known::default()).patches.unwrap().staged);
    assert_eq!(staged.len(), 3, "and found staged, whatever prefixes and colours the user's git has");
    stage_change(&dir, &found[0], false).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Work that is not committed and would not fit back on the new base:
/// the rebase is not begun, and the files are as the agent left them.
#[test]
fn a_rebase_that_would_break_uncommitted_work_is_not_begun() {
    let dir = repo("rebase");
    sh(&dir, "printf 'one\\ntwo\\nthree\\n' > f.txt; echo x > g.txt; git add .; git commit -qm base; git branch base
            git checkout -qb task; echo mine > mine.txt; git add mine.txt; git commit -qm mine
            git checkout -q base; printf 'one\\nTWO\\nthree\\n' > f.txt; git commit -qam theirs; git checkout -q task");
    // The same line as the base changed, not committed.
    sh(&dir, "printf 'one\\n2\\nthree\\n' > f.txt");
    let head = out(&dir, "git rev-parse HEAD");
    assert!(matches!(rebase_onto(&dir, "base"), Err(RebaseError::Conflicts(files)) if files == ["f.txt"]));
    assert_eq!(out(&dir, "cat f.txt"), "one\n2\nthree\n", "no conflict markers in it");
    assert_eq!((out(&dir, "git rev-parse HEAD"), out(&dir, "git stash list")), (head, String::new()), "nothing moved, nothing set aside");
    // Work that does fit goes along.
    sh(&dir, "git checkout -q f.txt; echo more >> g.txt");
    assert!(rebase_onto(&dir, "base").is_ok());
    assert_eq!((out(&dir, "sed -n 2p f.txt").trim(), out(&dir, "tail -1 g.txt").trim()), ("TWO", "more"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Before the first commit what is added shows as new; and a file whose
/// changes are megabytes is named, not shown.
#[test]
fn a_repository_without_commits_and_a_file_too_large_to_show() {
    let dir = repo("first");
    sh(&dir, "echo one > a.txt; git add a.txt; echo two > b.txt");
    let patches = refresh(&dir, None, false, &mut Known::default()).patches.unwrap();
    assert!(patches.working.contains("+++ b/a.txt") && patches.working.contains("+one") && patches.working.contains("+++ b/b.txt"), "{}", patches.working);

    sh(&dir, "git add .; git commit -qm base; seq 1 300000 > big.txt; echo three >> a.txt; git add big.txt; git commit -qm big; seq 300001 600000 > big.txt; echo more >> b.txt");
    let working = refresh(&dir, None, false, &mut Known::default()).patches.unwrap().working;
    assert!(working.len() < 10_000 && working.contains("Binary files a/big.txt and b/big.txt differ"), "{} bytes", working.len());
    assert!(working.contains("+more"), "the file next to it is shown");
    let files = gpui_kit::component::diff::DiffFile::parse(&working).unwrap();
    assert_eq!(files.iter().map(|f| f.path().to_string()).collect::<Vec<_>>(), ["a.txt", "b.txt", "big.txt"]);
    assert!(hunks(&working).iter().all(|hunk| hunk.path != "big.txt"), "no single change of it to take back");
    let _ = std::fs::remove_dir_all(&dir);
}

/// With whitespace left out the diff has the real change only, and that
/// change is staged and reverted alone: the reindent stays as it is.
#[test]
fn a_change_shown_without_whitespace_is_staged_and_reverted_alone() {
    let dir = repo("whitespace");
    sh(&dir, "printf 'fn f() {\\na();\\nb();\\n}\\n' > f.rs; git add f.rs; git commit -qm base");
    sh(&dir, "printf 'fn f() {\\n    a();\\n\\n    c();\\n}\\n' > f.rs");
    IGNORE_WHITESPACE.set(true);
    let patch = diff_against(&dir, "HEAD", None);
    assert!(patch.contains("+    c();") && patch.contains("-b();"), "{patch}");
    assert!(!patch.contains("+    a();") && !patch.contains("-a();"), "{patch}");
    let change = hunks(&patch).into_iter().next().expect("one change");
    stage_change(&dir, &change, true).expect("staged");
    let staged = out(&dir, "git show :f.rs");
    // The blank line is shown with the change it is in, and goes with it.
    assert_eq!(staged, "fn f() {\na();\n\n    c();\n}\n", "the reindent of a() is not staged");
    stage_change(&dir, &change, false).expect("taken out of the index");
    assert_eq!(out(&dir, "git show :f.rs"), "fn f() {\na();\nb();\n}\n");
    apply_hunk(&dir, &change.patch(), true, false).expect("reverted");
    let now = std::fs::read_to_string(dir.join("f.rs")).unwrap();
    assert!(now.contains("    a();") && now.contains("b();") && !now.contains("c();"), "{now}");
    IGNORE_WHITESPACE.set(false);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A branch an agent works on in its own worktree is what it did there,
/// new files too and not what this one did since; its index is left alone.
#[test]
fn a_branch_in_another_worktree_is_its_work_since_it_left() {
    let dir = repo("worked-on");
    sh(&dir, "echo one > f.txt; git add f.txt; git commit -qm base; git worktree add -q -b agent \"../$(basename \"$PWD\")-agent\"");
    let there = dir.with_file_name(format!("{}-agent", dir.file_name().unwrap().to_string_lossy()));
    sh(&there, "echo two >> f.txt; echo new > n.txt; echo ignored > i.log; echo '*.log' > .gitignore");
    let index = there.join(out(&there, "git rev-parse --git-path index").trim());
    let before = std::fs::read(&index).unwrap();
    sh(&dir, "echo main >> f.txt; git commit -qam later");
    let (diff, _) = work_of(&dir, "agent", None).unwrap();
    assert!(diff.contains("+two") && diff.contains("+new") && !diff.contains("main"), "{diff}");
    assert!(!diff.contains("ignored"), "{diff}");
    assert_eq!(std::fs::read(&index).unwrap(), before);
    assert!(work_of(&dir, "main", None).is_none());
    let _ = std::fs::remove_dir_all(&there);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The commit a pull is tried against leaves the repository's index
/// alone, and is made while something else holds its lock.
#[test]
fn the_worktree_is_committed_without_touching_the_index() {
    let dir = repo("index");
    sh(&dir, "echo one > f.txt; git add f.txt; git commit -qm base");
    assert_eq!(worktree_commit(&dir).as_deref(), Some("HEAD"), "clean");
    sh(&dir, "echo two >> f.txt; echo new > staged.txt; git add staged.txt; echo untracked > u.txt");
    let index = dir.join(".git/index");
    let before = (stamp(&index), std::fs::read(&index).unwrap());
    std::fs::write(dir.join(".git/index.lock"), "").unwrap();
    let made = worktree_commit(&dir).expect("made with the index locked");
    std::fs::remove_file(dir.join(".git/index.lock")).unwrap();
    assert!(before == (stamp(&index), std::fs::read(&index).unwrap()), "the index is as it was");
    assert_eq!(out(&dir, &format!("git ls-tree -r --name-only {made}")).lines().collect::<Vec<_>>(), ["f.txt", "staged.txt"], "what is tracked, as on disk");
    assert_eq!(out(&dir, &format!("git show {made}:f.txt")), "one\ntwo\n");
    assert!(out(&dir, "git stash list").is_empty() && out(&dir, "git status --short").contains("A  staged.txt"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// What went wrong in running git, said once with its name.
#[test]
fn git_that_did_not_answer_is_named_once() {
    let gave_up = std::io::Error::new(std::io::ErrorKind::TimedOut, "git: no answer in 8 s");
    assert_eq!(run::failed(gave_up), "git: no answer in 8 s");
    assert_eq!(run::failed(std::io::Error::from(std::io::ErrorKind::NotFound)), format!("git: {}", std::io::Error::from(std::io::ErrorKind::NotFound)));
}
