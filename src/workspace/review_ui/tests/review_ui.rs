use super::{BRANCHES_SHOWN, Pick, review_head as review_prompt, rows, wanted};
use crate::git::OriginBranch;
use crate::integrations::{Integration, Kind, OpenRequest};

fn request(number: u64, head: &str, for_me: bool, mine: bool) -> OpenRequest {
    OpenRequest { number, title: format!("Title {number}"), url: format!("https://github.com/o/r/pull/{number}"), head: head.into(), author: "ann".into(), for_me, mine, ..Default::default() }
}

fn branch(name: &str) -> OriginBranch {
    OriginBranch { name: name.into(), author: "bob".into(), when: "2 days ago".into() }
}

/// Requests asking your review first, yours last; then origin's branches
/// of no request, but its default; a filter over all of it.
#[test]
fn requests_asking_you_come_first_then_branches_of_none() {
    let requests = [request(1, "a", false, true), request(2, "b", false, false), request(3, "c", true, false)];
    let branches = [branch("main"), branch("a"), branch("DEV-7_fix"), branch("c")];
    let (picks, more) = rows(&requests, &branches, Some("main"), "");
    let names: Vec<String> = picks.iter().map(|p| match p { Pick::Request(r) => format!("#{}", r.number), Pick::Branch(b) => b.name.clone() }).collect();
    assert_eq!((names, more), (vec!["#3".to_string(), "#2".into(), "#1".into(), "DEV-7_fix".into()], 0));
    let (picks, _) = rows(&requests, &branches, Some("main"), "dev-7");
    assert_eq!(picks, [Pick::Branch(branch("DEV-7_fix"))], "the filter, any case");
    let (picks, _) = rows(&requests, &branches, Some("main"), "#2");
    assert_eq!(picks, [Pick::Request(request(2, "b", false, false))]);
    // A link pasted whole: a ticket's by its key, read by the project's integrations; a request's by itself.
    let tracker = Integration {
        id: "yt".into(),
        kind: Kind::YouTrack,
        name: "yt".into(),
        base: "https://tracker.example.com/youtrack".into(),
        keys: vec!["DEV".into()],
        from: crate::layers::Layer::Project,
        account: String::new(),
        connected: false,
        agent_read: false,
    };
    let ticket = " https://tracker.example.com/youtrack/issue/DEV-7?tab=comments ";
    assert_eq!(wanted(ticket, &[tracker.clone()]), "DEV-7");
    assert_eq!(rows(&requests, &branches, Some("main"), &wanted(ticket, &[tracker])).0, [Pick::Branch(branch("DEV-7_fix"))]);
    assert_eq!(wanted(ticket, &[]), ticket.trim(), "a tracker not set up, at an address of its own: as typed");
    assert_eq!(wanted("https://example.atlassian.net/browse/DEV-7", &[]), "DEV-7", "an address known to all");
    assert_eq!(wanted("https://github.com/o/r/issues/7", &[]), "https://github.com/o/r/issues/7", "an issue has no key");
    let link = wanted("https://github.com/o/r/pull/2", &[]);
    assert_eq!(rows(&requests, &branches, Some("main"), &link).0, [Pick::Request(request(2, "b", false, false))]);
    let (two, twenty_one) = (request(2, "b", false, false), request(21, "c", false, false));
    let both = [two.clone(), twenty_one];
    assert_eq!(rows(&both, &[], None, "https://github.com/o/r/pull/2").0, [Pick::Request(two.clone())], "not #21");
    assert_eq!(rows(&both, &[], None, "https://github.com/o/r/pull/2/files").0, [Pick::Request(two)], "a page of it");
    let titled = OpenRequest { title: "httpx client".into(), ..request(4, "d", false, false) };
    assert_eq!(rows(&[titled.clone()], &[], None, "httpx").0, [Pick::Request(titled)], "a word, not a link");
    assert_eq!(wanted("Fix the login", &[]), "Fix the login");

    let many: Vec<OriginBranch> = (0..BRANCHES_SHOWN + 5).map(|n| branch(&format!("b{n}"))).collect();
    let (picks, more) = rows(&[], &many, None, "");
    assert_eq!((picks.len(), more), (BRANCHES_SHOWN, 5));
}

