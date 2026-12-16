use super::*;
use chrono::{Local, NaiveDate};
use std::path::PathBuf;
use std::time::SystemTime;

struct CachedSession {
    len: u64,
    modified: SystemTime,
    day: NaiveDate,
    tokens: u64,
}

static SESSION_CACHE: OnceLock<Mutex<HashMap<PathBuf, CachedSession>>> = OnceLock::new();

fn cline_dir(home: &Path) -> PathBuf {
    std::env::var_os("CLINE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".cline"))
}

fn settings(dir: &Path) -> Option<Value> {
    read(&dir.join("data/settings/providers.json"))
}

fn session_tokens(v: &Value) -> Option<(NaiveDate, u64)> {
    let ts = date(&v["ended_at"]).or_else(|| date(&v["started_at"]))?;
    let meta = &v["metadata"];
    let usage = if meta["aggregateUsage"].is_object() {
        &meta["aggregateUsage"]
    } else {
        &meta["usage"]
    };
    let total = [
        "inputTokens",
        "outputTokens",
        "cacheReadTokens",
        "cacheWriteTokens",
    ]
    .iter()
    .filter_map(|k| usage[k].as_u64())
    .fold(0u64, u64::saturating_add);
    Some((logs::local_date(ts), total))
}

fn scan_cline_sessions(dir: &Path, today: NaiveDate) -> TokenSummary {
    let sessions_root = dir.join("data/sessions");
    let Ok(entries) = std::fs::read_dir(&sessions_root) else {
        return TokenSummary::default();
    };
    let cutoff = SystemTime::now()
        .checked_sub(Duration::from_secs(31 * 86400))
        .unwrap_or(SystemTime::UNIX_EPOCH);
    let cache_lock = SESSION_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut active = HashSet::new();
    let mut summary = TokenSummary::default();
    let mut cache = cache_lock.lock().unwrap_or_else(|e| e.into_inner());
    for entry in entries.flatten() {
        if !entry.file_type().is_ok_and(|t| t.is_dir()) {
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
            let Ok(modified) = meta.modified() else { continue };
            if modified < cutoff {
                continue;
            }
            let len = meta.len();
            active.insert(path.clone());
            let (day, tokens) = if let Some(hit) = cache
                .get(&path)
                .filter(|c| c.len == len && c.modified == modified)
            {
                (hit.day, hit.tokens)
            } else if let Some((day, tokens)) = read(&path).and_then(|v| session_tokens(&v)) {
                cache.insert(
                    path.clone(),
                    CachedSession {
                        len,
                        modified,
                        day,
                        tokens,
                    },
                );
                (day, tokens)
            } else {
                continue;
            };
            if tokens > 0 && logs::add_date(&mut summary, today, day, tokens) {
                summary.today_sessions = summary.today_sessions.saturating_add(1);
            }
        }
    }
    cache.retain(|p, _| !p.starts_with(&sessions_root) || active.contains(p));
    summary
}

fn merge_tokens(dst: &mut Option<TokenSummary>, extra: TokenSummary) {
    if !extra.has_any() {
        return;
    }
    match dst {
        Some(existing) => {
            existing.today_tokens = existing.today_tokens.saturating_add(extra.today_tokens);
            existing.week_tokens = existing.week_tokens.saturating_add(extra.week_tokens);
            existing.month_tokens = existing.month_tokens.saturating_add(extra.month_tokens);
            existing.today_sessions = existing.today_sessions.saturating_add(extra.today_sessions);
        }
        None => *dst = Some(extra),
    }
}

pub(super) fn fetch(a: &Agent, home: &Path, s: &mut ProviderSnapshot) -> Result<()> {
    let real_home = dirs::home_dir().is_some_and(|h| h == home);
    let dir = cline_dir(home);
    let cli_tokens = scan_cline_sessions(&dir, Local::now().date_naive());
    let Some(v) = settings(&dir) else {
        merge_tokens(&mut s.local_tokens, cli_tokens);
        return if real_home {
            roo::fetch_extension("saoudrizwan.claude-dev", "Cline", s)
        } else {
            Ok(())
        };
    };
    let login = &v["providers"]["cline"]["settings"]["auth"];
    let Some(token) = string(&login["accessToken"]) else {
        merge_tokens(&mut s.local_tokens, cli_tokens);
        return if real_home {
            roo::fetch_extension("saoudrizwan.claude-dev", "Cline", s)
        } else {
            Ok(())
        };
    };
    // The Cline app refreshes its own login; an expired token means Cline has not run since.
    if number(&login["expiresAt"])
        .is_some_and(|ms| ms <= (Utc::now().timestamp_millis() + 30_000) as f64)
    {
        return Err(EXPIRED);
    }
    let user = [
        &login["metadata"]["userInfo"]["clineUserId"],
        &login["accountId"],
    ]
    .into_iter()
    .find_map(string)
    .filter(|u| {
        u.chars()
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
    if real_home {
        let _ = roo::fetch_extension("saoudrizwan.claude-dev", "Cline", s);
    }
    merge_tokens(&mut s.local_tokens, cli_tokens);
    Ok(())
}

fn parse(v: &Value, s: &mut ProviderSnapshot) -> Result<()> {
    // Same scale as the Cline app: balance / 100 / 10_000 = USD.
    let raw = number(&v["data"]["balance"]).ok_or(INVALID)?;
    s.badge = Some(format!("${:.2} credits", raw / 1_000_000.));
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
        parse(&json!({"data":{"balance":0}}), &mut s).unwrap();
        assert_eq!(s.badge.as_deref(), Some("$0.00 credits"));
        assert!(parse(&json!({"data":null}), &mut snapshot(ProviderId::Cline)).is_err());
    }
}
