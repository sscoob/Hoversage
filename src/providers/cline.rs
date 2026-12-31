use super::*;
use chrono::{Local, NaiveDate};
use std::path::PathBuf;
use std::time::SystemTime;

const MAX_SESSION_BYTES: u64 = 32 * 1024 * 1024;
const MAX_CACHED_SESSIONS: usize = 4096;

struct CachedSession {
    len: u64,
    modified: SystemTime,
    tz_offset_secs: i32,
    day: NaiveDate,
    tokens: u64,
}

static SESSION_CACHE: OnceLock<Mutex<HashMap<PathBuf, CachedSession>>> = OnceLock::new();

fn cline_dir(home: &Path, real_home: bool) -> PathBuf {
    if real_home {
        if let Some(dir) = std::env::var_os("CLINE_DIR")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .filter(|p| t3::is_safe_local_path(p))
        {
            return dir;
        }
    }
    home.join(".cline")
}

fn settings(dir: &Path) -> Option<Value> {
    read(&dir.join("data/settings/providers.json"))
}

fn token_count(v: &Value) -> Option<u64> {
    v.as_u64()
        .or_else(|| number(v).filter(|n| *n >= 0.).map(|n| n as u64))
}

fn sum_usage(usage: &Value) -> Option<u64> {
    if !usage.is_object() {
        return None;
    }
    let mut total = 0u64;
    let mut saw_part = false;
    for k in [
        "inputTokens",
        "outputTokens",
        "cacheReadTokens",
        "cacheWriteTokens",
    ] {
        if let Some(n) = token_count(&usage[k]) {
            saw_part = true;
            total = total.saturating_add(n);
        }
    }
    if !saw_part {
        total = token_count(&usage["totalTokens"]).unwrap_or(0);
    }
    Some(total)
}

fn session_tokens(v: &Value, days: &logs::LocalDayTable) -> Option<(NaiveDate, u64)> {
    let ts = epoch(&v["ended_at"])
        .or_else(|| epoch(&v["updated_at"]))
        .or_else(|| epoch(&v["started_at"]))?;
    let meta = &v["metadata"];
    let total = sum_usage(&meta["aggregateUsage"])
        .filter(|&n| n > 0)
        .or_else(|| sum_usage(&meta["usage"]))?;
    Some((days.date_for_utc_secs(ts.timestamp()), total))
}

fn scan_cline_sessions(dir: &Path, today: NaiveDate) -> TokenSummary {
    let sessions_root = dir.join("data/sessions");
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
    let mut candidates = Vec::new();
    for entry in entries.flatten() {
        if !entry
            .file_type()
            .is_ok_and(|t| t.is_dir() || (t.is_symlink() && entry.path().is_dir()))
        {
            continue;
        }
        let Ok(files) = std::fs::read_dir(entry.path()) else {
            continue;
        };
        for file in files.flatten() {
            let path = file.path();
            let name = file.file_name();
            let name = name.to_string_lossy();
            if !name.ends_with(".json") || name.ends_with(".messages.json") {
                continue;
            }
            let Ok(meta) = file.metadata() else { continue };
            if !meta.is_file() {
                continue;
            }
            let len = meta.len();
            if len == 0 || len > MAX_SESSION_BYTES {
                continue;
            }
            let Ok(modified) = meta.modified() else { continue };
            if modified < cutoff {
                continue;
            }
            candidates.push((modified, len, path));
        }
    }
    if candidates.len() > MAX_CACHED_SESSIONS {
        candidates.sort_unstable_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
        candidates.truncate(MAX_CACHED_SESSIONS);
    }
    let current_tz = logs::local_tz_offset_secs();
    let cache_lock = SESSION_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut active = HashSet::new();
    let mut misses = Vec::new();
    let mut summary = TokenSummary::default();
    {
        let cache = cache_lock.lock().unwrap_or_else(|e| e.into_inner());
        for (modified, len, path) in candidates {
            if let Some(hit) = cache
                .get(&path)
                .filter(|c| c.len == len && c.modified == modified && c.tz_offset_secs == current_tz)
            {
                active.insert(path);
                if hit.tokens > 0 && logs::add_date(&mut summary, today, hit.day, hit.tokens) {
                    summary.today_sessions = summary.today_sessions.saturating_add(1);
                }
            } else {
                misses.push((modified, len, path));
            }
        }
    }
    let mut parsed_misses = Vec::with_capacity(misses.len());
    let mut failed_paths = Vec::new();
    if !misses.is_empty() {
        let days = logs::LocalDayTable::for_today(today);
        for (modified, len, path) in misses {
            if let Some(v) = read(&path) {
                let (day, tokens) = session_tokens(&v, &days).unwrap_or((today, 0));
                active.insert(path.clone());
                if tokens > 0 && logs::add_date(&mut summary, today, day, tokens) {
                    summary.today_sessions = summary.today_sessions.saturating_add(1);
                }
                parsed_misses.push((
                    path,
                    CachedSession {
                        len,
                        modified,
                        tz_offset_secs: current_tz,
                        day,
                        tokens,
                    },
                ));
            } else {
                failed_paths.push(path);
            }
        }
    }
    {
        let mut cache = cache_lock.lock().unwrap_or_else(|e| e.into_inner());
        for path in failed_paths {
            cache.remove(&path);
        }
        for (path, entry) in parsed_misses {
            cache.insert(path, entry);
        }
        cache.retain(|p, _| !p.starts_with(&sessions_root) || active.contains(p));
    }
    summary
}