/// The prompt names the review, the ticket in its branch or title that
/// a tracker set up owns, and says not to push.
#[test]
fn the_prompt_names_the_request_and_its_ticket() {
    use crate::integrations::{Integration, Kind};
    use crate::layers::Layer;
    let jira = [Integration { id: "jira".into(), kind: Kind::Jira, name: "Jira".into(), base: "https://jira.example.com".into(), keys: vec!["DEV".into()], from: Layer::Global, account: String::new(), connected: false, agent_read: false }];
    let r = OpenRequest { head: "DEV-7_fixLogin".into(), ..request(12, "", false, false) };
    assert_eq!(review_prompt(&Pick::Request(r.clone()), &jira, "main"), "Review Jira issue DEV-7, PR #12 (https://github.com/o/r/pull/12). Do not push.");
    assert_eq!(review_prompt(&Pick::Request(r), &[], "main"), "Review PR #12 (https://github.com/o/r/pull/12). Do not push.", "a key no tracker owns is none");
    let utf = OpenRequest { title: "Support UTF-8".into(), ..request(14, "utf", false, false) };
    assert!(review_prompt(&Pick::Request(utf), &jira, "main").starts_with("Review PR #14 "));
    assert_eq!(review_prompt(&Pick::Branch(branch("DEV-9_x")), &jira, "develop"), "Review Jira issue DEV-9: the branch DEV-9_x against origin/develop. Do not push.");
    let plain = request(13, "fix-login", false, false);
    assert_eq!(review_prompt(&Pick::Request(plain), &[], "main"), "Review PR #13 (https://github.com/o/r/pull/13). Do not push.");
    let mr = OpenRequest { url: "https://gitlab.com/g/p/-/merge_requests/4".into(), ..request(4, "x", false, false) };
    assert!(review_prompt(&Pick::Request(mr), &[], "main").starts_with("Review MR #4 "));
    assert_eq!(review_prompt(&Pick::Branch(branch("spike")), &[], "master"), "Review the branch spike against origin/master. Do not push.");
    let whole = super::review_prompt(&Pick::Branch(branch("spike")), &[], "master", super::review_method(true, ""));
    assert_eq!(super::review_method(false, "Our checklist"), super::REVIEW_QUICK, "quick is ideae's");
    assert_eq!(super::review_method(true, "  Our checklist\n"), "Our checklist", "thorough is the team's when it has one");
    assert_eq!(super::review_method(true, " "), super::REVIEW_METHOD);
    assert!(whole.starts_with("Review the branch spike against origin/master. Do not push.\n\n") && whole.contains("report_findings") && whole.contains("refute"), "{whole}");
}

/// A pick's task: a request's by its link or number, whatever its branch
/// is named here; a fork's head is no branch of origin's.
#[test]
fn a_request_s_task_is_found_by_its_link_not_its_branch() {
    use super::{TaskOf, names, task_for};
    let task = |branch: &str, path: &str, requests: &[&str], number: Option<u64>| TaskOf { branch: branch.into(), path: path.into(), requests: requests.iter().map(|r| r.to_string()).collect(), number };
    let tasks = [task("request-9", "/w/request-9", &["https://github.com/o/r/pull/9"], None), task("fix", "/w/fix", &[], None), task("DEV-7", "/w/DEV-7", &[], Some(7))];
    let fork = OpenRequest { cross: true, ..request(9, "main", false, false) };
    assert_eq!(task_for(&tasks, &Pick::Request(fork)).map(|p| p.to_str().unwrap()), Some("/w/request-9"), "by its link");
    let fork_fix = OpenRequest { cross: true, ..request(11, "fix", false, false) };
    assert_eq!(task_for(&tasks, &Pick::Request(fork_fix)), None, "a fork's fix is not origin's");
    assert_eq!(task_for(&tasks, &Pick::Request(request(7, "DEV-7", false, false))).map(|p| p.to_str().unwrap()), Some("/w/DEV-7"));
    assert_eq!(task_for(&tasks, &Pick::Branch(branch("fix"))).map(|p| p.to_str().unwrap()), Some("/w/fix"));
    assert!(names("Review PR #12 now", &Pick::Request(request(12, "x", false, false))));
    assert!(!names("Review PR #12 now", &Pick::Request(request(1, "x", false, false))), "#12 is not #1");
}

