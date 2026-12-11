/// A long command reaches the shell whole, through its variable; a short one is typed as it is.
#[test]
#[cfg(unix)]
fn a_long_command_is_run_from_a_variable() {
    let long = format!("echo {}", "x".repeat(2000));
    let (typed, run) = super::typed_line(long.clone());
    let (name, value) = run.expect("a variable");
    assert!(typed.len() < 30, "{typed}");
    let out = std::process::Command::new("sh").arg("-c").arg(&typed).env(name, &value).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "x".repeat(2000));
    assert_eq!(super::typed_line("claude --resume a".into()), ("claude --resume a".to_string(), None));
}
