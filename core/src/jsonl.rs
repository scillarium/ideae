//! Files of one JSON value a line: read, added to, written again whole.

use std::io::Write as _;
use std::path::Path;

use serde::Serialize;
use serde::de::DeserializeOwned;

/// Every line of `path` that reads as a `T`; none when there is no file.
pub fn read<T: DeserializeOwned>(path: &Path) -> Vec<T> {
    std::fs::read_to_string(path).map(|text| text.lines().filter_map(|l| serde_json::from_str(l).ok()).collect()).unwrap_or_default()
}

/// `value` as a line at the end of `path`, its folder made if missing. A
/// line written by one `write` call: appends of several processes do not
/// interleave within it.
pub fn append<T: Serialize + ?Sized>(path: &Path, value: &T) -> std::io::Result<()> {
    let mut line = serde_json::to_string(value).map_err(std::io::Error::other)?;
    line.push('\n');
    append_line(path, &line)
}

fn append_line(path: &Path, line: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::OpenOptions::new().create(true).append(true).open(path)?.write_all(line.as_bytes())
}

/// `path` written again whole with these values, a line each.
pub fn rewrite<'a, T: Serialize + 'a>(path: &Path, values: impl IntoIterator<Item = &'a T>) -> std::io::Result<()> {
    let text: String = values.into_iter().filter_map(|v| serde_json::to_string(v).ok()).map(|l| l + "\n").collect();
    crate::fsx::write_atomic(path, text.as_bytes())
}

/// A log kept from growing: once over `most` bytes, cut to its newer half
/// of lines, whole.
pub fn cap(path: &Path, most: u64) {
    if std::fs::metadata(path).map_or(0, |m| m.len()) <= most {
        return;
    }
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let lines: Vec<&str> = text.lines().collect();
    let kept = lines[lines.len() / 2..].join("\n") + "\n";
    let _ = crate::fsx::write_atomic(path, kept.as_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_are_added_read_rewritten_and_capped() {
        let dir = std::env::temp_dir().join(format!("ideae-jsonl-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let file = dir.join("log.jsonl");
        assert!(read::<u32>(&file).is_empty());
        for n in 0..10u32 {
            append(&file, &n).unwrap();
        }
        std::fs::OpenOptions::new().append(true).open(&file).unwrap().write_all(b"{not json\n").unwrap();
        assert_eq!(read::<u32>(&file), (0..10).collect::<Vec<_>>(), "a line that does not read is left out");
        rewrite(&file, &[7u32, 8]).unwrap();
        assert_eq!(read::<u32>(&file), vec![7, 8]);
        for n in 0..100u32 {
            append(&file, &n).unwrap();
        }
        cap(&file, 100);
        let left = read::<u32>(&file);
        assert_eq!(left, (49..100).collect::<Vec<_>>(), "the newer half");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
