use super::*;
use std::path::Path;

/// `queries/outline/cases.txt`: a file of each language and its outline.
fn cases() -> Vec<(&'static str, String, String)> {
    include_str!("../../../queries/outline/cases.txt")
        .split("=== ")
        .skip(1)
        .map(|case| {
            let (name, rest) = case.split_once('\n').unwrap();
            let (code, wanted) = rest.split_once("@@@\n").unwrap_or((rest, ""));
            (name.trim(), code.to_string(), wanted.trim_end().to_string())
        })
        .collect()
}

fn shown(path: &str, text: &str) -> String {
    outline(Path::new(path), text).iter().map(|i| format!("{}{} {} :{}", "  ".repeat(i.depth), i.kind, i.name, i.line + 1)).collect::<Vec<_>>().join("\n")
}

#[test]
fn every_language_has_the_outline_written_for_it() {
    crate::grammars::register();
    let mut wrong = Vec::new();
    for (name, code, wanted) in cases() {
        let found = shown(name, &code);
        if found != wanted {
            wrong.push(format!("=== {name}\n{found}\n--- wanted\n{wanted}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn a_region_across_a_declaration_holds_nothing() {
    let text = "class A {\n  // region half\n  void a() {}\n}\nclass B {}\n// endregion\n";
    assert_eq!(shown("A.java", text), "class A :1\n  region half :2\n  method a :3\nclass B :5");
}

#[test]
fn what_a_file_only_shows_is_not_among_the_project_s_symbols() {
    for kind in ["region", "heading", "key", "statement", "selector"] {
        assert!(!is_declaration(kind), "{kind}");
    }
    for kind in ["function", "class", "table", "view"] {
        assert!(is_declaration(kind), "{kind}");
    }
}

#[test]
fn a_statement_is_told_by_its_verb_and_what_it_is_on() {
    assert_eq!(sql_label("create temporary table if not exists `a`(id int)"), Some(("table".into(), "a".into())));
    assert_eq!(sql_label("CREATE OR REPLACE VIEW v AS select 1"), Some(("view".into(), "v".into())));
    assert_eq!(sql_label("select a,\n b from t where c"), Some(("statement".into(), "select t".into())));
    assert_eq!(sql_label("drop table if exists t"), Some(("statement".into(), "drop t".into())));
    assert_eq!(sql_label("with x as (select 1) select * from x").map(|l| l.0), Some("statement".into()));
}

#[test]
fn what_is_private_is_told_by_its_words() {
    let private = |path: &str, text: &str| -> Vec<String> {
        outline(Path::new(path), text).into_iter().filter(|i| i.private).map(|i| i.name).collect()
    };
    let rust = "pub struct Open {}\nstruct Kept {}\nimpl Open {\n    pub fn seen(&self) {}\n    fn hidden(&self) {}\n}\npub(crate) fn near() {}\n\
            pub trait Says {\n    fn say(&self);\n}\nimpl Says for Open {\n    fn say(&self) {}\n}\n";
    assert_eq!(private("a.rs", rust), ["Kept", "hidden"], "a trait's own, and what an impl gives it, are as public as the trait");
    let ts = "class A {\n  open() {}\n  private kept() {}\n  #hash() {}\n}\n";
    assert_eq!(private("a.ts", ts), ["kept", "#hash"]);
    let kt = "class A {\n    fun open() {}\n    private fun kept() {}\n}\n";
    assert_eq!(private("a.kt", kt), ["kept"]);
    assert_eq!(private("m.go", "package m\n\nfunc Open() {}\n\nfunc kept() {}\n"), ["kept"]);
    assert_eq!(private("a.py", "def open():\n    pass\n\ndef _kept():\n    pass\n"), ["_kept"]);
    let java = "class A {\n    public void open() {}\n    private void kept() {}\n}\n";
    assert_eq!(private("A.java", java), ["kept"]);
}

#[test]
fn go_declarations() {
    let src = "package main\n\ntype Server struct{}\n\nfunc (s *Server) Run() { go s.loop() }\n\nfunc main() {}\n";
    let labels: Vec<String> = outline(Path::new("m.go"), src).into_iter().map(|i| format!("{} {}", i.kind, i.name)).collect();
    assert!(labels.iter().any(|l| l.ends_with("Server")), "{labels:?}");
    assert!(labels.iter().any(|l| l.ends_with("Run")), "{labels:?}");
    assert!(labels.iter().any(|l| l.ends_with("main")), "{labels:?}");
    assert!(!labels.iter().any(|l| l.contains("loop")), "{labels:?}");
}

#[test]
fn fields_are_listed() {
    let ts = "class A {\n  count: number = 1;\n  name = 'x';\n  run() {}\n}\n";
    let labels: Vec<String> = outline(Path::new("a.ts"), ts).into_iter().map(|i| format!("{} {}", i.kind, i.name)).collect();
    assert!(labels.iter().any(|l| l.ends_with("count")), "{labels:?}");
    assert!(labels.iter().any(|l| l.ends_with("run")), "{labels:?}");
    let kt = "class A {\n    val count: Int = 1\n    fun run() {}\n}\n";
    let labels: Vec<String> = outline(Path::new("a.kt"), kt).into_iter().map(|i| format!("{} {}", i.kind, i.name)).collect();
    assert!(labels.iter().any(|l| l.ends_with("count")), "{labels:?}");
}

fn lines(path: &str, text: &str) -> Vec<(String, u32, u32)> {
    crate::grammars::register();
    outline(Path::new(path), text).into_iter().map(|i| (format!("{}{} {}", "  ".repeat(i.depth), i.kind, i.name), i.line, i.end)).collect()
}

#[test]
fn patterns_calls_and_clauses_are_not_declarations() {
    let rust = "struct P { x: u32 }\nfn f(o: Option<P>) {\n    match o { Some(P { x }) => {}, None => {} }\n    if let Ok(v) = parse::<u32>(\"1\") {}\n}\nimpl<T: 'static> Tr for P {}\n";
    assert_eq!(
        lines("a.rs", rust).into_iter().map(|(l, _, _)| l).collect::<Vec<_>>(),
        ["struct P", "  field x", "function f", "impl Tr for P"]
    );
    let ts = "export const run = async (req) => { list.map((item) => item.id); return { ok: true }; };\nclass A extends B implements C {}\n";
    assert_eq!(lines("a.ts", ts).into_iter().map(|(l, _, _)| l).collect::<Vec<_>>(), ["function run", "class A"]);
    let kt = "class A(val p: Int) : B() {\n    fun run() {}\n}\n";
    assert_eq!(lines("a.kt", kt).into_iter().map(|(l, _, _)| l).collect::<Vec<_>>(), ["class A", "  function run"]);
}

#[test]
fn kotlin_objects_are_declarations() {
    let kt = "object Registry {\n    fun get() {}\n}\nclass A {\n    companion object {\n        const val X = 1\n    }\n    companion object Factory\n}\n";
    assert_eq!(
        lines("a.kt", kt).into_iter().map(|(l, _, _)| l).collect::<Vec<_>>(),
        ["object Registry", "  function get", "class A", "  companion object Companion", "    property X", "  companion object Factory"]
    );
}

#[test]
fn an_annotated_class_starts_at_its_name() {
    let text = "@Obfuscate\nabstract class App : Base() {\n    @Suppress(\"x\")\n    fun run() {\n    }\n}\n";
    assert_eq!(lines("a.kt", text)[0].1, 1);
    assert!(lines("a.kt", text).iter().any(|(l, line, _)| l.ends_with("function run") && *line == 3), "{:?}", lines("a.kt", text));
}

#[test]
fn yaml_json_and_xml_have_their_keys_and_tags() {
    let yaml = lines("a.yml", "services:\n  web:\n    image: x\n");
    assert_eq!(yaml, [("key services".into(), 0, 2), ("  key web".into(), 1, 2), ("    key image".into(), 2, 2)]);
    let json = lines("a.json", "{\n  \"a\": {\n    \"b\": 1\n  }\n}\n");
    assert_eq!(json, [("key a".into(), 1, 3), ("  key b".into(), 2, 2)]);
    let xml = lines("a.xml", "<?xml version=\"1.0\"?>\n<project>\n  <dependency/>\n</project>\n");
    assert_eq!(xml, [("tag project".into(), 1, 3), ("  tag dependency".into(), 2, 2)]);
}

#[test]
fn every_query_compiles() {
    crate::grammars::register();
    let mut failed = Vec::new();
    for language in LANGUAGES {
        let grammar = LanguageRegistry::singleton().language(language).and_then(|c| c.language).unwrap_or_else(|| panic!("{language}: no grammar"));
        if let Err(e) = Query::new(&grammar, query_source(language).unwrap()) {
            failed.push(format!("{language}: {e}"));
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

