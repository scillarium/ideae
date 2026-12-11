//! What the editor does to lines and words on a key: delete, duplicate,
//! move and join lines, change case, find the next occurrence. Each is the
//! text to put in place of a range, and what to select after.

use std::ops::Range;

#[derive(Debug, PartialEq)]
pub struct Edit {
    /// What is replaced.
    pub range: Range<usize>,
    pub text: String,
    /// The selection after, in the new text.
    pub select: Range<usize>,
}

/// How the lines of `now` differ from those of `committed`: by row, the
/// added ones, the changed ones, and the rows before which lines are gone
/// (the row after the last, when the end is gone).
#[derive(Debug, Default, PartialEq)]
pub struct LineChanges {
    pub added: Vec<usize>,
    pub changed: Vec<usize>,
    pub gone_before: Vec<usize>,
}

#[cfg(test)]
pub fn line_changes(committed: &str, now: &str) -> LineChanges {
    LineChanges::of(&change_runs(committed, now))
}

impl LineChanges {
    pub fn of(runs: &[ChangeRun]) -> Self {
        let mut found = LineChanges::default();
        for run in runs {
            match (run.old.is_empty(), run.new.is_empty()) {
                (true, _) => found.added.extend(run.new.clone()),
                (false, false) => found.changed.extend(run.new.clone()),
                (false, true) => found.gone_before.push(run.new.start),
            }
        }
        found
    }
}

/// One change of the text: the rows it had and the rows it has now, either
/// empty when lines were only added or only taken away.
#[derive(Clone, Debug, PartialEq)]
pub struct ChangeRun {
    pub old: Range<usize>,
    pub new: Range<usize>,
}

impl ChangeRun {
    /// Whether its mark in the gutter is on `row`: one of its rows, or for
    /// lines only taken away, the row before which they were.
    pub fn is_at(&self, row: usize) -> bool {
        self.new.contains(&row) || (self.new.is_empty() && self.new.start == row)
    }
}

/// Where a text's lines went when it was replaced: those before and after
/// the part that differs are the same lines. Cheap, for a whole file reloaded.
pub struct LineShift {
    before: usize,
    old_end: usize,
    new_end: usize,
}

impl LineShift {
    pub fn of(old: &str, new: &str) -> Self {
        let (old, new): (Vec<&str>, Vec<&str>) = (old.split('\n').collect(), new.split('\n').collect());
        let before = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
        let after = old[before..].iter().rev().zip(new[before..].iter().rev()).take_while(|(a, b)| a == b).count();
        LineShift { before, old_end: old.len() - after, new_end: new.len() - after }
    }

    /// The line's row now; of a line that changed, as far into what replaced it.
    pub fn row(&self, row: usize) -> usize {
        if row < self.before {
            row
        } else if row >= self.old_end {
            row - self.old_end + self.new_end
        } else {
            row.min(self.new_end.saturating_sub(1).max(self.before))
        }
    }
}

/// The part of `old` that differs from `new`, and what is there in `new`,
/// each from and to a whole character.
pub fn changed_part(old: &str, new: &str) -> (Range<usize>, Range<usize>) {
    let (a, b) = (old.as_bytes(), new.as_bytes());
    let mut start = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    while !old.is_char_boundary(start) {
        start -= 1;
    }
    let most = a.len().min(b.len()) - start;
    let mut same = a.iter().rev().zip(b.iter().rev()).take(most).take_while(|(x, y)| x == y).count();
    while !old.is_char_boundary(a.len() - same) {
        same -= 1;
    }
    (start..a.len() - same, start..b.len() - same)
}

pub fn change_runs(committed: &str, now: &str) -> Vec<ChangeRun> {
    use similar::DiffOp;
    // A whole rewrite of a long file takes the full search over a second, and
    // runs after every pause in typing: past this, the marks are coarser.
    similar::TextDiff::configure()
        .timeout(std::time::Duration::from_millis(500))
        .diff_lines(committed, now)
        .ops()
        .iter()
        .filter_map(|op| match *op {
            DiffOp::Equal { .. } => None,
            DiffOp::Insert { old_index, new_index, new_len } => Some(ChangeRun { old: old_index..old_index, new: new_index..new_index + new_len }),
            DiffOp::Replace { old_index, old_len, new_index, new_len } => Some(ChangeRun { old: old_index..old_index + old_len, new: new_index..new_index + new_len }),
            DiffOp::Delete { old_index, old_len, new_index } => Some(ChangeRun { old: old_index..old_index + old_len, new: new_index..new_index }),
        })
        .collect()
}

/// The edit that makes `new` of `old`: the part of it that differs, so
/// that what is around stays, the cursor and the view with it. None when
/// they are the same.
pub fn rewrite(old: &str, new: &str, cursor: usize) -> Option<Edit> {
    if old == new {
        return None;
    }
    let same_start = old.bytes().zip(new.bytes()).take_while(|(a, b)| a == b).count();
    let mut start = same_start;
    while !old.is_char_boundary(start) || !new.is_char_boundary(start) {
        start -= 1;
    }
    let most = old.len().min(new.len()) - start;
    let mut end = old.bytes().rev().zip(new.bytes().rev()).take(most).take_while(|(a, b)| a == b).count();
    while !old.is_char_boundary(old.len() - end) || !new.is_char_boundary(new.len() - end) {
        end -= 1;
    }
    let text = new[start..new.len() - end].to_string();
    // The cursor stays in what did not change; from what did, to its end.
    let at = if cursor <= start {
        cursor
    } else if cursor >= old.len() - end {
        new.len() - (old.len() - cursor)
    } else {
        start + text.len()
    };
    Some(Edit { range: start..old.len() - end, text, select: at..at })
}

