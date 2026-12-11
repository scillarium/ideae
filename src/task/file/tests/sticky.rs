#[test]
fn declarations_that_span_lines_are_the_sticky_scopes() {
    let text = "impl A {\n    fn one() {\n        x();\n    }\n    fn two() {}\n}\nconst N: u8 = 1;\n";
    assert_eq!(super::sticky_scopes(std::path::Path::new("a.rs"), text), [0..5, 1..3]);
}

#[test]
fn regions_stick_and_tags_and_keys_do_not() {
    let sql = "#region A\nselect 1;\n#endregion\n";
    assert_eq!(super::sticky_scopes(std::path::Path::new("a.sql"), sql), [0..2]);
    let html = "<div>\n<p>\nx\n</p>\n</div>\n";
    assert!(super::sticky_scopes(std::path::Path::new("a.html"), html).is_empty());
    assert!(super::sticky_scopes(std::path::Path::new("a.yaml"), "a:\n  b: 1\n").is_empty());
}

#[test]
fn a_saved_fold_follows_its_line_or_is_dropped() {
    use crate::state::SavedFold;
    let text = super::Rope::from("new\nnew\n  #region A\nx\n#endregion\n");
    let fold = |line, text: &str| SavedFold { line, text: text.into() };
    assert_eq!(super::place_fold(&text, &fold(2, "#region A")), Some(2));
    assert_eq!(super::place_fold(&text, &fold(0, "#region A")), Some(2));
    assert_eq!(super::place_fold(&text, &fold(9, "#region A")), Some(2));
    assert_eq!(super::place_fold(&text, &fold(2, "#region B")), None);
}
