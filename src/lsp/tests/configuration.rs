use super::*;

/// A jdtls workspace goes with its project; one without a mark is not ours to judge.
#[test]
fn jdtls_workspaces_of_projects_gone_are_pruned() {
    let home = std::env::temp_dir().join(format!("ideae-jdtls-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    for (name, project) in [("kept", Some(home.clone())), ("gone", Some(home.join("no-such-project"))), ("unmarked", None)] {
        std::fs::create_dir_all(home.join(name)).unwrap();
        if let Some(project) = project {
            std::fs::write(home.join(name).join(PROJECT_MARK), project.to_string_lossy().as_bytes()).unwrap();
        }
    }
    prune_jdtls_in(&home);
    assert!(home.join("kept").exists() && home.join("unmarked").exists() && !home.join("gone").exists());
    let _ = std::fs::remove_dir_all(&home);
}

/// kotlin-lsp shows a kind of hint only when it is named as on.
#[test]
fn kotlin_lsp_is_told_which_hints_to_show() {
    let kotlin = section(&settings("kotlin-lsp"), "jetbrains.kotlin");
    assert_eq!(kotlin["hints"]["type.variable"], Value::Bool(true));
    assert_eq!(kotlin["hints"]["parameters"], Value::Bool(true));
    assert_eq!(section(&settings("intelephense"), "intelephense"), Value::Null);
}

/// gopls asks for its settings after starting with them: the answer
/// must not take back the hints its options turned on.
#[test]
fn gopls_is_asked_what_it_started_with() {
    let asked = section(&settings("gopls"), "gopls");
    assert_eq!(asked, init_options("gopls"));
    assert_eq!(asked["hints"]["parameterNames"], Value::Bool(true));
    assert_eq!(section(&settings("lua-language-server"), "Lua.hint.enable"), Value::Bool(true));
    assert_eq!(section(&settings("gopls"), "nothing.here"), Value::Null);
}

#[test]
fn files_find_their_server_by_extension_or_name() {
    let program = |path: &str| known(Path::new(path)).map(|(language, program, _)| (language, program));
    assert_eq!(program("/a/Dockerfile"), Some(("dockerfile", "docker-langserver")));
    assert_eq!(program("/a/Dockerfile.dev"), Some(("dockerfile", "docker-langserver")));
    assert_eq!(program("/a/app.dockerfile"), Some(("dockerfile", "docker-langserver")));
    assert_eq!(program("/a/.bashrc"), Some(("shellscript", "bash-language-server")));
    assert_eq!(program("/a/Gemfile"), Some(("ruby", "ruby-lsp")));
    assert_eq!(program("/a/main.py"), Some(("python", "basedpyright-langserver")));
    assert_eq!(program("/a/x.hpp"), Some(("cpp", "clangd")));
    assert_eq!(program("/a/Cargo.toml"), Some(("toml", "taplo")));
    assert_eq!(program("/a/dockerfile_test.go"), Some(("go", "gopls")));
    assert_eq!(program("/a/Gemfile.lock"), None);
    assert_eq!(program("/a/tsconfig.app.json"), Some(("jsonc", "vscode-json-language-server")));
    assert_eq!(program("/a/tsconfig.ts"), Some(("typescript", "typescript-language-server")));
    assert_eq!(program("/a/data.json"), Some(("json", "vscode-json-language-server")));
    assert_eq!(program("/a/notes.txt"), None);
}

#[test]
fn every_extension_has_one_server() {
    let mut seen = HashSet::new();
    for def in SERVERS {
        assert!(!def.languages.is_empty(), "{}", def.program);
        // A language's other servers serve what its first does.
        if ALTERNATIVES.iter().any(|(_, _, programs)| programs[1..].contains(&def.program)) {
            continue;
        }
        for (ext, _) in def.languages {
            assert!(seen.insert(*ext), ".{ext} twice");
        }
    }
}

#[test]
fn jvm_servers_give_memory_back() {
    assert_eq!(java_options("rust-analyzer", None), None);
    let ours = java_options("kotlin-lsp", None).unwrap();
    assert!(ours.to_string_lossy().starts_with("-XX:+IgnoreUnrecognizedVMOptions "));
    let with_user = java_options("jdtls", Some("-Xmx4g".into())).unwrap();
    assert!(with_user.to_string_lossy().ends_with(" -Xmx4g"));
}

#[test]
fn a_language_runs_the_server_chosen_for_it() {
    let mut settings = crate::state::Settings::default();
    assert_eq!(chosen("php", &settings), "intelephense");
    settings.lsp_choice.insert("php".into(), "phpactor".into());
    assert_eq!(chosen("php", &settings), "phpactor");
    settings.lsp_choice.insert("php".into(), "gone".into());
    assert_eq!(chosen("php", &settings), "intelephense");
    for (_, _, programs) in ALTERNATIVES {
        for program in *programs {
            assert!(SERVERS.iter().any(|d| d.program == *program), "{program}");
        }
    }
}
