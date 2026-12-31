use super::*;
use chrono::{Local, NaiveDate};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

const MAX_HTTP_BODY: u64 = 2 * 1024 * 1024;

#[derive(Default, Clone, Serialize, Deserialize)]
struct FileCounts {
    daily_tokens: HashMap<NaiveDate, u64>,
    daily_sessions: HashMap<NaiveDate, HashSet<String>>,
    #[serde(default)]
    seen_ids: HashMap<u64, u64>,
}

static FILE_CACHE: logs::LogCache<FileCounts> = logs::LogCache::new();

pub(super) fn persist_scan_cache() {
    FILE_CACHE.persist_disk_if_dirty("claude_v1");
}

#[derive(Deserialize)]
struct ClaudeRow<'a> {
    #[serde(default, deserialize_with = "logs::de_flex_utc_secs")]
    timestamp: Option<i64>,
    #[serde(rename = "sessionId", default, borrow, deserialize_with = "logs::de_flex_opt_cow_str")]
    session_id: Option<Cow<'a, str>>,
    message: Option<ClaudeMsg<'a>>,
}

#[derive(Deserialize)]
struct ClaudeMsg<'a> {
    #[serde(default, borrow, deserialize_with = "logs::de_flex_opt_cow_str")]
    id: Option<Cow<'a, str>>,
    usage: Option<ClaudeUsage>,
}

#[derive(Deserialize)]
struct ClaudeUsage {
    #[serde(default, deserialize_with = "logs::de_flex_u64")]
    input_tokens: Option<u64>,
    #[serde(default, deserialize_with = "logs::de_flex_u64")]
    output_tokens: Option<u64>,
    #[serde(default, deserialize_with = "logs::de_flex_u64")]
    cache_creation_input_tokens: Option<u64>,
    #[serde(default, deserialize_with = "logs::de_flex_u64")]
    cache_read_input_tokens: Option<u64>,
}

fn record_claude_row(
    file_counts: &mut FileCounts,
    row: ClaudeRow<'_>,
    file_fallback: &str,
    days: &logs::LocalDayTable,
) {
    let Some(msg) = row.message else {
        return;
    };
    let Some(usage) = msg.usage else {
        return;
    };
    let total = usage
        .input_tokens
        .unwrap_or(0)
        .saturating_add(usage.output_tokens.unwrap_or(0))
        .saturating_add(usage.cache_creation_input_tokens.unwrap_or(0))
        .saturating_add(usage.cache_read_input_tokens.unwrap_or(0));
    if total == 0 {
        return;
    }
    let Some(ts_secs) = row.timestamp else {
        return;
    };
    let mut delta = total;
    if let Some(id) = msg.id.as_deref().filter(|s| !s.trim().is_empty()) {
        let key = logs::fnv1a64(id.as_bytes());
        let max = file_counts.seen_ids.entry(key).or_default();
        delta = total.saturating_sub(*max);
        *max = (*max).max(total);
    }
    if delta == 0 {
        return;
    }
    let day = days.date_for_utc_secs(ts_secs);
    let entry = file_counts.daily_tokens.entry(day).or_default();
    *entry = entry.saturating_add(delta);
    let sid = row
        .session_id
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(file_fallback);
    let set = file_counts.daily_sessions.entry(day).or_default();
    if !set.contains(sid) {
        set.insert(sid.to_owned());
    }
}

fn update_claude_log(
    path: &Path,
    start_offset: u64,
    file_counts: &mut FileCounts,
    days: &logs::LocalDayTable,
) -> Option<u64> {
    let session = path.to_string_lossy();
    logs::scan_lines_from(path, start_offset, "\"usage\"", |slice| {
        if let Ok(row) = serde_json::from_slice::<ClaudeRow<'_>>(slice) {
            record_claude_row(file_counts, row, &session, days);
        }
    })
}

pub(super) fn scan_claude_logs(root: &Path, today: NaiveDate) -> TokenSummary {
    let days = logs::LocalDayTable::for_today(today);
    let all_counts = FILE_CACHE.collect_incremental(
        Some("claude_v1"),
        &[root.to_path_buf()],
        3,
        |_, _| false,
        |_| true,
        |path, offset, state| update_claude_log(path, offset, state, &days),
    );
    let mut summary = TokenSummary::default();
    let mut today_sessions = HashSet::new();
    for fc in &all_counts {
        for (&day, &tokens) in &fc.daily_tokens {
            logs::add_date(&mut summary, today, day, tokens);
        }
        if let Some(sessions) = fc.daily_sessions.get(&today) {
            today_sessions.extend(sessions.iter().map(String::as_str));
        }
    }
    summary.today_sessions = u32::try_from(today_sessions.len()).unwrap_or(u32::MAX);
    summary
}

