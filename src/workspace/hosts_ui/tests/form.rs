use super::{read_as, remote_target};

#[test]
fn a_project_there_is_given_whole_or_field_by_field() {
    let ok = |m, port, path, via| remote_target(m, port, path, via).unwrap();
    // Whole, in the first field.
    assert_eq!(ok("me@box:/srv/x", "", "", ""), ("me@box".into(), "/srv/x".into()));
    assert_eq!(ok("ssh://me@box:2222/srv/x", "", "", ""), ("me@box:2222".into(), "/srv/x".into()));
    assert_eq!(ok("hub>mac:~/p", "", "", ""), ("hub>mac".into(), "~/p".into()));
    assert_eq!(ok("mac:~/p", "", "", "hub"), ("hub>mac".into(), "~/p".into()), "the way through, from its own field");
    // Field by field.
    assert_eq!(ok("me@box", "2222", "~/p", ""), ("me@box:2222".into(), "~/p".into()));
    assert_eq!(ok(" mac ", "", " /Users/me/p ", " me@hub:2200 "), ("me@hub:2200>mac".into(), "/Users/me/p".into()));
    // What is missing or wrong, said.
    assert!(remote_target("", "", "/p", "").unwrap_err().starts_with("Which machine"));
    assert!(remote_target("box", "", "", "").unwrap_err().starts_with("Where the repository is"));
    assert!(remote_target("box", "22a", "/p", "").unwrap_err().starts_with("A port is a number"));
    assert!(remote_target("box", "", "/p", "a>b").unwrap_err().starts_with("One machine on the way"));
    assert_eq!(read_as("hub:2200>mac", "/p"), "/p on mac, which ssh reaches through hub, port 2200.");
    assert_eq!(read_as("box:2222", "~/p"), "~/p on box, port 2222.");
}
