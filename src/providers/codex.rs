use super::*;
use chrono::{Datelike, Local, NaiveDate};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

const MAX_HTTP_BODY: u64 = 2 * 1024 * 1024;
type BackoffMap = HashMap<String, (Option<Instant>, u32)>;
static BACKOFF: OnceLock<Mutex<BackoffMap>> = OnceLock::new();

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub(super) struct CodexWindow {
    used_percent: f64,
    window_seconds: Option<u64>,
    resets_at_secs: Option<i64>,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub(super) struct CodexRateLimits {
    primary: Option<CodexWindow>,
    secondary: Option<CodexWindow>,
}

impl CodexRateLimits {
    fn to_value(self) -> Value {
        let mk = |w: Option<CodexWindow>| -> Value {
            let Some(w) = w else {
                return Value::Null;
            };
            let mut m = serde_json::Map::new();
            m.insert("used_percent".into(), serde_json::json!(w.used_percent));
            if let Some(s) = w.window_seconds {
                m.insert("limit_window_seconds".into(), serde_json::json!(s));
            }
            if let Some(r) = w.resets_at_secs {
                m.insert("resets_at".into(), serde_json::json!(r));
            }
            Value::Object(m)
        };
        serde_json::json!({
            "primary": mk(self.primary),
            "secondary": mk(self.secondary),
        })
    }
}

#[derive(Default, Clone, Serialize, Deserialize)]
struct FileSession {
    daily_tokens: HashMap<NaiveDate, u64>,
    active_days: HashSet<NaiveDate>,
    latest: Option<(i64, CodexRateLimits)>,
    #[serde(default)]
    max_total: u64,
}

static SESSION_CACHE: logs::LogCache<FileSession> = logs::LogCache::new();

pub(super) fn persist_scan_cache() {
    SESSION_CACHE.persist_disk_if_dirty("codex_v1");
}

#[derive(Deserialize)]
struct CodexRow<'a> {
    #[serde(rename = "type", borrow)]
    kind: Option<Cow<'a, str>>,
    #[serde(default, deserialize_with = "logs::de_flex_utc_secs")]
    timestamp: Option<i64>,
    payload: Option<CodexPayload<'a>>,
}

#[derive(Deserialize)]
struct CodexPayload<'a> {
    #[serde(rename = "type", borrow)]
    kind: Option<Cow<'a, str>>,
    rate_limits: Option<RawCodexLimits>,
    info: Option<RawCodexInfo>,
}

#[derive(Deserialize)]
struct RawCodexLimits {
    primary: Option<RawCodexWindow>,
    secondary: Option<RawCodexWindow>,
}

#[derive(Deserialize)]
struct RawCodexWindow {
    #[serde(default, deserialize_with = "logs::de_flex_f64")]
    used_percent: Option<f64>,
    #[serde(default, deserialize_with = "logs::de_flex_u64")]
    limit_window_seconds: Option<u64>,
    #[serde(default, deserialize_with = "logs::de_flex_u64")]
    window_minutes: Option<u64>,
    #[serde(default, deserialize_with = "logs::de_flex_utc_secs")]
    resets_at: Option<i64>,
    #[serde(default, deserialize_with = "logs::de_flex_utc_secs")]
    reset_at: Option<i64>,
}

impl RawCodexWindow {
    fn into_window(self) -> Option<CodexWindow> {
        let pct = self.used_percent.filter(|n| n.is_finite())?;
        let secs = self
            .limit_window_seconds
            .or_else(|| self.window_minutes?.checked_mul(60))
            .filter(|&n| n > 0);
        let reset = self.resets_at.or(self.reset_at);
        Some(CodexWindow {
            used_percent: pct,
            window_seconds: secs,
            resets_at_secs: reset,
        })
    }
}

#[derive(Deserialize)]
struct RawCodexInfo {
    total_token_usage: Option<RawCodexUsage>,
}

#[derive(Deserialize)]
struct RawCodexUsage {
    #[serde(default, deserialize_with = "logs::de_flex_u64")]
    total_tokens: Option<u64>,
    #[serde(default, deserialize_with = "logs::de_flex_u64")]
    input_tokens: Option<u64>,
    #[serde(default, deserialize_with = "logs::de_flex_u64")]
    output_tokens: Option<u64>,
}

