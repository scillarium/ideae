use super::rows_above;

/// 100 rows of 24 px in a view of 240: its middle third is 80..160 px.
#[test]
fn the_file_read_is_kept_in_the_middle_third() {
    let (count, row, view) = (100, 24., 240.);
    assert_eq!(rows_above(4, count, 0., view, row), None, "96..120: in it");
    assert_eq!(rows_above(5, count, 0., view, row), None, "120..144: in it");
    // Below it, or out of view below: its bottom on the third's bottom.
    assert_eq!(rows_above(6, count, 0., view, row), Some(5));
    assert_eq!(rows_above(40, count, 0., view, row), Some(5));
    // Above it, or out of view above: its top on the third's top.
    assert_eq!(rows_above(19, count, 480., view, row), Some(4));
    assert_eq!(rows_above(3, count, 0., view, row), Some(4), "the list's top keeps it higher");
    // Wherever it is put, it is in the third.
    for above in [4, 5] {
        let y = above as f32 * row;
        assert!((view / 3.0..=view * 2. / 3.).contains(&y) && y + row <= view * 2. / 3.);
    }
    assert_eq!(rows_above(3, 8, 0., view, row), None, "a list that fits has no scroll");
    assert_eq!(rows_above(3, count, 0., 0., row), None, "not laid out yet");
}
