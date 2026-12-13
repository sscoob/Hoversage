use super::*;
use chrono::{Local, NaiveDate};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{Instant, SystemTime};

#[derive(Default, Clone)]
struct FileCounts {
    daily_tokens: HashMap<NaiveDate, u64>,
    daily_sessions: HashMap<NaiveDate, HashSet<String>>,
}

struct CachedFile {
    len: u64,
    modified: SystemTime,
    counts: FileCounts,
}

static FILE_CACHE: OnceLock<Mutex<HashMap<PathBuf, CachedFile>>> = OnceLock::new();

fn scan_claude_logs(root: &Path, today: NaiveDate) -> TokenSummary {
    let stamps = logs::recent(root, 3);
    let cache_lock = FILE_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut active_paths: HashSet<PathBuf> = HashSet::with_capacity(stamps.len());
    let mut to_parse = Vec::new();
    let mut all_counts = Vec::with_capacity(stamps.len());

    {
        let cache = cache_lock.lock().unwrap_or_else(|e| e.into_inner());
        for stamp in stamps {
            active_paths.insert(stamp.path.clone());
            if let Some(hit) = cache
                .get(&stamp.path)
                .filter(|c| c.len == stamp.len && c.modified == stamp.modified)
            {
                all_counts.push(hit.counts.clone());
            } else {
                to_parse.push(stamp);
            }
        }
    }

    let mut newly_parsed = Vec::with_capacity(to_parse.len());
    for stamp in to_parse {
        let mut counts = Counts::default();
        let session = stamp.path.to_string_lossy().into_owned();
        logs::scan(&stamp.path, "\"usage\"", |v| counts.record(&v, &session));
        all_counts.push(counts.file.clone());
        newly_parsed.push((stamp, counts.file));
    }

    {
        let mut cache = cache_lock.lock().unwrap_or_else(|e| e.into_inner());
        for (stamp, counts) in newly_parsed {
            cache.insert(
                stamp.path,
                CachedFile {
                    len: stamp.len,
                    modified: stamp.modified,
                    counts,
                },
            );
        }
        cache.retain(|path, _| !path.starts_with(root) || active_paths.contains(path));
    }

    let mut summary = TokenSummary::default();
    let mut today_sessions = HashSet::new();
    for fc in all_counts {
        for (day, tokens) in fc.daily_tokens {
            logs::add_date(&mut summary, today, day, tokens);
        }
        if let Some(sessions) = fc.daily_sessions.get(&today) {
            today_sessions.extend(sessions.iter().cloned());
        }
    }
    summary.today_sessions = today_sessions.len() as u32;
    summary
}

fn claude_creds_dir(profile_dir: &Path) -> Option<PathBuf> {
    if profile_dir.join(".credentials.json").is_file() {
        Some(profile_dir.to_path_buf())
    } else if profile_dir.join(".claude/.credentials.json").is_file() {
        Some(profile_dir.join(".claude"))
    } else {
        None
    }
}

pub(super) fn fetch_all(
    a: &Agent,
    home: &Path,
    skip_accounts: &HashSet<String>,
) -> Vec<(ProviderSnapshot, bool)> {
    let mut t3_profiles: Vec<(t3::T3Profile, PathBuf)> = Vec::new();
    for dir_name in ["claudeAgent", "claude"] {
        for p in t3::discover_profiles(home, dir_name, &["claudeAgent", "claude"], "claudeAgent") {
            if let Some(cdir) = claude_creds_dir(&p.dir) {
                if !t3_profiles.iter().any(|(_, d)| d == &cdir) {
                    t3_profiles.push((p, cdir));
                }
            }
        }
    }

    let default_dir = home.join(".claude");
    let default_tok = read(&default_dir.join(".credentials.json"))
        .and_then(|v| string(&v["claudeAiOauth"]["accessToken"]).map(str::to_owned));

    let mut default_label: Option<String> = None;
    let mut seen_tokens: HashSet<String> = HashSet::new();
    if let Some(tok) = &default_tok {
        seen_tokens.insert(tok.clone());
    }
    let mut extra: Vec<(t3::T3Profile, PathBuf)> = Vec::new();
    for (p, cdir) in t3_profiles {
        let Some(tok) = read(&cdir.join(".credentials.json"))
            .and_then(|v| string(&v["claudeAiOauth"]["accessToken"]).map(str::to_owned))
        else {
            continue;
        };
        if default_tok.as_deref() == Some(tok.as_str()) {
            if default_label.is_none() {
                default_label = p.display_name;
            }
            continue;
        }
        if seen_tokens.insert(tok) {
            extra.push((p, cdir));
        }
    }

    if extra.is_empty() {
        let mut s = snapshot(ProviderId::Claude);
        if skip_accounts.contains(&s.key()) {
            return vec![(s, false)];
        }
        let res = fetch_dir(a, &default_dir, &mut s);
        return vec![finish_probe(s, res)];
    }

    let mut targets: Vec<(ProviderSnapshot, PathBuf)> = Vec::new();
    if default_tok.is_some() {
        let mut s = snapshot(ProviderId::Claude);
        if let Some(lbl) = default_label {
            s.account_label = Some(lbl.clone());
            s.name = lbl;
        }
        targets.push((s, default_dir));
    }
    for (idx, (p, cdir)) in extra.into_iter().enumerate() {
        let label = p
            .display_name
            .unwrap_or_else(|| format!("Claude Code #{}", idx + 2));
        targets.push((
            snapshot_account(ProviderId::Claude, p.id, label),
            cdir,
        ));
    }

    std::thread::scope(|scope| {
        let jobs: Vec<_> = targets
            .into_iter()
            .map(|(mut s, dir)| {
                let skipped = skip_accounts.contains(&s.key());
                scope.spawn(move || {
                    if skipped {
                        return (s, false);
                    }
                    let res = fetch_dir(a, &dir, &mut s);
                    finish_probe(s, res)
                })
            })
            .collect();
        jobs.into_iter().filter_map(|j| j.join().ok()).collect()
    })
}