fn is_expired(login: &Value, now: DateTime<Utc>) -> bool {
    epoch(&login["expiresAt"]).is_some_and(|exp| exp <= now + chrono::Duration::seconds(30))
}

fn scan_standalone_tasks(dir: &Path, today: NaiveDate) -> Option<ProviderSnapshot> {
    let mut probe = snapshot(ProviderId::Cline);
    let roots = [dir.join("data/tasks"), dir.join("tasks")];
    if roo::scan_task_roots(&roots, "Cline", today, &mut probe).is_err() {
        return None;
    }
    let has_data = probe.local_tokens.as_ref().is_some_and(TokenSummary::has_any)
        || probe
            .badge
            .as_deref()
            .is_some_and(|b| b != "$0.00 this week");
    has_data.then_some(probe)
}

fn parse_week_spend(badge: &str) -> Option<f64> {
    let raw = badge.strip_prefix('$')?.strip_suffix(" this week")?;
    raw.parse::<f64>().ok().filter(|n| n.is_finite() && *n >= 0.0)
}

fn finish_local_only(
    ext_snap: Option<(ProviderSnapshot, bool)>,
    standalone: Option<ProviderSnapshot>,
    s: &mut ProviderSnapshot,
) -> Result<()> {
    let has_cli_tokens = s.local_tokens.as_ref().is_some_and(TokenSummary::has_any);
    if let Some((ext, ext_has_data)) = ext_snap {
        let ext_spend = ext.badge.as_deref().and_then(parse_week_spend);
        let st_spend = standalone
            .as_ref()
            .and_then(|st| st.badge.as_deref())
            .and_then(parse_week_spend);
        if ext_has_data || (!has_cli_tokens && standalone.is_none()) {
            if s.note.is_none() {
                s.note = ext.note;
            }
            if s.badge.is_none() {
                s.badge = match (ext_spend, st_spend) {
                    (Some(es), Some(ss)) if es >= 0.005 || ss >= 0.005 => {
                        Some(format!("${:.2} this week", es + ss))
                    }
                    (None, Some(ss)) if ss >= 0.005 => Some(format!("${ss:.2} this week")),
                    _ => ext.badge,
                };
            }
            s.status = ProviderStatus::Connected;
        }
    }
    if let Some(st) = standalone {
        if s.note.is_none() {
            s.note = st.note;
        }
        if s.badge.is_none() {
            s.badge = st.badge;
        }
        if s.status == ProviderStatus::NotDetected && st.status == ProviderStatus::Connected {
            s.status = ProviderStatus::Connected;
        }
    }
    if s.status == ProviderStatus::NotDetected && has_cli_tokens {
        let sessions = s.local_tokens.as_ref().map_or(0, |t| t.today_sessions);
        s.note = Some(format!("Sessions {sessions} today · local CLI"));
        s.status = ProviderStatus::Connected;
    }
    Ok(())
}

pub(super) fn fetch_local_tokens_only(home: &Path, s: &mut ProviderSnapshot) {
    let real_home = crate::win_util::home_dir().is_some_and(|h| h == home);
    let dir = cline_dir(home, real_home);
    let today = Local::now().date_naive();
    let cli_tokens = scan_cline_sessions(&dir, today);
    roo::merge_tokens(&mut s.local_tokens, cli_tokens);
    if let Some(mut st) = scan_standalone_tasks(&dir, today) {
        if let Some(tok) = st.local_tokens.take() {
            roo::merge_tokens(&mut s.local_tokens, tok);
        }
    }
    if real_home {
        let mut ext = snapshot(ProviderId::Cline);
        if roo::fetch_extension("saoudrizwan.claude-dev", "Cline", &mut ext).is_ok() {
            if let Some(tok) = ext.local_tokens.take() {
                roo::merge_tokens(&mut s.local_tokens, tok);
            }
        }
    }
    if s.local_tokens.as_ref().is_some_and(TokenSummary::has_any) {
        s.status = ProviderStatus::Connected;
    }
}