fn record_codex_row(data: &mut FileSession, row: CodexRow<'_>, days: &logs::LocalDayTable) {
    if row.kind.as_deref() != Some("event_msg") {
        return;
    }
    let Some(p) = row.payload else {
        return;
    };
    if p.kind.as_deref() != Some("token_count") {
        return;
    }
    let Some(ts_secs) = row.timestamp else {
        return;
    };
    if let Some(rl) = p.rate_limits {
        let primary = rl.primary.and_then(RawCodexWindow::into_window);
        let secondary = rl.secondary.and_then(RawCodexWindow::into_window);
        if (primary.is_some() || secondary.is_some())
            && data.latest.is_none_or(|(prev, _)| ts_secs >= prev)
        {
            data.latest = Some((ts_secs, CodexRateLimits { primary, secondary }));
        }
    }
    if let Some(usage) = p.info.and_then(|i| i.total_token_usage) {
        let total = usage.total_tokens.filter(|&n| n > 0).or_else(|| {
            let sum = usage
                .input_tokens
                .unwrap_or(0)
                .saturating_add(usage.output_tokens.unwrap_or(0));
            (sum > 0).then_some(sum)
        });
        if let Some(total) = total {
            let delta = total.saturating_sub(data.max_total);
            data.max_total = data.max_total.max(total);
            if delta > 0 {
                let day = days.date_for_utc_secs(ts_secs);
                let entry = data.daily_tokens.entry(day).or_default();
                *entry = entry.saturating_add(delta);
                data.active_days.insert(day);
            }
        }
    }
}

fn update_codex_log(
    path: &Path,
    start_offset: u64,
    data: &mut FileSession,
    days: &logs::LocalDayTable,
) -> Option<u64> {
    logs::scan_lines_from(path, start_offset, "\"token_count\"", |slice| {
        if let Ok(row) = serde_json::from_slice::<CodexRow<'_>>(slice) {
            record_codex_row(data, row, days);
        }
    })
}

/// Prune `sessions/YYYY/MM/DD` directories older than 31 days by folder name before descending.
fn prune_old_date_dir(path: &Path, cutoff: NaiveDate) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    if name.len() == 4 && name.bytes().all(|b| b.is_ascii_digit()) {
        if let Ok(year) = name.parse::<i32>() {
            return year < cutoff.year();
        }
    } else if name.len() == 2 && name.bytes().all(|b| b.is_ascii_digit()) {
        let Ok(val) = name.parse::<u32>() else {
            return false;
        };
        let Some(parent_name) = path.parent().and_then(|p| p.file_name()).and_then(|n| n.to_str())
        else {
            return false;
        };
        // YYYY/MM
        if parent_name.len() == 4 && parent_name.bytes().all(|b| b.is_ascii_digit()) {
            if let Ok(year) = parent_name.parse::<i32>() {
                return (year, val) < (cutoff.year(), cutoff.month());
            }
        }
        // YYYY/MM/DD
        if parent_name.len() == 2 && parent_name.bytes().all(|b| b.is_ascii_digit()) {
            if let Some(gp) = path
                .parent()
                .and_then(|p| p.parent())
                .and_then(|p| p.file_name())
                .and_then(|n| n.to_str())
                .filter(|g| g.len() == 4 && g.bytes().all(|b| b.is_ascii_digit()))
            {
                if let (Ok(y), Ok(m)) = (gp.parse::<i32>(), parent_name.parse::<u32>()) {
                    if let Some(d) = NaiveDate::from_ymd_opt(y, m, val) {
                        return d < cutoff;
                    }
                }
            }
        }
    }
    false
}

pub(super) fn scan_codex_logs(
    root: &Path,
    today: NaiveDate,
) -> (TokenSummary, Option<(DateTime<Utc>, Value)>) {
    // Keep a 180-day folder window so resumed threads created >31 days ago still scan cleanly.
    let cutoff = today - chrono::Duration::days(180);
    let days = logs::LocalDayTable::for_today(today);
    // Codex stores sessions under YYYY/MM/DD/*.jsonl; prune old date folders & cap depth.
    let all_sessions = SESSION_CACHE.collect_incremental(
        Some("codex_v1"),
        &[root.to_path_buf()],
        6,
        |dir, _| prune_old_date_dir(dir, cutoff),
        |_| true,
        |path, offset, state| update_codex_log(path, offset, state, &days),
    );

    let mut summary = TokenSummary::default();
    let mut fallback: Option<(i64, CodexRateLimits)> = None;
    for data in &all_sessions {
        for (&day, &tokens) in &data.daily_tokens {
            logs::add_date(&mut summary, today, day, tokens);
        }
        if data.active_days.contains(&today) {
            summary.today_sessions = summary.today_sessions.saturating_add(1);
        }
        if let Some(latest) = data
            .latest
            .filter(|&(ts, _)| fallback.is_none_or(|(last, _)| ts > last))
        {
            fallback = Some(latest);
        }
    }
    let fallback_val = fallback.and_then(|(ts, limits)| {
        DateTime::from_timestamp(ts, 0).map(|dt| (dt, limits.to_value()))
    });
    (summary, fallback_val)
}

