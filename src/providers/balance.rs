//! Read-only account balance & coding-plan quota endpoints.
//! Only numeric fields and known labels reach the cache; API keys stay strictly in memory.
use super::*;

const MAX_HTTP_BODY: usize = 1024 * 1024;

/// Trim whitespace/newlines and reject ASCII control characters to prevent header injection.
pub(super) fn clean_token(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    (!trimmed.is_empty() && !trimmed.bytes().any(|b| b < 0x20 || b == 0x7f)).then_some(trimmed)
}

pub(super) fn read_json_body(r: http::Response) -> Result<Value> {
    let body = r.body();
    if body.len() > MAX_HTTP_BODY {
        return Err(INVALID);
    }
    serde_json::from_slice(body).map_err(|_| INVALID)
}

pub(super) fn bounded_response(
    r: std::result::Result<http::Response, http::Error>,
) -> Result<Value> {
    let r = r.map_err(|err| match err {
        http::Error::Status(401 | 403, _) => "Account access denied",
        http::Error::Status(429, _) => "Too many requests",
        _ => "Usage service unavailable",
    })?;
    if !(200..300).contains(&r.status()) {
        return Err("Usage service unavailable");
    }
    read_json_body(r)
}

fn env_key(vars: &[&str]) -> Option<String> {
    vars.iter().find_map(|name| {
        let val = std::env::var(name).ok()?;
        clean_token(&val).map(str::to_owned)
    })
}

pub(super) fn clean_zero(n: f64) -> f64 {
    if !n.is_finite() || n.abs() < 0.005 {
        0.0
    } else {
        n
    }
}

fn non_negative(v: &Value) -> Option<f64> {
    number(v).map(|n| clean_zero(n.max(0.0)))
}

fn clean_plan(v: &Value) -> Option<String> {
    string(v)
        .map(str::trim)
        .filter(|p| {
            !p.is_empty()
                && p.len() <= 24
                && p.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b' ' || b == b'-' || b == b'_')
        })
        .map(|p| title_case(&p.replace('_', " ")))
}

fn is_json_auth_error(v: &Value) -> bool {
    v["status"] == false
        || v["success"] == false
        || matches!(v["code"].as_i64(), Some(401 | 403 | 1001))
        || number(&v["base_resp"]["status_code"]).is_some_and(|c| c != 0.0)
        || v["error"].is_object()
        || string(&v["error"]).is_some()
}

static PREFERRED_HOST: OnceLock<Mutex<HashMap<ProviderId, usize>>> = OnceLock::new();

pub(super) fn has_env_key(id: ProviderId) -> bool {
    let vars: &[&str] = match id {
        ProviderId::OpenRouter => &["OPENROUTER_API_KEY"],
        ProviderId::DeepSeek => &["DEEPSEEK_API_KEY"],
        ProviderId::Moonshot => &["MOONSHOT_API_KEY"],
        ProviderId::SiliconFlow => &["SILICONFLOW_API_KEY"],
        ProviderId::Zai => &["ZAI_API_KEY", "ZHIPU_API_KEY"],
        ProviderId::Synthetic => &["SYNTHETIC_API_KEY"],
        ProviderId::Novita => &["NOVITA_API_KEY"],
        ProviderId::Venice => &["VENICE_API_KEY"],
        ProviderId::NanoGpt => &["NANOGPT_API_KEY"],
        ProviderId::Chutes => &["CHUTES_API_KEY"],
        ProviderId::MiniMax => &["MINIMAX_API_KEY", "MINIMAX_CODING_API_KEY"],
        ProviderId::Requesty => &["REQUESTY_API_KEY"],
        ProviderId::Hyperbolic => &["HYPERBOLIC_API_KEY"],
        _ => return true,
    };
    env_key(vars).is_some()
}

