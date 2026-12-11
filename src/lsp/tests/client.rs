use super::*;

#[test]
fn the_parameter_being_written_is_found_in_the_signature() {
    let help = |label: &str, parameters: Vec<lsp_types::ParameterLabel>, active: u32| lsp_types::SignatureHelp {
        signatures: vec![lsp_types::SignatureInformation {
            label: label.into(),
            documentation: None,
            parameters: Some(parameters.into_iter().map(|label| lsp_types::ParameterInformation { label, documentation: None }).collect()),
            active_parameter: None,
        }],
        active_signature: Some(0),
        active_parameter: Some(active),
    };
    let offsets = |start, end| lsp_types::ParameterLabel::LabelOffsets([start, end]);
    let (label, range) = signature_shown(&help("fn put(key: &str, value: u32)", vec![offsets(7, 16), offsets(18, 28)], 1)).unwrap();
    assert_eq!(&label[range.unwrap()], "value: u32");
    // Offsets are in UTF-16 units: `é` is one, two bytes.
    let (label, range) = signature_shown(&help("fn é(a: u8, b: u8)", vec![offsets(5, 10), offsets(12, 17)], 1)).unwrap();
    assert_eq!(&label[range.unwrap()], "b: u8");
    let named = lsp_types::ParameterLabel::Simple("b int".into());
    let (label, range) = signature_shown(&help("func f(a int, b int)", vec![lsp_types::ParameterLabel::Simple("a int".into()), named], 1)).unwrap();
    assert_eq!(&label[range.unwrap()], "b int");
    assert_eq!(signature_shown(&help("fn none()", vec![], 0)).unwrap().1, None);
}

#[test]
fn edits_apply_from_the_end() {
    let at = |line: u32, from: u32, to: u32, new: &str| lsp_types::TextEdit {
        range: lsp_types::Range::new(lsp_types::Position::new(line, from), lsp_types::Position::new(line, to)),
        new_text: new.to_string(),
    };
    let text = "let aé = foo(aé);\nprint(aé)\n";
    let renamed = apply_edits(text, &[at(0, 4, 6, "total"), at(0, 13, 15, "total"), at(1, 6, 8, "total")]);
    assert_eq!(renamed, "let total = foo(total);\nprint(total)\n", "columns are characters, and every range is of the text as it was");
    assert_eq!(apply_edits("a\n", &[at(5, 0, 0, "end")]), "a\nend", "past the end is the end");
    // One reaching into another, and one inside a letter of two bytes: left out, the rest made.
    assert_eq!(apply_edits("abcdef\n", &[at(0, 2, 5, "X"), at(0, 0, 3, "Y"), at(0, 5, 6, "Z")]), "abXZ\n");
    assert_eq!(apply_edits("\u{e9}a\n", &[at(0, 1, 2, "b")]), "\u{e9}b\n");
}

#[test]
fn uris_round_trip() {
    let path = if cfg!(windows) { PathBuf::from(r"C:\Users\A B\src\main.rs") } else { PathBuf::from("/home/a b/src/main.rs") };
    let uri = path_to_uri(&path);
    assert!(!uri.contains(' ') && !uri.contains('\\'), "{uri}");
    assert_eq!(uri_to_path(&uri), Some(path));
    if !cfg!(windows) {
        assert_eq!(uri_to_path("file:///tmp/50%_\u{441}\u{43a}.rs"), Some(PathBuf::from("/tmp/50%_\u{441}\u{43a}.rs")), "a bare % before a letter of two bytes");
    }
    if cfg!(windows) {
        assert_eq!(uri, "file:///C:/Users/A%20B/src/main.rs");
        assert_eq!(uri_to_path("file:///c%3A/Users/x.rs"), Some(PathBuf::from(r"C:\Users\x.rs")));
    }
}

