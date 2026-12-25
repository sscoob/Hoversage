use super::*;
use chrono::{Local, NaiveDate};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{BufRead, BufReader, ErrorKind, Read},
    path::PathBuf,
    sync::{Arc, Mutex, OnceLock},
    time::SystemTime,
};

const MAX_LINE_BYTES: usize = 32 * 1024 * 1024;
const MAX_RECENT_FILES: usize = 4096;
const UTF8_BOM: &[u8] = b"\xEF\xBB\xBF";

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct FileStamp {
    pub path: PathBuf,
    pub len: u64,
    pub modified: SystemTime,
}

struct CachedEntry<T> {
    len: u64,
    modified: SystemTime,
    data: Arc<T>,
}

/// Thread-safe per-file `(len, modified)` cache shared across JSONL-based providers.
pub(super) struct LogCache<T>(OnceLock<Mutex<HashMap<PathBuf, CachedEntry<T>>>>);

impl<T> LogCache<T> {
    pub(super) const fn new() -> Self {
        Self(OnceLock::new())
    }

    pub(super) fn collect(
        &self,
        roots: &[PathBuf],
        depth: usize,
        filter: impl Fn(&Path) -> bool,
        mut parse: impl FnMut(&Path) -> Option<T>,
    ) -> Vec<Arc<T>> {
        let cache_lock = self.0.get_or_init(|| Mutex::new(HashMap::new()));
        let mut seen_roots = HashSet::new();
        let mut seen_paths = HashSet::new();
        let mut stamps = Vec::new();
        for root in roots {
            if !root.is_dir() {
                continue;
            }
            if let Ok(canon) = fs::canonicalize(root) {
                if !seen_roots.insert(canon) {
                    continue;
                }
            }
            for stamp in recent(root, depth) {
                if filter(&stamp.path) && seen_paths.insert(stamp.path.clone()) {
                    stamps.push(stamp);
                }
            }
        }
        if stamps.len() > MAX_RECENT_FILES {
            stamps.sort_unstable_by(|a, b| b.modified.cmp(&a.modified).then_with(|| b.path.cmp(&a.path)));
            stamps.truncate(MAX_RECENT_FILES);
            seen_paths = stamps.iter().map(|s| s.path.clone()).collect();
        }
        if stamps.is_empty() {
            let mut cache = cache_lock.lock().unwrap_or_else(|e| e.into_inner());
            cache.retain(|path, _| !roots.iter().any(|r| path.starts_with(r)));
            return Vec::new();
        }

        let mut to_parse = Vec::new();
        let mut results = Vec::with_capacity(stamps.len());
        {
            let cache = cache_lock.lock().unwrap_or_else(|e| e.into_inner());
            for stamp in stamps {
                if let Some(hit) = cache
                    .get(&stamp.path)
                    .filter(|c| c.len == stamp.len && c.modified == stamp.modified)
                {
                    results.push(Arc::clone(&hit.data));
                } else {
                    to_parse.push(stamp);
                }
            }
        }

        let mut newly_parsed = Vec::with_capacity(to_parse.len());
        for stamp in to_parse {
            if let Some(data) = parse(&stamp.path) {
                let data = Arc::new(data);
                results.push(Arc::clone(&data));
                newly_parsed.push((stamp, data));
            }
        }

        {
            let mut cache = cache_lock.lock().unwrap_or_else(|e| e.into_inner());
            for (stamp, data) in newly_parsed {
                cache.insert(
                    stamp.path,
                    CachedEntry {
                        len: stamp.len,
                        modified: stamp.modified,
                        data,
                    },
                );
            }
            cache.retain(|path, _| {
                !roots.iter().any(|r| path.starts_with(r)) || seen_paths.contains(path)
            });
        }

        results
    }

    #[cfg(test)]
    pub(super) fn contains(&self, path: &Path) -> bool {
        self.0
            .get()
            .is_some_and(|m| m.lock().unwrap_or_else(|e| e.into_inner()).contains_key(path))
    }
}

