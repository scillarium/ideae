#[cfg(unix)]
#[test]
fn a_request_s_task_has_its_head_as_it_is_now() {
    let sh = |dir: &std::path::Path, script: &str| assert!(std::process::Command::new("bash").arg("-ec").arg(script).current_dir(dir).status().unwrap().success(), "{script}");
    let base = std::env::temp_dir().join(format!("ideae-request-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let g = "git -c user.name=t -c user.email=t@t -c init.defaultBranch=main";
    sh(&base, &format!("{g} init -q origin && cd origin && echo a > f && git add f && {g} commit -qm a && git checkout -qb fix && echo b >> f && {g} commit -qam b && git update-ref refs/pull/5/head HEAD && git checkout -q main"));
    sh(&base, &format!("git clone -q origin here && cd here && git branch fix main && git checkout -qb other main && echo c > g && git add g && {g} commit -qm c && git update-ref refs/pull/6/head refs/remotes/origin/fix 2>/dev/null; true"));
    let (repo, worktrees) = (base.join("here"), base.join("here.worktrees"));
    let tip = |r: &str| super::git(&base.join("origin"), &["rev-parse", r]).unwrap().trim().to_string();
    let head_of = |dir: &std::path::Path| super::git(dir, &["rev-parse", "HEAD"]).unwrap().trim().to_string();
    // An older `fix` here is moved on to the request's head.
    let (dir, branch) = super::request_worktree(&repo, crate::integrations::Kind::GitHub, 5, "fix", false, false).unwrap();
    assert_eq!((branch.as_str(), head_of(&dir)), ("fix", tip("fix")));
    // A branch of that name with commits of its own is left alone: request-5.
    sh(&repo, &format!("{g} worktree remove --force {} && git branch -f fix other", dir.display()));
    let (dir, branch) = super::request_worktree(&repo, crate::integrations::Kind::GitHub, 5, "fix", false, false).unwrap();
    assert_eq!((branch.as_str(), head_of(&dir)), ("request-5", tip("fix")));
    assert_eq!(super::git(&repo, &["rev-parse", "other"]), super::git(&repo, &["rev-parse", "fix"]), "fix as it was");
    let _ = std::fs::remove_dir_all(&base);
    let _ = std::fs::remove_dir_all(&worktrees);
}

#[test]
fn a_request_says_what_it_does_of_its_tickets() {
    let text = super::RequestText {
        title_template: crate::layers::DEFAULT_PR_TITLE.into(),
        key: "DEV-1".into(),
        tickets: vec![("DEV-1".into(), "https://example.atlassian.net/browse/DEV-1".into()), ("o/r#4".into(), String::new())],
        closes: "fixes".into(),
    };
    assert_eq!(text.title("Fix the login"), "DEV-1 Fix the login");
    assert_eq!(text.body("Body.\n"), "Body.\n\nFixes DEV-1 (https://example.atlassian.net/browse/DEV-1)\nFixes o/r#4");
    assert_eq!(super::RequestText { closes: "none".into(), ..text.clone() }.body("Body."), "Body.");
    assert_eq!(super::RequestText { closes: "refs".into(), ..text }.body(""), "Refs DEV-1 (https://example.atlassian.net/browse/DEV-1)\nRefs o/r#4");
}