fn fetch_dir(a: &Agent, claude_dir: &Path, s: &mut ProviderSnapshot) -> Result<()> {
    let creds = read(&claude_dir.join(".credentials.json")).unwrap_or_default();
    let oauth = &creds["claudeAiOauth"];
    let Some(token) = string(&oauth["accessToken"]) else {
        return Ok(());
    };
    s.plan = string(&oauth["subscriptionType"]).and_then(|raw| {
        let lower = raw.to_ascii_lowercase();
        let label = if lower == "pro" {
            "Pro"
        } else if lower == "max" || lower.starts_with("max_") {
            "Max"
        } else if lower == "team" {
            "Team"
        } else if lower == "enterprise" {
            "Enterprise"
        } else {
            return None;
        };
        Some(label.to_owned())
    });
    let today = Local::now().date_naive();
    s.local_tokens = Some(scan_claude_logs(&claude_dir.join("projects"), today));
    // Claude Code renews its own short-lived login the next time it runs; until then the
    // last numbers still hold (nothing was used meanwhile).
    if number(&oauth["expiresAt"]).is_some_and(|ms| ms <= Utc::now().timestamp_millis() as f64) {
        return Err(EXPIRED);
    }
    // Back off per account after a rate limit: 5, 10, 20, then 30 minutes.
    let key = s.key();
    let backoff_lock = BACKOFF.get_or_init(|| Mutex::new(HashMap::new()));
    {
        let backoff = backoff_lock.lock().unwrap_or_else(|e| e.into_inner());
        if backoff
            .get(&key)
            .and_then(|(until, _)| *until)
            .is_some_and(|until| Instant::now() < until)
        {
            return Err("Too many requests");
        }
    }
    let data = response(
        auth(
            a.get("https://api.anthropic.com/api/oauth/usage"),
            token,
            "claude-code/2.1.0",
        )
        .set("anthropic-beta", "oauth-2025-04-20")
        .call(),
    );
    {
        let mut backoff = backoff_lock.lock().unwrap_or_else(|e| e.into_inner());
        match &data {
            Err("Too many requests") => {
                let strikes = backoff.get(&key).map_or(0, |(_, n)| *n);
                let mins = (5u64 << strikes.min(3)).min(30);
                backoff.insert(
                    key,
                    (
                        Some(Instant::now() + std::time::Duration::from_secs(mins * 60)),
                        strikes + 1,
                    ),
                );
            }
            _ => {
                backoff.remove(&key);
            }
        }
    }
    parse(
        &data.map_err(|e| {
            if e == "Account access denied" {
                EXPIRED
            } else {
                e
            }
        })?,
        s,
    )
}
type BackoffMap = HashMap<String, (Option<Instant>, u32)>;
static BACKOFF: OnceLock<Mutex<BackoffMap>> = OnceLock::new();

