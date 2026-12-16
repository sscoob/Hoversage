use super::*;
use chrono::{Local, NaiveDate};
use std::{
    fs,
    io::{BufRead, BufReader},
    path::PathBuf,
    time::SystemTime,
};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct FileStamp {
    pub path: PathBuf,
    pub len: u64,
    pub modified: SystemTime,
}

pub(super) fn recent(root: &Path, depth: usize) -> Vec<FileStamp> {
    let mut files = Vec::new();
    let mut dirs = vec![(root.to_path_buf(), depth)];
    let cutoff = SystemTime::now()
        .checked_sub(Duration::from_secs(31 * 86400))
        .unwrap_or(SystemTime::UNIX_EPOCH);
    while let Some((dir, levels)) = dirs.pop() {
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let path = entry.path();
            if kind.is_dir() && levels > 0 {
                dirs.push((path, levels - 1));
            } else if kind.is_file() && path.extension().is_some_and(|v| v == "jsonl") {
                if let Ok(meta) = entry.metadata() {
                    if let Ok(modified) = meta.modified() {
                        if modified >= cutoff {
                            files.push(FileStamp {
                                path,
                                len: meta.len(),
                                modified,
                            });
                        }
                    }
                }
            }
        }
    }
    files.sort_unstable_by(|a, b| b.modified.cmp(&a.modified).then_with(|| b.path.cmp(&a.path)));
    files
}

pub(super) fn scan(path: &Path, needle: &str, mut accept: impl FnMut(Value)) {
    let Ok(file) = File::open(path) else { return };
    let mut reader = BufReader::new(file);
    let mut line = Vec::new();
    while {
        line.clear();
        matches!(reader.read_until(b'\n', &mut line), Ok(n) if n > 0)
    } {
        if std::str::from_utf8(&line).is_ok_and(|s| s.contains(needle)) {
            if let Ok(row) = serde_json::from_slice(&line) {
                accept(row)
            }
        }
    }
}

pub(super) fn add_date(
    summary: &mut TokenSummary,
    today: NaiveDate,
    date: NaiveDate,
    tokens: u64,
) -> bool {
    let days = (today - date).num_days();
    if (0..30).contains(&days) {
        summary.month_tokens = summary.month_tokens.saturating_add(tokens);
    }
    if (0..7).contains(&days) {
        summary.week_tokens = summary.week_tokens.saturating_add(tokens);
    }
    if days == 0 {
        summary.today_tokens = summary.today_tokens.saturating_add(tokens);
    }
    days == 0
}

pub(super) fn local_date(ts: DateTime<Utc>) -> NaiveDate {
    ts.with_timezone(&Local).date_naive()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn streams_recent_files_and_skips_damaged_lines() {
        let root = std::env::temp_dir().join(format!(
            "hoversage-scan-{}-{}",
            std::process::id(),
            Utc::now().timestamp_nanos_opt().unwrap()
        ));
        fs::create_dir(&root).unwrap();
        let new = root.join("new.jsonl");
        let old = root.join("old.jsonl");
        fs::write(
            &new,
            b"unrelated\n{broken usage\n{\"usage\":2}\n{\"usage\":3}",
        )
        .unwrap();
        let file = File::create(&old).unwrap();
        file.set_modified(SystemTime::now() - Duration::from_secs(35 * 86400))
            .unwrap();
        drop(file);
        let files = recent(&root, 1);
        let mut values = vec![];
        for stamp in &files {
            scan(&stamp.path, "usage", |v| values.push(v["usage"].as_u64()));
        }
        fs::remove_file(new).unwrap();
        fs::remove_file(old).unwrap();
        fs::remove_dir(root).unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(values, [Some(2), Some(3)]);
    }
}
