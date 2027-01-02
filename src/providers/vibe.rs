use super::*;
use chrono::{Local, NaiveDate};
use std::{
    path::PathBuf,
    sync::Arc,
    time::SystemTime,
};
use windows::{
    core::w,
    Win32::Security::Credentials::{CredFree, CredReadW, CREDENTIALW, CRED_TYPE_GENERIC},
};

const MAX_SESSION_BYTES: u64 = 32 * 1024 * 1024;
const MAX_CACHED_SESSIONS: usize = 4096;

#[derive(Clone)]
struct CachedSession {
    len: u64,
    modified: SystemTime,
    tz_offset_secs: i32,
    daily_tokens: Option<Arc<HashMap<NaiveDate, u64>>>,
}

static SESSION_CACHE: OnceLock<Mutex<HashMap<PathBuf, CachedSession>>> = OnceLock::new();

struct CredGuard(*mut CREDENTIALW);

impl Drop for CredGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                CredFree(self.0 as *const _);
            }
        }
    }
}

fn clean_token(s: &str) -> Option<String> {
    let trimmed = s.trim_matches(|c: char| c == '\0' || c.is_whitespace());
    (!trimmed.is_empty() && trimmed.chars().all(|c| c.is_ascii_graphic()))
        .then(|| trimmed.to_owned())
}

fn decode_blob(blob: &[u8]) -> Option<String> {
    if blob.is_empty() {
        return None;
    }
    if blob.len().is_multiple_of(2) {
        let utf16: Vec<u16> = blob
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| u16::from_le_bytes(*b))
            .collect();
        if let Some(decoded) = String::from_utf16(&utf16).ok().and_then(|s| clean_token(&s)) {
            return Some(decoded);
        }
    }
    std::str::from_utf8(blob).ok().and_then(clean_token)
}

/// Vibe stores its API key in Windows Credential Manager (target "ai.mistral.vibe").
fn key() -> Option<String> {
    if let Ok(k) = std::env::var("MISTRAL_API_KEY") {
        if let Some(cleaned) = clean_token(&k) {
            return Some(cleaned);
        }
    }
    unsafe {
        let mut p: *mut CREDENTIALW = std::ptr::null_mut();
        CredReadW(w!("ai.mistral.vibe"), CRED_TYPE_GENERIC, 0, &mut p).ok()?;
        if p.is_null() {
            return None;
        }
        let _guard = CredGuard(p);
        let c = &*p;
        if c.CredentialBlob.is_null() || c.CredentialBlobSize == 0 {
            return None;
        }
        let blob = std::slice::from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize);
        decode_blob(blob)
    }
}

