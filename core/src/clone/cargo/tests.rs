//! These build a small workspace with the cargo that runs the tests: they
//! fail when cargo lays out its fingerprints in a way not known here.

use super::*;
use crate::clone::tests::{repo, run_git, temp, worktree};

/// A workspace: `dep`, a library, and `app`, which uses it and whose build
/// script watches its checkout's HEAD by its absolute path, as ideae's does.
const FILES: &[(&str, &str)] = &[
    ("Cargo.toml", "[workspace]\nmembers = [\"app\", \"dep\"]\nresolver = \"3\"\n"),
    (".gitignore", "/target\n"),
    ("dep/Cargo.toml", "[package]\nname = \"dep\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
    ("dep/src/lib.rs", "pub fn answer() -> u32 { 42 }\n"),
    ("app/Cargo.toml", "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\ndep = { path = \"../dep\" }\n"),
    ("app/src/main.rs", "fn main() { println!(\"{} {}\", env!(\"APP_HEAD\"), dep::answer()); }\n"),
    (
        "app/build.rs",
        r#"fn main() {
    let git = |args: &[&str]| String::from_utf8(std::process::Command::new("git").args(args).output().unwrap().stdout).unwrap().trim().to_string();
    let dir = std::path::PathBuf::from(git(&["rev-parse", "--absolute-git-dir"]));
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed={}", dir.join("HEAD").display());
    println!("cargo:rustc-env=APP_HEAD={}", git(&["rev-parse", "--short", "HEAD"]));
}
"#,
    ),
];

/// `cargo build -v` in `dir`: its output.
fn build(dir: &Path) -> String {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let out = std::process::Command::new(cargo)
        .args(["build", "-v", "--offline"])
        .current_dir(dir)
        // CI sets it to always: "Fresh" would come wrapped in escapes.
        .env("CARGO_TERM_COLOR", "never")
        .env_remove("CARGO_TARGET_DIR")
        .env_remove("CARGO_BUILD_TARGET_DIR")
        .env_remove("CARGO_BUILD_BUILD_DIR")
        .env_remove("RUSTC_WRAPPER")
        .env_remove("CARGO_BUILD_RUSTC_WRAPPER")
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "{text}");
    text
}

fn built_fresh(log: &str, package: &str) -> bool {
    log.lines().any(|l| l.trim_start().starts_with(&format!("Fresh {package} ")))
}

/// A copy keeping times, for disks that cannot clone: what follows a clone
/// is the same.
fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let (source, dest) = (entry.path(), to.join(entry.file_name()));
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&source, &dest);
        } else {
            std::fs::copy(&source, &dest).unwrap();
            crate::clone::set_mtime(&dest, entry.metadata().unwrap().modified().unwrap()).unwrap();
        }
    }
}

#[test]
fn cargo_s_fingerprints_are_where_they_are_looked_for() {
    let root = temp("fingerprints");
    let main = repo(&root, FILES);
    build(&main);
    let profile = main.join("target/debug");
    let (units, runs) = fingerprints(&profile, &watched_roots(&main, &crate::clone::Here)).unwrap();
    assert!(units >= 4, "dep, app, app's build script and its run: {units}");
    assert_eq!(runs.len(), 1, "app's build script ran once: {runs:?}");
    assert!(runs[0].watches_roots, "it watches the checkout's HEAD");
    assert!(runs[0].dir.starts_with(&profile));
    assert!(runs[0].output.as_ref().is_some_and(|o| o.is_file()), "its output: {:?}", runs[0].output);
    let (_, others) = fingerprints(&profile, &[PathBuf::from("/elsewhere")]).unwrap();
    assert!(!others[0].watches_roots);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_profile_with_builds_and_no_known_fingerprints_is_refused() {
    let root = temp("unknown");
    std::fs::create_dir_all(root.join("debug/deps")).unwrap();
    std::fs::create_dir_all(root.join("debug/.fingerprint/x-1")).unwrap();
    assert!(matches!(fingerprints(&root.join("debug"), &[]), Err(NoClone::UnknownLayout(_))));
    assert!(fingerprints(&root.join("nothing"), &[]).is_ok());
    let _ = std::fs::remove_dir_all(&root);
}

/// The steps after a clone, on a copy: the workspace's crates are fresh in
/// the task, and the build script that watched the source's HEAD runs again
/// and stamps the task's commit. Without them every crate is built again.
#[test]
fn a_copied_target_with_times_and_scripts_set_right_builds_only_what_watched_the_source() {
    let root = temp("fresh");
    let main = repo(&root, FILES);
    build(&main);
    let task = worktree(&main, &root);
    copy_tree(&main.join("target/debug"), &task.join("target/debug"));
    let scripts = scrub(&task.join("target/debug"), &watched_roots(&main, &crate::clone::Here)).unwrap();
    assert_eq!(scripts, 1);
    assert!(super::super::match_mtimes(&main, &task, &crate::clone::Here).unwrap() >= 7);
    let log = build(&task);
    assert!(built_fresh(&log, "dep"), "{log}");
    assert!(!built_fresh(&log, "app"), "its build script ran again: {log}");
    let log = build(&task);
    assert!(built_fresh(&log, "app"), "and only once: {log}");

    // The task moves on; its stamp follows its HEAD, not the source's.
    std::fs::write(task.join("dep/src/lib.rs"), "pub fn answer() -> u32 { 43 }\n").unwrap();
    run_git(&task, &["commit", "-q", "-am", "second"]);
    let log = build(&task);
    assert!(!built_fresh(&log, "dep"), "{log}");
    let head = run_git(&task, &["rev-parse", "--short", "HEAD"]);
    let program = if cfg!(windows) { "app.exe" } else { "app" };
    let out = std::process::Command::new(task.join("target/debug").join(program)).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), format!("{head} 43"));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_copy_without_them_builds_the_workspace_again() {
    let root = temp("stale");
    let main = repo(&root, FILES);
    build(&main);
    let task = worktree(&main, &root);
    copy_tree(&main.join("target/debug"), &task.join("target/debug"));
    let log = build(&task);
    assert!(!built_fresh(&log, "dep"), "{log}");
    let _ = std::fs::remove_dir_all(&root);
}

/// The whole of it, where the disk can clone (APFS, btrfs, XFS, ReFS).
#[test]
fn a_cloned_target_is_fresh_in_the_task() {
    let root = temp("cloned");
    let main = repo(&root, FILES);
    build(&main);
    let task = worktree(&main, &root);
    let cloned = match clone_target(&main, &task, &crate::clone::Here) {
        Err(why @ (NoClone::Filesystem(_) | NoClone::OtherVolume)) => {
            eprintln!("not tried: {why}");
            return;
        }
        other => other.unwrap(),
    };
    assert_eq!(cloned.profiles, ["debug"]);
    assert_eq!(cloned.scripts, 1);
    assert!(task.join("target/CACHEDIR.TAG").is_file());
    assert!(built_fresh(&build(&task), "dep"));
    assert!(matches!(clone_target(&main, &task, &crate::clone::Here), Err(NoClone::Present)));
    let _ = std::fs::remove_dir_all(&root);
}
