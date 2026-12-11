use super::*;

#[test]
fn a_quoted_word_comes_back_whole() {
    for word in ["plain", "with space", "it's", "'", "$HOME `x` \\n", "", "naïve 日本"] {
        assert_eq!(words(&posix(word)), Some(vec![word.to_string()]), "{word:?}");
        assert_eq!(words(&format!("a {} b", posix_if_needed(word))), Some(vec!["a".into(), word.to_string(), "b".into()]), "{word:?}");
    }
}

#[test]
fn only_what_needs_it_is_quoted() {
    assert_eq!(posix_if_needed("src/a-b_c.rs"), "src/a-b_c.rs");
    assert_eq!(posix_if_needed("a b"), "'a b'");
    assert_eq!(posix_if_needed(""), "''", "an empty word is kept as one");
    assert_eq!(posix("it's"), r"'it'\''s'");
    assert_eq!(powershell("it's"), "'it''s'");
}

#[test]
fn a_word_the_shell_makes_is_not_read() {
    assert_eq!(words("cd $HOME"), None);
    assert_eq!(words("cd ~/x"), None);
    assert_eq!(words("echo \"a `b`\""), None);
    assert_eq!(words("echo '$HOME'"), Some(vec!["echo".into(), "$HOME".into()]));
    assert_eq!(words(r"a\ b 'c d' "), Some(vec!["a b".into(), "c d".into()]));
}
