use super::*;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};

// Cursor's dashboard session cookie combines the user's ID and the local app JWT.
fn user_id(token: &str) -> Option<String> {
    if !token
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
    {
        return None;
    }
    let payload = URL_SAFE_NO_PAD.decode(token.split('.').nth(1)?).ok()?;
    let claims: Value = serde_json::from_slice(&payload).ok()?;
    let id = claims["sub"].as_str()?.rsplit('|').next()?;
    (!id.is_empty()
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b)))
    .then(|| id.to_owned())
}

pub(super) fn fetch(a: &Agent, s: &mut ProviderSnapshot) -> Result<()> {
    let Some(root) = dirs::config_dir() else {
        return Ok(());
    };
    let db = root.join("Cursor/User/globalStorage/state.vscdb");
    if !db.is_file() {
        return Ok(());
    }
    let token = sqlite::query_one(
        &db,
        "SELECT coalesce((SELECT value FROM ItemTable WHERE key='cursorAuth/accessToken'), '')",
    )
    .ok_or("Cursor usage database unavailable")?;
    if token.is_empty() {
        return Ok(());
    }
    let id = user_id(&token).ok_or("Invalid Cursor session")?;
    let cookie = format!("WorkosCursorSessionToken={id}%3A%3A{token}");
    let get = |req: ureq::Request| {
        response(
            req.set("Cookie", &cookie)
                .set("Accept", "application/json")
                .call(),
        )
    };
    let summary = get(a.get("https://cursor.com/api/usage-summary"))?;
    parse_summary(s, &summary);
    if !s.bars.iter().any(|b| b.label != "On-demand") && summary["isUnlimited"] != true {
        let legacy = get(a.get("https://cursor.com/api/usage").query("user", &id));
        match legacy {
            Ok(v) => parse_requests(s, &v, date(&summary["billingCycleEnd"])),
            Err(err) if s.plan.is_none() => return Err(err),
            _ => {}
        }
    }
    if s.bars.is_empty() && s.plan.is_none() {
        return Err(INVALID);
    }
    s.status = ProviderStatus::Connected;
    Ok(())
}

fn parse_summary(s: &mut ProviderSnapshot, v: &Value) {
    s.plan = string(&v["membershipType"])
        .filter(|p| {
            p.len() <= 32
                && p.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b" -_+".contains(&b))
        })
        .map(str::to_owned);
    let reset = date(&v["billingCycleEnd"]);
    for (field, label) in [
        ("plan", "Included credits"),
        ("overall", "Personal cap"),
        ("onDemand", "On-demand"),
    ] {
        let bucket = &v["individualUsage"][field];
        if bucket["enabled"] == false {
            continue;
        }
        let amount = number(&bucket["used"]).zip(number(&bucket["limit"]).filter(|v| *v > 0.0));
        let pct = number(&bucket["totalPercentUsed"])
            .or_else(|| amount.map(|(used, limit)| 100.0 * used / limit));
        if let Some(pct) = pct {
            let mut b = bar(label, pct, reset);
            b.detail =
                amount.map(|(used, limit)| format!("${:.2} / ${:.2}", used / 100., limit / 100.));
            s.bars.push(b);
        }
    }
}

fn parse_requests(s: &mut ProviderSnapshot, v: &Value, reset: Option<DateTime<Utc>>) {
    let d = &v["gpt-4"];
    let used = d["numRequestsTotal"]
        .as_u64()
        .or_else(|| d["numRequests"].as_u64());
    if let (Some(used), Some(limit)) = (used, d["maxRequestUsage"].as_u64().filter(|n| *n > 0)) {
        let mut b = bar("Requests", 100.0 * used as f64 / limit as f64, reset);
        b.detail = Some(format!("{used} / {limit}"));
        s.bars.push(b);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn reads_credits_in_cents_and_legacy_requests() {
        let mut s = snapshot(ProviderId::Cursor);
        parse_summary(
            &mut s,
            &json!({"membershipType":"pro","individualUsage":{"plan":{"used":500,"limit":2000},"onDemand":{"enabled":false,"limit":100,"used":0}}}),
        );
        assert_eq!(s.bars.len(), 1);
        assert_eq!(s.bars[0].used_percent, 25.);
        assert_eq!(s.bars[0].detail.as_deref(), Some("$5.00 / $20.00"));
        parse_requests(
            &mut s,
            &json!({"gpt-4":{"numRequests":1,"numRequestsTotal":50,"maxRequestUsage":500}}),
            None,
        );
        assert_eq!(s.bars[1].used_percent, 10.);
    }

    #[test]
    fn accepts_only_cookie_safe_subjects_and_tokens() {
        let jwt = |id| {
            format!(
                "h.{}.s",
                URL_SAFE_NO_PAD.encode(json!({"sub":id}).to_string())
            )
        };
        assert_eq!(user_id(&jwt("auth0|user_123")).as_deref(), Some("user_123"));
        assert!(user_id(&jwt("a;b")).is_none());
        assert!(user_id(&(jwt("abc") + ";")).is_none());
    }
}