fn fetch_with(
    urls: &[&str],
    s: &mut ProviderSnapshot,
    mut call_url: impl FnMut(&str) -> Result<Value>,
) -> Result<Value> {
    let mut last_err = "Usage service unavailable";
    for (idx, url) in urls.iter().enumerate() {
        let has_next = idx + 1 < urls.len();
        match call_url(url) {
            Ok(v) => {
                let mut probe = s.clone();
                match parse(&mut probe, &v) {
                    Ok(()) => {
                        *s = probe;
                        return Ok(v);
                    }
                    Err(err) if has_next && is_json_auth_error(&v) => {
                        last_err = err;
                    }
                    Err(err) => return Err(err),
                }
            }
            Err(err) => {
                last_err = err;
                // Only fall back to the provider's alternate regional host on auth rejection.
                if err != "Account access denied" || !has_next {
                    return Err(err);
                }
            }
        }
    }
    Err(last_err)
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
        ProviderId::Venice => (
            &["VENICE_API_KEY"],
            &["https://api.venice.ai/api/v1/api_keys/rate_limits"],
        ),
        ProviderId::NanoGpt => (
            &["NANOGPT_API_KEY"],
            &["https://api.nano-gpt.com/api/check-balance"],
        ),
        ProviderId::Chutes => (
            &["CHUTES_API_KEY"],
            &["https://api.chutes.ai/users/me"],
        ),
        ProviderId::MiniMax => (
            &["MINIMAX_API_KEY", "MINIMAX_CODING_API_KEY"],
            &[
                "https://api.minimax.io/v1/api/openplatform/coding_plan/remains",
                "https://api.minimaxi.com/v1/api/openplatform/coding_plan/remains",
            ],
        ),
        ProviderId::Requesty => (
            &["REQUESTY_API_KEY"],
            &["https://api.requesty.ai/v1/balance"],
        ),
        ProviderId::Hyperbolic => (
            &["HYPERBOLIC_API_KEY"],
            &["https://api.hyperbolic.xyz/v1/billing/get_current_balance"],
        ),
        _ => return Err(INVALID),
    };
    let Some(key) = env_key(vars) else {
        return Ok(());
    };
    let id = s.id;
    let call_url = |url: &str| {
        if id == ProviderId::NanoGpt {
            bounded_response(
                a.post(url)
                    .set("x-api-key", &key)
                    .set("User-Agent", "Hoversage")
                    .set("Accept", "application/json")
                    .call(),
            )
        } else {
            bounded_response(auth(a.get(url), &key, "Hoversage").call())
        }
    };
    let mut ordered_urls: Vec<&str> = urls.to_vec();
    if ordered_urls.len() > 1 {
        let pref = PREFERRED_HOST
            .get_or_init(|| Mutex::new(HashMap::new()))
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&id)
            .copied()
            .filter(|&i| i < ordered_urls.len())
            .unwrap_or(0);
        if pref > 0 {
            ordered_urls.swap(0, pref);
        }
    }
    let mut winning_url: Option<String> = None;
    let v = fetch_with(&ordered_urls, s, |url| {
        let res = call_url(url);
        if res.is_ok() {
            winning_url = Some(url.to_owned());
        }
        res
    })?;
    if urls.len() > 1 {
        if let Some(win) = winning_url.as_deref() {
            if let Some(orig_idx) = urls.iter().position(|&u| u == win) {
                PREFERRED_HOST
                    .get_or_init(|| Mutex::new(HashMap::new()))
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(id, orig_idx);
            }
        }
    }
    if s.id == ProviderId::OpenRouter && v["data"]["is_management_key"] == true {
        if let Ok(credits) = call_url("https://openrouter.ai/api/v1/credits") {
            let data = &credits["data"];
            if let (Some(total), Some(spent)) =
                (number(&data["total_credits"]), number(&data["total_usage"]))
            {
                let diff = total - spent;
                if diff.is_finite() {
                    let rem = clean_zero(diff.max(0.0));
                    s.badge = Some(format!("${rem:.2} account balance"));
                }
            }
        }
    }
    Ok(())
}