fn has_claude_account(oauth: &Value) -> bool {
    string(&oauth["accessToken"]).is_some()
        || string(&oauth["refreshToken"]).is_some()
        || string(&oauth["accountUuid"]).is_some()
        || string(&oauth["organizationUuid"]).is_some()
        || string(&oauth["subscriptionType"]).is_some()
        || string(&oauth["rateLimitTier"]).is_some()
        || string(&oauth["loginEnded"]).is_some()
}

fn claude_account_key(dir: &Path) -> Option<String> {
    let data = t3::read_stable_json(&dir.join(".credentials.json"))?;
    let oauth = data.get("claudeAiOauth")?;
    if let Some(uuid) = string(&oauth["accountUuid"]) {
        let org = string(&oauth["organizationUuid"]).unwrap_or_default();
        return Some(format!("uuid:{uuid}:{org}"));
    }
    if let Some(tok) = string(&oauth["accessToken"]) {
        return Some(format!("tok:{tok}"));
    }
    has_claude_account(oauth).then(|| format!("dir:{}", dir.display()))
}

pub(super) fn fetch_local_tokens_only(
    home: &Path,
    skip_accounts: &HashSet<String>,
    aliases: &HashMap<String, Vec<String>>,
) -> Vec<(ProviderSnapshot, bool)> {
    let (profiles, primary_name) = t3::discover_profiles_with_primary(
        home,
        &["claudeAgent", "claude"],
        &["claudeAgent", "claude"],
        "claudeAgent",
    );
    let mut targets = t3::account_targets(
        ProviderId::Claude,
        home.join(".claude"),
        profiles.into_iter(),
        skip_accounts,
        aliases,
        claude_creds_dir,
        claude_account_key,
    );
    if targets.len() > 1 {
        if let Some((default, _)) = targets.first_mut() {
            if default.account_id.is_none() && default.account_label.is_none() {
                if let Some(label) = primary_name {
                    default.name = label.clone();
                    default.account_label = Some(label);
                }
            }
        }
    }
    let today = Local::now().date_naive();
    if targets.len() <= 1 {
        return targets
            .into_iter()
            .map(|(mut row, path)| {
                if let Some(dir) = path {
                    let tok = scan_claude_logs(&dir.join("projects"), today);
                    if tok.has_any() {
                        row.local_tokens = Some(tok);
                        row.status = ProviderStatus::Connected;
                    }
                }
                (row, false)
            })
            .collect();
    }
    std::thread::scope(|scope| {
        let handles: Vec<_> = targets
            .into_iter()
            .map(|(mut row, path)| {
                scope.spawn(move || {
                    if let Some(dir) = path {
                        let tok = scan_claude_logs(&dir.join("projects"), today);
                        if tok.has_any() {
                            row.local_tokens = Some(tok);
                            row.status = ProviderStatus::Connected;
                        }
                    }
                    (row, false)
                })
            })
            .collect();
        handles.into_iter().filter_map(|h| h.join().ok()).collect()
    })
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
    aliases: &HashMap<String, Vec<String>>,
) -> Vec<(ProviderSnapshot, bool)> {
    let (profiles, primary_name) = t3::discover_profiles_with_primary(
        home,
        &["claudeAgent", "claude"],
        &["claudeAgent", "claude"],
        "claudeAgent",
    );
    let mut targets = t3::account_targets(
        ProviderId::Claude,
        home.join(".claude"),
        profiles.into_iter(),
        skip_accounts,
        aliases,
        claude_creds_dir,
        claude_account_key,
    );
    if targets.len() > 1 {
        if let Some((default, _)) = targets.first_mut() {
            if default.account_id.is_none() && default.account_label.is_none() {
                if let Some(label) = primary_name {
                    default.name = label.clone();
                    default.account_label = Some(label);
                }
            }
        }
    }
    t3::probe_targets(targets, |dir, s| fetch_dir(a, dir, s))
}