pub(super) fn fetch(a: &Agent, home: &Path, s: &mut ProviderSnapshot) -> Result<()> {
    let real_home = crate::win_util::home_dir().is_some_and(|h| h == home);
    let dir = cline_dir(home, real_home);
    let today = Local::now().date_naive();
    let cli_tokens = scan_cline_sessions(&dir, today);
    // Attach CLI tokens before any auth/network checks so error/stale fallbacks preserve them.
    roo::merge_tokens(&mut s.local_tokens, cli_tokens);
    let mut standalone = scan_standalone_tasks(&dir, today);
    if let Some(st) = standalone.as_mut().and_then(|st| st.local_tokens.take()) {
        roo::merge_tokens(&mut s.local_tokens, st);
    }
    let mut ext_snap = None;
    if real_home {
        let mut ext = snapshot(ProviderId::Cline);
        if roo::fetch_extension("saoudrizwan.claude-dev", "Cline", &mut ext).is_ok()
            && ext.status == ProviderStatus::Connected
        {
            let ext_has_data = ext.local_tokens.as_ref().is_some_and(TokenSummary::has_any)
                || ext
                    .badge
                    .as_deref()
                    .and_then(parse_week_spend)
                    .is_some_and(|c| c >= 0.005);
            if let Some(tok) = ext.local_tokens.take() {
                roo::merge_tokens(&mut s.local_tokens, tok);
            }
            ext_snap = Some((ext, ext_has_data));
        }
    }

    let Some(v) = settings(&dir) else {
        return finish_local_only(ext_snap, standalone, s);
    };
    let login = &v["providers"]["cline"]["settings"]["auth"];
    let Some(token) = string(&login["accessToken"]).and_then(balance::clean_token) else {
        return finish_local_only(ext_snap, standalone, s);
    };
    // The Cline app refreshes its own login; an expired token means Cline has not run since.
    if is_expired(login, Utc::now()) {
        return Err(EXPIRED);
    }
    let user = [
        &login["metadata"]["userInfo"]["clineUserId"],
        &login["accountId"],
    ]
    .into_iter()
    .find_map(string)
    .filter(|u| {
        u.len() <= 128
            && u.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    })
    .ok_or(INVALID)?;
    let token = if token.starts_with("workos:") {
        token.to_owned()
    } else {
        format!("workos:{token}")
    };
    let data = response(
        auth(
            a.get(&format!(
                "https://api.cline.bot/api/v1/users/{user}/balance"
            )),
            &token,
            "Hoversage",
        )
        .call(),
    )
    .map_err(|e| {
        if e == "Account access denied" {
            EXPIRED
        } else {
            e
        }
    })?;
    parse(&data, s)?;
    if let Some((ext, ext_has_data)) = ext_snap {
        if ext_has_data {
            if s.note.is_none() {
                s.note = ext.note;
            }
            if s.badge.is_none() {
                s.badge = ext.badge;
            }
        }
    }
    Ok(())
}

