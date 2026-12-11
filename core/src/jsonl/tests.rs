use super::*;

#[test]
fn lines_are_added_read_rewritten_and_capped() {
    let dir = std::env::temp_dir().join(format!("ideae-jsonl-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let file = dir.join("log.jsonl");
    assert!(read::<u32>(&file).is_empty());
    for n in 0..10u32 {
        append(&file, &n).unwrap();
    }
    std::fs::OpenOptions::new().append(true).open(&file).unwrap().write_all(b"{not json\n").unwrap();
    assert_eq!(read::<u32>(&file), (0..10).collect::<Vec<_>>(), "a line that does not read is left out");
    rewrite(&file, &[7u32, 8]).unwrap();
    assert_eq!(read::<u32>(&file), vec![7, 8]);
    for n in 0..100u32 {
        append(&file, &n).unwrap();
    }
    cap(&file, 100);
    let left = read::<u32>(&file);
    assert_eq!(left, (49..100).collect::<Vec<_>>(), "the newer half");
    let _ = std::fs::remove_dir_all(&dir);
}