fn line_start(text: &str, offset: usize) -> usize {
    text[..offset].rfind('\n').map_or(0, |i| i + 1)
}

fn line_end(text: &str, offset: usize) -> usize {
    text[offset..].find('\n').map_or(text.len(), |i| offset + i)
}

/// The lines the selection is on, without the last one's line break. A
/// selection that ends at a line's start does not take that line.
fn lines_of(text: &str, selection: &Range<usize>) -> Range<usize> {
    let last = if selection.end > selection.start && text[..selection.end].ends_with('\n') { selection.end - 1 } else { selection.end };
    line_start(text, selection.start)..line_end(text, last)
}

/// Removes the lines the selection is on; the cursor stays in its column,
/// on the line that takes their place.
pub fn delete_lines(text: &str, selection: Range<usize>) -> Edit {
    let lines = lines_of(text, &selection);
    let column = selection.start - lines.start;
    if lines.end < text.len() {
        let next = lines.end + 1..line_end(text, lines.end + 1);
        let at = lines.start + column.min(next.len());
        return Edit { range: lines.start..lines.end + 1, text: String::new(), select: at..at };
    }
    // The last line: its break goes with it, and the cursor to the line before.
    let start = lines.start.saturating_sub(1);
    let before = line_start(text, start);
    let at = before + column.min(start - before);
    Edit { range: start..lines.end, text: String::new(), select: at..at }
}

/// A copy of the selection after it, selected; with nothing selected, of
/// the line under it, the cursor in the same column of the copy.
pub fn duplicate(text: &str, selection: Range<usize>) -> Edit {
    if selection.is_empty() {
        let line = lines_of(text, &selection);
        let copy = format!("\n{}", &text[line.clone()]);
        let at = selection.start + copy.len();
        return Edit { range: line.end..line.end, text: copy, select: at..at };
    }
    let copy = text[selection.clone()].to_string();
    Edit { range: selection.end..selection.end, select: selection.end..selection.end + copy.len(), text: copy }
}

/// The selection's lines one line up or down, the selection with them.
pub fn move_lines(text: &str, selection: Range<usize>, up: bool) -> Option<Edit> {
    let lines = lines_of(text, &selection);
    let block = &text[lines.clone()];
    if up {
        if lines.start == 0 {
            return None;
        }
        let before = line_start(text, lines.start - 1)..lines.start - 1;
        let by = before.len() + 1;
        Some(Edit {
            range: before.start..lines.end,
            text: format!("{block}\n{}", &text[before]),
            select: selection.start - by..selection.end - by,
        })
    } else {
        if lines.end == text.len() {
            return None;
        }
        let after = lines.end + 1..line_end(text, lines.end + 1);
        let by = after.len() + 1;
        Some(Edit {
            range: lines.start..after.end,
            text: format!("{}\n{block}", &text[after]),
            select: selection.start + by..selection.end + by,
        })
    }
}

/// The line under the cursor and the next as one, a space between what
/// they hold; every line of a selection so. The cursor is where they met.
pub fn join_lines(text: &str, selection: Range<usize>) -> Option<Edit> {
    let lines = lines_of(text, &selection);
    let breaks = text[lines.clone()].matches('\n').count().max(1);
    let mut joined = text[lines.start..line_end(text, lines.start)].to_string();
    let mut rest = line_end(text, lines.start);
    let mut met = lines.start + joined.len();
    for _ in 0..breaks {
        if rest >= text.len() {
            break;
        }
        let next = &text[rest + 1..line_end(text, rest + 1)];
        let (left, right) = (joined.trim_end().len(), next.trim_start());
        joined.truncate(left);
        met = lines.start + joined.len();
        if left > 0 && !right.is_empty() {
            joined.push(' ');
        }
        joined.push_str(right);
        rest = line_end(text, rest + 1);
    }
    (rest > line_end(text, lines.start)).then(|| Edit { range: lines.start..rest, text: joined, select: met..met })
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The identifier the offset is in or next to.
pub fn word_at(text: &str, offset: usize) -> Option<Range<usize>> {
    let start = text[..offset].char_indices().rev().take_while(|(_, c)| is_word(*c)).last().map_or(offset, |(i, _)| i);
    let end = offset + text[offset..].char_indices().find(|(_, c)| !is_word(*c)).map_or(text.len() - offset, |(i, _)| i);
    (end > start).then_some(start..end)
}

/// Upper case if any of it is lower, else lower: the selection, or the
/// word under the cursor.
pub fn toggle_case(text: &str, selection: Range<usize>) -> Option<Edit> {
    let range = if selection.is_empty() { word_at(text, selection.start)? } else { selection };
    let old = &text[range.clone()];
    let new = if old.chars().any(char::is_lowercase) { old.to_uppercase() } else { old.to_lowercase() };
    Some(Edit { select: range.start..range.start + new.len(), range, text: new })
}

/// Where `needle` is next at or after `from`, then from the start; never
/// at `first`, where the search began: that one is selected already.
pub fn next_occurrence(text: &str, needle: &str, from: usize, first: usize) -> Option<Range<usize>> {
    if needle.is_empty() {
        return None;
    }
    let from = from.min(text.len());
    let at = text[from..].find(needle).map(|i| from + i).or_else(|| text.find(needle))?;
    (at != first).then_some(at..at + needle.len())
}

#[cfg(test)]
mod tests;
