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

#[test]
fn a_followed_file_is_read_on_whole_lines_at_a_time() {
    let dir = std::env::temp_dir().join(format!("ideae-jsonl-followed-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("t.jsonl");
    std::fs::write(&file, "a\nb\nhalf").unwrap();
    let mut followed = Followed::default();
    let mut got = Vec::new();
    let read = |followed: &mut Followed, got: &mut Vec<String>| {
        followed
            .read_on(&file, |line| match line {
                Line::Anew => got.push("anew".into()),
                Line::Whole(l) => got.push(String::from_utf8_lossy(l).trim_end().to_string()),
            })
            .unwrap()
    };
    assert!(read(&mut followed, &mut got));
    assert_eq!(got, ["anew", "a", "b"], "the half line waits");
    got.clear();
    assert!(!read(&mut followed, &mut got), "nothing new");
    std::fs::OpenOptions::new().append(true).open(&file).unwrap().write_all(b" done\nc\n").unwrap();
    assert!(read(&mut followed, &mut got));
    assert_eq!(got, ["half done", "c"]);
    got.clear();
    // Another file under the name, as long or longer: read anew.
    std::fs::write(&file, "x\ny\nz\nlonger than before\n").unwrap();
    read(&mut followed, &mut got);
    assert_eq!(got, ["anew", "x", "y", "z", "longer than before"]);
    got.clear();
    std::fs::write(&file, "s\n").unwrap();
    read(&mut followed, &mut got);
    assert_eq!(got, ["anew", "s"], "shorter");
    let _ = std::fs::remove_dir_all(&dir);
}
