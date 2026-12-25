use super::*;

/// Newest first, through a rename and names in any script; other
/// files of the same commits left out of the patch.
#[test]
fn a_file_s_versions_go_through_its_renames() {
    let dir = crate::testing::fresh("versions");
    crate::testing::new_repo(&dir, "printf 'one\\ntwo\\nthree\\nfour\\n' > 'старый файл.txt'; echo x > other.txt; git add .; git commit -qm first
        git mv 'старый файл.txt' 'new [1].txt'; git commit -qm renamed
        printf 'one\\nTWO\\nthree\\nfour\\n' > 'new [1].txt'; echo y > other.txt; git commit -qam second
        echo z > other.txt; git commit -qam 'not of it'
        printf 'one\\nTWO\\nthree\\nFOUR\\n' > 'new [1].txt'; echo new > untracked.txt");
    let root = dir.join("repo");
    let of = |path: &str, limit: usize| file_versions(&root, path, limit).unwrap();
    let versions = of("new [1].txt", 100).list;
    let told: Vec<(&str, &str, &str)> = versions.iter().map(|v| (v.commit.as_ref().map_or("", |c| c.subject.as_str()), v.before.as_str(), v.path.as_str())).collect();
    assert_eq!(told, [
        ("", "new [1].txt", "new [1].txt"),
        ("second", "new [1].txt", "new [1].txt"),
        ("renamed", "старый файл.txt", "new [1].txt"),
        ("first", "старый файл.txt", "старый файл.txt"),
    ]);
    assert!(file_version_patch(&root, &versions[0]).contains("+FOUR"));
    let second = file_version_patch(&root, &versions[1]);
    assert!(second.contains("+TWO") && !second.contains("other.txt"), "{second}");
    assert!(file_version_patch(&root, &versions[2]).contains("rename from"));
    assert!(file_version_patch(&root, &versions[3]).contains("+one"));
    let one = of("new [1].txt", 1);
    assert!(one.list.len() == 2 && one.more, "one commit, and what is not committed");

    let new = of("untracked.txt", 100).list;
    assert!(new.len() == 1 && new[0].commit.is_none());
    assert!(file_version_patch(&root, &new[0]).contains("+new"));

    // Renamed, not committed yet: its history is the old name's.
    crate::testing::sh(&root, "git checkout -q -- .; git mv other.txt moved.txt");
    let moved = of("moved.txt", 100).list;
    assert_eq!((moved.len(), moved[0].before.as_str()), (4, "other.txt"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Renamed by a file manager, git not told: still its history and its diff.
#[test]
fn a_plain_rename_keeps_the_history() {
    let dir = crate::testing::fresh("versions-mv");
    crate::testing::new_repo(&dir, "printf 'one\\ntwo\\nthree\\nfour\\n' > a.txt; git add .; git commit -qm first; mv a.txt b.txt; echo five >> b.txt");
    let root = dir.join("repo");
    let list = file_versions(&root, "b.txt", 100).unwrap().list;
    assert_eq!((list.len(), list[0].before.as_str(), list[1].path.as_str()), (2, "a.txt", "a.txt"));
    let patch = file_version_patch(&root, &list[0]);
    assert!(patch.contains("rename from a.txt") && patch.contains("+five") && !patch.contains("+one"), "{patch}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A merge that resolved a conflict in the file is a version of it, one that
/// only took a side in is not; a copy's history starts where it was made.
#[test]
fn merges_and_copies_in_a_file_s_history() {
    let dir = crate::testing::fresh("versions-merge");
    crate::testing::new_repo(&dir, "printf '1\\n2\\n3\\n' > f; git add f; git commit -qm first
        git checkout -qb side; printf '1\\n2\\nS\\n' > f; git commit -qam side
        git checkout -q main; printf '1\\n2\\nM\\n' > f; git commit -qam main
        git merge side >/dev/null || true; printf '1\\n2\\nBOTH\\n' > f; git commit -qam resolved
        git checkout -qb later; printf '0\\n1\\n2\\nBOTH\\n' > f; git commit -qam later
        git checkout -q main; echo x > other; git add other; git commit -qm other; git merge -q --no-edit later
        cp f copy; git add copy; git commit -qm copied");
    let root = dir.join("repo");
    let subjects = |list: &[FileVersion]| list.iter().map(|v| v.commit.as_ref().unwrap().subject.clone()).collect::<Vec<_>>();
    let list = file_versions(&root, "f", 100).unwrap().list;
    let mut told = subjects(&list);
    assert_eq!(told[..2], ["later", "resolved"]);
    told[2..].sort();
    assert_eq!(told[2..], ["first", "main", "side"]);
    assert!(file_version_patch(&root, &list[1]).contains("+BOTH"));
    let copy = file_versions(&root, "copy", 100).unwrap().list;
    assert_eq!(subjects(&copy), ["copied"]);
    assert!(file_version_patch(&root, &copy[0]).contains("+BOTH"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// No git to ask is not a file of no history; a repository of no commits is.
#[test]
fn git_that_does_not_answer_is_told_apart() {
    let dir = crate::testing::fresh("versions-none");
    assert!(file_versions(&dir.join("gone"), "f", 100).is_none());
    crate::testing::sh(&dir, "git init -q new; echo a > new/f");
    let new = file_versions(&dir.join("new"), "f", 100).unwrap().list;
    assert!(new.len() == 1 && new[0].commit.is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

/// Several versions together, from before the oldest of them; two against
/// each other; through a rename that kept little of the text, to the worktree.
#[test]
fn several_versions_are_one_diff() {
    let dir = crate::testing::fresh("versions-span");
    crate::testing::new_repo(&dir, "printf 'a\\nb\\nc\\nd\\n' > old; git add .; git commit -qm one
        printf 'A\\nb\\nc\\nd\\n' > old; git commit -qam two
        printf 'A\\nB\\nc\\nd\\n' > old; git commit -qam three; git mv old new; git commit -qm moved
        printf 'A\\nB\\nC\\nd\\n' > new; git commit -qam four; echo e >> new");
    let root = dir.join("repo");
    let list = file_versions(&root, "new", 100).unwrap().list;
    let subjects: Vec<_> = list.iter().map(|v| v.commit.as_ref().map_or("", |c| c.subject.as_str())).collect();
    assert_eq!(subjects, ["", "four", "moved", "three", "two", "one"]);
    let lines = |patch: &str| patch.lines().filter(|l| (l.starts_with('+') || l.starts_with('-')) && !l.starts_with("+++") && !l.starts_with("---")).map(str::to_string).collect::<Vec<_>>();
    assert_eq!(lines(&file_span_patch(&root, &list[4], &list[3], true)), ["-a", "-b", "+A", "+B"], "with what the oldest changed");
    assert_eq!(lines(&file_span_patch(&root, &list[4], &list[3], false)), ["-b", "+B"], "from the older as it was left");
    let through = file_span_patch(&root, &list[4], &list[1], true);
    assert!(through.contains("rename from old") && lines(&through).len() == 6, "{through}");
    assert_eq!(lines(&file_span_patch(&root, &list[1], &list[0], false)), ["+e"], "to the worktree");
    assert_eq!(lines(&file_span_patch(&root, &list[5], &list[4], true)), ["+A", "+b", "+c", "+d"], "from before the first commit");

    // Renamed again, git not told.
    crate::testing::sh(&root, "mv new newest");
    let list = file_versions(&root, "newest", 100).unwrap().list;
    assert_eq!(lines(&file_span_patch(&root, &list[1], &list[0], false)), ["+e"]);
    let _ = std::fs::remove_dir_all(&dir);
}