fn parse_retry_after_at(raw: &str, now: DateTime<Utc>) -> Option<u64> {
    let trimmed = raw.trim();
    if let Ok(secs) = trimmed.parse::<u64>() {
        return (secs > 0).then_some(secs);
    }
    let dt = DateTime::parse_from_rfc2822(trimmed).ok()?.with_timezone(&Utc);
    let secs = (dt - now).num_seconds();
    u64::try_from(secs).ok().filter(|&s| s > 0)
}

fn claude_response(
    r: std::result::Result<http::Response, http::Error>,
    now: DateTime<Utc>,
) -> std::result::Result<Value, (&'static str, Option<u64>)> {
    let r = r.map_err(|err| match err {
        http::Error::Status(401 | 403, _) => ("Account access denied", None),
        http::Error::Status(429, resp) => (
            "Too many requests",
            resp.header("retry-after")
                .and_then(|v| parse_retry_after_at(v, now)),
        ),
        _ => ("Usage service unavailable", None),
    })?;
    if !(200..300).contains(&r.status()) {
        return Err(("Usage service unavailable", None));
    }
    let body = r.body();
    if body.len() as u64 > MAX_HTTP_BODY {
        return Err((INVALID, None));
    }
    serde_json::from_slice(body).map_err(|_| (INVALID, None))
}

fn is_token_expired(oauth: &Value, now: DateTime<Utc>) -> bool {
    epoch(&oauth["expiresAt"]).is_some_and(|exp| exp <= now)
}

fn parse_plan(oauth: &Value) -> Option<String> {
    if let Some(raw) = string(&oauth["subscriptionType"]) {
        let lower = raw.trim().to_ascii_lowercase();
        let label = if lower == "pro" || lower.starts_with("pro_") || lower == "claude_pro" {
            "Pro"
        } else if lower == "max" || lower.starts_with("max_") || lower == "claude_max" {
            "Max"
        } else if lower == "team" || lower.starts_with("team_") || lower == "claude_team" {
            "Team"
        } else if lower == "enterprise"
            || lower.starts_with("enterprise_")
            || lower == "claude_enterprise"
        {
            "Enterprise"
        } else if lower == "free" {
            "Free"
        } else {
            return None;
        };
        return Some(label.to_owned());
    }
    let tier = string(&oauth["rateLimitTier"])?.trim().to_ascii_lowercase();
    if tier.contains("_max") {
        Some("Max".into())
    } else if tier.contains("_team") {
        Some("Team".into())
    } else if tier.contains("raven") || tier.contains("enterprise") {
        Some("Enterprise".into())
    } else {
        None
    }
}

fn call_usage(a: &Agent, token: &str, now: DateTime<Utc>) -> std::result::Result<Value, (&'static str, Option<u64>)> {
    claude_response(
        auth(
            a.get("https://api.anthropic.com/api/oauth/usage"),
            token,
            "claude-code/2.1.0",
        )
        .set("anthropic-beta", "oauth-2025-04-20")
        .call(),
        now,
    )
}

fn valid_fresh_token(path: &Path, prev_token: &str, now: DateTime<Utc>) -> Option<(String, Option<String>)> {
    let creds = t3::read_stable_json(path)?;
    let oauth = &creds["claudeAiOauth"];
    let tok = string(&oauth["accessToken"]).and_then(balance::clean_token)?;
    if tok == prev_token || is_token_expired(oauth, now) {
        return None;
    }
    Some((tok.to_owned(), parse_plan(oauth)))
}

