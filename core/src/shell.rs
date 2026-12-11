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
mod tests;
