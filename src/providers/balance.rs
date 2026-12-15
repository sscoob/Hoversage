//! Read-only account balance & coding-plan quota endpoints.
//! Only numeric fields and known labels reach the cache; API keys stay strictly in memory.
use super::*;

fn env_key(vars: &[&str]) -> Option<String> {
    vars.iter().find_map(|name| {
        let val = std::env::var(name).ok()?;
        let trimmed = val.trim();
        (!trimmed.is_empty()).then(|| trimmed.to_owned())
    })
}

fn clean_zero(n: f64) -> f64 {
    if n.abs() < 0.005 {
        0.0
    } else {
        n
    }
}

fn format_plan_word(raw: &str) -> String {
    let mut chars = raw.trim().chars();
    match chars.next() {
        Some(first) => first
            .to_uppercase()
            .chain(chars.flat_map(char::to_lowercase))
            .collect(),
        None => String::new(),
    }
}

pub(super) fn fetch(a: &Agent, s: &mut ProviderSnapshot) -> Result<()> {
    let (vars, urls): (&[&str], &[&str]) = match s.id {
        ProviderId::OpenRouter => (
            &["OPENROUTER_API_KEY"],
            &["https://openrouter.ai/api/v1/key"],
        ),
        ProviderId::DeepSeek => (
            &["DEEPSEEK_API_KEY"],
            &["https://api.deepseek.com/user/balance"],
        ),
        ProviderId::Moonshot => (
            &["MOONSHOT_API_KEY"],
            &[
                "https://api.moonshot.ai/v1/users/me/balance",
                "https://api.moonshot.cn/v1/users/me/balance",
            ],
        ),
        ProviderId::SiliconFlow => (
            &["SILICONFLOW_API_KEY"],
            &[
                "https://api.ap.siliconflow.com/v1/user/info",
                "https://api.siliconflow.cn/v1/user/info",
            ],
        ),
        ProviderId::Zai => (
            &["ZAI_API_KEY", "ZHIPU_API_KEY"],
            &[
                "https://api.z.ai/api/monitor/usage/quota/limit",
                "https://open.bigmodel.cn/api/monitor/usage/quota/limit",
            ],
        ),
        ProviderId::Synthetic => (
            &["SYNTHETIC_API_KEY"],
            &["https://api.synthetic.new/v2/quotas"],
        ),
        ProviderId::Novita => (
            &["NOVITA_API_KEY"],
            &["https://api.novita.ai/openapi/v1/billing/balance/detail"],
        ),
        _ => return Err(INVALID),
    };
    let Some(key) = env_key(vars) else {
        return Ok(());
    };
    let get = |url: &str| response(auth(a.get(url), &key, "Hoversage").call());
    let mut last_err = "Usage service unavailable";
    let mut payload = None;
    for (idx, url) in urls.iter().enumerate() {
        match get(url) {
            Ok(v) => {
                payload = Some(v);
                break;
            }
            Err(err) => {
                last_err = err;
                // Only fall back to the provider's alternate regional host on auth rejection.
                if err != "Account access denied" || idx + 1 == urls.len() {
                    return Err(err);
                }
            }
        }
    }
    let v = payload.ok_or(last_err)?;
    parse(s, &v)?;
    if s.id == ProviderId::OpenRouter && v["data"]["is_management_key"] == true {
        if let Ok(credits) = get("https://openrouter.ai/api/v1/credits") {
            let data = &credits["data"];
            if let (Some(total), Some(spent)) =
                (number(&data["total_credits"]), number(&data["total_usage"]))
            {
                let rem = clean_zero((total - spent).max(0.0));
                s.badge = Some(format!("${rem:.2} account balance"));
            }
        }
    }
    Ok(())
}

fn epoch_ms(v: &Value) -> Option<DateTime<Utc>> {
    number(v)
        .and_then(|n| {
            let secs = if n > 1e12 {
                (n / 1000.0) as i64
            } else {
                n as i64
            };
            DateTime::from_timestamp(secs, 0)
        })
        .or_else(|| date(v))
}