pub(super) fn recent(root: &Path, depth: usize) -> Vec<FileStamp> {
    let mut files: Vec<FileStamp> = Vec::new();
    let mut visited_raw_dirs: Vec<PathBuf> = vec![root.to_path_buf()];
    let mut seen_dirs: HashSet<PathBuf> = HashSet::new();
    let mut seen_files: HashSet<PathBuf> = HashSet::new();
    let mut has_symlink = false;
    let mut dirs = vec![(root.to_path_buf(), depth)];
    let cutoff = SystemTime::now()
        .checked_sub(Duration::from_secs(31 * 86400))
        .unwrap_or(SystemTime::UNIX_EPOCH);

    let activate_canonical = |has_symlink: &mut bool,
                              visited_raw_dirs: &mut Vec<PathBuf>,
                              seen_dirs: &mut HashSet<PathBuf>,
                              seen_files: &mut HashSet<PathBuf>,
                              files: &[FileStamp]| {
        if *has_symlink {
            return;
        }
        *has_symlink = true;
        for d in visited_raw_dirs.drain(..) {
            if let Ok(c) = fs::canonicalize(&d) {
                seen_dirs.insert(c);
            }
        }
        for f in files {
            if let Ok(c) = fs::canonicalize(&f.path) {
                seen_files.insert(c);
            }
        }
    };

    while let Some((dir, levels)) = dirs.pop() {
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let path = entry.path();
            let is_symlink = kind.is_symlink();
            if (kind.is_dir() || (is_symlink && path.is_dir())) && levels > 0 {
                if is_symlink {
                    activate_canonical(
                        &mut has_symlink,
                        &mut visited_raw_dirs,
                        &mut seen_dirs,
                        &mut seen_files,
                        &files,
                    );
                }
                if has_symlink {
                    let Ok(canon) = fs::canonicalize(&path) else {
                        continue;
                    };
                    if !seen_dirs.insert(canon) {
                        continue;
                    }
                } else {
                    visited_raw_dirs.push(path.clone());
                }
                dirs.push((path, levels - 1));
            } else if (kind.is_file() || (is_symlink && path.is_file()))
                && path
                    .extension()
                    .and_then(|v| v.to_str())
                    .is_some_and(|v| v.eq_ignore_ascii_case("jsonl"))
            {
                if is_symlink {
                    activate_canonical(
                        &mut has_symlink,
                        &mut visited_raw_dirs,
                        &mut seen_dirs,
                        &mut seen_files,
                        &files,
                    );
                }
                if has_symlink
                    && fs::canonicalize(&path)
                        .ok()
                        .is_some_and(|canon| !seen_files.insert(canon))
                {
                    continue;
                }
                let meta = if is_symlink {
                    fs::metadata(&path)
                } else {
                    entry.metadata()
                };
                if let Ok(meta) = meta {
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
    if files.len() > MAX_RECENT_FILES {
        files.truncate(MAX_RECENT_FILES);
    }
    files
}

fn read_bounded_line<R: BufRead>(
    reader: &mut R,
    buf: &mut Vec<u8>,
    limit: usize,
) -> std::io::Result<Option<bool>> {
    buf.clear();
    loop {
        let remaining = limit.saturating_add(1).saturating_sub(buf.len());
        if remaining == 0 {
            break;
        }
        match reader.take(remaining as u64).read_until(b'\n', buf) {
            Ok(0) => {
                return Ok(if buf.is_empty() { None } else { Some(true) });
            }
            Ok(_) => {
                if buf.ends_with(b"\n") || buf.len() <= limit {
                    return Ok(Some(true));
                }
                break;
            }
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    loop {
        let chunk = match reader.fill_buf() {
            Ok([]) => return Ok(Some(false)),
            Ok(b) => b,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        if let Some(pos) = chunk.iter().position(|&b| b == b'\n') {
            reader.consume(pos + 1);
            return Ok(Some(false));
        }
        let len = chunk.len();
        reader.consume(len);
    }
}

fn bytes_contains(haystack: &[u8], needle: &[u8]) -> bool {
    let len = needle.len();
    if len == 0 {
        return true;
    }
    if haystack.len() < len {
        return false;
    }
    if len == 1 {
        return haystack.contains(&needle[0]);
    }
    // Anchor on a non-structural byte so JSON quotes/whitespace don't trigger inner compares.
    let anchor = needle
        .iter()
        .position(|&b| !matches!(b, b'"' | b' ' | b':' | b',' | b'{' | b'}'))
        .unwrap_or(0);
    let target = needle[anchor];
    let max_start = haystack.len() - len;
    let mut start = 0;
    while start <= max_start {
        let Some(rel) = haystack[start + anchor..=max_start + anchor]
            .iter()
            .position(|&b| b == target)
        else {
            return false;
        };
        let cand = start + rel;
        if &haystack[cand..cand + len] == needle {
            return true;
        }
        start = cand + 1;
    }
    false
}

fn scan_with_limit(
    path: &Path,
    needle: &str,
    limit: usize,
    mut accept: impl FnMut(Value),
) -> bool {
    let Ok(file) = File::open(path) else {
        return false;
    };
    let mut reader = BufReader::with_capacity(64 * 1024, file);
    let mut line = Vec::with_capacity(4096);
    let needle = needle.as_bytes();
    let mut first = true;
    loop {
        let within_limit = match read_bounded_line(&mut reader, &mut line, limit) {
            Ok(Some(ok)) => ok,
            Ok(None) => return true,
            Err(_) => return false,
        };
        if !within_limit {
            first = false;
            continue;
        }
        let slice = if first {
            first = false;
            line.strip_prefix(UTF8_BOM).unwrap_or(&line)
        } else {
            &line
        };
        if bytes_contains(slice, needle) {
            if let Ok(row) = serde_json::from_slice(slice) {
                accept(row)
            }
        }
    }
}

/// Stream a JSONL file, calling `accept` for each valid JSON line containing `needle`.
/// Returns `false` if the file could not be opened or hit a read error.
pub(super) fn scan(path: &Path, needle: &str, accept: impl FnMut(Value)) -> bool {
    scan_with_limit(path, needle, MAX_LINE_BYTES, accept)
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
        fs::remove_dir(&root).unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(values, [Some(2), Some(3)]);
        assert!(!scan(&root.join("missing.jsonl"), "usage", |_| {}));
    }

    #[test]
    fn bounded_scan_handles_bom_and_skips_oversized_lines() {
        let root = std::env::temp_dir().join(format!(
            "hoversage-bounded-{}-{}",
            std::process::id(),
            Utc::now().timestamp_nanos_opt().unwrap()
        ));
        fs::create_dir(&root).unwrap();
        let file = root.join("mixed.jsonl");
        let mut bytes = b"\xEF\xBB\xBF{\"usage\":1}\r\n".to_vec();
        bytes.extend_from_slice(b"{\"usage\":\"");
        bytes.extend_from_slice(&[b'a'; 128]);
        bytes.extend_from_slice(b"\"}\n");
        bytes.extend_from_slice(b"\xFF\xFEusage\n");
        bytes.extend_from_slice(b"{\"usage\":9}\n");
        fs::write(&file, bytes).unwrap();

        let mut values = Vec::new();
        assert!(scan_with_limit(&file, "usage", 64, |v| {
            values.push(v["usage"].as_u64());
        }));
        let _ = fs::remove_dir_all(&root);
        assert_eq!(values, [Some(1), Some(9)]);
    }

    #[test]
    fn log_cache_invalidates_on_change_skips_failed_reads_and_evicts_deleted() {
        let root = std::env::temp_dir().join(format!(
            "hoversage-logcache-{}-{}",
            std::process::id(),
            Utc::now().timestamp_nanos_opt().unwrap()
        ));
        fs::create_dir(&root).unwrap();
        let path = root.join("session.jsonl");
        fs::write(&path, b"{\"n\":1}\n").unwrap();

        let cache: LogCache<u64> = LogCache::new();
        let roots = [root.clone()];

        // Transient failure (`None`) must not poison the cache.
        let r0 = cache.collect(&roots, 1, |_| true, |_| None);
        assert!(r0.is_empty());
        assert!(!cache.contains(&path));

        let mut parses = 0usize;
        let r1 = cache.collect(&roots, 1, |_| true, |p| {
            parses += 1;
            let mut sum = 0u64;
            scan(p, "n", |v| sum += v["n"].as_u64().unwrap_or(0)).then_some(sum)
        });
        assert_eq!(r1.iter().map(|v| **v).collect::<Vec<_>>(), [1]);
        assert_eq!(parses, 1);

        // Cache hit without re-parsing.
        let r2 = cache.collect(&roots, 1, |_| true, |_| {
            parses += 1;
            Some(999)
        });
        assert_eq!(r2.iter().map(|v| **v).collect::<Vec<_>>(), [1]);
        assert_eq!(parses, 1);

        // Appending changes length, invalidating cache.
        fs::write(&path, b"{\"n\":1}\n{\"n\":4}\n").unwrap();
        let r3 = cache.collect(&roots, 1, |_| true, |p| {
            parses += 1;
            let mut sum = 0u64;
            scan(p, "n", |v| sum += v["n"].as_u64().unwrap_or(0)).then_some(sum)
        });
        assert_eq!(r3.iter().map(|v| **v).collect::<Vec<_>>(), [5]);
        assert_eq!(parses, 2);

        // Deleting the file evicts it cleanly.
        fs::remove_file(&path).unwrap();
        let r4 = cache.collect(&roots, 1, |_| true, |_| Some(0));
        assert!(r4.is_empty());
        assert!(!cache.contains(&path));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn add_date_enforces_calendar_windows_and_saturates() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 16).unwrap();
        let mut s = TokenSummary::default();
        assert!(add_date(&mut s, today, today, 10));
        assert!(!add_date(&mut s, today, today - chrono::Duration::days(6), 20));
        assert!(!add_date(&mut s, today, today - chrono::Duration::days(7), 30));
        assert!(!add_date(&mut s, today, today - chrono::Duration::days(29), 40));
        assert!(!add_date(&mut s, today, today - chrono::Duration::days(30), 50));
        assert!(!add_date(&mut s, today, today + chrono::Duration::days(1), 60));
        assert_eq!((s.today_tokens, s.week_tokens, s.month_tokens), (10, 30, 100));

        add_date(&mut s, today, today, u64::MAX);
        assert_eq!(s.today_tokens, u64::MAX);
        assert_eq!(s.week_tokens, u64::MAX);
        assert_eq!(s.month_tokens, u64::MAX);
    }

    #[test]
    fn bytes_contains_and_duplicate_roots_work_accurately() {
        assert!(bytes_contains(b"hello", b""));
        assert!(bytes_contains(b"x\"usage\":1", b"\"usage\""));
        assert!(!bytes_contains(b"\"usag", b"\"usage\""));
        assert!(!bytes_contains(b"\"usage", b"\"usage\""));
        assert!(bytes_contains(b"\xFF\"_tokens\":5", b"_tokens\""));
        assert!(!bytes_contains(b"ab", b"abc"));

        let root = std::env::temp_dir().join(format!(
            "hoversage-duproots-{}-{}",
            std::process::id(),
            Utc::now().timestamp_nanos_opt().unwrap()
        ));
        fs::create_dir(&root).unwrap();
        fs::write(root.join("a.jsonl"), b"{\"usage\":7}\n").unwrap();

        let cache: LogCache<u64> = LogCache::new();
        let dup_roots = [root.clone(), root.join(".")];
        let vals = cache.collect(&dup_roots, 1, |_| true, |p| {
            let mut sum = 0u64;
            scan(p, "\"usage\"", |v| sum = sum.saturating_add(v["usage"].as_u64().unwrap_or(0)))
                .then_some(sum)
        });
        let _ = fs::remove_dir_all(&root);
        assert_eq!(vals.iter().map(|v| **v).collect::<Vec<_>>(), [7]);
    }
}
