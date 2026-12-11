use super::{copy_files, files_of, prepare};

/// A chat's folder: a repository with a commit, made once; its files
/// but git's and ideae's, copied into a project where git leaves them out.
#[test]
fn a_chat_s_files_go_to_a_project_out_of_its_commits() {
    let dir = std::env::temp_dir().join(format!("ideae-chats-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (root, chat, project) = (dir.join("chats"), dir.join("chat"), dir.join("project"));
    prepare(&root).unwrap();
    prepare(&root).unwrap();
    assert!(crate::git::git_status(&root, &["rev-parse", "--verify", "-q", "HEAD^{commit}"]).is_ok(), "a commit to start worktrees from");
    for (rel, text) in [("notes/plan.md", "plan"), ("run.sh", "echo"), (".git/HEAD", "x"), (".ideae/out/said.md", "x")] {
        std::fs::create_dir_all(chat.join(rel).parent().unwrap()).unwrap();
        std::fs::write(chat.join(rel), text).unwrap();
    }
    let files = files_of(&chat);
    assert_eq!(files, vec![std::path::PathBuf::from("notes/plan.md"), "run.sh".into()]);
    prepare(&project).unwrap();
    let dest = project.join(".ideae/out/chat-1");
    assert_eq!(copy_files(&chat, &files, &dest).len(), 2);
    assert_eq!(std::fs::read_to_string(dest.join("notes/plan.md")).unwrap(), "plan");
    let status = crate::git::git_status(&project, &["status", "--porcelain", "--untracked-files=all"]).unwrap();
    assert!(status.trim().is_empty(), "nothing to commit: {status}");
    let _ = std::fs::remove_dir_all(&dir);
}