fn has_codex_account(creds: &Value) -> bool {
    let tokens = &creds["tokens"];
    string(&tokens["access_token"]).is_some()
        || string(&tokens["refresh_token"]).is_some()
        || string(&tokens["id_token"]).is_some()
        || string(&tokens["account_id"]).is_some()
}

fn codex_account_key(dir: &Path) -> Option<String> {
    let data = t3::read_stable_json(&dir.join("auth.json"))?;
    // `account_id` is a workspace/org ID shared by all members of a Team/Edu/Enterprise workspace,
    // so only use it together with the per-user JWT identity (`chatgpt_user_id` / `sub`).
    if let Some(user) = resolve_user_id(&data) {
        let acct = resolve_account_id(&data).unwrap_or_default();
        return Some(format!("seat:{user}:{acct}"));
    }
    if let Some(tok) = data.pointer("/tokens/access_token").and_then(string) {
        return Some(format!("tok:{tok}"));
    }
    has_codex_account(&data).then(|| t3::dir_account_key(dir))
}

pub(super) fn fetch_local_tokens_only(
    home: &Path,
    skip_accounts: &HashSet<String>,
    aliases: &HashMap<String, Vec<String>>,
) -> Vec<(ProviderSnapshot, bool)> {
    let (profiles, primary_name) =
        t3::discover_profiles_with_primary(home, &["codex"], &["codex"], "codex");
    let mut targets = t3::account_targets(
        ProviderId::Codex,
        home.join(".codex"),
        profiles.into_iter(),
        skip_accounts,
        aliases,
        codex_auth_dir,
        codex_account_key,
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
                    let (tok, _) = scan_codex_logs(&dir.join("sessions"), today);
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
                        let (tok, _) = scan_codex_logs(&dir.join("sessions"), today);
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

fn codex_auth_dir(profile_dir: &Path) -> Option<PathBuf> {
    if profile_dir.join("auth.json").is_file() {
        Some(profile_dir.to_path_buf())
    } else if profile_dir.join(".codex/auth.json").is_file() {
        Some(profile_dir.join(".codex"))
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
    let (profiles, primary_name) =
        t3::discover_profiles_with_primary(home, &["codex"], &["codex"], "codex");
    let mut targets = t3::account_targets(
        ProviderId::Codex,
        home.join(".codex"),
        profiles.into_iter(),
        skip_accounts,
        aliases,
        codex_auth_dir,
        codex_account_key,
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

fn codex_response(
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

fn jwt_claims(jwt: &str) -> Option<Value> {
    let payload = jwt.split('.').nth(1)?.trim_end_matches('=');
    let bytes = decode_base64url(payload)?;
    serde_json::from_slice(&bytes).ok()
}

fn jwt_account_id(jwt: &str) -> Option<String> {
    let claims = jwt_claims(jwt)?;
    string(&claims["https://api.openai.com/auth"]["chatgpt_account_id"]).map(str::to_owned)
}

fn jwt_user_id(jwt: &str) -> Option<String> {
    let claims = jwt_claims(jwt)?;
    string(&claims["https://api.openai.com/auth"]["chatgpt_user_id"])
        .or_else(|| string(&claims["sub"]))
        .map(str::to_owned)
}

fn resolve_user_id(creds: &Value) -> Option<String> {
    let tokens = &creds["tokens"];
    string(&tokens["id_token"])
        .and_then(jwt_user_id)
        .or_else(|| string(&tokens["access_token"]).and_then(jwt_user_id))
}

fn resolve_account_id(creds: &Value) -> Option<String> {
    let tokens = &creds["tokens"];
    string(&tokens["account_id"])
        .map(str::to_owned)
        .or_else(|| string(&tokens["id_token"]).and_then(jwt_account_id))
        .or_else(|| string(&tokens["access_token"]).and_then(jwt_account_id))
        .and_then(|id| balance::clean_token(&id).map(str::to_owned))
}

fn call_wham_usage(
    a: &Agent,
    token: &str,
    account: Option<&str>,
    now: DateTime<Utc>,
) -> std::result::Result<Value, (&'static str, Option<u64>)> {
    let mut req = auth(
        a.get("https://chatgpt.com/backend-api/wham/usage"),
        token,
        "codex-cli",
    );
    if let Some(account_id) = account {
        req = req.set("ChatGPT-Account-Id", account_id);
    }
    codex_response(req.call(), now)
}

fn refreshed_codex_creds(path: &Path, prev_token: &str) -> Option<(String, Option<String>)> {
    let creds = t3::read_stable_json(path)?;
    let tok = string(&creds["tokens"]["access_token"]).and_then(balance::clean_token)?;
    if tok == prev_token {
        return None;
    }
    Some((tok.to_owned(), resolve_account_id(&creds)))
}

fn fetch_dir(a: &Agent, codex_dir: &Path, s: &mut ProviderSnapshot) -> Result<()> {
    let auth_path = codex_dir.join("auth.json");
    let creds = t3::read_stable_json(&auth_path).unwrap_or_default();
    let today = Local::now().date_naive();
    let sessions_dir = codex_dir.join("sessions");
    let Some(raw_token) = string(&creds["tokens"]["access_token"]) else {
        if has_codex_account(&creds) {
            let (summary, _) = scan_codex_logs(&sessions_dir, today);
            s.local_tokens = Some(summary);
            return Err(EXPIRED);
        }
        return Ok(());
    };
    let Some(initial_token) = balance::clean_token(raw_token) else {
        let (summary, _) = scan_codex_logs(&sessions_dir, today);
        s.local_tokens = Some(summary);
        return Err(EXPIRED);
    };
    let mut token = initial_token.to_owned();
    let mut account = resolve_account_id(&creds);

    let key = s.key();
    let backoff_lock = BACKOFF.get_or_init(|| Mutex::new(HashMap::new()));
    let rate_limited = {
        let backoff = backoff_lock.lock().unwrap_or_else(|e| e.into_inner());
        backoff
            .get(&key)
            .and_then(|(until, _)| *until)
            .is_some_and(|until| Instant::now() < until)
    };

    let (summary, fallback, raw_resp) = if rate_limited {
        let (summary, fallback) = scan_codex_logs(&sessions_dir, today);
        (summary, fallback, Err(("Too many requests", None)))
    } else {
        // Overlap local JSONL log scan with the HTTPS usage request.
        std::thread::scope(|scope| {
            let log_handle = scope.spawn(|| scan_codex_logs(&sessions_dir, today));
            let now = Utc::now();
            let mut resp = call_wham_usage(a, &token, account.as_deref(), now);
            if matches!(resp, Err(("Account access denied", _))) {
                if let Some((fresh_tok, fresh_acct)) = refreshed_codex_creds(&auth_path, &token) {
                    token = fresh_tok;
                    account = fresh_acct;
                    resp = call_wham_usage(a, &token, account.as_deref(), Utc::now());
                }
            }
            let (summary, fallback) = log_handle.join().unwrap_or_default();
            (summary, fallback, resp)
        })
    };
    s.local_tokens = Some(summary);

    let api_result = if rate_limited {
        Err("Too many requests")
    } else {
        {
            let mut backoff = backoff_lock.lock().unwrap_or_else(|e| e.into_inner());
            match &raw_resp {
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
        raw_resp.map_err(|(e, _)| e).and_then(|v| {
            // Personal plans (Free/Plus/Pro/Go) do not have enterprise monthly credit pools;
            // skip the redundant sequential HTTPS RTT to chatgpt.com.
            let is_personal = string(&v["plan_type"]).is_some_and(|p| {
                let p = p.trim();
                p.eq_ignore_ascii_case("free")
                    || p.eq_ignore_ascii_case("plus")
                    || p.eq_ignore_ascii_case("pro")
                    || p.eq_ignore_ascii_case("pro_lite")
                    || p.eq_ignore_ascii_case("prolite")
                    || p.eq_ignore_ascii_case("go")
            });
            let monthly = if is_personal {
                None
            } else {
                account
                    .as_deref()
                    .and_then(|acc| fetch_monthly(a, &token, acc))
            };
            parse(&v, false, monthly, s)
        })
    };

    match api_result {
        Ok(()) => Ok(()),
        Err(error) => {
            if let Some((recorded_at, limits)) = fallback {
                let mut cached = ProviderSnapshot {
                    id: s.id,
                    account_id: s.account_id.clone(),
                    account_label: s.account_label.clone(),
                    nickname: None,
                    profile_aliases: s.profile_aliases.clone(),
                    name: s.name.clone(),
                    status: ProviderStatus::NotDetected,
                    plan: None,
                    badge: None,
                    bars: vec![],
                    daily_tokens: Vec::new(),
                    local_tokens: None,
                    note: None,
                    fetched_at: Utc::now(),
                };
                if parse(&limits, true, None, &mut cached).is_ok() {
                    let now = Utc::now();
                    cached.bars.retain(|b| {
                        b.resets_at.map_or_else(
                            || now - recorded_at < chrono::Duration::hours(CACHE_HOURS),
                            |reset| reset > now,
                        )
                    });
                    if !cached.bars.is_empty() {
                        // Do not let an older, incomplete local session fallback override a fresher
                        // live API snapshot already in `last_good` (which retains plan & monthly credits).
                        if error != "Account access denied" {
                            if let Some((last_at, last_plan)) = last_good_info(&s.key(), now) {
                                if last_at >= recorded_at {
                                    return Err(error);
                                }
                                if cached.plan.is_none() {
                                    cached.plan = last_plan;
                                }
                            }
                        }
                        cached.fetched_at = recorded_at;
                        cached.local_tokens = s.local_tokens.take();
                        cached.note = Some("Last recorded session limits".into());
                        *s = cached;
                        if error == "Account access denied" {
                            return Err(EXPIRED);
                        }
                        return Ok(());
                    }
                }
            }
            Err(if error == "Account access denied" {
                EXPIRED
            } else {
                error
            })
        }
    }
}
#[cfg(test)]
#[derive(Default)]
struct Session {
    data: FileSession,
}
#[cfg(test)]
impl Session {
    fn record(&mut self, v: &Value) {
        if let Ok(bytes) = serde_json::to_vec(v) {
            if let Ok(parsed) = serde_json::from_slice::<CodexRow<'_>>(&bytes) {
                let days = logs::LocalDayTable::new(Local::now().date_naive());
                record_codex_row(&mut self.data, parsed, &days);
            }
        }
    }
}
fn parse(
    data: &Value,
    stale: bool,
    monthly: Option<UsageBar>,
    s: &mut ProviderSnapshot,
) -> Result<()> {
    let limits = if stale { data } else { &data["rate_limit"] };
    let mut bars: Vec<_> = monthly.into_iter().collect();
    for (live, local, default) in [
        ("primary_window", "primary", "5h Session"),
        ("secondary_window", "secondary", "7d Weekly"),
    ] {
        let w = &limits[if stale { local } else { live }];
        let Some(p) = number(&w["used_percent"]) else {
            continue;
        };
        let to_u64 = |v: &Value| {
            v.as_u64().or_else(|| {
                number(v)
                    .filter(|n| *n >= 0.0 && *n <= u64::MAX as f64)
                    .map(|n| n as u64)
            })
        };
        let seconds = to_u64(&w["limit_window_seconds"])
            .or_else(|| to_u64(&w["window_minutes"])?.checked_mul(60))
            .filter(|&n| n > 0);
        let label = match seconds {
            Some(18000) => "5h Session".into(),
            Some(604800) => "7d Weekly".into(),
            Some(n) if n > 0 && n % 86400 == 0 => format!("{}d Window", n / 86400),
            Some(n) if n > 0 && n % 3600 == 0 => format!("{}h Window", n / 3600),
            Some(n) if n > 0 && n % 60 == 0 => format!("{}m Window", n / 60),
            Some(n) => format!("{n}s Window"),
            _ => default.into(),
        };
        let (primary_key, alt_key) = if stale {
            ("resets_at", "reset_at")
        } else {
            ("reset_at", "resets_at")
        };
        let ts = epoch(&w[primary_key])
            .or_else(|| epoch(&w[alt_key]))
            .or_else(|| {
                (!stale)
                    .then(|| number(&w["reset_after_seconds"]))
                    .flatten()
                    .filter(|&n| (0.0..=365.0 * 86400.0).contains(&n))
                    .and_then(|n| {
                        Utc::now().checked_add_signed(chrono::Duration::seconds(n.round() as i64))
                    })
            });
        let mut quota = bar(&label, p, ts);
        quota.window_seconds = seconds.and_then(|n| i64::try_from(n).ok());
        bars.push(quota);
    }
    let reached = limits["limit_reached"] == true || limits["allowed"] == false;
    if bars.is_empty() && !reached {
        return Err(INVALID);
    }
    s.bars = bars;
    s.plan = string(&data["plan_type"]).and_then(|raw| {
        let label = match raw.trim().to_ascii_lowercase().as_str() {
            "education" | "edu" => "Edu",
            "k12" => "K12",
            "plus" => "Plus",
            "pro" => "Pro",
            "prolite" | "pro_lite" => "Pro Lite",
            "go" => "Go",
            "team" => "Team",
            "business" => "Business",
            "free" => "Free",
            "enterprise" => "Enterprise",
            _ => return None,
        };
        Some(label.to_owned())
    });
    s.status = if stale {
        ProviderStatus::Stale
    } else if reached {
        ProviderStatus::RateLimited
    } else {
        ProviderStatus::Connected
    };
    Ok(())
}
fn fetch_monthly(a: &Agent, token: &str, account: &str) -> Option<UsageBar> {
    if account.is_empty()
        || !account
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    {
        return None;
    }
    let url = format!("https://chatgpt.com/backend-api/accounts/{account}/spend-controls/current-user/monthly-usage?supports_usage_limit_modes=true");
    let req = auth(a.get(&url), token, "codex-cli").set("ChatGPT-Account-Id", account);
    monthly_bar(&codex_response(req.call(), Utc::now()).ok()?)
}

fn monthly_bar(data: &Value) -> Option<UsageBar> {
    if data["balance_unit"] != "credit" {
        return None;
    }
    let limit = number(&data["effective_monthly_limit"]["limit"]).filter(|n| *n > 0.)?;
    let used = number(&data["current_month_usage"]).filter(|n| *n >= 0.)?;
    let mut monthly = bar("Monthly", used / limit * 100., None);
    let used_rounded = if used.round() == 0.0 { 0.0 } else { used.round() };
    monthly.detail = Some(format!("{used_rounded:.0}/{limit} credits"));
    Some(monthly)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn live_limits_and_credit_string() {
        let mut s = snapshot(ProviderId::Codex);
        parse(&json!({"plan_type":"education","rate_limit":{"limit_reached":true,"primary_window":{"used_percent":80,"reset_at":123},"secondary_window":{"used_percent":99}},"credits":{"has_credits":true,"balance":"79.4"}}),false,None,&mut s).unwrap();
        assert_eq!(s.plan.as_deref(), Some("Edu"));
        assert_eq!(s.status, ProviderStatus::RateLimited);
        assert!(s.badge.is_none());
        assert_eq!(s.bars[0].resets_at.unwrap().timestamp(), 123);
        assert_eq!(s.bars[1].label, "7d Weekly");
    }
    #[test]
    fn shared_monthly_allowance() {
        let mut data = json!({"balance_unit":"credit","effective_monthly_limit":{"limit":250,"limit_mode":"amount_credits"},"current_month_usage":170.603});
        let monthly = monthly_bar(&data).unwrap();
        assert!((monthly.used_percent - 68.2412).abs() < 0.0001);
        assert_eq!(monthly.detail.as_deref(), Some("171/250 credits"));
        data["effective_monthly_limit"] = Value::Null;
        assert!(monthly_bar(&data).is_none());
    }

    #[test]
    fn session_deltas_and_fallback() {
        let now = Utc::now();
        let today = now.with_timezone(&Local).date_naive();
        let mut summary = TokenSummary::default();
        let mut session = Session::default();
        for (ts, n) in [
            (now - chrono::Duration::days(1), 10),
            (now, 25),
            (now, 25),
            (now, 8),
        ] {
            session.record(&json!({"type":"event_msg","timestamp":ts,"payload":{"type":"token_count","rate_limits":{"primary":{"used_percent":n,"window_minutes":60,"resets_at":456}},"info":{"total_token_usage":{"total_tokens":n}}}}));
        }
        for (day, tokens) in &session.data.daily_tokens {
            logs::add_date(&mut summary, today, *day, *tokens);
        }
        let active = session.data.active_days.contains(&today);
        assert_eq!(
            (summary.today_tokens, summary.week_tokens, active),
            (15, 25, true)
        );
        let mut s = snapshot(ProviderId::Codex);
        let (recorded_secs, limits) = session.data.latest.unwrap();
        assert_eq!(recorded_secs, now.timestamp());
        parse(&limits.to_value(), true, None, &mut s).unwrap();
        assert_eq!(s.status, ProviderStatus::Stale);
        assert_eq!(s.bars[0].label, "1h Window");
        assert_eq!(s.bars[0].window_seconds, Some(3600));
        assert_eq!(s.bars[0].used_percent, 8.);
    }

    #[test]
    fn jwt_account_id_and_reset_time_fallbacks() {
        let payload = encode_base64url(
            r#"{"https://api.openai.com/auth":{"chatgpt_account_id":"acct-from-jwt"}}"#,
        );
        let jwt = format!("hdr.{payload}.sig");
        assert_eq!(
            resolve_account_id(&json!({"tokens": {"id_token": jwt}})).as_deref(),
            Some("acct-from-jwt")
        );
        assert_eq!(
            resolve_account_id(&json!({"tokens": {"account_id": "acct-direct", "id_token": "bad"}}))
                .as_deref(),
            Some("acct-direct")
        );

        let mut s = snapshot(ProviderId::Codex);
        parse(
            &json!({
                "rate_limit": {
                    "primary_window": { "used_percent": 20, "reset_at": "2026-12-20T00:00:00Z" },
                    "secondary_window": { "used_percent": 30, "reset_after_seconds": 3600 }
                }
            }),
            false,
            None,
            &mut s,
        )
        .unwrap();
        assert_eq!(
            s.bars[0].resets_at.unwrap().to_rfc3339(),
            "2026-12-20T00:00:00+00:00"
        );
        assert!(s.bars[1].resets_at.is_some());
    }

    #[test]
    fn session_falls_back_to_input_plus_output_and_caps_http_body() {
        let now = Utc::now();
        let today = logs::local_date(now);
        let mut session = Session::default();
        session.record(&json!({
            "type": "event_msg",
            "timestamp": now,
            "payload": {
                "type": "token_count",
                "info": { "total_token_usage": { "input_tokens": 30, "output_tokens": 12 } }
            }
        }));
        assert_eq!(session.data.daily_tokens[&today], 42);

        assert!(fetch_monthly(agent(), "tok", "").is_none());
        let big = "a".repeat((MAX_HTTP_BODY as usize) + 16);
        let huge = http::Response::new(200, "OK", &big).unwrap();
        assert_eq!(codex_response(Ok(huge), now), Err((INVALID, None)));
    }

    #[test]
    fn plan_variants_allowed_false_zero_tokens_and_refresh_helper() {
        for (raw, expected) in [
            (" Plus ", "Plus"),
            ("go", "Go"),
            ("prolite", "Pro Lite"),
            ("pro_lite", "Pro Lite"),
            ("k12", "K12"),
        ] {
            let mut s = snapshot(ProviderId::Codex);
            parse(
                &json!({
                    "plan_type": raw,
                    "rate_limit": {
                        "allowed": false,
                        "primary_window": {"used_percent": 100}
                    }
                }),
                false,
                None,
                &mut s,
            )
            .unwrap();
            assert_eq!(s.plan.as_deref(), Some(expected));
            assert_eq!(s.status, ProviderStatus::RateLimited);
        }

        let m = monthly_bar(&json!({
            "balance_unit": "credit",
            "effective_monthly_limit": {"limit": 250},
            "current_month_usage": -0.0
        }))
        .unwrap();
        assert_eq!(m.detail.as_deref(), Some("0/250 credits"));

        let mut session = Session::default();
        session.record(&json!({
            "type": "event_msg",
            "timestamp": Utc::now(),
            "payload": {
                "type": "token_count",
                "info": { "total_token_usage": { "total_tokens": 0 } }
            }
        }));
        assert!(session.data.active_days.is_empty());

        let root = std::env::temp_dir().join(format!(
            "hs-codex-refresh-{}-{}",
            std::process::id(),
            Utc::now().timestamp_nanos_opt().unwrap()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let auth = root.join("auth.json");
        std::fs::write(
            &auth,
            json!({"tokens": {"access_token": "tok-2", "account_id": "acct-2"}}).to_string(),
        )
        .unwrap();
        assert_eq!(
            refreshed_codex_creds(&auth, "tok-1"),
            Some(("tok-2".into(), Some("acct-2".into())))
        );
        assert_eq!(refreshed_codex_creds(&auth, "tok-2"), None);
        let _ = std::fs::remove_dir_all(&root);

        let mut zero_win = snapshot(ProviderId::Codex);
        parse(
            &json!({
                "rate_limit": {
                    "primary_window": { "used_percent": 15, "limit_window_seconds": 0 }
                }
            }),
            false,
            None,
            &mut zero_win,
        )
        .unwrap();
        assert_eq!(zero_win.bars[0].label, "5h Session");
        assert_eq!(zero_win.bars[0].window_seconds, None);
    }

    #[test]
    fn expired_empty_access_token_keeps_codex_account_visible() {
        let root = std::env::temp_dir().join(format!(
            "hs-codex-empty-tok-{}-{}",
            std::process::id(),
            Utc::now().timestamp_nanos_opt().unwrap()
        ));
        let default_dir = root.join("default");
        let second_dir = root.join("second");
        std::fs::create_dir_all(&default_dir).unwrap();
        std::fs::create_dir_all(&second_dir).unwrap();

        std::fs::write(
            default_dir.join("auth.json"),
            json!({
                "tokens": {
                    "access_token": "",
                    "account_id": "acct-primary"
                }
            })
            .to_string(),
        )
        .unwrap();
        std::fs::write(
            second_dir.join("auth.json"),
            json!({
                "tokens": {
                    "access_token": "tok-second",
                    "account_id": "acct-second"
                }
            })
            .to_string(),
        )
        .unwrap();

        let profiles = vec![t3::T3Profile {
            id: "codex_2".into(),
            display_name: Some("Codex 2".into()),
            dir: second_dir,
            is_primary: false,
        }];
        let targets = t3::account_targets(
            ProviderId::Codex,
            default_dir.clone(),
            profiles.into_iter(),
            &HashSet::new(),
            &HashMap::new(),
            codex_auth_dir,
            codex_account_key,
        );
        assert_eq!(targets.len(), 2);
        assert_eq!(targets[0].0.key(), "codex");
        assert_eq!(targets[1].0.key(), "codex:codex_2");

        let a = agent();
        let mut s = snapshot(ProviderId::Codex);
        assert_eq!(fetch_dir(a, &default_dir, &mut s), Err(EXPIRED));

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn shared_workspace_account_id_does_not_merge_distinct_users() {
        let root = std::env::temp_dir().join(format!(
            "hs-codex-shared-ws-{}-{}",
            std::process::id(),
            Utc::now().timestamp_nanos_opt().unwrap()
        ));
        let user_a_dir = root.join("user_a");
        let user_b_dir = root.join("user_b");
        std::fs::create_dir_all(&user_a_dir).unwrap();
        std::fs::create_dir_all(&user_b_dir).unwrap();

        // Two different users in the same Edu/Team workspace share `account_id`,
        // but have distinct `chatgpt_user_id` claims in their JWTs.
        let jwt_a = format!(
            "eyJhbGciOiJub25lIn0.{}.sig",
            b64url(
                br#"{"sub":"user-a","https://api.openai.com/auth":{"chatgpt_user_id":"user-A","chatgpt_account_id":"ws-shared-edu"}}"#
            )
        );
        let jwt_b = format!(
            "eyJhbGciOiJub25lIn0.{}.sig",
            b64url(
                br#"{"sub":"user-b","https://api.openai.com/auth":{"chatgpt_user_id":"user-B","chatgpt_account_id":"ws-shared-edu"}}"#
            )
        );
        std::fs::write(
            user_a_dir.join("auth.json"),
            json!({
                "tokens": {
                    "access_token": "tok-a",
                    "id_token": jwt_a,
                    "account_id": "ws-shared-edu"
                }
            })
            .to_string(),
        )
        .unwrap();
        std::fs::write(
            user_b_dir.join("auth.json"),
            json!({
                "tokens": {
                    "access_token": "tok-b",
                    "id_token": jwt_b,
                    "account_id": "ws-shared-edu"
                }
            })
            .to_string(),
        )
        .unwrap();

        let profiles = vec![t3::T3Profile {
            id: "codex_2".into(),
            display_name: Some("Codex JOSHUA".into()),
            dir: user_b_dir,
            is_primary: false,
        }];
        let targets = t3::account_targets(
            ProviderId::Codex,
            user_a_dir,
            profiles.into_iter(),
            &HashSet::new(),
            &HashMap::new(),
            codex_auth_dir,
            codex_account_key,
        );
        assert_eq!(targets.len(), 2);
        assert_eq!(targets[0].0.key(), "codex");
        assert_eq!(targets[1].0.key(), "codex:codex_2");

        let _ = std::fs::remove_dir_all(&root);
    }

    fn b64url(bytes: &[u8]) -> String {
        const TABLE: &[u8; 64] =
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
        let mut out = String::new();
        for chunk in bytes.chunks(3) {
            let b0 = chunk[0] as u32;
            let b1 = *chunk.get(1).unwrap_or(&0) as u32;
            let b2 = *chunk.get(2).unwrap_or(&0) as u32;
            let n = (b0 << 16) | (b1 << 8) | b2;
            out.push(TABLE[((n >> 18) & 63) as usize] as char);
            out.push(TABLE[((n >> 12) & 63) as usize] as char);
            if chunk.len() > 1 {
                out.push(TABLE[((n >> 6) & 63) as usize] as char);
            }
            if chunk.len() > 2 {
                out.push(TABLE[(n & 63) as usize] as char);
            }
        }
        out
    }
}
