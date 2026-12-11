#[test]
fn a_name_of_before_is_kept_while_it_is_there() {
    let dir = std::env::temp_dir().join(format!("ideae-per-state-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let state = std::ffi::OsStr::new("/scratch/state.json");
    let new = super::per_state(&dir, "daemon", ".sock", state.as_encoded_bytes(), state);
    assert_eq!(new, dir.join(format!("daemon-{:016x}.sock", super::stable_hash(b"/scratch/state.json"))));
    use std::hash::{Hash as _, Hasher as _};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    state.hash(&mut h);
    let old = dir.join(format!("daemon-{:016x}.sock", h.finish()));
    std::fs::write(&old, "").unwrap();
    assert_eq!(super::per_state(&dir, "daemon", ".sock", state.as_encoded_bytes(), state), old, "an older build's daemon is found");
    std::fs::remove_file(&old).unwrap();
    assert_eq!(super::per_state(&dir, "daemon", ".sock", state.as_encoded_bytes(), state), new);
    // Where there are no sockets (Windows), the address written beside the name tells it is there.
    std::fs::write(old.with_extension("addr"), "").unwrap();
    assert_eq!(super::per_state(&dir, "daemon", ".sock", state.as_encoded_bytes(), state), old);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Without the session's variables (ssh), the same folder as with them.
#[cfg(target_os = "macos")]
#[test]
fn the_sockets_folder_is_the_desktop_s_without_its_variables() {
    let Some(tmp) = std::env::var_os(crate::test_tmp::WAS).or_else(|| std::env::var_os("TMPDIR")) else { return };
    let with = std::path::PathBuf::from(tmp).join("x");
    let canon = |p: &std::path::Path| std::fs::canonicalize(p.parent().unwrap()).unwrap();
    assert_eq!(canon(&super::no_runtime_var("x")), canon(&with));
}
