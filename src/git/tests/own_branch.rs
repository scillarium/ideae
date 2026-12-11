use super::*;

fn sh(dir: &Path, script: &str) {
    let ok = std::process::Command::new("bash").arg("-ec").arg(script).current_dir(dir).status().unwrap().success();
    assert!(ok, "{script}");
}

#[test]
fn a_task_keeps_its_branch_wherever_an_agent_puts_its_worktree() {
    let base = std::env::temp_dir().join(format!("ideae-own-branch-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    sh(&base, "git init -q --bare -b main origin.git; git init -q -b main repo; cd repo; git config user.email t@t; git config user.name t
            git remote add origin ../origin.git; echo one > f; git add f; git commit -qm base; git push -q origin main
            GIT_COMMITTER_DATE='2001-01-01T00:00:00' git branch develop
            git worktree add -q -b task ../wt; cd ../wt; echo two >> f; git commit -qam mine");
    let (repo, wt) = (base.join("repo"), base.join("wt"));
    let since = crate::state::now() - 60;

    // Its work merged into main, the agent leaves its worktree on main, detached.
    sh(&wt, "git push -q origin task:main; git fetch -q origin; git checkout -q --detach origin/main");
    let head = head_of(&wt, "(detached)");
    assert_eq!(head.off("task").as_deref(), Some("detached at origin/main"));
    // The branch is not deleted with the worktree, since it holds nothing that is not elsewhere.
    assert_eq!(remove_task_worktree(&repo, &wt, "task", false), Ok(None));
    assert!(!branch_exists(&repo, "task"));

    // On another branch: that one is not the task's, and stays.
    sh(&repo, "git worktree add -q -b task ../wt origin/main; cd ../wt; echo three >> f; git commit -qam unpushed; git switch -q develop");
    assert_eq!(head_of(&wt, "develop").off("task").as_deref(), Some("on develop"));
    assert!(!grew_from(&wt, "task", "develop", since), "made before the task, and not from its branch");
    let stays = remove_task_worktree(&repo, &wt, "task", false).unwrap();
    assert!(stays.is_some_and(|s| s.contains("1 commit")), "its commit is nowhere else");
    assert!(branch_exists(&repo, "task") && branch_exists(&repo, "develop"));

    // A branch the agent made from the task's: the same work under another name.
    sh(&repo, "git worktree add -q ../wt task; cd ../wt; git switch -q -c task-2; echo four >> f; git commit -qam more");
    assert!(grew_from(&wt, "task", "task-2", since));
    assert!(!grew_from(&wt, "task", "task-2", 0), "a worktree made elsewhere owns nothing");

    // Back on its branch: moved to where the worktree is when it has all of it.
    sh(&wt, "git checkout -q --detach HEAD");
    assert_eq!(head_of(&wt, "(detached)").off("task").as_deref(), Some("detached at task-2"));
    assert!(back_on_branch(&wt, "task").unwrap().contains("moved here"));
    assert_eq!(git(&wt, &["rev-parse", "task"]), git(&wt, &["rev-parse", "task-2"]));
    // Else the worktree goes to it, and what is on no branch gets one.
    sh(&wt, "git checkout -q --detach origin/main; echo five > g; git add g; git commit -qm loose");
    let back = back_on_branch(&wt, "task").unwrap();
    assert!(back.contains("task-here"), "{back}");
    assert_eq!(git(&wt, &["symbolic-ref", "--short", "HEAD"]).unwrap().trim(), "task");

    // Mid-rebase: told as such, the branch being rebased read from git.
    let dir = git_dir_of(&wt).unwrap();
    std::fs::create_dir_all(dir.join("rebase-merge")).unwrap();
    std::fs::write(dir.join("rebase-merge/head-name"), "refs/heads/task\n").unwrap();
    let head = head_of(&wt, "(detached)");
    assert_eq!((head.branch.as_str(), head.off("task").as_deref()), ("task", Some("rebasing")));
    assert_eq!(head.off("other").as_deref(), Some("rebasing task"));
    let _ = std::fs::remove_dir_all(&base);
}