fn parse(v: &Value, s: &mut ProviderSnapshot) -> Result<()> {
    // Same scale as the Cline app: balance / 100 / 10_000 = USD.
    let raw = number(&v["data"]["balance"]).ok_or(INVALID)?;
    let usd = roo::clean_usd((raw / 1_000_000.).max(0.0));
    s.badge = Some(format!("${usd:.2} credits"));
    s.note = Some("Pay-as-you-go balance".into());
    s.status = ProviderStatus::Connected;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn balance_in_dollars() {
        let mut s = snapshot(ProviderId::Cline);
        parse(
            &json!({"data":{"balance":12_345_678},"success":true}),
            &mut s,
        )
        .unwrap();
        assert_eq!(s.badge.as_deref(), Some("$12.35 credits"));
        let mut s = snapshot(ProviderId::Cline);
        parse(&json!({"data":{"balance":-1}}), &mut s).unwrap();
        assert_eq!(s.badge.as_deref(), Some("$0.00 credits"));
        assert!(parse(&json!({"data":null}), &mut snapshot(ProviderId::Cline)).is_err());
    }

    #[test]
    fn expires_at_handles_seconds_millis_and_iso8601() {
        let now = Utc::now();
        let future = now + chrono::Duration::minutes(10);
        let past = now - chrono::Duration::minutes(1);
        assert!(!is_expired(&json!({"expiresAt": future.timestamp()}), now));
        assert!(!is_expired(&json!({"expiresAt": future.timestamp_millis()}), now));
        assert!(!is_expired(&json!({"expiresAt": future.to_rfc3339()}), now));
        assert!(is_expired(&json!({"expiresAt": past.timestamp()}), now));
        assert!(is_expired(&json!({"expiresAt": past.timestamp_millis()}), now));
        assert!(!is_expired(&json!({}), now));
    }

    #[test]
    fn scans_local_cli_sessions_and_marks_connected() {
        let home = std::env::temp_dir().join(format!(
            "hs-cline-{}-{}",
            std::process::id(),
            Utc::now().timestamp_nanos_opt().unwrap()
        ));
        let sess_dir = home.join(".cline/data/sessions/s1");
        std::fs::create_dir_all(&sess_dir).unwrap();
        let now = Utc::now();
        std::fs::write(
            sess_dir.join("s1.json"),
            json!({
                "started_at": now.timestamp(),
                "metadata": {
                    "aggregateUsage": {
                        "inputTokens": 40,
                        "outputTokens": 10.0,
                        "cacheReadTokens": "5"
                    }
                }
            })
            .to_string(),
        )
        .unwrap();
        std::fs::write(
            sess_dir.join("s1.messages.json"),
            json!([{"metadata": {"usage": {"totalTokens": 999}}}]).to_string(),
        )
        .unwrap();

        let mut s = snapshot(ProviderId::Cline);
        fetch(agent(), &home, &mut s).unwrap();
        assert_eq!(s.status, ProviderStatus::Connected);
        let t = s.local_tokens.unwrap();
        assert_eq!((t.today_tokens, t.today_sessions), (55, 1));
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn falls_back_from_zero_aggregate_usage_and_ignores_empty_standalone_tasks() {
        let now = Utc::now();
        let v = json!({
            "updated_at": now.to_rfc3339(),
            "metadata": {
                "aggregateUsage": {"inputTokens": 0, "outputTokens": 0},
                "usage": {"inputTokens": 30, "outputTokens": 12}
            }
        });
        let days = logs::LocalDayTable::for_today(Local::now().date_naive());
        assert_eq!(session_tokens(&v, &days), Some((logs::local_date(now), 42)));

        let home = std::env::temp_dir().join(format!(
            "hs-cline-empty-tasks-{}-{}",
            std::process::id(),
            now.timestamp_nanos_opt().unwrap()
        ));
        std::fs::create_dir_all(home.join(".cline/tasks")).unwrap();
        let mut s = snapshot(ProviderId::Cline);
        fetch(agent(), &home, &mut s).unwrap();
        assert_eq!(s.status, ProviderStatus::NotDetected);

        let task_dir = home.join(".cline/tasks/t1");
        std::fs::create_dir_all(&task_dir).unwrap();
        std::fs::write(
            task_dir.join("ui_messages.json"),
            json!([{"ts": now.timestamp_millis(), "say": "api_req_started", "text": "{\"tokensIn\": 25, \"cost\": 0.15}"}]).to_string(),
        )
        .unwrap();
        let mut s2 = snapshot(ProviderId::Cline);
        fetch(agent(), &home, &mut s2).unwrap();
        assert_eq!(s2.status, ProviderStatus::Connected);
        assert_eq!(s2.local_tokens.unwrap().today_tokens, 25);
        assert_eq!(s2.badge.as_deref(), Some("$0.15 this week"));
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn finish_local_only_keeps_standalone_spend_when_extension_spend_is_zero() {
        let mut ext = snapshot(ProviderId::Cline);
        ext.status = ProviderStatus::Connected;
        ext.badge = Some("$0.00 this week".into());
        ext.note = Some("Tasks 1 today / 1 in 7d · $0.00 today".into());

        let mut standalone = snapshot(ProviderId::Cline);
        standalone.status = ProviderStatus::Connected;
        standalone.badge = Some("$1.50 this week".into());

        let mut s = snapshot(ProviderId::Cline);
        finish_local_only(Some((ext, true)), Some(standalone), &mut s).unwrap();
        assert_eq!(s.status, ProviderStatus::Connected);
        assert_eq!(s.badge.as_deref(), Some("$1.50 this week"));
    }
}
