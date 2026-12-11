use super::{slashed, slashed_keys};
use std::{collections::BTreeMap, path::Path};

/// Keys are parted by `/` on every system; a `\` is a separator on Windows alone.
#[test]
fn a_path_is_keyed_with_slashes() {
    assert_eq!(slashed(&Path::new("src").join("a.rs")), "src/a.rs");
    let old = BTreeMap::from([("src\\a.rs".to_string(), 1)]);
    let now = slashed_keys(old);
    if cfg!(windows) {
        assert_eq!(slashed(Path::new("src\\a.rs")), "src/a.rs");
        assert!(now.contains_key("src/a.rs"), "a key of before, found again");
    } else {
        assert_eq!(slashed(Path::new("a\\b.rs")), "a\\b.rs", "part of the name");
        assert!(now.contains_key("src\\a.rs"));
    }
}