/// Needs gopls: `cargo test -- --ignored`.
#[test]
#[ignore]
fn gopls_definition_across_packages() {
    let root = std::env::temp_dir().join(format!("ideae-gopls-{}", std::process::id()));
    std::fs::create_dir_all(root.join("greet")).unwrap();
    std::fs::write(root.join("go.mod"), "module example.com/m\n\ngo 1.21\n").unwrap();
    std::fs::write(root.join("greet/greet.go"), "package greet\n\n// Hello says hi.\nfunc Hello() string { return \"hi\" }\n").unwrap();
    let file = root.join("main.go");
    let text = "package main\n\nimport \"example.com/m/greet\"\n\nfunc main() { _ = greet.Hello() }\n";
    std::fs::write(&file, text).unwrap();
    let (line, row) = text.lines().enumerate().find(|(_, l)| l.contains("greet.Hello(")).unwrap();
    let col = row.find("Hello").unwrap() as u32;

    let client = LspClient::spawn("gopls", Path::new("gopls"), &[], &root, Value::Null).unwrap();
    client.did_open(&file, "go", text).unwrap();
    let links = client
        .definition(&path_to_uri(&file), lsp_types::Position::new(line as u32, col + 2))
        .unwrap();
    let target = uri_to_path(links[0].target_uri.as_str()).unwrap();
    assert_eq!(target, root.join("greet/greet.go"));
    assert_eq!(links[0].target_selection_range.start.line, 3);

    let hover = client.hover(&path_to_uri(&file), lsp_types::Position::new(line as u32, col + 2)).unwrap();
    assert!(format!("{hover:?}").contains("Hello"));
    let _ = std::fs::remove_dir_all(&root);
}

/// Needs rust-analyzer: `cargo test -- --ignored`. The root comes from
/// project_root, as in the app: the directory above is no cargo project.
/// What the editor asks of a server beyond navigation, on a crate made
/// for it: what is wrong, the fix offered, completion, rename, format.
#[test]
#[ignore]
fn rust_analyzer_completes_fixes_renames_and_formats() {
    let root = std::env::temp_dir().join(format!("ideae-ra-{}", std::process::id()));
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("Cargo.toml"), "[package]\nname = \"probe\"\nversion = \"0.1.0\"\nedition = \"2021\"\n").unwrap();
    let file = root.join("src/main.rs");
    let text = "fn greeting() -> String {\n    String::new()\n}\n\nfn main() {\n    let   words = greeting();\n    let n: u32 = words;\n    println!(\"{}\", n);\n}\n";
    std::fs::write(&file, text).unwrap();
    let client = LspClient::spawn("rust-analyzer", Path::new("rust-analyzer"), &[], &root, Value::Null).unwrap();
    client.did_open(&file, "rust", text).unwrap();
    let uri = path_to_uri(&file);
    let wait = |what: &str, done: &mut dyn FnMut() -> bool| {
        let started = std::time::Instant::now();
        while !done() {
            assert!(started.elapsed() < Duration::from_secs(240), "{what} never came");
            thread::sleep(Duration::from_secs(1));
        }
    };

    let mut wrong = Vec::new();
    wait("the type error", &mut || {
        wrong = client.problems(&uri).1;
        wrong.iter().any(|d| d.range.start.line == 6)
    });

    let mut items = Vec::new();
    wait("completion", &mut || {
        let typed = text.replace("words = greeting()", "words = gre()");
        client.did_change(&file, 0, &typed).unwrap();
        items = match client.completion(&uri, lsp_types::Position::new(5, 21), None) {
            Ok(lsp_types::CompletionResponse::Array(items)) => items,
            Ok(lsp_types::CompletionResponse::List(list)) => list.items,
            Err(_) => Vec::new(),
        };
        items.iter().any(|item| item.label.starts_with("greeting"))
    });
    client.did_change(&file, 0, text).unwrap();

    let mut renamed = None;
    wait("rename", &mut || {
        renamed = client.rename(&uri, lsp_types::Position::new(0, 4), "salute").ok().flatten();
        renamed.is_some()
    });
    let edits = edits_by_file(&renamed.unwrap());
    let (path, edits) = &edits[0];
    assert_eq!(path.canonicalize().unwrap(), file.canonicalize().unwrap());
    let after = apply_edits(text, edits);
    assert!(after.contains("fn salute()") && after.contains("words = salute()"), "{after}");

    let formatted = apply_edits(text, &client.formatting(&uri, 4, true).unwrap());
    assert!(formatted.contains("    let words = greeting();"), "{formatted}");

    let line = lsp_types::Range::new(lsp_types::Position::new(5, 10), lsp_types::Position::new(5, 10));
    let actions = client.code_actions(&uri, line).unwrap();
    assert!(!actions.is_empty(), "something is offered on a `let`");
    let action = match actions[0].edit {
        Some(_) => actions[0].clone(),
        None => client.resolve_code_action(&uri, &actions[0]).unwrap(),
    };
    assert!(action.edit.is_some(), "{action:?}");

    let found = client.workspace_symbols("greet").unwrap();
    assert!(found.iter().any(|s| s.name == "greeting" && s.kind == 12 && s.line == 0), "{found:?}");
    let typed = text.replace("greeting();", "greeting(");
    client.did_change(&file, 0, &typed).unwrap();
    let help = client.signature_help(&uri, lsp_types::Position::new(5, 31)).unwrap().expect("inside a call");
    assert!(help.signatures[0].label.contains("fn greeting() -> String"), "{help:?}");
    client.did_change(&file, 0, text).unwrap();
    let legend = client.semantic_legend();
    assert!(legend.iter().any(|name| name == "function"), "{legend:?}");
    let all = lsp_types::Range::new(lsp_types::Position::new(0, 0), lsp_types::Position::new(9, 0));
    let tokens = client.semantic_tokens(&uri, all).unwrap();
    // `fn greeting`: the first token named is the function, at 0:3.
    let first = tokens.data.iter().find(|t| legend[t.token_type as usize] == "function").unwrap();
    assert_eq!((first.delta_start, first.length), (3, 8));
    // `let   words`: its type, after the name.
    let hints = client.inlay_hints(&uri, all).unwrap();
    let words = hints.iter().find(|h| h.position == lsp_types::Position::new(5, 15)).unwrap_or_else(|| panic!("no hint after `words`: {hints:?}"));
    let label = match &words.label {
        lsp_types::InlayHintLabel::String(label) => label.clone(),
        lsp_types::InlayHintLabel::LabelParts(parts) => parts.iter().map(|p| p.value.as_str()).collect(),
    };
    assert!(label.contains("String"), "{hints:?}");
    assert_eq!(words.kind, Some(lsp_types::InlayHintKind::TYPE));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
