use super::*;
use chrono::{Local, NaiveDate};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::SystemTime;

#[derive(Default, Clone)]
struct FileSession {
    daily_tokens: HashMap<NaiveDate, u64>,
    active_days: HashSet<NaiveDate>,
    latest: Option<(DateTime<Utc>, Value)>,
}

struct CachedSession {
    len: u64,
    modified: SystemTime,
    data: FileSession,
}

static SESSION_CACHE: OnceLock<Mutex<HashMap<PathBuf, CachedSession>>> = OnceLock::new();

fn scan_codex_logs(root: &Path, today: NaiveDate) -> (TokenSummary, Option<(DateTime<Utc>, Value)>) {
    // Codex stores sessions under YYYY/MM/DD/*.jsonl; cap traversal depth to avoid runaway walks.
    let stamps = logs::recent(root, 6);
    let cache_lock = SESSION_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut active_paths: HashSet<PathBuf> = HashSet::with_capacity(stamps.len());
    let mut to_parse = Vec::new();
    let mut all_sessions = Vec::with_capacity(stamps.len());

    {
        let cache = cache_lock.lock().unwrap_or_else(|e| e.into_inner());
        for stamp in stamps {
            active_paths.insert(stamp.path.clone());
            if let Some(hit) = cache
                .get(&stamp.path)
                .filter(|c| c.len == stamp.len && c.modified == stamp.modified)
            {
                all_sessions.push(hit.data.clone());
            } else {
                to_parse.push(stamp);
            }
        }
    }

    let mut newly_parsed = Vec::with_capacity(to_parse.len());
    for stamp in to_parse {
        let mut session = Session::default();
        logs::scan(&stamp.path, "\"token_count\"", |v| session.record(&v));
        all_sessions.push(session.data.clone());
        newly_parsed.push((stamp, session.data));
    }

    {
        let mut cache = cache_lock.lock().unwrap_or_else(|e| e.into_inner());
        for (stamp, data) in newly_parsed {
            cache.insert(
                stamp.path,
                CachedSession {
                    len: stamp.len,
                    modified: stamp.modified,
                    data,
                },
            );
        }
        cache.retain(|path, _| !path.starts_with(root) || active_paths.contains(path));
    }

    let mut summary = TokenSummary::default();
    let mut fallback: Option<(DateTime<Utc>, Value)> = None;
    for data in all_sessions {
        for (day, tokens) in data.daily_tokens {
            logs::add_date(&mut summary, today, day, tokens);
        }
        if data.active_days.contains(&today) {
            summary.today_sessions += 1;
        }
        if data
            .latest
            .as_ref()
            .is_some_and(|(ts, _)| fallback.as_ref().is_none_or(|(last, _)| ts > last))
        {
            fallback = data.latest;
        }
    }
    (summary, fallback)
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
) -> Vec<(ProviderSnapshot, bool)> {
    let t3_profiles: Vec<(t3::T3Profile, PathBuf)> =
        t3::discover_profiles(home, "codex", &["codex"], "codex")
            .into_iter()
            .filter_map(|p| {
                let dir = codex_auth_dir(&p.dir)?;
                Some((p, dir))
            })
            .collect();

    let default_dir = home.join(".codex");
    let default_tok = read(&default_dir.join("auth.json"))
        .and_then(|v| string(&v["tokens"]["access_token"]).map(str::to_owned));

    let mut default_label: Option<String> = None;
    let mut seen_tokens: HashSet<String> = HashSet::new();
    if let Some(tok) = &default_tok {
        seen_tokens.insert(tok.clone());
    }
    let mut extra: Vec<(t3::T3Profile, PathBuf)> = Vec::new();
    for (p, cdir) in t3_profiles {
        let Some(tok) = read(&cdir.join("auth.json"))
            .and_then(|v| string(&v["tokens"]["access_token"]).map(str::to_owned))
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
        let mut s = snapshot(ProviderId::Codex);
        if skip_accounts.contains(&s.key()) {
            return vec![(s, false)];
        }
        let res = fetch_dir(a, &default_dir, &mut s);
        return vec![finish_probe(s, res)];
    }

    let mut targets: Vec<(ProviderSnapshot, PathBuf)> = Vec::new();
    if default_tok.is_some() {
        let mut s = snapshot(ProviderId::Codex);
        if let Some(lbl) = default_label {
            s.account_label = Some(lbl.clone());
            s.name = lbl;
        }
        targets.push((s, default_dir));
    }
    for (idx, (p, cdir)) in extra.into_iter().enumerate() {
        let label = p
            .display_name
            .unwrap_or_else(|| format!("Codex #{}", idx + 2));
        targets.push((snapshot_account(ProviderId::Codex, p.id, label), cdir));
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

fn fetch_dir(a: &Agent, codex_dir: &Path, s: &mut ProviderSnapshot) -> Result<()> {
    let creds = read(&codex_dir.join("auth.json")).unwrap_or_default();
    let Some(token) = string(&creds["tokens"]["access_token"]) else {
        return Ok(());
    };
    let mut req = auth(
        a.get("https://chatgpt.com/backend-api/wham/usage"),
        token,
        "codex-cli",
    );
    let account = string(&creds["tokens"]["account_id"]);
    if let Some(account) = account {
        req = req.set("ChatGPT-Account-Id", account);
    }
    let today = Local::now().date_naive();
    let (summary, fallback) = scan_codex_logs(&codex_dir.join("sessions"), today);
    s.local_tokens = Some(summary);
    match response(req.call()).and_then(|v| {
        let monthly = account.and_then(|account| fetch_monthly(a, token, account));
        parse(&v, false, monthly, s)
    }) {
        Ok(()) => Ok(()),
        Err(error) => {
            if let Some((recorded_at, limits)) = fallback {
                let mut cached = ProviderSnapshot {
                    id: s.id,
                    account_id: s.account_id.clone(),
                    account_label: s.account_label.clone(),
                    name: s.name.clone(),
                    status: ProviderStatus::NotDetected,
                    plan: None,
                    badge: None,
                    bars: vec![],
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
                        cached.fetched_at = recorded_at;
                        cached.local_tokens = s.local_tokens.take();
                        cached.note = Some("Last recorded session limits".into());
                        *s = cached;
                        return Ok(());
                    }
                }
            }
            Err(error)
        }
    }
}
#[derive(Default)]
struct Session {
    max: u64,
    data: FileSession,
}
impl Session {
    fn record(&mut self, v: &Value) {
        let p = &v["payload"];
        if v["type"] != "event_msg" || p["type"] != "token_count" {
            return;
        }
        let Some(ts) = date(&v["timestamp"]) else {
            return;
        };
        if ["primary", "secondary"]
            .iter()
            .any(|k| number(&p["rate_limits"][k]["used_percent"]).is_some())
            && self
                .data
                .latest
                .as_ref()
                .is_none_or(|(previous, _)| ts >= *previous)
        {
            self.data.latest = Some((ts, p["rate_limits"].clone()));
        }
        if let Some(total) = p["info"]["total_token_usage"]["total_tokens"].as_u64() {
            let delta = total.saturating_sub(self.max);
            self.max = self.max.max(total);
            let day = logs::local_date(ts);
            let entry = self.data.daily_tokens.entry(day).or_default();
            *entry = entry.saturating_add(delta);
            self.data.active_days.insert(day);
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
        let seconds = w["limit_window_seconds"]
            .as_u64()
            .or_else(|| w["window_minutes"].as_u64()?.checked_mul(60));
        let label = match seconds {
            Some(18000) => "5h Session".into(),
            Some(604800) => "7d Weekly".into(),
            Some(n) if n > 0 && n % 86400 == 0 => format!("{}d Window", n / 86400),
            Some(n) if n > 0 && n % 3600 == 0 => format!("{}h Window", n / 3600),
            Some(n) if n >= 60 => format!("{}m Window", n / 60),
            _ => default.into(),
        };
        let ts = w[if stale { "resets_at" } else { "reset_at" }]
            .as_i64()
            .and_then(|n| DateTime::from_timestamp(n, 0));
        bars.push(bar(&label, p, ts));
    }
    let reached = limits["limit_reached"] == true;
    if bars.is_empty() && !reached {
        return Err(INVALID);
    }
    s.bars = bars;
    s.plan = match string(&data["plan_type"]) {
        Some("education" | "edu") => Some("Edu"),
        Some("plus") => Some("Plus"),
        Some("pro") => Some("Pro"),
        Some("team") => Some("Team"),
        Some("business") => Some("Business"),
        Some("free") => Some("Free"),
        Some("enterprise") => Some("Enterprise"),
        _ => None,
    }
    .map(str::to_owned);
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
    if !account
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    {
        return None;
    }
    let url = format!("https://chatgpt.com/backend-api/accounts/{account}/spend-controls/current-user/monthly-usage?supports_usage_limit_modes=true");
    let req = auth(a.get(&url), token, "codex-cli").set("ChatGPT-Account-Id", account);
    monthly_bar(&response(req.call()).ok()?)
}

fn monthly_bar(data: &Value) -> Option<UsageBar> {
    if data["balance_unit"] != "credit" {
        return None;
    }
    let limit = number(&data["effective_monthly_limit"]["limit"]).filter(|n| *n > 0.)?;
    let used = number(&data["current_month_usage"]).filter(|n| *n >= 0.)?;
    let mut monthly = bar("Monthly", used / limit * 100., None);
    monthly.detail = Some(format!("{:.0}/{limit} credits", used.round()));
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
        assert_eq!((summary.today_tokens, summary.week_tokens, active), (15, 25, true));
        let mut s = snapshot(ProviderId::Codex);
        let (recorded_at, limits) = session.data.latest.unwrap();
        assert_eq!(recorded_at, now);
        parse(&limits, true, None, &mut s).unwrap();
        assert_eq!(s.status, ProviderStatus::Stale);
        assert_eq!(s.bars[0].label, "1h Window");
        assert_eq!(s.bars[0].used_percent, 8.);
    }
}
