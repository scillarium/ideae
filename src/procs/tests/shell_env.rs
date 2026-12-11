#[test]
fn takes_what_is_missing_and_merges_path() {
    let out = "motd\nMARKPATH=/opt/bin:/usr/bin\0HOME=/other\0ANDROID_HOME=/sdk\0MULTI=a\nb\0SHLVL=2\0MARK";
    let current = |name: &str| match name {
        "PATH" => Some("/usr/bin:/bin".to_string()),
        "HOME" => Some("/home/me".to_string()),
        _ => None,
    };
    let changes = super::shell_env_changes(out, "MARK", current);
    let expected = [("PATH", "/opt/bin:/usr/bin:/bin"), ("ANDROID_HOME", "/sdk"), ("MULTI", "a\nb")];
    assert_eq!(changes, expected.map(|(n, v)| (n.to_string(), v.to_string())));
    assert!(super::shell_env_changes("no marks", "MARK", current).is_empty());
}
