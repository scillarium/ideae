#[test]
fn a_long_message_is_cut_between_blocks_never_in_code() {
    let para = "word ".repeat(300);
    let code = format!("```\n{}\n\n{}\n```\n", "let a = 1;".repeat(80), "let b = 2;".repeat(80));
    let text = format!("{para}\n\n{code}\n{para}\n\n{para}");
    let blocks = super::blocks(&text);
    assert!(blocks.len() >= 3, "{blocks:?}");
    assert_eq!(blocks.first().unwrap().0, 0);
    assert_eq!(blocks.last().unwrap().1, text.len());
    for pair in blocks.windows(2) {
        assert_eq!(pair[0].1, pair[1].0, "no gap, no overlap");
    }
    for (start, end) in &blocks {
        let fences = text[*start..*end].matches("```").count();
        assert_eq!(fences % 2, 0, "a block keeps its code whole: {}", &text[*start..*end]);
    }
    assert_eq!(super::blocks("short"), vec![(0, 5)]);

    // A very long piece of code: cut too, each part shown as code.
    let code = format!("```rust\n{}```\n", "let x = 1;\n".repeat(5000));
    let parts = super::blocks_with_fences(&code);
    assert!(parts.len() >= 3, "{}", parts.len());
    assert_eq!(parts[0].opens, None);
    assert!(parts[0].closes && parts[1].opens.as_deref() == Some("```rust") && parts[1].closes);
    assert!(parts.last().is_some_and(|p| p.opens.is_some() && !p.closes));
}
