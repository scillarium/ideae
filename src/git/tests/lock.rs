use super::*;

#[test]
fn an_old_git_saying_an_option_back_gives_no_folder() {
    assert!(absolute_there("/repo/.git/worktrees/t") && absolute_there("C:/repo/.git") && absolute_there("D:\\r\\.git"));
    assert!(!absolute_there("--path-format=absolute") && !absolute_there(".git") && !absolute_there(""));
}

#[test]
fn lock_owner_and_liveness() {
    let me = std::process::id();
    assert_eq!(lock_owner("claude agent agent-a3 (pid 1532754 start 82664722)"), Some((1532754, Some(82664722))));
    assert_eq!(lock_owner("moved to usb disk"), None);
    assert!(process_alive(me, None));
    if cfg!(target_os = "linux") {
        assert!(!process_alive(me, Some(1)));
    }
    assert!(!process_alive(u32::MAX - 1, None));
}