#[derive(Default)]
struct Counts {
    file: FileCounts,
    seen: HashMap<String, u64>,
}
impl Counts {
    fn record(&mut self, row: &Value, file: &str) {
        let Some(ts) = date(&row["timestamp"]) else {
            return;
        };
        let usage = &row["message"]["usage"];
        if !usage.is_object() {
            return;
        }
        let total = [
            "input_tokens",
            "output_tokens",
            "cache_creation_input_tokens",
            "cache_read_input_tokens",
        ]
        .iter()
        .filter_map(|k| usage[k].as_u64())
        .fold(0, u64::saturating_add);
        let mut delta = total;
        if let Some(id) = string(&row["message"]["id"]) {
            let max = self.seen.entry(id.to_owned()).or_default();
            delta = total.saturating_sub(*max);
            *max = (*max).max(total);
        }
        let day = logs::local_date(ts);
        let entry = self.file.daily_tokens.entry(day).or_default();
        *entry = entry.saturating_add(delta);
        self.file
            .daily_sessions
            .entry(day)
            .or_default()
            .insert(string(&row["sessionId"]).unwrap_or(file).into());
    }
}
fn parse(data: &Value, s: &mut ProviderSnapshot) -> Result<()> {
    let mut limited = string(&data["locked_reason"]).is_some();
    for (key, label) in [
        ("five_hour", "5h Session"),
        ("seven_day", "7d Weekly"),
        ("seven_day_opus", "7d Opus"),
        ("seven_day_sonnet", "7d Sonnet"),
        ("extra_usage", "Extra Usage"),
    ] {
        let item = &data[key];
        if key == "extra_usage" && item["is_enabled"] != true {
            continue;
        }
        let precise = number(&item["utilization_precise"]);
        if let Some(p) = number(&item["utilization"]).or_else(|| precise.map(f64::round)) {
            limited |= matches!(key, "five_hour" | "seven_day") && precise.unwrap_or(p) >= 99.5;
            s.bars.push(bar(label, p, date(&item["resets_at"])));
        }
    }
    if s.bars.is_empty() && !limited {
        return Err(INVALID);
    }
    s.status = if limited {
        ProviderStatus::RateLimited
    } else {
        ProviderStatus::Connected
    };
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn windows_and_lock() {
        let mut s = snapshot(ProviderId::Claude);
        parse(&json!({"five_hour":{"utilization_precise":99.5,"utilization":99,"resets_at":"2026-01-01T00:00:00Z"},"seven_day":{"utilization":42},"seven_day_opus":null,"seven_day_sonnet":{"utilization":3},"extra_usage":{"is_enabled":true,"utilization":10}}),&mut s).unwrap();
        assert_eq!(s.status, ProviderStatus::RateLimited);
        assert_eq!(s.bars.len(), 4);
        assert_eq!(s.bars[0].used_percent, 99.);
        assert!(s.bars[0].resets_at.is_some());
        assert_eq!(s.bars[3].label, "Extra Usage");
        parse(
            &json!({"locked_reason":"usage"}),
            &mut snapshot(ProviderId::Claude),
        )
        .unwrap();
    }
    #[test]
    fn duplicate_usage_counts_once() {
        let now = Utc::now();
        let today = now.with_timezone(&Local).date_naive();
        let row = json!({"timestamp":now,"sessionId":"fixture","message":{"id":"message","usage":{"input_tokens":1,"output_tokens":2,"cache_creation_input_tokens":3,"cache_read_input_tokens":4}}});
        let mut c = Counts::default();
        for _ in 0..2 {
            c.record(&row, "file");
        }
        let mut summary = TokenSummary::default();
        for (day, tokens) in &c.file.daily_tokens {
            logs::add_date(&mut summary, today, *day, *tokens);
        }
        let sessions = c
            .file
            .daily_sessions
            .get(&today)
            .map_or(0, |s| s.len());
        assert_eq!(
            (summary.today_tokens, summary.week_tokens, sessions),
            (10, 10, 1)
        );
    }

    #[test]
    fn multi_account_log_cache_does_not_cross_evict() {
        let base = std::env::temp_dir().join(format!(
            "hs-claude-cache-{}-{}",
            std::process::id(),
            Utc::now().timestamp_nanos_opt().unwrap()
        ));
        let root_a = base.join("acct_a");
        let root_b = base.join("acct_b");
        std::fs::create_dir_all(&root_a).unwrap();
        std::fs::create_dir_all(&root_b).unwrap();
        let now = Utc::now();
        let today = now.with_timezone(&Local).date_naive();
        let line = json!({
            "timestamp": now,
            "sessionId": "s1",
            "message": {"id": "m1", "usage": {"input_tokens": 5, "output_tokens": 7}}
        })
        .to_string();
        let fa = root_a.join("a.jsonl");
        let fb = root_b.join("b.jsonl");
        std::fs::write(&fa, format!("{line}\n")).unwrap();
        std::fs::write(&fb, format!("{line}\n")).unwrap();

        let sa = scan_claude_logs(&root_a, today);
        let sb = scan_claude_logs(&root_b, today);
        assert_eq!(sa.today_tokens, 12);
        assert_eq!(sb.today_tokens, 12);

        let cache = FILE_CACHE
            .get()
            .unwrap()
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        assert!(cache.contains_key(&fa));
        assert!(cache.contains_key(&fb));
        drop(cache);
        let _ = std::fs::remove_dir_all(&base);
    }
}