fn vibe_dir(home: &Path, real_home: bool) -> PathBuf {
    if real_home {
        if let Some(dir) = std::env::var_os("VIBE_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .filter(|p| t3::is_safe_local_path(p))
        {
            return dir;
        }
    }
    home.join(".vibe")
}

fn token_u64(v: &Value) -> Option<u64> {
    v.as_u64()
        .or_else(|| number(v).filter(|n| *n >= 0.0 && *n <= u64::MAX as f64).map(|n| n as u64))
}

fn sum_fields(obj: &Value, keys: &[&str]) -> Option<u64> {
    let mut sum = 0u64;
    let mut saw = false;
    for k in keys {
        if let Some(n) = token_u64(&obj[*k]) {
            saw = true;
            sum = sum.saturating_add(n);
        }
    }
    saw.then_some(sum)
}

fn sum_token_usage(u: &Value) -> Option<u64> {
    if !u.is_object() {
        return None;
    }
    if let Some(total) = token_u64(&u["totalTokens"]).filter(|&n| n > 0) {
        return Some(total);
    }
    // `cachedInputTokens` is already included in `inputTokens` in unified Vibe summaries.
    sum_fields(u, &["inputTokens", "outputTokens"]).or_else(|| token_u64(&u["totalTokens"]))
}

fn sum_vibe_stats(stats: &Value) -> Option<u64> {
    if !stats.is_object() {
        return None;
    }
    sum_fields(stats, &["session_prompt_tokens", "session_completion_tokens"])
        .filter(|&n| n > 0)
        .or_else(|| sum_fields(stats, &["prompt_tokens", "completion_tokens"]).filter(|&n| n > 0))
        .or_else(|| sum_fields(stats, &["input_tokens", "output_tokens"]).filter(|&n| n > 0))
        .or_else(|| token_u64(&stats["session_total_llm_tokens"]).filter(|&n| n > 0))
        .or_else(|| token_u64(&stats["total_tokens"]).filter(|&n| n > 0))
        .or_else(|| sum_token_usage(stats))
}

fn meta_timestamp(v: &Value) -> Option<DateTime<Utc>> {
    epoch(&v["end_time"])
        .or_else(|| epoch(&v["updated_at"]))
        .or_else(|| epoch(&v["start_time"]))
        .or_else(|| epoch(&v["created_at"]))
}

/// Returns `Err(())` on transient file I/O errors so callers do not poison the cache,
/// `Ok(None)` when the file was read cleanly but contains no usable token stats,
/// and `Ok(Some(map))` when token stats were extracted.
fn parse_summary_or_meta(
    path: &Path,
    days: &logs::LocalDayTable,
) -> std::result::Result<Option<HashMap<NaiveDate, u64>>, ()> {
    use std::io::Read as _;
    let file = std::fs::File::open(path).map_err(|_| ())?;
    let meta = file.metadata().map_err(|_| ())?;
    if !meta.is_file() || meta.len() > MAX_SESSION_BYTES {
        return Ok(None);
    }
    let mut raw = Vec::new();
    if file
        .take(MAX_SESSION_BYTES + 1)
        .read_to_end(&mut raw)
        .is_err()
    {
        return Err(());
    }
    if raw.len() as u64 > MAX_SESSION_BYTES {
        return Ok(None);
    }
    let Ok(v) = serde_json::from_slice::<Value>(&raw) else {
        return Ok(None);
    };
    let sess = &v["entry"]["session"];
    if sess.is_object() {
        let Some(ts) = epoch(&sess["updatedAt"]).or_else(|| epoch(&sess["createdAt"])) else {
            return Ok(None);
        };
        let Some(tokens) = sum_token_usage(&sess["tokenUsage"]).filter(|&n| n > 0) else {
            return Ok(None);
        };
        let mut daily = HashMap::new();
        daily.insert(days.date_for_utc_secs(ts.timestamp()), tokens);
        return Ok(Some(daily));
    }
    let Some(ts) = meta_timestamp(&v) else {
        return Ok(None);
    };
    let tokens = if v["stats"].is_object() {
        sum_vibe_stats(&v["stats"])
    } else if v["tokenUsage"].is_object() {
        sum_token_usage(&v["tokenUsage"])
    } else {
        None
    };
    let Some(tokens) = tokens.filter(|&n| n > 0) else {
        return Ok(None);
    };
    let mut daily = HashMap::new();
    daily.insert(days.date_for_utc_secs(ts.timestamp()), tokens);
    Ok(Some(daily))
}

fn turn_tokens(row: &Value) -> u64 {
    for candidate in [&row["usage"], &row["stats"], &row["tokens"], row] {
        if let Some(n) = sum_vibe_stats(candidate) {
            return n;
        }
    }
    0
}

fn parse_messages_jsonl(
    path: &Path,
    fallback_ts: Option<DateTime<Utc>>,
    modified: SystemTime,
    days: &logs::LocalDayTable,
) -> Option<HashMap<NaiveDate, u64>> {
    let default_day = days.date_for_utc_secs(
        fallback_ts
            .unwrap_or_else(|| DateTime::<Utc>::from(modified))
            .timestamp(),
    );
    let mut daily: HashMap<NaiveDate, u64> = HashMap::new();
    let ok = logs::scan_lines_from(path, 0, "okens\"", |slice| {
        let Ok(row) = serde_json::from_slice::<Value>(slice) else {
            return;
        };
        let tokens = turn_tokens(&row);
        if tokens == 0 {
            return;
        }
        let day = epoch(&row["timestamp"])
            .or_else(|| epoch(&row["created_at"]))
            .map(|dt| days.date_for_utc_secs(dt.timestamp()))
            .unwrap_or(default_day);
        let entry = daily.entry(day).or_default();
        *entry = entry.saturating_add(tokens);
    })
    .is_some();
    ok.then_some(daily)
}

fn file_stamp(path: &Path, cutoff: SystemTime) -> Option<(SystemTime, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let len = meta.len();
    if len == 0 || len > MAX_SESSION_BYTES {
        return None;
    }
    let modified = meta.modified().ok()?;
    (modified >= cutoff).then_some((modified, len))
}

enum VibeCandidate {
    Summary(PathBuf),
    Legacy {
        meta: PathBuf,
        meta_stamp: Option<(SystemTime, u64)>,
        messages: PathBuf,
        messages_stamp: Option<(SystemTime, u64)>,
    },
}

fn is_dir_entry(entry: &std::fs::DirEntry) -> bool {
    entry
        .file_type()
        .is_ok_and(|t| t.is_dir() || (t.is_symlink() && entry.path().is_dir()))
}

fn scan_vibe_sessions(dir: &Path, today: NaiveDate) -> TokenSummary {
    let sessions_root = dir.join("logs/session");
    let Ok(entries) = std::fs::read_dir(&sessions_root) else {
        if let Some(lock) = SESSION_CACHE.get() {
            lock.lock()
                .unwrap_or_else(|e| e.into_inner())
                .retain(|p, _| !p.starts_with(&sessions_root));
        }
        return TokenSummary::default();
    };
    let cutoff = SystemTime::now()
        .checked_sub(Duration::from_secs(31 * 86400))
        .unwrap_or(SystemTime::UNIX_EPOCH);

    let mut candidates: Vec<(SystemTime, u64, VibeCandidate)> = Vec::new();
    for entry in entries.flatten() {
        if !is_dir_entry(&entry) {
            continue;
        }
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name == "unified" {
            if let Ok(unified_entries) = std::fs::read_dir(entry.path()) {
                for uentry in unified_entries.flatten() {
                    if !is_dir_entry(&uentry) {
                        continue;
                    }
                    let udir = uentry.path();
                    let summary = udir.join("listing-summary.json");
                    let chosen = if summary.is_file() {
                        summary
                    } else {
                        udir.join("meta.json")
                    };
                    if let Some((modified, len)) = file_stamp(&chosen, cutoff) {
                        candidates.push((modified, len, VibeCandidate::Summary(chosen)));
                    }
                }
            }
            continue;
        }
        if matches!(name.as_ref(), "active" | "plugins") {
            continue;
        }
        let sdir = entry.path();
        let meta = sdir.join("meta.json");
        let messages = sdir.join("messages.jsonl");
        let meta_stamp = file_stamp(&meta, cutoff);
        let messages_stamp = file_stamp(&messages, cutoff);
        if let Some((modified, len)) = meta_stamp.or(messages_stamp) {
            candidates.push((
                modified,
                len,
                VibeCandidate::Legacy {
                    meta,
                    meta_stamp,
                    messages,
                    messages_stamp,
                },
            ));
        }
    }

    if candidates.len() > MAX_CACHED_SESSIONS {
        candidates.sort_unstable_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
        candidates.truncate(MAX_CACHED_SESSIONS);
    }

    let current_tz = logs::local_tz_offset_secs();
    let cache_lock = SESSION_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut active = HashSet::new();
    let mut summary = TokenSummary::default();

    enum WorkItem {
        Summary(PathBuf, SystemTime, u64),
        Legacy {
            meta: PathBuf,
            meta_stamp: Option<(SystemTime, u64)>,
            meta_cached: Option<Option<Arc<HashMap<NaiveDate, u64>>>>,
            messages: PathBuf,
            messages_stamp: Option<(SystemTime, u64)>,
            messages_cached: Option<Option<Arc<HashMap<NaiveDate, u64>>>>,
        },
    }

    let mut work = Vec::with_capacity(candidates.len());
    let mut record_daily = |path: PathBuf, daily: Option<&HashMap<NaiveDate, u64>>| {
        active.insert(path);
        let Some(daily) = daily else { return };
        let mut active_today = false;
        for (&day, &tokens) in daily {
            if tokens > 0 && logs::add_date(&mut summary, today, day, tokens) {
                active_today = true;
            }
        }
        if active_today {
            summary.today_sessions = summary.today_sessions.saturating_add(1);
        }
    };

    // Batch all cache hits under a single lock before doing disk I/O.
    {
        let cache = cache_lock.lock().unwrap_or_else(|e| e.into_inner());
        let get_cached = |path: &Path, modified: SystemTime, len: u64| {
            cache
                .get(path)
                .filter(|c| c.len == len && c.modified == modified && c.tz_offset_secs == current_tz)
                .map(|c| c.daily_tokens.clone())
        };
        for (modified, len, cand) in candidates {
            match cand {
                VibeCandidate::Summary(path) => {
                    if let Some(hit) = get_cached(&path, modified, len) {
                        record_daily(path, hit.as_deref());
                    } else {
                        work.push(WorkItem::Summary(path, modified, len));
                    }
                }
                VibeCandidate::Legacy {
                    meta,
                    meta_stamp,
                    messages,
                    messages_stamp,
                } => {
                    let meta_cached = meta_stamp.and_then(|(m, l)| get_cached(&meta, m, l));
                    if let Some(Some(hit)) = &meta_cached {
                        record_daily(meta, Some(hit.as_ref()));
                        continue;
                    }
                    let messages_cached =
                        messages_stamp.and_then(|(m, l)| get_cached(&messages, m, l));
                    if meta_cached.is_some() {
                        record_daily(meta.clone(), None);
                        if let Some(hit) = messages_cached {
                            record_daily(messages, hit.as_deref());
                            continue;
                        }
                    }
                    work.push(WorkItem::Legacy {
                        meta,
                        meta_stamp,
                        meta_cached,
                        messages,
                        messages_stamp,
                        messages_cached,
                    });
                }
            }
        }
    }

    let mut to_store: Vec<(PathBuf, CachedSession)> = Vec::new();
    if !work.is_empty() {
        let days = logs::LocalDayTable::for_today(today);
        for item in work {
            match item {
                WorkItem::Summary(path, modified, len) => {
                    if let Ok(parsed) = parse_summary_or_meta(&path, &days) {
                        let arc = parsed.map(Arc::new);
                        record_daily(path.clone(), arc.as_deref());
                        to_store.push((
                            path,
                            CachedSession {
                                len,
                                modified,
                                tz_offset_secs: current_tz,
                                daily_tokens: arc,
                            },
                        ));
                    }
                }
                WorkItem::Legacy {
                    meta,
                    meta_stamp,
                    meta_cached,
                    messages,
                    messages_stamp,
                    messages_cached,
                } => {
                    if meta_cached.is_none() {
                        if let Some((meta_mod, meta_len)) = meta_stamp {
                            if let Ok(parsed) = parse_summary_or_meta(&meta, &days) {
                            let arc = parsed.map(Arc::new);
                            let has_stats = arc.is_some();
                            record_daily(meta.clone(), arc.as_deref());
                            to_store.push((
                                meta.clone(),
                                CachedSession {
                                    len: meta_len,
                                    modified: meta_mod,
                                    tz_offset_secs: current_tz,
                                    daily_tokens: arc,
                                },
                            ));
                            if has_stats {
                                continue;
                            }
                        }
                    }
                }
                let Some((msg_mod, msg_len)) = messages_stamp else {
                    continue;
                };
                if let Some(hit) = messages_cached {
                    record_daily(messages, hit.as_deref());
                    continue;
                }
                let fallback_ts = read(&meta).as_ref().and_then(meta_timestamp);
                    if let Some(parsed) = parse_messages_jsonl(&messages, fallback_ts, msg_mod, &days) {
                    let arc = Arc::new(parsed);
                    record_daily(messages.clone(), Some(arc.as_ref()));
                        to_store.push((
                            messages,
                            CachedSession {
                                len: msg_len,
                                modified: msg_mod,
                                tz_offset_secs: current_tz,
                                daily_tokens: Some(arc),
                            },
                        ));
                    }
                }
            }
        }
    }

    {
        let mut cache = cache_lock.lock().unwrap_or_else(|e| e.into_inner());
        for (path, entry) in to_store {
            cache.insert(path, entry);
        }
        cache.retain(|p, _| !p.starts_with(&sessions_root) || active.contains(p));
    }
    summary
}

fn finish_local_only(s: &mut ProviderSnapshot) {
    if s.status == ProviderStatus::NotDetected
        && s.local_tokens.as_ref().is_some_and(TokenSummary::has_any)
    {
        let sessions = s.local_tokens.as_ref().map_or(0, |t| t.today_sessions);
        s.note = Some(format!("Sessions {sessions} today · local logs"));
        s.status = ProviderStatus::Connected;
    }
}

pub(super) fn fetch_local_tokens_only(home: &Path, s: &mut ProviderSnapshot) {
    let real_home = crate::win_util::home_dir().is_some_and(|h| h == home);
    let dir = vibe_dir(home, real_home);
    let local = scan_vibe_sessions(&dir, Local::now().date_naive());
    if local.has_any() {
        s.local_tokens = Some(local);
        s.status = ProviderStatus::Connected;
    }
}

pub(super) fn fetch(a: &Agent, home: &Path, s: &mut ProviderSnapshot) -> Result<()> {
    let real_home = crate::win_util::home_dir().is_some_and(|h| h == home);
    let dir = vibe_dir(home, real_home);
    let local = scan_vibe_sessions(&dir, Local::now().date_naive());
    if local.has_any() {
        s.local_tokens = Some(local);
    }
    let Some(key) = key() else {
        finish_local_only(s);
        return Ok(());
    };
    let data = response(
        auth(
            a.get("https://console.mistral.ai/api/vibe/whoami"),
            &key,
            "Hoversage",
        )
        .call(),
    )?;
    parse(&data, s)
}

fn parse(v: &Value, s: &mut ProviderSnapshot) -> Result<()> {
    let plan = string(&v["plan_name"])
        .filter(|p| p.len() <= 48 && p.chars().all(|c| !c.is_control()))
        .ok_or(INVALID)?;
    s.plan = Some(title_case(&plan.replace('_', " ")));
    // Mistral only reports Vibe usage in the signed-in web console, not to API keys.
    s.note = Some("Usage: console.mistral.ai".into());
    s.status = ProviderStatus::Connected;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn plan_name() {
        let mut s = snapshot(ProviderId::MistralVibe);
        parse(&json!({"plan_type":"CHAT","plan_name":"FREE"}), &mut s).unwrap();
        assert_eq!(s.plan.as_deref(), Some("Free"));
        assert!(parse(&json!({}), &mut snapshot(ProviderId::MistralVibe)).is_err());
        assert!(parse(
            &json!({"plan_name": "BAD\nPLAN"}),
            &mut snapshot(ProviderId::MistralVibe)
        )
        .is_err());
    }

    #[test]
    fn decode_blob_handles_empty_utf16_and_utf8() {
        assert_eq!(decode_blob(&[]), None);
        let utf16: Vec<u8> = "abc123".encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(decode_blob(&utf16).as_deref(), Some("abc123"));
        let utf16_nul: Vec<u8> = "abc123\0"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        assert_eq!(decode_blob(&utf16_nul).as_deref(), Some("abc123"));
        assert_eq!(decode_blob(b"odd-key").as_deref(), Some("odd-key"));
        assert_eq!(decode_blob(b"bad\0key"), None);
        assert_eq!(decode_blob(b"bad\nkey"), None);
        assert_eq!(decode_blob(b"   "), None);
    }

    #[test]
    fn scans_unified_and_legacy_vibe_sessions_with_caching() {
        let home = std::env::temp_dir().join(format!(
            "hs-vibe-{}-{}",
            std::process::id(),
            Utc::now().timestamp_nanos_opt().unwrap()
        ));
        let unified_root = home.join(".vibe/logs/session/unified");
        let s1 = unified_root.join("sess-1");
        let s2 = unified_root.join("child-2");
        let legacy = home.join(".vibe/logs/session/session_legacy");
        let legacy_msgs = home.join(".vibe/logs/session/session_jsonl");
        let active_ignored = home.join(".vibe/logs/session/active");
        std::fs::create_dir_all(&s1).unwrap();
        std::fs::create_dir_all(&s2).unwrap();
        std::fs::create_dir_all(&legacy).unwrap();
        std::fs::create_dir_all(&legacy_msgs).unwrap();
        std::fs::create_dir_all(&active_ignored).unwrap();

        let now = Utc::now();
        let today = logs::local_date(now);
        let five_days_ago = now - chrono::Duration::days(5);
        let twenty_days_ago = now - chrono::Duration::days(20);

        std::fs::write(
            s1.join("listing-summary.json"),
            json!({
                "entry": {
                    "session": {
                        "id": "sess-1",
                        "createdAt": now.timestamp_millis(),
                        "updatedAt": now.timestamp_millis(),
                        "tokenUsage": {
                            "inputTokens": 100,
                            "outputTokens": 25,
                            "totalTokens": 125,
                            "cachedInputTokens": 80
                        }
                    }
                }
            })
            .to_string(),
        )
        .unwrap();
        // Should not be double-counted alongside listing-summary.json in the same directory.
        std::fs::write(
            s1.join("meta.json"),
            json!({
                "end_time": now.to_rfc3339(),
                "stats": {"session_prompt_tokens": 9999, "session_completion_tokens": 1}
            })
            .to_string(),
        )
        .unwrap();
        std::fs::write(
            s2.join("listing-summary.json"),
            json!({
                "entry": {
                    "session": {
                        "id": "child-2",
                        "updatedAt": five_days_ago.timestamp_millis(),
                        "tokenUsage": {
                            "inputTokens": 40,
                            "outputTokens": 10
                        }
                    }
                }
            })
            .to_string(),
        )
        .unwrap();
        std::fs::write(
            legacy.join("meta.json"),
            json!({
                "end_time": twenty_days_ago.to_rfc3339(),
                "stats": {
                    "session_prompt_tokens": 200,
                    "session_completion_tokens": 50
                }
            })
            .to_string(),
        )
        .unwrap();
        // Legacy session whose meta.json lacks stats falls back to messages.jsonl.
        std::fs::write(
            legacy_msgs.join("meta.json"),
            json!({"start_time": now.to_rfc3339()}).to_string(),
        )
        .unwrap();
        std::fs::write(
            legacy_msgs.join("messages.jsonl"),
            format!(
                "{}\n{}\n{}\n",
                json!({"role": "user", "content": "hi"}),
                json!({"role": "assistant", "usage": {"prompt_tokens": 20, "completion_tokens": 5}}),
                json!({"role": "assistant", "usage": {"inputTokens": 7, "outputTokens": 3}})
            ),
        )
        .unwrap();
        std::fs::write(
            active_ignored.join("meta.json"),
            json!({"end_time": now.to_rfc3339(), "stats": {"total_tokens": 5000}}).to_string(),
        )
        .unwrap();

        let summary = scan_vibe_sessions(&home.join(".vibe"), today);
        assert_eq!(
            (
                summary.today_tokens,
                summary.week_tokens,
                summary.month_tokens,
                summary.today_sessions
            ),
            (160, 210, 460, 2)
        );

        let mut snap = snapshot(ProviderId::MistralVibe);
        snap.local_tokens = Some(summary);
        finish_local_only(&mut snap);
        assert_eq!(snap.status, ProviderStatus::Connected);
        assert_eq!(snap.note.as_deref(), Some("Sessions 2 today · local logs"));

        let _ = std::fs::remove_dir_all(&home);
    }
}