#[ignore]
fn rust_analyzer_local_definition() {
    let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let file = crate_dir.join("src/git.rs");
    let root = project_root("rust-analyzer", &file, crate_dir.parent().unwrap());
    assert_eq!(root, crate_dir);

    let text = std::fs::read_to_string(&file).unwrap();
    let (use_line, row) = text.lines().enumerate().find(|(_, l)| l.contains("} else if line.starts_with")).unwrap();
    let col = row.find("line.").unwrap() as u32 + 1;
    let (decl_line, _) = text.lines().enumerate().find(|(_, l)| l.trim_start().starts_with("for line in patch.lines()")).unwrap();

    let client = LspClient::spawn("rust-analyzer", Path::new("rust-analyzer"), &[], &root, Value::Null).unwrap();
    client.did_open(&file, "rust", &text).unwrap();
    let uri = path_to_uri(&file);
    let started = std::time::Instant::now();
    let links = loop {
        let links = client.definition(&uri, lsp_types::Position::new(use_line as u32, col)).unwrap_or_default();
        if !links.is_empty() || started.elapsed() > Duration::from_secs(180) {
            break links;
        }
        thread::sleep(Duration::from_secs(2));
    };
    eprintln!("answered after {:?}", started.elapsed());
    assert!(!links.is_empty(), "no definition");
    assert_eq!(uri_to_path(links[0].target_uri.as_str()).unwrap(), file);
    assert_eq!(links[0].target_selection_range.start.line as usize, decl_line);
}
