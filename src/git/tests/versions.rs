use super::*;

/// Newest first, through a rename, a merge and names in any script; other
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
    let versions = file_versions(&root, "new [1].txt", 100);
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
    assert_eq!(file_versions(&root, "new [1].txt", 1).len(), 2, "one commit, and what is not committed");

    let new = file_versions(&root, "untracked.txt", 100);
    assert!(new.len() == 1 && new[0].commit.is_none());
    assert!(file_version_patch(&root, &new[0]).contains("+new"));

    // Renamed, not committed yet: its history is the old name's.
    crate::testing::sh(&root, "git checkout -q -- .; git mv other.txt moved.txt");
    let moved = file_versions(&root, "moved.txt", 100);
    assert_eq!((moved.len(), moved[0].before.as_str()), (4, "other.txt"));
    let _ = std::fs::remove_dir_all(&dir);
}