fn fetch_dir(a: &Agent, claude_dir: &Path, s: &mut ProviderSnapshot) -> Result<()> {
    let creds_path = claude_dir.join(".credentials.json");
    let creds = t3::read_stable_json(&creds_path).unwrap_or_default();
    let oauth = &creds["claudeAiOauth"];
    let today = Local::now().date_naive();
    let projects_dir = claude_dir.join("projects");
    let Some(raw_token) = string(&oauth["accessToken"]) else {
        if has_claude_account(oauth) {
            s.plan = parse_plan(oauth);
            s.local_tokens = Some(scan_claude_logs(&projects_dir, today));
            return Err(EXPIRED);
        }
        return Ok(());
    };
    let Some(initial_token) = balance::clean_token(raw_token) else {
        s.plan = parse_plan(oauth);
        s.local_tokens = Some(scan_claude_logs(&projects_dir, today));
        return Err(EXPIRED);
    };
    s.plan = parse_plan(oauth);
    // Claude Code renews its own short-lived login the next time it runs; until then the
    // last numbers still hold (nothing was used meanwhile).
    let now = Utc::now();
    let mut token = initial_token.to_owned();
    if is_token_expired(oauth, now) {
        if let Some((fresh, plan)) = valid_fresh_token(&creds_path, &token, now) {
            token = fresh;
            if plan.is_some() {
                s.plan = plan;
            }
        } else {
            s.local_tokens = Some(scan_claude_logs(&projects_dir, today));
            return Err(EXPIRED);
        }
    }
    // Back off per account after a rate limit: 5, 10, 20, then 30 minutes (or Retry-After).
    let key = s.key();
    let backoff_lock = BACKOFF.get_or_init(|| Mutex::new(HashMap::new()));
    let rate_limited = {
        let backoff = backoff_lock.lock().unwrap_or_else(|e| e.into_inner());
        backoff
            .get(&key)
            .and_then(|(until, _)| *until)
            .is_some_and(|until| Instant::now() < until)
    };
    if rate_limited {
        s.local_tokens = Some(scan_claude_logs(&projects_dir, today));
        return Err("Too many requests");
    }
    // Overlap local JSONL log scan with the HTTPS usage request.
    let (tok_summary, mut data) = std::thread::scope(|scope| {
        let log_handle = scope.spawn(|| scan_claude_logs(&projects_dir, today));
        let net_res = call_usage(a, &token, now);
        (log_handle.join().unwrap_or_default(), net_res)
    });
    s.local_tokens = Some(tok_summary);
    if matches!(data, Err(("Account access denied", _))) {
        if let Some((fresh, plan)) = valid_fresh_token(&creds_path, &token, Utc::now()) {
            if plan.is_some() {
                s.plan = plan;
            }
            data = call_usage(a, &fresh, Utc::now());
        }
    }
    {
        let mut backoff = backoff_lock.lock().unwrap_or_else(|e| e.into_inner());
        match &data {
            Err(("Too many requests", retry_after)) => {
                let strikes = backoff.get(&key).map_or(0, |(_, n)| *n);
                let exp_secs = (300u64 << strikes.min(3)).min(1800);
                let wait_secs = retry_after.map_or(exp_secs, |r| r.max(exp_secs).min(3600));
                backoff.insert(
                    key,
                    (
                        Some(Instant::now() + std::time::Duration::from_secs(wait_secs)),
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
        &data.map_err(|(e, _)| {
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

#[cfg(test)]
#[derive(Default)]
struct Counts {
    file: FileCounts,
}
#[cfg(test)]
impl Counts {
    fn record(&mut self, row: &Value, file: &str) {
        if let Ok(bytes) = serde_json::to_vec(row) {
            if let Ok(parsed) = serde_json::from_slice::<ClaudeRow<'_>>(&bytes) {
                let days = logs::LocalDayTable::new(Local::now().date_naive());
                record_claude_row(&mut self.file, parsed, file, &days);
            }
        }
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
        let used_cents = number(&item["used_credits"]).filter(|n| *n >= 0.0);
        let limit_cents = number(&item["monthly_limit"]).filter(|n| *n > 0.0);
        let util = number(&item["utilization"])
            .or_else(|| precise.map(f64::round))
            .or_else(|| {
                (key == "extra_usage")
                    .then(|| Some((used_cents? / limit_cents?) * 100.0))
                    .flatten()
            });
        if let Some(p) = util {
            limited |= matches!(key, "five_hour" | "seven_day") && precise.unwrap_or(p) >= 99.5;
            let mut b = bar(label, p, epoch(&item["resets_at"]));
            if key == "extra_usage" {
                if let (Some(used), Some(limit)) = (used_cents, limit_cents) {
                    b.detail = Some(format!("${:.2}/${:.2}", used / 100.0, limit / 100.0));
                }
            }
            s.bars.push(b);
        } else if key == "extra_usage" {
            if let Some(used) = used_cents.filter(|n| *n > 0.0) {
                s.badge = Some(format!("${:.2} extra", used / 100.0));
            }
        }
    }
    if s.bars.is_empty() && s.badge.is_none() && !limited {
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
        let sessions = c.file.daily_sessions.get(&today).map_or(0, |s| s.len());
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

        assert!(FILE_CACHE.contains(&fa));
        assert!(FILE_CACHE.contains(&fb));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn retry_after_and_expiry_parse_all_formats() {
        let now = DateTime::from_timestamp(1_700_000_000, 0).unwrap();
        assert_eq!(parse_retry_after_at("120", now), Some(120));
        assert_eq!(parse_retry_after_at("0", now), None);
        assert_eq!(
            parse_retry_after_at("Tue, 14 Nov 2023 22:15:20 +0000", now),
            Some(120)
        );
        assert_eq!(
            parse_retry_after_at("Tue, 14 Nov 2023 22:10:00 +0000", now),
            None
        );

        assert!(is_token_expired(&json!({"expiresAt": 1_700_000_000i64}), now));
        assert!(!is_token_expired(&json!({"expiresAt": 1_700_000_060i64}), now));
        assert!(is_token_expired(
            &json!({"expiresAt": 1_699_999_999_000i64}),
            now
        ));
        assert!(!is_token_expired(
            &json!({"expiresAt": "2023-11-14T22:14:00Z"}),
            now
        ));
    }

    #[test]
    fn zero_usage_rows_do_not_count_as_sessions_and_oversized_response_is_rejected() {
        let now = Utc::now();
        let mut c = Counts::default();
        c.record(
            &json!({"timestamp": now, "sessionId": "s0", "message": {"id": "m0", "usage": {"input_tokens": 0}}}),
            "f",
        );
        assert!(c.file.daily_sessions.is_empty());
        c.record(
            &json!({"timestamp": now, "sessionId": "s0", "message": {"id": "m0", "usage": {"input_tokens": 4}}}),
            "f",
        );
        assert_eq!(c.file.daily_tokens[&logs::local_date(now)], 4);

        let limited = http::Response::new(429, "Too Many Requests", "").unwrap();
        assert_eq!(
            claude_response(Err(http::Error::Status(429, limited)), now),
            Err(("Too many requests", None))
        );
        let big = "a".repeat((MAX_HTTP_BODY as usize) + 16);
        let huge = http::Response::new(200, "OK", &big).unwrap();
        assert_eq!(claude_response(Ok(huge), now), Err((INVALID, None)));
    }

    #[test]
    fn extra_usage_handles_null_utilization_cents_detail_and_uncapped_badge() {
        let mut s = snapshot(ProviderId::Claude);
        parse(
            &json!({
                "five_hour": {"utilization": 10},
                "extra_usage": {
                    "is_enabled": true,
                    "monthly_limit": 5000,
                    "used_credits": 1250,
                    "utilization": null
                }
            }),
            &mut s,
        )
        .unwrap();
        assert_eq!(s.bars.len(), 2);
        assert_eq!(s.bars[1].label, "Extra Usage");
        assert!((s.bars[1].used_percent - 25.0).abs() < 1e-9);
        assert_eq!(s.bars[1].detail.as_deref(), Some("$12.50/$50.00"));

        let mut uncapped = snapshot(ProviderId::Claude);
        parse(
            &json!({
                "five_hour": {"utilization": 100},
                "extra_usage": {
                    "is_enabled": true,
                    "monthly_limit": null,
                    "used_credits": 340,
                    "utilization": null
                }
            }),
            &mut uncapped,
        )
        .unwrap();
        assert_eq!(uncapped.bars.len(), 1);
        assert_eq!(uncapped.badge.as_deref(), Some("$3.40 extra"));

        let mut disabled = snapshot(ProviderId::Claude);
        parse(
            &json!({
                "five_hour": {"utilization": 5},
                "extra_usage": {"is_enabled": false, "monthly_limit": 5000, "used_credits": 1000, "utilization": 20}
            }),
            &mut disabled,
        )
        .unwrap();
        assert_eq!(disabled.bars.len(), 1);
        assert!(disabled.badge.is_none());
    }

    #[test]
    fn plan_formatting_and_fresh_token_race_helper() {
        assert_eq!(parse_plan(&json!({"subscriptionType": " Pro "})).as_deref(), Some("Pro"));
        assert_eq!(parse_plan(&json!({"subscriptionType": "max_5x"})).as_deref(), Some("Max"));
        assert_eq!(parse_plan(&json!({"subscriptionType": "claude_max"})).as_deref(), Some("Max"));
        assert_eq!(parse_plan(&json!({"subscriptionType": "free"})).as_deref(), Some("Free"));
        assert_eq!(
            parse_plan(&json!({"rateLimitTier": "default_claude_max_20x"})).as_deref(),
            Some("Max")
        );

        let root = std::env::temp_dir().join(format!(
            "hs-claude-refresh-{}-{}",
            std::process::id(),
            Utc::now().timestamp_nanos_opt().unwrap()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let creds = root.join(".credentials.json");
        let now = Utc::now();
        std::fs::write(
            &creds,
            json!({
                "claudeAiOauth": {
                    "accessToken": "tok-new",
                    "expiresAt": (now + chrono::Duration::hours(1)).timestamp(),
                    "subscriptionType": "max_20x"
                }
            })
            .to_string(),
        )
        .unwrap();
        assert_eq!(
            valid_fresh_token(&creds, "tok-old", now),
            Some(("tok-new".into(), Some("Max".into())))
        );
        assert_eq!(valid_fresh_token(&creds, "tok-new", now), None);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn duplicate_message_id_does_not_count_as_new_session_day() {
        let mut counts = Counts::default();
        counts.record(
            &json!({
                "timestamp": "2026-05-09T23:59:00Z",
                "sessionId": "sess-1",
                "message": { "id": "msg-1", "usage": { "input_tokens": 100, "output_tokens": 50 } }
            }),
            "a.jsonl",
        );
        counts.record(
            &json!({
                "timestamp": "2026-05-10T00:01:00Z",
                "sessionId": "sess-1",
                "message": { "id": "msg-1", "usage": { "input_tokens": 100, "output_tokens": 50 } }
            }),
            "a.jsonl",
        );
        assert_eq!(counts.file.daily_tokens.len(), 1);
        assert_eq!(counts.file.daily_sessions.len(), 1);
    }

    #[test]
    fn expired_login_ended_account_stays_visible_with_plan_and_tokens() {
        let root = std::env::temp_dir().join(format!(
            "hs-claude-login-ended-{}-{}",
            std::process::id(),
            Utc::now().timestamp_nanos_opt().unwrap()
        ));
        let default_dir = root.join("default");
        let pro2_dir = root.join("pro2");
        let proj_dir = default_dir.join("projects/demo");
        std::fs::create_dir_all(&proj_dir).unwrap();
        std::fs::create_dir_all(&pro2_dir).unwrap();

        std::fs::write(
            default_dir.join(".credentials.json"),
            json!({
                "claudeAiOauth": {
                    "accessToken": "",
                    "refreshToken": "",
                    "expiresAt": 0,
                    "subscriptionType": "pro",
                    "rateLimitTier": "default_claude_ai",
                    "accountUuid": "89073f9e-0000-0000-0000-000000000001",
                    "loginEnded": "time_limit"
                }
            })
            .to_string(),
        )
        .unwrap();
        std::fs::write(
            pro2_dir.join(".credentials.json"),
            json!({
                "claudeAiOauth": {
                    "accessToken": "tok-pro2",
                    "expiresAt": (Utc::now() + chrono::Duration::hours(2)).timestamp(),
                    "subscriptionType": "pro",
                    "accountUuid": "20929279-0000-0000-0000-000000000002"
                }
            })
            .to_string(),
        )
        .unwrap();
        std::fs::write(
            proj_dir.join("session.jsonl"),
            json!({
                "timestamp": Utc::now().to_rfc3339(),
                "sessionId": "s1",
                "message": { "id": "m1", "usage": { "input_tokens": 1200, "output_tokens": 300 } }
            })
            .to_string(),
        )
        .unwrap();

        let profiles = vec![t3::T3Profile {
            id: "claudeAgent_claude_pro_2".into(),
            display_name: Some("Claude Pro 2".into()),
            dir: pro2_dir.clone(),
            is_primary: false,
        }];
        let targets = t3::account_targets(
            ProviderId::Claude,
            default_dir.clone(),
            profiles.into_iter(),
            &HashSet::new(),
            &HashMap::new(),
            claude_creds_dir,
            claude_account_key,
        );
        assert_eq!(targets.len(), 2);
        assert_eq!(targets[0].0.key(), "claude");
        assert_eq!(targets[1].0.key(), "claude:claudeAgent_claude_pro_2");

        let a = agent();
        let mut s = snapshot(ProviderId::Claude);
        let res = fetch_dir(a, &default_dir, &mut s);
        assert_eq!(res, Err(EXPIRED));
        assert_eq!(s.plan.as_deref(), Some("Pro"));
        assert_eq!(s.local_tokens.map(|t| t.today_tokens), Some(1500));

        let _ = std::fs::remove_dir_all(&root);
    }
}