fn parse(s: &mut ProviderSnapshot, v: &Value) -> Result<()> {
    let d = &v["data"];
    if matches!(v["code"].as_i64(), Some(401 | 403 | 1001)) {
        return Err("Account access denied");
    }
    if v["status"] == false || v["success"] == false {
        return Err(INVALID);
    }
    let mut rate_limited = false;
    match s.id {
        ProviderId::OpenRouter => {
            let usage = non_negative(&d["usage"]).ok_or(INVALID)?;
            s.plan = d["is_free_tier"]
                .as_bool()
                .map(|free| if free { "Free" } else { "Paid" }.into());
            s.badge = Some(format!("${usage:.2} spent"));
            if let (Some(cap), Some(left)) = (
                number(&d["limit"]).filter(|c| *c >= 0.0),
                number(&d["limit_remaining"]),
            ) {
                let raw_left = left.max(0.0);
                let pct = if cap > 0.0 {
                    (1.0 - raw_left / cap) * 100.0
                } else {
                    100.0
                };
                let left_clean = clean_zero(raw_left);
                let cap_clean = clean_zero(cap);
                let mut b = bar("Key limit", pct, None);
                b.detail = Some(format!("${left_clean:.2} of ${cap_clean:.2} left"));
                if cap > 0.0 && raw_left <= 0.0 {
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
            .filter_map(|(label, k)| Some(format!("{label} ${:.2}", non_negative(&d[k])?)))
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
                let total = non_negative(&wallet["total_balance"]).ok_or(INVALID)?;
                let grant = non_negative(&wallet["granted_balance"]).ok_or(INVALID)?;
                let paid = non_negative(&wallet["topped_up_balance"]).ok_or(INVALID)?;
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
            let balance = non_negative(&d["available_balance"]).ok_or(INVALID)?;
            s.badge = Some(format!("${balance:.2} available"));
        }
        ProviderId::SiliconFlow => {
            let balance = non_negative(&d["totalBalance"]).ok_or(INVALID)?;
            s.badge = Some(format!("{balance:.2} credits"));
        }
        ProviderId::Zai => {
            let limits = d["limits"].as_array().ok_or(INVALID)?;
            s.plan = clean_plan(&d["level"]);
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
                s.bars.push(bar(&label_str, pct, epoch(&item["nextResetTime"])));
            }
            if s.bars.is_empty() && s.plan.is_none() {
                return Err(INVALID);
            }
        }
        ProviderId::Synthetic => {
            let sub = &v["subscription"];
            let limit = number(&sub["limit"]).filter(|n| *n > 0.0).ok_or(INVALID)?;
            let used = number(&sub["requests"])
                .filter(|n| *n >= 0.0)
                .map(|n| n + 0.0)
                .ok_or(INVALID)?;
            let pct = used / limit * 100.0;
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
            let usd = clean_zero((raw / 10_000.0).max(0.0));
            s.badge = Some(format!("${usd:.2} available"));
            let cash = number(&v["cashBalance"]).or_else(|| number(&d["cashBalance"]));
            let credit = number(&v["creditLimit"]).or_else(|| number(&d["creditLimit"]));
            if let Some(cash) = cash {
                let cash_usd = clean_zero((cash / 10_000.0).max(0.0));
                if let Some(credit_usd) = credit
                    .map(|c| clean_zero((c / 10_000.0).max(0.0)))
                    .filter(|c| *c > 0.0)
                {
                    s.note = Some(format!("Cash ${cash_usd:.2} · Credit ${credit_usd:.2}"));
                } else {
                    s.note = Some(format!("Cash balance ${cash_usd:.2}"));
                }
            }
        }
        ProviderId::Venice => {
            let balances = &d["balances"];
            let usd = non_negative(&balances["USD"]);
            let diem = non_negative(&balances["DIEM"]);
            let bundled = non_negative(&balances["BUNDLED_CREDITS"]);
            if usd.is_none() && diem.is_none() && bundled.is_none() {
                return Err(INVALID);
            }
            s.plan = clean_plan(&d["apiTier"]["id"]);
            if let Some(u) = usd {
                s.badge = Some(format!("${u:.2} USD"));
            } else if let Some(dm) = diem {
                s.badge = Some(format!("{dm:.2} DIEM"));
            } else if let Some(bc) = bundled {
                s.badge = Some(format!("${bc:.2} credits"));
            }
            let mut extras = Vec::new();
            if usd.is_some() {
                if let Some(dm) = diem.filter(|v| *v > 0.0) {
                    extras.push(format!("{dm:.2} DIEM"));
                }
            }
            if usd.is_some() || diem.is_some() {
                if let Some(bc) = bundled.filter(|v| *v > 0.0) {
                    extras.push(format!("${bc:.2} bundled"));
                }
            }
            if !extras.is_empty() {
                s.note = Some(extras.join(" · "));
            }
            if d["accessPermitted"] == false {
                rate_limited = true;
            }
        }
        ProviderId::NanoGpt => {
            let usd = non_negative(&v["usd_balance"]).ok_or(INVALID)?;
            s.badge = Some(format!("${usd:.2} USD"));
            if let Some(nano) = non_negative(&v["nano_balance"]).filter(|n| *n > 0.0) {
                s.note = Some(format!("{nano:.2} XNO"));
            }
        }
        ProviderId::Chutes => {
            let bal = non_negative(&v["balance"]).ok_or(INVALID)?;
            s.badge = Some(format!("${bal:.2} balance"));
            s.plan = clean_plan(&v["tier"]);
        }
        ProviderId::MiniMax => {
            if let Some(code) = number(&v["base_resp"]["status_code"]) {
                if code != 0.0 {
                    return Err("Account access denied");
                }
            }
            let remains = v["model_remains"]
                .as_array()
                .or_else(|| d["model_remains"].as_array())
                .ok_or(INVALID)?;
            for item in remains {
                let Some(total) =
                    number(&item["current_interval_total_count"]).filter(|n| *n > 0.0)
                else {
                    continue;
                };
                // MiniMax's `current_interval_usage_count` field reports remaining quota count.
                let Some(rem_raw) =
                    number(&item["current_interval_usage_count"]).filter(|n| *n >= 0.0)
                else {
                    continue;
                };
                let remaining = rem_raw.min(total) + 0.0;
                let used = (total - remaining).max(0.0);
                let pct = used / total * 100.0;
                if remaining <= 0.0 {
                    rate_limited = true;
                }
                let base_label = string(&item["model_name"])
                    .map(str::trim)
                    .filter(|l| !l.is_empty() && l.len() <= 32 && !l.chars().any(char::is_control))
                    .unwrap_or("Coding Plan");
                let mut label_str = base_label.to_owned();
                if s.bars.iter().any(|b| b.label == label_str) {
                    label_str = format!("{base_label} #{}", s.bars.len() + 1);
                }
                let mut b = bar(&label_str, pct, epoch(&item["end_time"]));
                b.window_seconds = b
                    .resets_at
                    .zip(epoch(&item["start_time"]))
                    .map(|(end, start)| (end - start).num_seconds())
                    .filter(|&n| n > 0);
                b.detail = Some(format!("{remaining:.0}/{total:.0} left"));
                s.bars.push(b);
            }
            if s.bars.is_empty() {
                return Err(INVALID);
            }
        }
        ProviderId::Requesty => {
            let bal = non_negative(&v["balance"])
                .or_else(|| non_negative(&d["balance"]))
                .or_else(|| non_negative(&v["credits"]))
                .or_else(|| non_negative(&d["credits"]))
                .or_else(|| non_negative(&v["remaining"]))
                .or_else(|| non_negative(&d["remaining"]))
                .ok_or(INVALID)?;
            s.badge = Some(format!("${bal:.2} balance"));
            s.plan = clean_plan(&v["plan"])
                .or_else(|| clean_plan(&d["plan"]))
                .or_else(|| clean_plan(&v["tier"]));
        }
        ProviderId::Hyperbolic => {
            // Hyperbolic returns `credits` in USD cents (100 = $1.00); fall back to `balance` in USD.
            let usd = number(&v["credits"])
                .or_else(|| number(&d["credits"]))
                .map(|cents| clean_zero((cents / 100.0).max(0.0)))
                .or_else(|| non_negative(&v["balance"]).or_else(|| non_negative(&d["balance"])))
                .ok_or(INVALID)?;
            s.badge = Some(format!("${usd:.2} balance"));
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
            (
                ProviderId::Venice,
                json!({"data":{"accessPermitted":true,"apiTier":{"id":"paid"},"balances":{"USD":50.23,"DIEM":10.5,"BUNDLED_CREDITS":25}}}),
                "$50.23 USD",
            ),
            (
                ProviderId::NanoGpt,
                json!({"usd_balance":"12.345","nano_balance":"4.5"}),
                "$12.35 USD",
            ),
            (
                ProviderId::Chutes,
                json!({"balance":15.5,"tier":"paid"}),
                "$15.50 balance",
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

    #[test]
    fn clamps_negative_nan_tiny_dust_and_rejects_control_tokens() {
        assert_eq!(clean_zero(-0.001), 0.0);
        assert!(clean_zero(-0.001).is_sign_positive());
        assert_eq!(clean_zero(f64::NAN), 0.0);
        assert_eq!(clean_zero(f64::INFINITY), 0.0);

        assert_eq!(clean_token("  sk-123 \n"), Some("sk-123"));
        assert_eq!(clean_token("sk\r\nx: y"), None);
        assert_eq!(clean_token("   "), None);

        // Negative balances clamp to $0.00 rather than rendering "$-1.50".
        let mut moon = snapshot(ProviderId::Moonshot);
        parse(&mut moon, &json!({"data":{"available_balance":-1.5}})).unwrap();
        assert_eq!(moon.badge.as_deref(), Some("$0.00 available"));

        // Tiny dust on NanoGPT / Venice does not render "0.00 XNO" or "0.00 DIEM".
        let mut nano = snapshot(ProviderId::NanoGpt);
        parse(&mut nano, &json!({"usd_balance":-0.001,"nano_balance":0.001})).unwrap();
        assert_eq!(nano.badge.as_deref(), Some("$0.00 USD"));
        assert!(nano.note.is_none());

        // Tiny remaining balance on OpenRouter keeps fractional remaining for rate-limit check.
        let mut or = snapshot(ProviderId::OpenRouter);
        parse(
            &mut or,
            &json!({"data":{"usage":0,"limit":0.01,"limit_remaining":0.004}}),
        )
        .unwrap();
        assert_eq!(or.status, ProviderStatus::Connected);
        assert_eq!(or.bars[0].detail.as_deref(), Some("$0.00 of $0.01 left"));

        // Negative OpenRouter cap is ignored safely.
        let mut neg_cap = snapshot(ProviderId::OpenRouter);
        parse(
            &mut neg_cap,
            &json!({"data":{"usage":1.0,"limit":-5.0,"limit_remaining":1.0}}),
        )
        .unwrap();
        assert!(neg_cap.bars.is_empty());
    }

    #[test]
    fn regional_fallback_only_retries_auth_and_json_auth_errors() {
        let urls = ["https://primary.test", "https://fallback.test"];

        let mut s = snapshot(ProviderId::Zai);
        let mut seen = Vec::new();
        fetch_with(&urls, &mut s, |u| {
            seen.push(u.to_owned());
            if u == urls[0] {
                Err("Account access denied")
            } else {
                Ok(json!({"data":{"level":"pro","limits":[{"type":"TOKENS_LIMIT","unit":3,"percentage":10}]}}))
            }
        })
        .unwrap();
        assert_eq!(seen, urls);
        assert_eq!(s.plan.as_deref(), Some("Pro"));

        // HTTP 200 JSON auth failure also falls back to the alternate regional host.
        let mut s2 = snapshot(ProviderId::Moonshot);
        let mut seen2 = Vec::new();
        fetch_with(&urls, &mut s2, |u| {
            seen2.push(u.to_owned());
            if u == urls[0] {
                Ok(json!({"code":401,"success":false}))
            } else {
                Ok(json!({"data":{"available_balance":9.5}}))
            }
        })
        .unwrap();
        assert_eq!(seen2, urls);
        assert_eq!(s2.badge.as_deref(), Some("$9.50 available"));

        // Rate-limit / outage does NOT hit the alternate host.
        let mut s3 = snapshot(ProviderId::Moonshot);
        let mut seen3 = Vec::new();
        let err = fetch_with(&urls, &mut s3, |u| {
            seen3.push(u.to_owned());
            Err("Too many requests")
        })
        .unwrap_err();
        assert_eq!(err, "Too many requests");
        assert_eq!(seen3, ["https://primary.test"]);
    }

    #[test]
    fn read_json_body_enforces_response_size_cap() {
        let ok_resp = http::Response::new(200, "OK", "{\"ok\":true}").unwrap();
        assert_eq!(read_json_body(ok_resp).unwrap()["ok"], true);

        let oversized = vec![b' '; MAX_HTTP_BODY + 16];
        let big_body = String::from_utf8(oversized).unwrap();
        let big_resp = http::Response::new(200, "OK", &big_body).unwrap();
        assert_eq!(read_json_body(big_resp).unwrap_err(), INVALID);
    }

    #[test]
    fn minimax_parses_model_remains_and_rejects_auth_or_empty_errors() {
        let mut mm = snapshot(ProviderId::MiniMax);
        parse(
            &mut mm,
            &json!({
                "base_resp": {"status_code": 0, "status_msg": "success"},
                "model_remains": [
                    {
                        "model_name": "MiniMax-M2",
                        "start_time": 1777801631597i64,
                        "current_interval_total_count": 1500,
                        "current_interval_usage_count": 1200,
                        "end_time": 1777819631597i64
                    },
                    {
                        "model_name": "MiniMax-M1",
                        "current_interval_total_count": 500,
                        "current_interval_usage_count": 0,
                        "end_time": 1777819631597i64
                    }
                ]
            }),
        )
        .unwrap();
        assert_eq!(mm.status, ProviderStatus::RateLimited);
        assert_eq!(mm.bars.len(), 2);
        assert_eq!(mm.bars[0].label, "MiniMax-M2");
        assert_eq!(mm.bars[0].window_seconds, Some(18000));
        assert_eq!(mm.bars[1].window_seconds, None);
        assert!((mm.bars[0].used_percent - 20.0).abs() < 1e-6);
        assert_eq!(mm.bars[0].detail.as_deref(), Some("1200/1500 left"));
        assert!(mm.bars[0].resets_at.is_some());
        assert_eq!(mm.bars[1].label, "MiniMax-M1");
        assert_eq!(mm.bars[1].used_percent, 100.0);
        assert_eq!(mm.bars[1].detail.as_deref(), Some("0/500 left"));

        // Clamps remaining > total safely to 0% used.
        let mut over = snapshot(ProviderId::MiniMax);
        parse(
            &mut over,
            &json!({
                "base_resp": {"status_code": 0},
                "model_remains": [
                    {"current_interval_total_count": 100, "current_interval_usage_count": 150}
                ]
            }),
        )
        .unwrap();
        assert_eq!(over.status, ProviderStatus::Connected);
        assert_eq!(over.bars[0].label, "Coding Plan");
        assert_eq!(over.bars[0].used_percent, 0.0);
        assert_eq!(over.bars[0].detail.as_deref(), Some("100/100 left"));

        // Malformed / empty responses fail cleanly.
        assert!(parse(&mut snapshot(ProviderId::MiniMax), &json!({})).is_err());
        assert!(parse(&mut snapshot(ProviderId::MiniMax), &json!({"model_remains": []})).is_err());
        assert!(parse(
            &mut snapshot(ProviderId::MiniMax),
            &json!({"model_remains": [{"current_interval_total_count": 0, "current_interval_usage_count": 10}]})
        )
        .is_err());

        // HTTP-200 auth error triggers .cn fallback in fetch_with.
        let urls = [
            "https://api.minimax.io/v1/api/openplatform/coding_plan/remains",
            "https://api.minimaxi.com/v1/api/openplatform/coding_plan/remains",
        ];
        let mut fallback = snapshot(ProviderId::MiniMax);
        let mut seen = Vec::new();
        fetch_with(&urls, &mut fallback, |u| {
            seen.push(u.to_owned());
            if u == urls[0] {
                Ok(json!({"base_resp": {"status_code": 1004, "status_msg": "invalid api key"}}))
            } else {
                Ok(json!({
                    "base_resp": {"status_code": 0},
                    "model_remains": [
                        {"model_name": "MiniMax-M2", "current_interval_total_count": 200, "current_interval_usage_count": 50}
                    ]
                }))
            }
        })
        .unwrap();
        assert_eq!(seen, urls);
        assert_eq!(fallback.status, ProviderStatus::Connected);
        assert!((fallback.bars[0].used_percent - 75.0).abs() < 1e-6);

        // Both hosts failing auth returns "Account access denied".
        let mut both_bad = snapshot(ProviderId::MiniMax);
        let err = fetch_with(&urls, &mut both_bad, |_| {
            Ok(json!({"base_resp": {"status_code": 2049, "status_msg": "invalid key"}}))
        })
        .unwrap_err();
        assert_eq!(err, "Account access denied");
    }

    #[test]
    fn requesty_parses_balance_variants_and_edges() {
        for (payload, expected_badge, expected_plan) in [
            (json!({"balance": 14.75, "plan": "pro"}), "$14.75 balance", Some("Pro")),
            (json!({"data": {"balance": "8.5"}}), "$8.50 balance", None),
            (json!({"credits": 5.0}), "$5.00 balance", None),
            (json!({"remaining": 2.25}), "$2.25 balance", None),
            (json!({"balance": -3.0}), "$0.00 balance", None),
            (json!({"balance": 0.001}), "$0.00 balance", None),
        ] {
            let mut s = snapshot(ProviderId::Requesty);
            parse(&mut s, &payload).unwrap();
            assert_eq!(s.status, ProviderStatus::Connected);
            assert_eq!(s.badge.as_deref(), Some(expected_badge));
            assert_eq!(s.plan.as_deref(), expected_plan);
        }

        assert!(parse(&mut snapshot(ProviderId::Requesty), &json!({})).is_err());
        assert!(parse(
            &mut snapshot(ProviderId::Requesty),
            &json!({"status": false, "balance": 10.0})
        )
        .is_err());
    }

    #[test]
    fn hyperbolic_parses_cents_credits_and_usd_balance_edges() {
        for (payload, expected_badge) in [
            (json!({"credits": 1550}), "$15.50 balance"),
            (json!({"credits": "2500"}), "$25.00 balance"),
            (json!({"data": {"credits": 425}}), "$4.25 balance"),
            (json!({"credits": 0}), "$0.00 balance"),
            (json!({"credits": -50}), "$0.00 balance"),
            (json!({"balance": 12.34}), "$12.34 balance"),
        ] {
            let mut s = snapshot(ProviderId::Hyperbolic);
            parse(&mut s, &payload).unwrap();
            assert_eq!(s.status, ProviderStatus::Connected);
            assert_eq!(s.badge.as_deref(), Some(expected_badge));
        }

        assert!(parse(&mut snapshot(ProviderId::Hyperbolic), &json!({})).is_err());
        assert!(parse(
            &mut snapshot(ProviderId::Hyperbolic),
            &json!({"credits": "not-a-number"})
        )
        .is_err());
    }

    #[test]
    fn venice_keeps_bundled_credits_when_usd_absent_and_minimax_ignores_non_positive_window() {
        let mut venice = snapshot(ProviderId::Venice);
        parse(
            &mut venice,
            &json!({
                "data": {
                    "balances": { "DIEM": 4.5, "BUNDLED_CREDITS": 12.0 }
                }
            }),
        )
        .unwrap();
        assert_eq!(venice.badge.as_deref(), Some("4.50 DIEM"));
        assert_eq!(venice.note.as_deref(), Some("$12.00 bundled"));

        let mut minimax = snapshot(ProviderId::MiniMax);
        parse(
            &mut minimax,
            &json!({
                "base_resp": { "status_code": 0 },
                "model_remains": [{
                    "model_name": "MiniMax-M1",
                    "current_interval_total_count": 100,
                    "current_interval_usage_count": 40,
                    "start_time": 1_800_000_000,
                    "end_time": 1_800_000_000
                }]
            }),
        )
        .unwrap();
        assert_eq!(minimax.bars[0].window_seconds, None);

        let mut zai = snapshot(ProviderId::Zai);
        assert_eq!(
            parse(&mut zai, &json!({ "code": 1001, "success": false })),
            Err("Account access denied")
        );
    }
}
