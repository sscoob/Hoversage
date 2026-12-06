use super::*;
use chrono::{Local, NaiveDate};

pub(super) fn fetch(a: &Agent, home: &Path, s: &mut ProviderSnapshot) -> Result<()> {
    let creds = read(&home.join(".codex/auth.json")).unwrap_or_default();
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
    let mut summary = TokenSummary::default();
    let mut fallback = None;
    let today = Local::now().date_naive();
    for (_, path) in logs::recent(&home.join(".codex/sessions"), usize::MAX) {
        let mut session = Session::default();
        logs::scan(&path, "\"token_count\"", |v| {
            session.record(&v, &mut summary, today)
        });
        summary.today_sessions += u32::from(session.active);
        if session
            .latest
            .as_ref()
            .is_some_and(|(ts, _)| fallback.as_ref().is_none_or(|(last, _)| ts > last))
        {
            fallback = session.latest;
        }
    }
    s.local_tokens = Some(summary);
    match response(req.call()).and_then(|v| {
        let monthly = account.and_then(|account| fetch_monthly(a, token, account));
        parse(&v, false, monthly, s)
    }) {
        Ok(()) => Ok(()),
        Err(error) => {
            if let Some((recorded_at, limits)) = fallback {
                let mut cached = snapshot(ProviderId::Codex);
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
    active: bool,
    latest: Option<(DateTime<Utc>, Value)>,
}
impl Session {
    fn record(&mut self, v: &Value, summary: &mut TokenSummary, today: NaiveDate) {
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
                .latest
                .as_ref()
                .is_none_or(|(previous, _)| ts >= *previous)
        {
            self.latest = Some((ts, p["rate_limits"].clone()));
        }
        if let Some(total) = p["info"]["total_token_usage"]["total_tokens"].as_u64() {
            let delta = total.saturating_sub(self.max);
            self.max = self.max.max(total);
            self.active |= logs::add(summary, today, ts, delta);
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
            session.record(&json!({"type":"event_msg","timestamp":ts,"payload":{"type":"token_count","rate_limits":{"primary":{"used_percent":n,"window_minutes":60,"resets_at":456}},"info":{"total_token_usage":{"total_tokens":n}}}}),&mut summary,today);
        }
        assert_eq!(
            (summary.today_tokens, summary.week_tokens, session.active),
            (15, 25, true)
        );
        let mut s = snapshot(ProviderId::Codex);
        let (recorded_at, limits) = session.latest.unwrap();
        assert_eq!(recorded_at, now);
        parse(&limits, true, None, &mut s).unwrap();
        assert_eq!(s.status, ProviderStatus::Stale);
        assert_eq!(s.bars[0].label, "1h Window");
        assert_eq!(s.bars[0].used_percent, 8.);
    }
}
