#[test]
fn gradle_failure_reason() {
    let log: Vec<String> = [
        "FAILURE: Build failed with an exception.",
        "",
        "* What went wrong:",
        "A problem occurred configuring project ':app'.",
        "> SDK location not found.",
        "",
        "* Try:",
        "> Run with --info",
    ]
    .map(String::from)
    .to_vec();
    assert_eq!(super::build_failure(&log).as_deref(), Some("A problem occurred configuring project ':app'. SDK location not found."));
    assert_eq!(super::build_failure(&log[..2]), None);
}
