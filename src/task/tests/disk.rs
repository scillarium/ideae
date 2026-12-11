use super::{DiskChange, Rope, changed_on_disk, mtime, parse_patch, same_text, text_hash, write_in_order};

#[test]
fn the_editor_text_is_compared_in_place() {
    // Long enough to be in several chunks of the rope.
    let text = "fn main() { println!(\"привет\"); }\n".repeat(4000);
    let rope = Rope::from(text.as_str());
    assert!(same_text(&rope, &text));
    assert!(!same_text(&rope, &text.replacen("main", "mine", 1)), "the same length, another text");
    assert!(!same_text(&rope, &text[..text.len() - 1]));
    assert!(same_text(&Rope::from(""), ""));
    // The same told from a print of the text, in whatever pieces the editor holds it.
    let print = super::file::Print::of(&text);
    assert!(print.is(&rope) && super::file::Print::of("").is(&Rope::from("")));
    assert!(!print.is(&Rope::from(text.replacen("main", "mine", 1).as_str())) && !print.is(&Rope::from(&text[..text.len() - 1])));
}

#[test]
fn writes_keep_their_order_and_changes_on_disk_are_read() {
    let dir = std::env::temp_dir().join(format!("ideae-disk-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("a.txt");
    let gate = super::file::WriteGate::default();
    let written = write_in_order(&gate, 2, &file, None, b"later").unwrap().unwrap();
    assert_eq!(written, mtime(&file));
    // A write asked for earlier that only starts now.
    write_in_order(&gate, 1, &file, None, b"earlier").unwrap().unwrap();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "later");
    // One asked before the view heard of the last: the file is as that left it.
    write_in_order(&gate, 3, &file, None, b"third").unwrap().unwrap();
    // Another wrote it since, and no refresh has told: it is not written over.
    let theirs = mtime(&file).unwrap() + std::time::Duration::from_secs(7);
    std::fs::write(&file, "the agent's").unwrap();
    std::fs::File::options().write(true).open(&file).unwrap().set_modified(theirs).unwrap();
    assert_eq!(write_in_order(&gate, 4, &file, written, b"mine").unwrap(), Err(super::file::ChangedOnDisk));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "the agent's");
    // Known as it is now (Keep mine), it is.
    let written = write_in_order(&gate, 5, &file, Some(theirs), b"later").unwrap().unwrap();

    let gone = dir.join("gone.txt");
    let stale = written.map(|t| t - std::time::Duration::from_secs(5));
    let found = changed_on_disk(vec![(file.clone(), written), (file.clone(), stale), (file.clone(), None), (gone, None)]);
    assert!(found[0].is_none(), "as known");
    assert!(matches!(&found[1], Some(DiskChange { known, now, content }) if *known == stale && Some(*now) == written && content == "later"));
    assert!(found[2].is_some() && found[3].is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_patch_is_parsed_once() {
    let patch = "diff --git a/a.txt b/a.txt\nindex 5626abf..f719efd 100644\n--- a/a.txt\n+++ b/a.txt\n@@ -1 +1,2 @@\n one\n+two\n";
    let mut seen = text_hash("");
    assert!(parse_patch(String::new(), &mut seen, std::path::Path::new("")).is_none(), "nothing changed, as at the start");
    let parsed = parse_patch(patch.into(), &mut seen, std::path::Path::new("")).unwrap();
    assert_eq!(parsed.files.len(), 1);
    assert_eq!(parsed.first_lines.get("a.txt"), Some(&1));
    assert!(parsed.hashes.contains_key("a.txt"));
    assert!(parse_patch(patch.into(), &mut seen, std::path::Path::new("")).is_none(), "the same again");
    assert!(parse_patch(String::new(), &mut seen, std::path::Path::new("")).is_some_and(|p| p.files.is_empty()), "committed: no changes left");
}
