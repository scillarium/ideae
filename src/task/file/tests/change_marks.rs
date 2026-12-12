use super::{CHANGE_ADDED, CHANGE_CHANGED, CHANGE_REMOVED, Hsla, Rope, change_decorations};

fn marks(committed: &str, now: &str) -> Vec<(std::ops::Range<usize>, Option<Hsla>)> {
    let text = Rope::from(now);
    let (strip, ruler) = change_decorations(&text, &crate::edit::change_runs(committed, now));
    assert_eq!(strip.iter().map(|m| m.range().clone()).collect::<Vec<_>>(), ruler.iter().map(|m| m.range().clone()).collect::<Vec<_>>(), "the scrollbar marks what the gutter does");
    strip.iter().map(|m| (m.range().clone(), m.color())).collect()
}

#[test]
fn a_change_is_marked_over_its_lines_by_their_bytes() {
    let now = "один\nДВА\nтри\nчетыре\n";
    let changed = "один\n".len();
    let added = "один\nДВА\nтри\n".len();
    assert_eq!(
        marks("один\nдва\nтри\n", now),
        [(changed..changed + "ДВА".len(), Some(CHANGE_CHANGED)), (added..added + "четыре".len(), Some(CHANGE_ADDED))]
    );
    for (range, _) in marks("один\nдва\nтри\n", now) {
        assert!(now.is_char_boundary(range.start) && now.is_char_boundary(range.end));
    }
}

#[test]
fn lines_gone_are_marked_between_two_and_at_the_end() {
    assert_eq!(marks("a\nb\nc\n", "a\nc\n"), [(2..2, Some(CHANGE_REMOVED))]);
    assert_eq!(marks("a\nb\n", "a\n"), [(2..2, Some(CHANGE_REMOVED))], "the end is gone");
    assert_eq!(marks("a\n", "a\n"), []);
}