fn parse(s: &mut ProviderSnapshot, v: &Value) -> Result<()> {
    let d = &v["data"];
    if v["status"] == false {
        return Err(INVALID);
    }
    let mut rate_limited = false;
    match s.id {
        ProviderId::OpenRouter => {
            let usage = clean_zero(number(&d["usage"]).ok_or(INVALID)?.max(0.0));
            s.plan = d["is_free_tier"]
                .as_bool()
                .map(|free| if free { "Free" } else { "Paid" }.into());
            s.badge = Some(format!("${usage:.2} spent"));
            if let (Some(cap), Some(left)) = (number(&d["limit"]), number(&d["limit_remaining"])) {
                let left_clamped = clean_zero(left.max(0.0));
                let pct = if cap > 0.0 {
                    100.0 * (1.0 - left_clamped / cap)
                } else {
                    100.0
                };
                let mut b = bar("Key limit", pct, None);
                b.detail = Some(format!("${left_clamped:.2} of ${cap:.2} left"));
                if cap > 0.0 && left_clamped <= 0.0 {
                    rate_limited = true;
                }
                s.bars.push(b);
            }
            let periods: Vec<_> = [
                ("Day", "usage_daily"),
                ("Week", "usage_weekly"),
                ("Month", "usage_monthly"),
            ]
            .into_iter()
            .filter_map(|(label, k)| Some(format!("{label} ${:.2}", clean_zero(number(&d[k])?.max(0.0)))))
            .collect();
            if !periods.is_empty() {
                s.note = Some(periods.join(" · "));
            }
        }
        ProviderId::DeepSeek => {
            let mut totals = Vec::new();
            let mut details = Vec::new();
            for wallet in v["balance_infos"].as_array().ok_or(INVALID)? {
                let currency = wallet["currency"]
                    .as_str()
                    .filter(|c| c.len() == 3 && c.bytes().all(|b| b.is_ascii_uppercase()))
                    .ok_or(INVALID)?;
                let total = clean_zero(number(&wallet["total_balance"]).ok_or(INVALID)?);
                let grant = clean_zero(number(&wallet["granted_balance"]).ok_or(INVALID)?);
                let paid = clean_zero(number(&wallet["topped_up_balance"]).ok_or(INVALID)?);
                totals.push(format!("{total:.2} {currency}"));
                details.push(format!(
                    "{currency} {grant:.2} granted + {paid:.2} topped up"
                ));
            }
            if totals.is_empty() {
                return Err(INVALID);
            }
            s.badge = Some(totals.join(" / "));
            s.note = Some(details.join(" · "));
        }
        ProviderId::Moonshot => {
            let balance = clean_zero(number(&d["available_balance"]).ok_or(INVALID)?);
            s.badge = Some(format!("${balance:.2} available"));
        }
        ProviderId::SiliconFlow => {
            let balance = clean_zero(number(&d["totalBalance"]).ok_or(INVALID)?);
            s.badge = Some(format!("{balance:.2} credits"));
        }
        ProviderId::Zai => {
            let limits = d["limits"].as_array().ok_or(INVALID)?;
            s.plan = string(&d["level"])
                .filter(|p| p.len() <= 24 && p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b' ' || b == b'-'))
                .map(format_plan_word);
            for item in limits {
                let Some(pct) = number(&item["percentage"]) else {
                    continue;
                };
                let kind = string(&item["type"]).unwrap_or("");
                let unit = item["unit"].as_i64().unwrap_or(0);
                let label = match (kind, unit) {
                    ("TOKENS_LIMIT", 3) => "5h Tokens",
                    ("TOKENS_LIMIT", 6) => "Weekly Tokens",
                    ("TOKENS_LIMIT", _) => "Token Limit",
                    ("TIME_LIMIT", _) => "MCP / Tools",
                    _ => "Quota",
                };
                if kind == "TOKENS_LIMIT" && pct >= 100.0 {
                    rate_limited = true;
                }
                let mut label_str = label.to_owned();
                if s.bars.iter().any(|b| b.label == label_str) {
                    label_str = format!("{label} #{}", s.bars.len() + 1);
                }
                s.bars.push(bar(&label_str, pct, epoch_ms(&item["nextResetTime"])));
            }
            if s.bars.is_empty() && s.plan.is_none() {
                return Err(INVALID);
            }
        }
        ProviderId::Synthetic => {
            let sub = &v["subscription"];
            let limit = number(&sub["limit"]).filter(|n| *n > 0.0).ok_or(INVALID)?;
            let used = number(&sub["requests"]).filter(|n| *n >= 0.0).ok_or(INVALID)?;
            let pct = 100.0 * used / limit;
            if used >= limit {
                rate_limited = true;
            }
            let mut b = bar("Subscription", pct, date(&sub["renewsAt"]));
            b.detail = Some(format!("{:.0}/{:.0} reqs", used, limit));
            s.bars.push(b);
        }
        ProviderId::Novita => {
            // Novita billing balances are returned in 1/10,000 USD units (10000 = $1.00).
            let raw = number(&v["availableBalance"])
                .or_else(|| number(&d["availableBalance"]))
                .ok_or(INVALID)?;
            let usd = clean_zero(raw / 10_000.0);
            s.badge = Some(format!("${usd:.2} available"));
            let cash = number(&v["cashBalance"]).or_else(|| number(&d["cashBalance"]));
            let credit = number(&v["creditLimit"]).or_else(|| number(&d["creditLimit"]));
            if let Some(cash) = cash {
                let cash_usd = clean_zero(cash / 10_000.0);
                if let Some(credit) = credit.filter(|c| *c > 0.0) {
                    s.note = Some(format!(
                        "Cash ${cash_usd:.2} · Credit ${:.2}",
                        clean_zero(credit / 10_000.0)
                    ));
                } else {
                    s.note = Some(format!("Cash balance ${cash_usd:.2}"));
                }
            }
        }
        _ => return Err(INVALID),
    }
    s.status = if rate_limited {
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
    fn key_cap_uses_remaining_allowance_even_after_reset() {
        let mut s = snapshot(ProviderId::OpenRouter);
        parse(&mut s,&json!({"data":{"usage":500,"limit":20,"limit_remaining":15,"is_free_tier":false,"usage_daily":1,"usage_weekly":2,"usage_monthly":3}})).unwrap();
        assert_eq!(s.bars[0].used_percent, 25.);
        assert_eq!(
            s.note.as_deref(),
            Some("Day $1.00 · Week $2.00 · Month $3.00")
        );
        let mut unlimited = snapshot(s.id);
        parse(
            &mut unlimited,
            &json!({"data":{"usage":0,"limit":null,"is_free_tier":true}}),
        )
        .unwrap();
        assert!(unlimited.bars.is_empty());
        assert_eq!(unlimited.plan.as_deref(), Some("Free"));

        let mut negative_left = snapshot(s.id);
        parse(
            &mut negative_left,
            &json!({"data":{"usage":10.0,"limit":10.0,"limit_remaining":-0.01,"is_free_tier":false}}),
        )
        .unwrap();
        assert_eq!(negative_left.status, ProviderStatus::RateLimited);
        assert_eq!(
            negative_left.bars[0].detail.as_deref(),
            Some("$0.00 of $10.00 left")
        );
    }

    #[test]
    fn balances_accept_numeric_strings_and_preserve_wallet_units() {
        for (id, data, badge) in [
            (
                ProviderId::DeepSeek,
                json!({"balance_infos":[{"currency":"CNY","total_balance":"3.45","granted_balance":"1","topped_up_balance":"2.45"}]}),
                "3.45 CNY",
            ),
            (
                ProviderId::Moonshot,
                json!({"data":{"available_balance":4.25}}),
                "$4.25 available",
            ),
            (
                ProviderId::SiliconFlow,
                json!({"data":{"totalBalance":"0.00"}}),
                "0.00 credits",
            ),
            (
                ProviderId::Novita,
                json!({"availableBalance":"250000","cashBalance":"200000","creditLimit":"50000"}),
                "$25.00 available",
            ),
        ] {
            let mut s = snapshot(id);
            parse(&mut s, &data).unwrap();
            assert_eq!(s.badge.as_deref(), Some(badge));
            assert!(parse(&mut s, &json!({})).is_err());
        }
    }

    #[test]
    fn zai_and_synthetic_quotas_parse_windows_and_limits() {
        let mut zai = snapshot(ProviderId::Zai);
        parse(
            &mut zai,
            &json!({
                "code": 200,
                "data": {
                    "level": "pro",
                    "limits": [
                        {"type": "TOKENS_LIMIT", "unit": 3, "percentage": 16, "nextResetTime": 1777819631597i64},
                        {"type": "TOKENS_LIMIT", "unit": 6, "percentage": 4, "nextResetTime": 1778262784969i64},
                        {"type": "TIME_LIMIT", "unit": 5, "percentage": 0, "nextResetTime": 1780336384978i64}
                    ]
                }
            }),
        )
        .unwrap();
        assert_eq!(zai.plan.as_deref(), Some("Pro"));
        assert_eq!(zai.status, ProviderStatus::Connected);
        assert_eq!(zai.bars.len(), 3);
        assert_eq!(zai.bars[0].label, "5h Tokens");
        assert_eq!(zai.bars[0].used_percent, 16.0);
        assert!(zai.bars[0].resets_at.is_some());
        assert_eq!(zai.bars[1].label, "Weekly Tokens");
        assert_eq!(zai.bars[2].label, "MCP / Tools");

        let mut syn = snapshot(ProviderId::Synthetic);
        parse(
            &mut syn,
            &json!({"subscription":{"limit":135,"requests":135,"renewsAt":"2026-12-20T14:36:14.288Z"}}),
        )
        .unwrap();
        assert_eq!(syn.status, ProviderStatus::RateLimited);
        assert_eq!(syn.bars[0].used_percent, 100.0);
        assert_eq!(syn.bars[0].detail.as_deref(), Some("135/135 reqs"));
        assert!(syn.bars[0].resets_at.is_some());
    }
}
