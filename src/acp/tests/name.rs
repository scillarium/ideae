/// The name a task's conversation is found by is the same for every build: a fixed hash.
#[test]
fn a_journal_s_name_stays_from_build_to_build() {
    let root = std::path::Path::new("/home/me/proj.worktrees/fix-login");
    let name = super::journal_path(root).file_name().unwrap().to_string_lossy().into_owned();
    assert_eq!(name, "fix-login-475fa1d3edf0771a.jsonl");
    assert_ne!(super::journal_before(root).file_name(), super::journal_path(root).file_name());
    assert_eq!(super::journal_of(root, Some("q-1")).file_name().unwrap().to_string_lossy(), "fix-login-475fa1d3edf0771a.q-1.jsonl");
}
