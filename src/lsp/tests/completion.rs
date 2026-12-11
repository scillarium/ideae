use lsp_types::{CompletionItem, CompletionItemLabelDetails, Position, Range, TextEdit};

fn item(label: &str, sort: &str) -> CompletionItem {
    CompletionItem { label: label.into(), sort_text: Some(sort.into()), ..Default::default() }
}

fn import(line: &str) -> Option<Vec<TextEdit>> {
    Some(vec![TextEdit { range: Range::new(Position::new(0, 0), Position::new(0, 0)), new_text: format!("{line}\n") }])
}

#[test]
fn twins_are_merged_and_namesakes_told_apart() {
    let package = |label: &str, sort: &str, package: Option<&str>| CompletionItem {
        label_details: package.map(|p| CompletionItemLabelDetails { detail: None, description: Some(p.into()) }),
        ..item(label, sort)
    };
    let items = vec![
        package("Main", "1", Some("app")),
        package("Main", "2", Some("app")),
        package("Main", "3", Some("tools")),
        CompletionItem { additional_text_edits: import("import a.Main"), ..item("Main", "4") },
        CompletionItem { additional_text_edits: import("import b.Main"), ..item("Main", "5") },
        CompletionItem { additional_text_edits: import("import b.Main"), ..item("Main", "6") },
        item("main", "0"),
    ];
    let shown: Vec<(String, Option<String>)> = super::arrange_completions(items, "Ma")
        .into_iter()
        .map(|i| (i.label, i.label_details.and_then(|d| d.description)))
        .collect();
    let expected = [
        ("main", None),
        ("Main", Some("app")),
        ("Main", Some("tools")),
        ("Main", Some("import a.Main")),
        ("Main", Some("import b.Main")),
    ];
    assert_eq!(shown, expected.map(|(l, d)| (l.to_string(), d.map(str::to_string))));
}

#[test]
fn the_typed_word_filters_and_sort_text_orders() {
    let items = vec![
        item("zeta", "2"),
        CompletionItem { filter_text: Some("println".into()), ..item("println!", "1") },
        item("print", "3"),
        item("other", "0"),
    ];
    let labels: Vec<String> = super::arrange_completions(items, "PRn").into_iter().map(|i| i.label).collect();
    assert_eq!(labels, ["println!", "print"]);
    assert_eq!(super::arrange_completions(vec![item("b", "2"), item("a", "1")], "").len(), 2);
}

#[test]
fn edits_beside_a_completion_land_around_it() {
    let before = "fn main() {\n    Has\n}\n";
    let at = before.find("Has").unwrap();
    let after = before.replace("Has", "HashMap::new()");
    let edits = vec![
        TextEdit { range: Range::new(Position::new(0, 0), Position::new(0, 0)), new_text: "use std::collections::HashMap;\n\n".into() },
        TextEdit { range: Range::new(Position::new(2, 1), Position::new(2, 1)), new_text: " // end".into() },
        TextEdit { range: Range::new(Position::new(1, 5), Position::new(1, 6)), new_text: "x".into() },
    ];
    let made = super::apply_edits_around(before, at..at + 3, "HashMap::new()".len(), &after, &edits);
    assert_eq!(made, "use std::collections::HashMap;\n\nfn main() {\n    HashMap::new()\n} // end\n");
    assert_eq!(super::offset_of("ab\nc你d", &Position::new(1, 2)), 7);
}
