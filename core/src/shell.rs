//! Words for a shell: quoted so that it takes each whole and as it is, and
//! a line split back into its words.

/// In single quotes for sh: nothing in it expanded, a quote in it closed,
/// escaped and opened again.
pub fn posix(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// A word sh takes as it is without quotes: letters, digits and a few signs.
pub fn plain(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "_@%+=:,./-".contains(c))
}

/// [`posix`] only when the word needs it, for a line a person reads.
pub fn posix_if_needed(s: &str) -> String {
    if plain(s) { s.to_string() } else { posix(s) }
}

/// In single quotes for PowerShell, which doubles a quote in them.
pub fn powershell(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

/// Quoted for this platform's shell: PowerShell on Windows, sh elsewhere.
pub fn for_platform(s: &str) -> String {
    if cfg!(windows) { powershell(s) } else { posix(s) }
}

/// A shell line's words, with their quotes taken off; None when the
/// shell would make a word itself (`$VAR`, `~`, a command in backquotes),
/// which no reader of the line can see.
pub fn words(line: &str) -> Option<Vec<String>> {
    let (mut words, mut word, mut quote, mut any) = (Vec::new(), String::new(), None, false);
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (None | Some('"'), '$' | '`') => return None,
            (None, '~') if !any => return None,
            (None, c) if c.is_whitespace() => {
                if any {
                    words.push(std::mem::take(&mut word));
                    any = false;
                }
            }
            (None, '\'' | '"') => {
                quote = Some(c);
                any = true;
            }
            (Some(q), c) if c == q => quote = None,
            (None | Some('"'), '\\') => {
                word.extend(chars.next());
                any = true;
            }
            (_, c) => {
                word.push(c);
                any = true;
            }
        }
    }
    if any {
        words.push(word);
    }
    Some(words)
}

#[cfg(test)]
mod tests {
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
}
