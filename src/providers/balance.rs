//! Read-only account endpoints. Only numeric fields and known labels reach the cache.
use super::*;

pub(super) fn fetch(a: &Agent, s: &mut ProviderSnapshot) -> Result<()> {
    let (variable, url) = match s.id {
        ProviderId::OpenRouter => ("OPENROUTER_API_KEY", "https://openrouter.ai/api/v1/key"),
        ProviderId::DeepSeek => ("DEEPSEEK_API_KEY", "https://api.deepseek.com/user/balance"),
        ProviderId::Moonshot => (
            "MOONSHOT_API_KEY",
            "https://api.moonshot.ai/v1/users/me/balance",
        ),
        ProviderId::SiliconFlow => (
            "SILICONFLOW_API_KEY",
            "https://api.ap.siliconflow.com/v1/user/info",
        ),
        _ => return Err(INVALID),
    };
    let Ok(key) = std::env::var(variable) else {
        return Ok(());
    };
    let key = key.trim();
    if key.is_empty() {
        return Ok(());
    }
    let get = |url| response(auth(a.get(url), key, "Hoversage").call());
    let v = get(url)?;
    parse(s, &v)?;
    if s.id == ProviderId::OpenRouter && v["data"]["is_management_key"] == true {
        if let Ok(credits) = get("https://openrouter.ai/api/v1/credits") {
            let data = &credits["data"];
            if let (Some(total), Some(spent)) =
                (number(&data["total_credits"]), number(&data["total_usage"]))
            {
                s.badge = Some(format!("${:.2} account balance", total - spent));
            }
        }
    }
    Ok(())
}

fn parse(s: &mut ProviderSnapshot, v: &Value) -> Result<()> {
    let d = &v["data"];
    if v["status"] == false {
        return Err(INVALID);
    }
    match s.id {
        ProviderId::OpenRouter => {
            let usage = number(&d["usage"]).ok_or(INVALID)?;
            s.plan = d["is_free_tier"]
                .as_bool()
                .map(|free| if free { "Free" } else { "Paid" }.into());
            s.badge = Some(format!("${usage:.2} spent"));
            if let (Some(cap), Some(left)) = (number(&d["limit"]), number(&d["limit_remaining"])) {
                let mut b = bar(
                    "Key limit",
                    if cap > 0.0 {
                        100.0 * (1.0 - left / cap)
                    } else {
                        100.0
                    },
                    None,
                );
                b.detail = Some(format!("${left:.2} of ${cap:.2} left"));
                s.bars.push(b);
            }
            let periods: Vec<_> = [
                ("Day", "usage_daily"),
                ("Week", "usage_weekly"),
                ("Month", "usage_monthly"),
            ]
            .into_iter()
            .filter_map(|(label, k)| Some(format!("{label} ${:.2}", number(&d[k])?)))
            .collect();
            if !periods.is_empty() {
                s.note = Some(periods.join(" · "));
            }
        }
        ProviderId::DeepSeek => {
            let mut totals = Vec::new();
            let mut details = Vec::new();
            for wallet in v["balance_infos"].as_array().ok_or(INVALID)? {
                let currency = match wallet["currency"].as_str() {
                    Some("USD") => "USD",
                    Some("CNY") => "CNY",
                    _ => return Err(INVALID),
                };
                let total = number(&wallet["total_balance"]).ok_or(INVALID)?;
                let grant = number(&wallet["granted_balance"]).ok_or(INVALID)?;
                let paid = number(&wallet["topped_up_balance"]).ok_or(INVALID)?;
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
            let balance = number(&d["available_balance"]).ok_or(INVALID)?;
            s.badge = Some(format!("${balance:.2} available"));
        }
        ProviderId::SiliconFlow => {
            let balance = number(&d["totalBalance"]).ok_or(INVALID)?;
            s.badge = Some(format!("{balance:.2} credits"));
        }
        _ => return Err(INVALID),
    }
    s.status = ProviderStatus::Connected;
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
        ] {
            let mut s = snapshot(id);
            parse(&mut s, &data).unwrap();
            assert_eq!(s.badge.as_deref(), Some(badge));
            assert!(parse(&mut s, &json!({})).is_err());
        }
    }
}
