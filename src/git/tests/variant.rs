use super::*;

// Scripted with bash, which Windows lacks or has as WSL's.
#[cfg(unix)]
fn sh(dir: &Path, script: &str) {
    let ok = std::process::Command::new("bash").arg("-ec").arg(script).current_dir(dir).status().unwrap().success();
    assert!(ok, "{script}");
}

#[cfg(unix)]
#[test]
fn variants_fork_from_one_commit_and_the_ones_not_kept_are_parked() {
    let base = std::env::temp_dir().join(format!("ideae-variants-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    sh(&base, "git init -q -b main repo; cd repo; git config user.email t@t; git config user.name t
            printf 'one\\n' > f.txt; git add f.txt; git commit -qm base");
    let repo = base.join("repo");
    let branches = ["fix-a".to_string(), "fix-b".to_string()];
    let (from, made) = create_variant_worktrees(&repo, &branches, None, "", false).unwrap();
    let made: Vec<PathBuf> = made.into_iter().map(Result::unwrap).collect();
    let taken = TakenNames::read(&repo);
    assert!(taken.has("fix-a") && taken.has("main") && !taken.has("fix-c"));
    let head = |dir: &Path| git(dir, &["rev-parse", "HEAD"]).unwrap();
    assert_eq!(head(&made[0]), head(&made[1]));
    assert_eq!((head(&made[0]), from.clone()), (head(&repo), head(&repo).trim().to_string()));

    // A commits, B leaves its work uncommitted, with a new file.
    sh(&made[0], "printf 'one\\ntwo\\n' > f.txt; git commit -qam more");
    sh(&made[1], "printf 'ONE\\n' > f.txt; echo new > g.txt");
    // No remote here: the base is main itself.
    assert_eq!(change_size(&made[0], Some(&from)), Some((1, 1, 0)));
    assert_eq!(change_size(&made[1], None), Some((2, 2, 1)), "the new file's line too");
    // A later try at the task starts where the first did.
    let later = create_variant_worktrees(&repo, &["fix-c".to_string()], fork_point(&made[0]).as_deref(), "", false).unwrap().1.remove(0).unwrap();
    assert_eq!(head(&later), head(&repo));

    // What the gutter compares a file with: the last commit, or where the branch forked.
    assert_eq!(committed_text(&made[0], &made[0].join("f.txt"), false).as_deref(), Some("one\ntwo\n"), "A committed its line");
    assert_eq!(committed_text(&made[0], &made[0].join("f.txt"), true).as_deref(), Some("one\n"), "before the branch");
    assert_eq!(committed_text(&made[1], &made[1].join("g.txt"), false).as_deref(), Some(""), "a new file: all of it is new");
    sh(&later, "echo 'build/' > .gitignore; mkdir build; echo x > build/out.txt");
    assert_eq!(committed_text(&later, &later.join("build/out.txt"), false), None, "what git ignores is compared with nothing");
    assert_eq!(committed_text(&base, &base.join("state.json"), false), None, "nor what is in no repository");

    // One change of two in a file is taken back, then staged, the other stays.
    sh(&repo, "seq 1 30 > n.txt; git add n.txt; git commit -qm numbers; sed -i.bak -e 's/^2$/two/' -e 's/^28$/twenty-eight/' n.txt; rm n.txt.bak");
    let found = hunks(&working_patch(&repo));
    assert_eq!(found.iter().map(|h| (h.path.as_str(), h.line, h.modified)).collect::<Vec<_>>(), [("n.txt", 2, true), ("n.txt", 28, true)]);
    apply_hunk(&repo, &found[0].patch(), true, false).unwrap();
    let text = std::fs::read_to_string(repo.join("n.txt")).unwrap();
    assert!(text.starts_with("1\n2\n3\n") && text.contains("twenty-eight"), "the first is back, the second is there");
    apply_hunk(&repo, &hunks(&working_patch(&repo))[0].stage(), false, true).unwrap();
    assert!(git(&repo, &["diff", "--cached"]).unwrap().contains("+twenty-eight"), "staged");
    assert!(apply_hunk(&repo, &found[0].patch(), true, false).is_err(), "what is no longer there cannot be taken back");
    sh(&repo, "git reset -q --hard; rm -f gone.txt; echo new > untracked.txt");
    assert!(hunks(&working_patch(&repo)).is_empty(), "a new file is no hunk");

    // Changes a line apart are one hunk to git, and still each its own:
    // a line changed, one removed, two added.
    sh(&repo, "git checkout -q -- n.txt; git reset -q; printf '1\\ntwo\\n3\\n5\\n6\\nsix\\nand a half\\n' > m.txt; seq 7 12 >> m.txt
            seq 1 12 > n.txt; git add n.txt; git commit -qm short; mv m.txt n.txt");
    let found = hunks(&working_patch(&repo));
    assert_eq!(found.iter().map(|h| (h.line, h.modified)).collect::<Vec<_>>(), [(2, true), (4, false), (7, true)]);
    let numbers = |repo: &Path| std::fs::read_to_string(repo.join("n.txt")).unwrap().replace('\n', " ");
    apply_hunk(&repo, &found[1].patch(), true, false).unwrap();
    assert_eq!(numbers(&repo), "1 two 3 4 5 6 six and a half 7 8 9 10 11 12 ", "the removed line is back, alone");
    apply_hunk(&repo, &found[2].stage(), false, true).unwrap();
    assert_eq!(git(&repo, &["diff", "--cached", "--numstat"]).unwrap().trim(), "2\t0\tn.txt", "only the two added lines are staged");
    let left = hunks(&working_patch(&repo));
    assert_eq!(left.len(), 2, "the patch is against the commit: what is staged is still in it");
    // Its neighbour in the same hunk is staged after it, then the first is taken out again.
    stage_change(&repo, &left[0], true).unwrap();
    assert_eq!(git(&repo, &["diff", "--cached", "--numstat"]).unwrap().trim(), "3\t1\tn.txt");
    assert_eq!(hunks(&refresh(&repo, None, false, &mut Known::default()).patches.unwrap().staged).len(), 2);
    stage_change(&repo, &found[2], false).unwrap();
    assert_eq!(git(&repo, &["diff", "--cached", "--numstat"]).unwrap().trim(), "1\t1\tn.txt", "the changed line stays staged");
    assert!(stage_change(&repo, &found[2], false).is_err(), "it is not staged any more");
    stage_change(&repo, &left[0], false).unwrap();
    assert_eq!(refresh(&repo, None, false, &mut Known::default()).patches.unwrap().staged, "", "nothing staged: not asked for");
    apply_hunk(&repo, &left[0].patch(), true, false).unwrap();
    assert_eq!(numbers(&repo), "1 2 3 4 5 6 six and a half 7 8 9 10 11 12 ");
    sh(&repo, "rm untracked.txt");

    assert!(!has_upstream(&made[0]));
    let parked = format!("{PARKED}/1000-fix/b");
    park_and_remove(&repo, &made[1], "fix-b", &parked).unwrap();
    assert!(!made[1].exists() && !branch_exists(&repo, "fix-b"));
    let kept = git(&repo, &["show", "--stat", "--format=", &parked]).unwrap();
    assert!(kept.contains("f.txt") && kept.contains("g.txt"), "what it had, uncommitted work too: {kept}");

    assert!(!branch_exists(&repo, "fix"));
    rename_branch(&made[0], "fix-a", "fix").unwrap();
    assert!(branch_exists(&repo, "fix") && !branch_exists(&repo, "fix-a"));

    prune_parked(&repo, 1000 + 10, 100);
    assert!(git(&repo, &["rev-parse", "--verify", "-q", &parked]).is_some(), "still young");
    prune_parked(&repo, 1000 + 200, 100);
    assert!(git(&repo, &["rev-parse", "--verify", "-q", &parked]).is_none_or(|s| s.trim().is_empty()), "gone when old");
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn shortstat_reads_what_is_there() {
    assert_eq!(shortstat(" 3 files changed, 84 insertions(+), 12 deletions(-)\n"), (3, 84, 12));
    assert_eq!(shortstat(" 1 file changed, 1 deletion(-)\n"), (1, 0, 1));
    assert_eq!(shortstat(""), (0, 0, 0));
}