/// How to review naming a skill at its start, in any case: its name, and what it says after it for the agent.
#[test]
fn how_to_review_names_a_skill() {
    use super::named_skill;
    assert_eq!(named_skill("skill:team-review"), Some(("team-review", "")));
    assert_eq!(named_skill("  Skill: team-review, only the backend.  "), Some(("team-review", "only the backend.")));
    assert_eq!(named_skill("skill:team-review\nOnly the backend."), Some(("team-review", "Only the backend.")));
    assert_eq!(named_skill("Our checklist: skill: none"), None, "a method in words");
    assert_eq!(named_skill("skill:"), None);
    assert_eq!(named_skill("ski"), None);
}

/// What the agent is told for each way: a skill called on one line as Claude Code calls one, or named (another
/// agent, or a skill you may not call yourself), with what How to review says after it and what ideae asks;
/// thorough is ideae's where a skill is How to review, with what was said for the skill.
#[test]
fn a_skill_is_called_with_what_is_reviewed() {
    use super::{FoundSkill, How, REVIEW_METHOD, REVIEW_QUICK, SKILL_ASKS, review_text};
    let pick = Pick::Request(request(12, "fix", false, false));
    let head = "Review PR #12 (https://github.com/o/r/pull/12). Do not push.";
    let skill = How::Skill("team-review".into());
    assert_eq!(review_text(&pick, &[], "main", &skill, "skill:team-review", true, &[]), format!("/team-review {head} {SKILL_ASKS}"));
    assert_eq!(review_text(&pick, &[], "main", &skill, "skill:team-review high,\nonly the backend.", false, &[]), format!("Use your skill team-review: high, only the backend. {head} {SKILL_ASKS}"), "its arguments first");
    assert_eq!(review_text(&pick, &[], "main", &How::Skill("other-review".into()), "skill:team-review Only the backend.", true, &[]), format!("/other-review {head} {SKILL_ASKS}"), "what it says is for its own skill");
    let not_yours = [FoundSkill { name: "team-review".into(), label: "team-review".into(), about: String::new(), callable: false }];
    assert_eq!(review_text(&pick, &[], "main", &skill, "", true, &not_yours), format!("Use your skill team-review: {head} {SKILL_ASKS}"), "one the model calls");
    assert!(!review_text(&pick, &[], "main", &skill, "", true, &[]).contains('\n'), "one line");
    assert_eq!(review_text(&pick, &[], "main", &How::Thorough, "skill:team-review", true, &[]), format!("{head}\n\n{REVIEW_METHOD}"));
    assert_eq!(review_text(&pick, &[], "main", &How::Thorough, "skill:absent Only the backend.", true, &[]), format!("{head}\n\n{REVIEW_METHOD}\n\nOnly the backend."));
    assert_eq!(review_text(&pick, &[], "main", &How::Thorough, "Our checklist", true, &[]), format!("{head}\n\nOur checklist"));
    assert_eq!(review_text(&pick, &[], "main", &How::Quick, "Our checklist", true, &[]), format!("{head}\n\n{REVIEW_QUICK}"));
}

