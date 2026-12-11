use super::{Position, find_places, is_at, search_places, PlacesQuery};

fn project(name: &str, files: &[(&str, &str)]) -> std::path::PathBuf {
    let root = std::env::temp_dir().join(format!("ideae-places-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    for (path, text) in files {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    root
}

#[test]
fn search_finds_implementations_and_usages_without_declarations() {
    let root = project("search", &[
        ("Shape.kt", "interface Shape {\n    fun area(): Double\n}\n"),
        ("Circle.kt", "class Circle(val r: Double) : Shape {\n    override fun area() = 3.14 * r * r\n}\n"),
        ("Square.java", "class Square implements Shape {}\n"),
        ("Main.kt", "fun total(shapes: List<Shape>) = shapes.sumOf { it.area() }\nval s: Shape = Circle(1.0)\n"),
    ]);
    let files = vec!["Shape.kt".into(), "Circle.kt".into(), "Square.java".into(), "Main.kt".into()];
    let (implementations, usages) = search_places(&root, &files, "Shape", true);
    let at = |hits: &[crate::finder::Hit]| hits.iter().map(|h| format!("{}:{}", h.path, h.line)).collect::<Vec<_>>();
    let mut found = at(&implementations);
    found.sort();
    assert_eq!(found, ["Circle.kt:1", "Square.java:1"]);
    let mut found = at(&usages);
    found.sort();
    assert_eq!(found, ["Main.kt:1", "Main.kt:2"]);
    assert_eq!(usages.iter().find(|h| h.line == 2).unwrap().col, 7);
    let _ = std::fs::remove_dir_all(&root);
}

/// The lit name is the server's range of each reference, in any language: a PHP variable
/// with its `$`, a constant beside a variable of its name.
#[test]
fn a_place_is_lit_by_its_server_range() {
    let root = project("server-lit", &[("src/Cart.php", "<?php\nclass Cart\n{\n    const ID = 1;\n    function f($total)\n    {\n        return $total + self::ID + $ID;\n    }\n}\n")]);
    let file = root.join("src/Cart.php");
    let mut texts = super::TextCache { texts: Default::default() };
    let at = |line: u32, from: u32, to: u32| lsp_types::Location {
        uri: crate::lsp::path_to_uri(&file).parse().unwrap(),
        range: lsp_types::Range { start: Position::new(line, from), end: Position::new(line, to) },
    };
    let lit = |hit: crate::finder::Hit| hit.ranges.iter().map(|r| hit.text.get(r.clone()).unwrap_or_default().to_string()).collect::<Vec<_>>();
    // `        return $total + self::ID + $ID;`: $total at 15, ID at 30.
    assert_eq!(lit(texts.hit(&root, &at(6, 15, 21)).unwrap()), ["$total"]);
    let constant = texts.hit(&root, &at(6, 30, 32)).unwrap();
    assert_eq!((constant.path.replace('\\', "/"), constant.text.as_str()), ("src/Cart.php".to_string(), "return $total + self::ID + $ID;"));
    assert_eq!(lit(constant), ["ID"], "not $ID");
    // A place that goes on to the next line is lit to its line's end.
    assert_eq!(lit(texts.hit(&root, &lsp_types::Location { range: lsp_types::Range { start: Position::new(4, 13), end: Position::new(5, 1) }, ..at(0, 0, 0) }).unwrap()), ["f($total)"]);
    let _ = std::fs::remove_dir_all(&root);
}

/// Found by search, a usage is lit where it matched: `$total` for `total` too.
#[test]
fn a_place_found_by_search_is_lit_where_it_matched() {
    let root = project("search-lit", &[("a.php", "<?php\n    $total = total($total);\n")]);
    let (_, usages) = search_places(&root, &[], "total", false);
    let lit: Vec<&str> = usages.iter().flat_map(|h| h.ranges.iter().map(|r| h.text.get(r.clone()).unwrap())).collect();
    assert_eq!(lit, ["total", "total", "total"]);
    assert_eq!(usages[0].ranges[0], 1..6, "in the trimmed line");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_search_result_is_here_on_its_line() {
    let range = |a: (u32, u32), b: (u32, u32)| lsp_types::Range { start: Position::new(a.0, a.1), end: Position::new(b.0, b.1) };
    assert!(is_at(range((3, 0), (3, 0)), Position::new(3, 12)));
    assert!(!is_at(range((3, 0), (3, 0)), Position::new(4, 0)));
    assert!(is_at(range((3, 4), (3, 9)), Position::new(3, 9)));
    assert!(!is_at(range((3, 4), (3, 9)), Position::new(3, 10)));
}

/// Needs gopls: `cargo test -- --ignored`.
#[test]
#[ignore]
fn gopls_implementations_and_usages() {
    let root = project("gopls", &[
        ("go.mod", "module example.com/m\n\ngo 1.21\n"),
        ("shape.go", "package main\n\ntype Shape interface{ Area() float64 }\n\ntype Sq struct{}\n\nfunc (Sq) Area() float64 { return 1 }\n\nfunc main() { var s Shape = Sq{}; _ = s.Area() }\n"),
    ]);
    let file = root.join("shape.go");
    let text = std::fs::read_to_string(&file).unwrap();
    let client = crate::lsp::LspClient::spawn("gopls", std::path::Path::new("gopls"), &[], &root, serde_json::Value::Null).unwrap();
    client.did_open(&file, "go", &text).unwrap();
    let query = PlacesQuery { path: file.clone(), pos: Position::new(2, 6), word: "Shape".into(), implementations: true };
    // Ctrl+B on the declaration turns into its usages only if the server
    // answers with the declaration itself.
    let links = client.definition(&crate::lsp::path_to_uri(&file), query.pos).unwrap();
    assert!(!links.is_empty() && links.iter().all(|l| is_at(l.target_selection_range, query.pos)), "{links:?}");
    let places = find_places(&root, &[], &query, &text, Some(&client));
    assert!(!places.implementations_by_search && !places.usages_by_search);
    assert_eq!(places.implementations.iter().map(|h| h.line).collect::<Vec<_>>(), [5]);
    assert_eq!(places.usages.iter().map(|h| (h.line, h.text.as_str())).collect::<Vec<_>>(), [(9, "func main() { var s Shape = Sq{}; _ = s.Area() }")]);
    let _ = std::fs::remove_dir_all(&root);
}
