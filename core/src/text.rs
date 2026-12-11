//! Text cut to be shown.

use std::borrow::Cow;

/// `text` in at most `most` characters, and `…` after them when it is cut,
/// so that what is shown does not look whole.
pub fn ellipsized(text: &str, most: usize) -> Cow<'_, str> {
    match text.char_indices().nth(most) {
        Some((at, _)) => Cow::Owned(format!("{}…", text.get(..at).unwrap_or(text))),
        None => Cow::Borrowed(text),
    }
}
