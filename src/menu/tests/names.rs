#[test]
fn the_palette_says_it_in_sentence_case() {
    assert_eq!(crate::commands::sentence("Keep Only This Variant…"), "Keep only this variant…");
    assert_eq!(crate::commands::sentence("Push"), "Push");
    assert_eq!(crate::commands::sentence("Open the PR Page"), "Open the PR page");
}
