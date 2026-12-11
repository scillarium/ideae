use super::markdown_link_at;

#[test]
fn a_link_is_found_under_the_pointer() {
    let line = "Весь план готов, см. [PLAN.md](docs/PLAN.md#top \"t\"). Задачи";
    let inside = line.find("PLAN").unwrap();
    let (bytes, target) = markdown_link_at(line, inside).unwrap();
    assert_eq!((&line[bytes], target), ("[PLAN.md](docs/PLAN.md#top \"t\")", "docs/PLAN.md"));
    assert!(markdown_link_at(line, 0).is_none());
    assert!(markdown_link_at("[a](https://example.com)", 1).is_none());
    assert!(markdown_link_at("[a](#here)", 1).is_none());
    let two = "[a](a.md) and [b](b.md)";
    assert_eq!(markdown_link_at(two, two.find("[b").unwrap()).unwrap().1, "b.md");
}
