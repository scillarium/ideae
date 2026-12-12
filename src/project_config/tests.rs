use super::*;

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ideae-config-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn suggests_from_the_files_a_project_has() {
    let root = scratch("suggest");
    std::fs::write(root.join("package.json"), r#"{"scripts":{"dev":"vite","test":"vitest"}}"#).unwrap();
    std::fs::write(root.join("pnpm-lock.yaml"), "").unwrap();
    std::fs::write(root.join(".env.example"), "A=1").unwrap();
    let s = suggest(&root);
    assert_eq!(s.setup, ["pnpm install --frozen-lockfile"]);
    assert_eq!(s.check, "pnpm test");
    assert_eq!(s.copy, [".env"]);
    assert_eq!(s.services.first().map(|s| s.name.as_str()), Some("dev"));

    let root = scratch("suggest-rust-go");
    std::fs::write(root.join("Cargo.toml"), "").unwrap();
    std::fs::write(root.join("go.mod"), "").unwrap();
    let s = suggest(&root);
    assert_eq!(s.check, "cargo test", "the first tool found gives the check");
    assert_eq!(s.setup, ["go mod download"]);
    assert!(s.copy.is_empty());
    assert!(s.cloned.is_empty(), "no Cargo.lock, nothing built to clone from");
    std::fs::write(root.join("Cargo.lock"), "").unwrap();
    assert_eq!(suggest(&root).cloned, ["target"]);

    let root = scratch("suggest-npm");
    std::fs::write(root.join("package.json"), r#"{"scripts":{"test":"echo \"Error: no test specified\" && exit 1"}}"#).unwrap();
    std::fs::write(root.join("package-lock.json"), "{}").unwrap();
    std::fs::write(root.join("gradlew"), "").unwrap();
    let s = suggest(&root);
    assert_eq!(s.setup, ["npm ci"]);
    assert_eq!(s.check, "./gradlew test", "npm's placeholder is no test");
    assert!(s.cloned.is_empty(), "node_modules only when the user lists it");
    assert!(suggest(&scratch("suggest-empty")).is_empty());
    for name in ["suggest", "suggest-rust-go", "suggest-npm", "suggest-empty"] {
        let _ = std::fs::remove_dir_all(scratch(name));
    }
}

#[test]
fn the_file_is_written_and_read_back_keeping_the_rest() {
    let text = "# ours\n[[service]]\nname = \"web\" # the site\ncommand = \"npm run dev\"\nport = 3000\n";
    let mut config = parse(text).unwrap();
    config.task = TaskSetup {
        setup: vec!["npm ci".into(), "make gen".into()],
        teardown: vec!["docker compose down".into()],
        check: "npm test".into(),
        copy: Some(vec![".env".into()]),
        cloned: vec!["target".into()],
    };
    let out = render(Some(text), &config).unwrap();
    assert!(out.contains("clone = [\"target\"]"), "{out}");
    assert!(out.contains("# ours") && out.contains("# the site"), "comments stay:\n{out}");
    assert!(out.find("[task]") < out.find("[[service]]"), "the task's part first:\n{out}");
    assert_eq!(parse(&out).unwrap(), config);

    config.service.push(Service { name: "api".into(), command: "make api".into(), port: Some(8080), url: None, env: Default::default(), cwd: Some("api".into()) });
    config.task = TaskSetup::default();
    let out = render(Some(&out), &config).unwrap();
    assert!(!out.contains("[task]"), "nothing left of it:\n{out}");
    assert_eq!(parse(&out).unwrap(), config);

    let only_cloned = Config { task: TaskSetup { cloned: vec!["target".into()], ..Default::default() }, ..Default::default() };
    assert_eq!(parse(&render(None, &only_cloned).unwrap()).unwrap(), only_cloned, "a task part of folders to clone alone stays");

    let fresh = render(None, &config).unwrap();
    assert!(fresh.starts_with("# What ideae does"));
    assert_eq!(parse(&fresh).unwrap(), config);
    // One string of lines reads as a list.
    let lines = parse("[task]\nsetup = \"npm ci\\n\\nmake\"\n").unwrap();
    assert_eq!(lines.task.setup, ["npm ci", "make"]);
}

#[test]
fn trust_follows_the_commands() {
    let a = TaskSetup { setup: vec!["npm ci".into()], ..Default::default() };
    let mut b = a.clone();
    b.copy = Some(vec![".env".into()]);
    assert_eq!(trust_key(&a), trust_key(&b), "files to copy run nothing");
    b.cloned = vec!["target".into()];
    assert_eq!(trust_key(&a), trust_key(&b), "nor folders to clone");
    b.check = "npm test".into();
    assert_ne!(trust_key(&a), trust_key(&b));
    let moved = TaskSetup { teardown: vec!["npm ci".into()], ..Default::default() };
    assert_ne!(trust_key(&a), trust_key(&moved), "the same command elsewhere is another");
    assert_eq!(trust_key(&TaskSetup::default()), None);
    assert_eq!(trust_key(&a).map(|k| k.len()), Some(32));
}

#[test]
fn an_integration_for_the_team_goes_into_the_file() {
    let entry = crate::layers::Entry { id: "acme".into(), kind: Some("jira".into()), url: Some("https://example.atlassian.net".into()), keys: Some(vec!["DEV".into()]), ..Default::default() };
    let text = "# ours\n[task]\ncheck = \"cargo test\"\n";
    let out = super::render_integration(Some(text), &entry).unwrap();
    assert!(out.starts_with("# ours\n[task]"), "{out}");
    let layer = crate::layers::team_layer(&out).unwrap();
    assert_eq!(layer.integrations, vec![entry]);
    assert_eq!(super::parse(&out).unwrap().task.check, "cargo test");
}

#[test]
fn your_own_settings_come_before_the_file() {
    let file = Config { task: TaskSetup { check: "make test".into(), ..Default::default() }, ..Default::default() };
    let own = Config { task: TaskSetup { check: "make quick".into(), ..Default::default() }, ..Default::default() };
    let r = choose(Some(own.clone()), || Ok(Some(file.clone())), || unreachable!());
    assert_eq!((r.config, r.from_file), (own, false));
    let r = choose(None, || Ok(None), || Ok(Some(file.clone())));
    assert_eq!((r.config.task.check.as_str(), r.from_file), ("make test", true), "the main checkout's file when the worktree has none");
    let r = choose(None, || Err("bad".into()), || Ok(Some(file.clone())));
    assert_eq!(r.error.as_deref(), Some("bad"));
    assert_eq!(choose(None, || Ok(None), || Ok(None)), Resolved::default());

    let (project, task) = (scratch("own-project"), scratch("own-task"));
    std::fs::write(project.join(FILE), "[task]\ncheck = \"make test\"\n").unwrap();
    register(&task, &project);
    assert_eq!(resolve(&task).config.task.check, "make test");
    set_own(&project, Some(Config::default()));
    assert!(!resolve(&task).from_file);
    set_own(&project, None);
    let _ = (std::fs::remove_dir_all(project), std::fs::remove_dir_all(task));
}

#[test]
fn runs_bounded_and_says_how_it_went() {
    let dir = scratch("run");
    let cancel = AtomicBool::new(false);
    let ok = run(&["echo one".into(), "printf '\\033[31mred\\033[0m\\n' >&2".into()], &dir, &[], Duration::from_secs(10), &cancel);
    assert!(ok.ok(), "{ok:?}");
    assert_eq!(ok.output, "one\nred\n");
    let failed = run(&["echo a".into(), "exit 3".into(), "echo never".into()], &dir, &[("X".into(), "y".into())], Duration::from_secs(10), &cancel);
    assert_eq!((failed.code, failed.output.as_str()), (Some(3), "a\n"));
    let slow = run(&["sleep 5".into()], &dir, &[], Duration::from_millis(200), &cancel);
    assert!(slow.timed_out && !slow.ok());
    assert_eq!(tail("1\n2\n3\n", 2), "2\n3");
    assert_eq!(plain(b"10%\r50%\r100%\ndone"), "100%\ndone");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_setup_script_tells_how_it_ended() {
    if cfg!(windows) {
        return;
    }
    let dir = scratch("script");
    let status = dir.join("status");
    let body = setup_script(&["echo 'it''s'".into(), "false".into(), "echo never".into()], &status);
    std::fs::write(dir.join("setup.sh"), body).unwrap();
    let out = std::process::Command::new("sh").arg(dir.join("setup.sh")).current_dir(&dir).output().unwrap();
    assert_eq!(std::fs::read_to_string(&status).unwrap(), "1");
    let text = plain(&out.stdout);
    assert!(text.contains("its") && text.contains("Setup failed") && !text.contains("never"), "{text}");
    let _ = std::fs::remove_dir_all(dir);
}
