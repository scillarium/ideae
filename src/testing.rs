//! What tests set up again and again: a folder of their own, a shell script
//! run in it, a throwaway repository.

use std::path::{Path, PathBuf};

/// An empty folder of this run's (the run's own temporary one), named
/// after the test.
pub fn fresh(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ideae-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Runs `script` by bash in `dir`, stopping at the first line that fails,
/// which fails the test.
#[cfg_attr(not(unix), allow(dead_code))]
pub fn sh(dir: &Path, script: &str) {
    assert!(std::process::Command::new("bash").arg("-ec").arg(script).current_dir(dir).status().unwrap().success(), "{script}");
}

/// `repo` in `dir`, on `main`, with a name and an address to commit as
/// (the app commits there too), then `then` run in it.
#[cfg_attr(not(unix), allow(dead_code))]
pub fn new_repo(dir: &Path, then: &str) {
    sh(dir, &format!("git init -q -b main repo; cd repo; git config user.email t@t; git config user.name t\n{then}"));
}
