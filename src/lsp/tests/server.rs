use super::*;

struct Answers {
    hover: String,
    definition: Vec<lsp_types::LocationLink>,
    hints: Vec<String>,
}

fn label(hint: &lsp_types::InlayHint) -> String {
    match &hint.label {
        lsp_types::InlayHintLabel::String(text) => text.clone(),
        lsp_types::InlayHintLabel::LabelParts(parts) => parts.iter().map(|p| p.value.as_str()).collect(),
    }
}

/// Writes `files`, opens the first and asks at the first `at` in it,
/// waiting out the server's indexing; hints too when they are expected.
fn ask(program: &str, files: &[(&str, &str)], at: &str, hints: bool) -> Answers {
    let base = std::env::temp_dir().join(format!("ideae-server-{program}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    for (name, text) in files {
        let path = base.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let (name, text) = files[0];
    let file = base.join(name);
    let (language, _, args) = known(&file).unwrap();
    let command = locate(program).unwrap_or_else(|| panic!("{program} is not installed"));
    let root = project_root(program, &file, &base);
    let options = crate::lsp_install::init_options(program, &command);
    let client = LspClient::spawn(program, &command, args, &root, options).unwrap();
    client.did_open(&file, language, text).unwrap();
    let uri = path_to_uri(&file);
    let (line, row) = text.lines().enumerate().find(|(_, l)| l.contains(at)).unwrap();
    let pos = lsp_types::Position::new(line as u32, row.find(at).unwrap() as u32 + 1);
    let started = std::time::Instant::now();
    let waited = || started.elapsed() > Duration::from_secs(120);
    let hover = loop {
        let hover = client.hover(&uri, pos).ok().flatten().map(|h| format!("{:?}", h.contents)).unwrap_or_default();
        // LuaLS answers with its progress until it has read the project.
        if (!hover.is_empty() && !hover.contains("Workspace loading")) || waited() {
            break hover;
        }
        thread::sleep(Duration::from_millis(500));
    };
    let definition = client.definition(&uri, pos).unwrap_or_default();
    let whole = lsp_types::Range::new(lsp_types::Position::new(0, 0), lsp_types::Position::new(text.lines().count() as u32, 0));
    let hints = loop {
        let found: Vec<String> = client.inlay_hints(&uri, whole).unwrap_or_default().iter().map(label).collect();
        if !found.is_empty() || !hints || waited() {
            break found;
        }
        thread::sleep(Duration::from_millis(500));
    };
    eprintln!(
        "{program} after {:?}\n  hover {hover:.300}\n  definition {:?}\n  hints {hints:?}",
        started.elapsed(),
        definition.first().map(|l| l.target_range)
    );
    drop(client);
    let _ = std::fs::remove_dir_all(&base);
    Answers { hover, definition, hints }
}

/// Needs pyright, which counts in UTF-16 whatever it is offered.
#[test]
#[ignore]
fn a_utf16_server_renames_and_finds_a_name_after_an_emoji() {
    let base = std::env::temp_dir().join(format!("ideae-utf16-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let file = base.join("a.py");
    let text = "note = '😀😀'; value = 1\nprint('😀', value)\n";
    std::fs::write(&file, text).unwrap();
    let program = locate("pyright-langserver").expect("pyright is not installed");
    let client = LspClient::spawn("pyright-langserver", &program, &["--stdio"], &base, Value::Null).unwrap();
    client.did_open(&file, "python", text).unwrap();
    let uri = path_to_uri(&file);
    let used = position_of(text, text.rfind("value").unwrap());
    let declared = position_of(text, text.find("value").unwrap());
    let started = std::time::Instant::now();
    let found = loop {
        let links = client.definition(&uri, used).unwrap_or_default();
        if !links.is_empty() || started.elapsed() > Duration::from_secs(30) {
            break links;
        }
        thread::sleep(Duration::from_millis(200));
    };
    assert_eq!(found.first().map(|l| l.target_selection_range.start), Some(declared));
    let edit = client.rename(&uri, used, "total").unwrap().expect("an edit");
    let (_, edits) = edits_by_file(&edit).into_iter().next().expect("the file");
    drop(client);
    let _ = std::fs::remove_dir_all(&base);
    assert_eq!(apply_edits(text, &edits), "note = '😀😀'; total = 1\nprint('😀', total)\n");
}

fn position_of(text: &str, offset: usize) -> lsp_types::Position {
    let line_start = text[..offset].rfind('\n').map_or(0, |i| i + 1);
    let line = text[..line_start].matches('\n').count() as u32;
    lsp_types::Position::new(line, text[line_start..offset].chars().count() as u32)
}

/// The first file with `|` where the cursor is: completion there, the
/// item `chosen` picks taken as the editor takes it (its edit or
/// snippet over the typed word, resolved, the edits beside it, then its
/// command and what that asks back). The text after it, and the cursor.
fn accept(program: &str, files: &[(&str, &str)], chosen: &dyn Fn(&lsp_types::CompletionItem) -> bool) -> (String, usize) {
    let base = std::env::temp_dir().join(format!("ideae-accept-{program}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let text = files[0].1.replace('|', "");
    let cursor = files[0].1.find('|').unwrap();
    for (i, (name, content)) in files.iter().enumerate() {
        let path = base.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, if i == 0 { text.as_str() } else { content }).unwrap();
    }
    let file = base.join(files[0].0);
    let (language, _, args) = known(&file).unwrap();
    let command = locate(program).unwrap_or_else(|| panic!("{program} is not installed"));
    let root = project_root(program, &file, &base);
    let options = crate::lsp_install::init_options(program, &command);
    let client = LspClient::spawn(program, &command, args, &root, options).unwrap();
    client.did_open(&file, language, &text).unwrap();
    let uri = path_to_uri(&file);
    let typed: String = text[..cursor].chars().rev().take_while(|c| c.is_alphanumeric() || *c == '_').collect::<Vec<_>>().into_iter().rev().collect();
    let started = std::time::Instant::now();
    let item = loop {
        let items = match client.completion(&uri, position_of(&text, cursor), None) {
            Ok(lsp_types::CompletionResponse::Array(items)) => items,
            Ok(lsp_types::CompletionResponse::List(list)) => list.items,
            Err(_) => Vec::new(),
        };
        if let Some(item) = arrange_completions(items, &typed).into_iter().find(|item| chosen(item)) {
            break item;
        }
        assert!(started.elapsed() < Duration::from_secs(240), "{program}: the item never came");
        thread::sleep(Duration::from_secs(1));
    };
    eprintln!("{program}: {}", serde_json::to_string(&item).unwrap());

    let word = cursor - typed.len();
    let (mut range, mut new_text) = (word..cursor, item.label.clone());
    match &item.text_edit {
        Some(lsp_types::CompletionTextEdit::Edit(edit)) => {
            range = offset_of(&text, &edit.range.start)..offset_of(&text, &edit.range.end);
            new_text.clone_from(&edit.new_text);
        }
        Some(lsp_types::CompletionTextEdit::InsertAndReplace(edit)) => {
            range = offset_of(&text, &edit.replace.start)..offset_of(&text, &edit.replace.end);
            new_text.clone_from(&edit.new_text);
        }
        None => new_text = item.insert_text.clone().unwrap_or(new_text),
    }
    let mut caret = new_text.len()..new_text.len();
    if item.insert_text_format == Some(lsp_types::InsertTextFormat::SNIPPET) {
        (new_text, caret) = gpui_kit::base::input::expand_snippet(&new_text);
    }
    let mut after = format!("{}{new_text}{}", &text[..range.start], &text[range.end..]);
    let mut at = range.start + caret.start;
    let item = if item.additional_text_edits.is_none() && client.resolves_completions() {
        let resolved = client.resolve_completion(&uri, &item).unwrap();
        lsp_types::CompletionItem { command: resolved.command.clone().or(item.command), ..resolved }
    } else {
        item
    };
    if let Some(edits) = &item.additional_text_edits {
        let made = apply_edits_around(&text, range.clone(), new_text.len(), &after, edits);
        at += made.len() - after.len();
        after = made;
    }
    if let Some(command) = &item.command {
        client.did_change(&file, 0, &after).unwrap();
        let done = client.execute_command(command).unwrap();
        for edit in &done.edits {
            for (path, edits) in edits_by_file(edit) {
                assert_eq!(path.canonicalize().unwrap(), file.canonicalize().unwrap());
                after = apply_edits(&after, &edits);
            }
        }
        if let Some((_, selection)) = done.show {
            at = offset_of(&after, &selection.start);
        }
    }
    drop(client);
    let _ = std::fs::remove_dir_all(&base);
    (after, at)
}

/// rust-analyzer: a type not imported yet comes with its `use`, a
/// method as a snippet with the caret inside its parentheses.
#[test]
#[ignore]
fn rust_analyzer_completion_imports_and_snippets() {
    let cargo = ("Cargo.toml", "[package]\nname = \"probe\"\nversion = \"0.1.0\"\nedition = \"2021\"\n");
    let main = "fn main() {\n    let m: HashMa| = Default::default();\n}\n";
    let (text, _) = accept("rust-analyzer", &[("src/main.rs", main), cargo], &|item| item.label.starts_with("HashMap"));
    assert!(text.starts_with("use std::collections::HashMap;\n"), "{text}");
    assert!(text.contains("let m: HashMap<> = "), "the caret between the brackets: {text}");

    let main = "fn main() {\n    let mut v: Vec<u8> = Vec::new();\n    v.pu|\n}\n";
    let (text, at) = accept("rust-analyzer", &[("src/main.rs", main), cargo], &|item| item.label.starts_with("push"));
    assert!(text.contains("v.push("), "{text}");
    assert_eq!(&text[at - 1..at], "(", "the caret inside: {text}");
}

/// gopls: a package not imported yet gets its import.
#[test]
#[ignore]
fn gopls_completion_imports() {
    let main = "package main\n\nfunc main() {\n\t_ = strings.Spl|\n}\n";
    let (text, _) = accept("gopls", &[("main.go", main), ("go.mod", "module example.com/m\n\ngo 1.21\n")], &|item| item.label == "Split");
    assert!(text.contains("import \"strings\""), "{text}");
    assert!(text.contains("strings.Split("), "{text}");
}

/// kotlin-lsp: the item's edit is empty; its command asks the editor
/// to make the edit and to put the caret after it.
#[test]
#[ignore]
fn kotlin_lsp_completion_by_command() {
    let main = "data class Point(val x: Int, val yield: Int)\n\nfun main() {\n    val p = Point(1, 2)\n    println(p.yi|)\n}\n";
    let files = [
        ("src/main/kotlin/Main.kt", main),
        ("settings.gradle.kts", "rootProject.name = \"p\"\n"),
        ("build.gradle.kts", "plugins { kotlin(\"jvm\") version \"2.1.0\" }\nrepositories { mavenCentral() }\n"),
    ];
    let (text, at) = accept("kotlin-lsp", &files, &|item| item.label == "yield");
    assert!(text.contains("println(p.yield)"), "{text}");
    assert_eq!(&text[at..at + 1], ")", "the caret after it: {text}");
}

/// basedpyright: a name from the standard library not imported yet.
#[test]
#[ignore]
fn basedpyright_completion_imports() {
    let main = "def main():\n    return OrderedDic|\n";
    let (text, _) = accept("basedpyright-langserver", &[("main.py", main), ("pyproject.toml", "[project]\nname = \"p\"\n")], &|item| {
        item.label == "OrderedDict" && serde_json::to_string(item).unwrap().contains("collections")
    });
    assert!(text.contains("from collections import OrderedDict"), "{text}");
    assert!(text.contains("return OrderedDict"), "{text}");
}

/// typescript-language-server: an export of another file, imported.
#[test]
#[ignore]
fn typescript_completion_imports() {
    let main = "const x = greetEvery|\n";
    let other = "export function greetEveryone(): string { return \"hi\" }\n";
    let files = [("a.ts", main), ("b.ts", other), ("package.json", "{}\n"), ("tsconfig.json", "{}\n")];
    let (text, _) = accept("typescript-language-server", &files, &|item| item.label == "greetEveryone");
    assert!(text.contains("import { greetEveryone } from \"./b\""), "{text}");
    assert!(text.contains("const x = greetEveryone"), "{text}");
}

#[test]
#[ignore]
fn gopls_shows_types_and_parameter_names() {
    let main = "package main\n\nfunc add(left, right int) int { return left + right }\n\nfunc main() {\n\tx := add(1, 2)\n\t_ = x\n}\n";
    let answers = ask("gopls", &[("main.go", main), ("go.mod", "module example.com/m\n\ngo 1.21\n")], "add(1", true);
    assert!(answers.hover.contains("func add"), "{}", answers.hover);
    assert_eq!(answers.definition[0].target_selection_range.start.line, 2);
    assert!(answers.hints.iter().any(|h| h.contains("left")) && answers.hints.iter().any(|h| h.contains("int")), "{:?}", answers.hints);
}

#[test]
#[ignore]
fn typescript_shows_types_and_parameter_names() {
    let main = "function greet(name: string, times: number) {\n  return name.repeat(times)\n}\nconst x = greet(\"a\", 2)\n";
    let answers = ask("typescript-language-server", &[("a.ts", main), ("package.json", "{}\n")], "greet(\"a", true);
    assert!(answers.hover.contains("function greet"), "{}", answers.hover);
    assert_eq!(answers.definition[0].target_selection_range.start.line, 0);
    assert!(answers.hints.iter().any(|h| h.contains("name:")) && answers.hints.iter().any(|h| h.contains("string")), "{:?}", answers.hints);
}

/// Imports the Gradle build first: a minute or more, with network.
#[test]
#[ignore]
fn kotlin_lsp_shows_types_and_parameter_names() {
    let main = "fun greet(name: String, times: Int): String = name.repeat(times)\n\nfun main() {\n    val word = greet(\"hi\", 3)\n    println(word)\n}\n";
    let files = [
        ("src/main/kotlin/Main.kt", main),
        ("settings.gradle.kts", "rootProject.name = \"p\"\n"),
        ("build.gradle.kts", "plugins { kotlin(\"jvm\") version \"2.1.0\" }\nrepositories { mavenCentral() }\n"),
    ];
    let answers = ask("kotlin-lsp", &files, "greet(\"hi", true);
    assert!(answers.hover.contains("greet"), "{}", answers.hover);
    assert_eq!(answers.definition[0].target_selection_range.start.line, 0);
    assert!(answers.hints.iter().any(|h| h.contains("name")) && answers.hints.iter().any(|h| h.contains("String")), "{:?}", answers.hints);
}

#[test]
#[ignore]
fn basedpyright_shows_types_and_parameter_names() {
    let main = "def greet(name: str, times: int):\n    return name * times\n\n\nx = greet(\"a\", 2)\n";
    let answers = ask("basedpyright-langserver", &[("main.py", main), ("pyproject.toml", "[project]\nname = \"p\"\n")], "greet(\"a", true);
    assert!(answers.hover.contains("def greet"), "{}", answers.hover);
    assert_eq!(answers.definition[0].target_selection_range.start.line, 0);
    assert!(answers.hints.iter().any(|h| h.contains("name")) && answers.hints.iter().any(|h| h.contains("str")), "{:?}", answers.hints);
}

#[test]
#[ignore]
fn clangd_shows_types_and_parameter_names() {
    let main = "int add(int left, int right) { return left + right; }\nint main() {\n  auto x = add(1, 2);\n  return x;\n}\n";
    let answers = ask("clangd", &[("main.cpp", main), ("compile_flags.txt", "-std=c++17\n")], "add(1", true);
    assert!(answers.hover.contains("add"), "{}", answers.hover);
    assert_eq!(answers.definition[0].target_selection_range.start.line, 0);
    assert!(answers.hints.iter().any(|h| h.contains("left")) && answers.hints.iter().any(|h| h.contains("int")), "{:?}", answers.hints);
}

#[test]
#[ignore]
fn jdtls_shows_parameter_names() {
    let main = "public class Main {\n    static int add(int left, int right) { return left + right; }\n\n    public static void main(String[] args) {\n        var x = add(1, 2);\n        System.out.println(x);\n    }\n}\n";
    let answers = ask("jdtls", &[("src/Main.java", main)], "add(1", true);
    assert!(answers.hover.contains("add"), "{}", answers.hover);
    assert_eq!(answers.definition[0].target_selection_range.start.line, 1);
    assert!(answers.hints.iter().any(|h| h.contains("left")), "{:?}", answers.hints);
}

#[test]
#[ignore]
fn csharp_ls_shows_parameter_names() {
    let main = "class Program {\n    static int Add(int left, int right) => left + right;\n    static void Main() {\n        var x = Add(1, 2);\n        System.Console.WriteLine(x);\n    }\n}\n";
    let project = "<Project Sdk=\"Microsoft.NET.Sdk\">\n  <PropertyGroup>\n    <OutputType>Exe</OutputType>\n    <TargetFramework>net10.0</TargetFramework>\n  </PropertyGroup>\n</Project>\n";
    let answers = ask("csharp-ls", &[("Program.cs", main), ("p.csproj", project)], "Add(1", true);
    assert!(answers.hover.contains("Add"), "{}", answers.hover);
    assert_eq!(answers.definition[0].target_selection_range.start.line, 1);
    assert!(answers.hints.iter().any(|h| h.contains("left")), "{:?}", answers.hints);
}

#[test]
#[ignore]
fn lua_language_server_shows_types_and_parameter_names() {
    let main = "local function add(left, right)\n  return left + right\nend\n\nlocal x = add(1, 2)\nprint(x)\n";
    let answers = ask("lua-language-server", &[("main.lua", main)], "add(1", true);
    assert!(answers.hover.contains("add"), "{}", answers.hover);
    assert_eq!(answers.definition[0].target_selection_range.start.line, 0);
    assert!(answers.hints.iter().any(|h| h.contains("left")), "{:?}", answers.hints);
}

#[test]
#[ignore]
fn zls_shows_types_and_parameter_names() {
    let main = "const std = @import(\"std\");\n\nfn add(left: i32, right: i32) i32 {\n    return left + right;\n}\n\npub fn main() void {\n    const x = add(1, 2);\n    std.debug.print(\"{}\\n\", .{x});\n}\n";
    let answers = ask("zls", &[("main.zig", main)], "add(1", true);
    assert!(answers.hover.contains("add"), "{}", answers.hover);
    assert_eq!(answers.definition[0].target_selection_range.start.line, 2);
    assert!(answers.hints.iter().any(|h| h.contains("left")) && answers.hints.iter().any(|h| h.contains("i32")), "{:?}", answers.hints);
}

#[test]
#[ignore]
fn bash_language_server_finds_functions() {
    let main = "greet() {\n  echo hi\n}\n\ngreet world\n";
    let answers = ask("bash-language-server", &[("main.sh", main)], "greet world", false);
    assert_eq!(answers.definition[0].target_selection_range.start.line, 0);
}

#[test]
#[ignore]
fn the_extracted_servers_hover() {
    let css = ask("vscode-css-language-server", &[("a.css", "a {\n  color: red;\n}\n")], "color", false);
    assert!(css.hover.contains("color"), "{}", css.hover);
    let html = ask("vscode-html-language-server", &[("a.html", "<html>\n<body>\n<div class=\"x\"></div>\n</body>\n</html>\n")], "div", false);
    assert!(html.hover.contains("div"), "{}", html.hover);
    // Its schema comes from SchemaStore: needs network.
    let json = ask("vscode-json-language-server", &[("package.json", "{\n  \"name\": \"x\",\n  \"version\": \"1.0.0\"\n}\n")], "\"version", false);
    assert!(json.hover.to_lowercase().contains("version"), "{}", json.hover);
}

#[test]
#[ignore]
fn yaml_language_server_knows_a_workflow() {
    let workflow = "on: push\njobs:\n  build:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo hi\n";
    let answers = ask("yaml-language-server", &[(".github/workflows/ci.yml", workflow)], "runs-on", false);
    assert!(!answers.hover.is_empty());
}

#[test]
#[ignore]
fn taplo_knows_cargo_toml() {
    let manifest = "[package]\nname = \"x\"\nversion = \"0.1.0\"\nedition = \"2021\"\n";
    let answers = ask("taplo", &[("Cargo.toml", manifest)], "edition", false);
    assert!(answers.hover.to_lowercase().contains("edition"), "{}", answers.hover);
}

#[test]
#[ignore]
fn marksman_follows_links() {
    let doc = "# Title\n\nText.\n\n## Usage\n\nSee [usage](#usage).\n";
    let answers = ask("marksman", &[("README.md", doc), (".marksman.toml", "")], "(#usage", false);
    assert_eq!(answers.definition[0].target_range.start.line, 4);
}

#[test]
#[ignore]
fn docker_langserver_hovers() {
    let answers = ask("docker-langserver", &[("Dockerfile", "FROM alpine:3\nRUN echo hi\n")], "RUN", false);
    assert!(answers.hover.contains("RUN"), "{}", answers.hover);
}

#[test]
#[ignore]
fn terraform_ls_finds_variables() {
    let main = "variable \"region\" {\n  default = \"x\"\n}\n\noutput \"where\" {\n  value = var.region\n}\n";
    let answers = ask("terraform-ls", &[("main.tf", main)], "var.region", false);
    assert_eq!(answers.definition[0].target_range.start.line, 0);
}