/// The skills offered: those whose name says they review and the one How to review names, where the agent reads
/// them (Claude Code: the repository's .claude and its CLAUDE_CONFIG_DIR, commands too; another agent:
/// .agents), that one first, then by name; a skill's name is its folder's where its own is none or not one word.
#[test]
fn the_agent_s_skills_that_review_are_offered() {
    use super::{Named, review_skills};
    let dir = std::env::temp_dir().join(format!("ideae-review-skills-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let write = |file: std::path::PathBuf, text: &str| {
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    };
    let skill = |folder: std::path::PathBuf, front: &str| write(folder.join("SKILL.md"), &format!("---\n{front}\n---\n\nThe steps.\n"));
    let (repo, config) = (dir.join("repo"), dir.join("config"));
    skill(repo.join(".claude/skills/team-review"), "name: team-review\ndescription: How the team reviews a request");
    skill(repo.join(".claude/skills/deploy"), "name: deploy\ndescription: Ships it");
    skill(repo.join(".claude/skills/preview-docs"), "name: preview-docs");
    skill(config.join("skills/pr-review"), "name: pr-review\ndescription: >\n  Reviews a pull\n  request\nuser-invocable: false");
    skill(config.join("skills/nameless-review"), "description: no name");
    skill(config.join("skills/spaced"), "name: Spaced Review");
    std::fs::create_dir_all(config.join("skills/empty-review")).unwrap();
    write(config.join("commands/review-api.md"), "---\ndescription: The API's checklist\n---\nCheck it.\n");
    skill(repo.join(".agents/skills/shared-review"), "name: shared-review");
    skill(config.join("skills/our-review"), "name: code-review");
    // Longer than is read of it: its head says what it is.
    write(config.join("skills/long-review/SKILL.md"), &format!("---\nname: long-review\n---\n{}", "Ш".repeat(40 * 1024)));
    let claude = crate::agents::Profile { kind: crate::agents::Kind::Claude, env: [("CLAUDE_CONFIG_DIR".to_string(), config.display().to_string())].into(), ..Default::default() };
    let codex = crate::agents::Profile { kind: crate::agents::Kind::Codex, ..Default::default() };
    // Yours (~/.agents) are read too for another agent: only these folders' are looked at here.
    let ours = ["deploy", "team-review", "preview-docs", "pr-review", "nameless-review", "spaced", "empty-review", "review-api", "shared-review", "our-review", "long-review"];
    let found = |profile: &crate::agents::Profile, wanted: Option<&str>| {
        review_skills(profile, &repo, wanted).unwrap().into_iter().filter(|s| ours.contains(&s.name.as_str())).map(|s| (s.name, s.callable)).collect::<Vec<_>>()
    };
    assert_eq!(
        found(&claude, Some("deploy")),
        [("deploy".to_string(), true), ("long-review".into(), true), ("nameless-review".into(), true), ("our-review".into(), true), ("pr-review".into(), false), ("review-api".into(), true), ("spaced".into(), true), ("team-review".into(), true)]
    );
    assert_eq!(found(&codex, None), [("shared-review".to_string(), true)], "another agent's folders");
    let read = review_skills(&claude, &repo, None).map(|found| found.into_iter().filter(|s| ours.contains(&s.name.as_str())).collect::<Vec<_>>());
    assert_eq!(Named::of("team-review", &read, true), Named::Found("team-review".into()));
    assert_eq!(Named::of("code-review", &read, true), Named::Found("our-review".into()), "by the name it gives itself, called by its folder's");
    assert_eq!(Named::of("security-review", &read, true), Named::Unlisted("security-review".into()), "built into Claude Code");
    assert_eq!(Named::of("security-review", &read, false), Named::Missing("security-review".into()));
    assert_eq!(Named::of("x", &Err("no host".into()), true).usable(), Some("x"));
    let _ = std::fs::remove_dir_all(&dir);
}
