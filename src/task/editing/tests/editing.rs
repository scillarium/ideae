use super::{plain_parent, toggle_comment_lines};
use std::path::Path;

#[test]
fn comment_toggles_both_ways() {
    let text = "fn main() {\n    let a = 1;\n    let b = 2;\n}\n";
    let a = text.find("let a").unwrap();
    let b_end = text.find("2;").unwrap() + 2;
    let (s, e, out) = toggle_comment_lines(Path::new("x.rs"), text, a..b_end).unwrap();
    assert_eq!(out, "    // let a = 1;\n    // let b = 2;");
    let commented = format!("{}{}{}", &text[..s], out, &text[e..]);
    let (s2, e2, back) = toggle_comment_lines(Path::new("x.rs"), &commented, s..s + out.len()).unwrap();
    assert_eq!(format!("{}{}{}", &commented[..s2], back, &commented[e2..]), text);
}

#[test]
fn a_line_led_by_a_wider_blank_is_commented_whole() {
    let text = "\u{a0}a\n b";
    let (_, _, out) = toggle_comment_lines(Path::new("x.rs"), text, 0..text.len()).unwrap();
    assert_eq!(out, "// \u{a0}a\n//  b");
}

#[test]
fn xml_wraps_lines() {
    let (_, _, out) = toggle_comment_lines(Path::new("a.xml"), "<a/>", 0..0).unwrap();
    assert_eq!(out, "<!-- <a/> -->");
}

#[test]
fn plain_expansion_steps_out() {
    let text = "alpha beta\ngamma";
    assert_eq!(plain_parent(text, 7..7), 6..10);
    assert_eq!(plain_parent(text, 6..10), 0..10);
    assert_eq!(plain_parent(text, 0..10), 0..text.len());
}
