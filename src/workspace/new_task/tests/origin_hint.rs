use super::{OnOrigin, branch_hint, origin_note};
use crate::git::OriginBranch;

/// What origin has of the title's branch, apart from the branch's line:
/// that branch, which Create starts on; else others of its key.
#[test]
fn the_hint_says_what_origin_has_of_the_branch() {
    let branch = |name: &str| OriginBranch { name: name.into(), author: "Someone".into(), when: "2 days ago".into() };
    let origin = OnOrigin::from_branches(vec![branch("DEV-7"), branch("DEV-7_more"), branch("DEV-8_fixLogin")]);
    let template = crate::naming::DEFAULT_TEMPLATE;
    assert_eq!(branch_hint("DEV-7", template), "Branch: DEV-7. The title is named from what its agent reads in the issue");
    assert_eq!(
        origin_note("DEV-7", template, &origin),
        Some(("DEV-7 is on origin already (last commit by Someone, 2 days ago): Create starts the task on it, from its commits.".into(), "DEV-7".into()))
    );
    assert!(origin_note("DEV-8 Fix login", template, &origin).is_some_and(|(said, find)| said.starts_with("DEV-8_fixLogin is on origin already") && find == "DEV-8_fixLogin"));
    assert_eq!(
        origin_note("DEV-8", template, &origin),
        Some(("DEV-8 has DEV-8_fixLogin on origin (last commit by Someone, 2 days ago): Create makes DEV-8 beside it.".into(), "DEV-8".into()))
    );
    assert_eq!(origin_note("Plain words", template, &origin), None);
    assert_eq!(branch_hint("Plain words", template), "Branch: plain-words-…");
    assert_eq!(origin_note("DEV-9 Fix", template, &OnOrigin::default()), None);
    // The branch Create makes, by the project's template, a key alone too.
    let feature = OnOrigin::from_branches(vec![branch("feature/DEV-7"), branch("DEV-8")]);
    assert_eq!(branch_hint("DEV-7", "feature/{key}-{slug}"), "Branch: feature/DEV-7. The title is named from what its agent reads in the issue");
    assert!(origin_note("DEV-7", "feature/{key}-{slug}", &feature).is_some_and(|(said, _)| said.starts_with("feature/DEV-7 is on origin already")));
    assert!(origin_note("DEV-8", "feature/{key}-{slug}", &feature).is_some_and(|(said, _)| said.ends_with("Create makes feature/DEV-8 beside it.")));
}
