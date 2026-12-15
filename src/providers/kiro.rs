use super::*;
use std::{
    path::PathBuf,
    process::{Command, Stdio},
    time::Instant,
};

fn dir() -> Option<PathBuf> {
    Some(dirs::data_local_dir()?.join("Kiro-Cli"))
}

fn token(db: &Path) -> Option<Value> {
    ["kirocli:social:token", "kirocli:odic:token"]
        .iter()
        .find_map(|k| {
            let raw = sqlite::query_one(db, &format!("select value from auth_kv where key='{k}'"))?;
            serde_json::from_str::<Value>(&raw).ok()
        })
}

fn fresh(t: &Value, now: DateTime<Utc>) -> bool {
    date(&t["expires_at"]).is_some_and(|e| e - now > chrono::Duration::seconds(60))
}

/// At most every 30 minutes, so a dead login does not spawn kiro-cli each poll.
static LAST_REFRESH: std::sync::Mutex<Option<Instant>> = std::sync::Mutex::new(None);

pub(super) fn clear_backoff() {
    *LAST_REFRESH.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// Let kiro-cli refresh its own expired login (it owns and rewrites the token).
fn refresh(dir: &Path) {
    {
        let mut last = LAST_REFRESH.lock().unwrap_or_else(|e| e.into_inner());
        if last.is_some_and(|t| t.elapsed() < Duration::from_secs(30 * 60)) {
            return;
        }
        *last = Some(Instant::now());
    }
    let exe = dir.join("kiro-cli.exe");
    if !exe.exists() {
        return;
    }
    let mut cmd = Command::new(exe);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let Ok(mut child) = cmd
        .arg("whoami")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return;
    };
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(15) {
        if let Ok(Some(_)) = child.try_wait() {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let _ = child.kill();
    let _ = child.wait();
}

pub(super) fn fetch(a: &Agent, _home: &Path, s: &mut ProviderSnapshot) -> Result<()> {
    let Some(dir) = dir() else { return Ok(()) };
    let db = dir.join("data.sqlite3");
    let Some(mut t) = token(&db) else {
        return Ok(());
    };
    if !fresh(&t, Utc::now()) {
        refresh(&dir);
        t = token(&db).ok_or(EXPIRED)?;
        if !fresh(&t, Utc::now()) {
            return Err(EXPIRED);
        }
    }
    let access = string(&t["access_token"]).ok_or(EXPIRED)?;
    let arn = string(&t["profile_arn"]).map(str::to_owned).or_else(|| {
        let raw = sqlite::query_one(
            &db,
            "select value from state where key='api.codewhisperer.profile'",
        )?;
        string(&serde_json::from_str::<Value>(&raw).ok()?["arn"]).map(str::to_owned)
    });
    let region = arn
        .as_deref()
        .and_then(|a| a.split(':').nth(3))
        .filter(|r| !r.is_empty() && r.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
        .unwrap_or("us-east-1");
    let call_api = |access: &str| {
        let mut req = auth(
            a.get(&format!("https://q.{region}.amazonaws.com/getUsageLimits")),
            access,
            "Hoversage",
        )
        .query("origin", "AI_EDITOR")
        .query("resourceType", "AGENTIC_REQUEST");
        if let Some(arn) = &arn {
            req = req.query("profileArn", arn);
        }
        response(req.call())
    };
    let data = match call_api(access) {
        Err("Account access denied") => {
            refresh(&dir);
            let refreshed = token(&db).ok_or(EXPIRED)?;
            let new_access = string(&refreshed["access_token"]).ok_or(EXPIRED)?;
            call_api(new_access).map_err(|e| {
                if e == "Account access denied" {
                    EXPIRED
                } else {
                    e
                }
            })?
        }
        other => other?,
    };
    parse(&data, s)
}

fn credits(n: f64) -> String {
    if (n - n.round()).abs() < 0.005 {
        format!("{}", n.round() as i64)
    } else {
        format!("{n:.2}")
    }
}
fn epoch(v: &Value) -> Option<DateTime<Utc>> {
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
fn first(v: &Value, keys: &[&str]) -> Option<f64> {
    keys.iter().find_map(|k| number(&v[*k]))
}
fn credit_bar(label: &str, used: f64, limit: f64, reset: Option<DateTime<Utc>>) -> UsageBar {
    let mut b = bar(label, used / limit * 100., reset);
    b.detail = Some(format!("{}/{} credits", credits(used), credits(limit)));
    b
}

fn parse(v: &Value, s: &mut ProviderSnapshot) -> Result<()> {
    let list = v["usageBreakdownList"].as_array().ok_or(INVALID)?;
    s.plan = string(&v["subscriptionInfo"]["subscriptionTitle"]).map(|t| {
        let t = t.trim();
        let t = t.strip_prefix("KIRO ").unwrap_or(t);
        let mut out = String::new();
        for (i, w) in t.split_whitespace().enumerate() {
            if i > 0 {
                out.push(' ');
            }
            let mut c = w.chars();
            if let Some(f) = c.next() {
                out.extend(f.to_uppercase());
                out.extend(c.flat_map(char::to_lowercase));
            }
        }
        out
    });
    for item in list {
        let reset = epoch(&item["nextDateReset"]).or_else(|| epoch(&v["nextDateReset"]));
        let trial = &item["freeTrialInfo"];
        if string(&trial["freeTrialStatus"]) == Some("ACTIVE") {
            if let (Some(used), Some(limit)) = (
                first(trial, &["currentUsageWithPrecision", "currentUsage"]),
                first(trial, &["usageLimitWithPrecision", "usageLimit"]).filter(|l| *l > 0.),
            ) {
                s.bars.push(credit_bar(
                    "Trial",
                    used,
                    limit,
                    epoch(&trial["freeTrialExpiry"]),
                ));
            }
        }
        let mut bonus_idx = 0usize;
        for b in item["bonuses"].as_array().into_iter().flatten() {
            if string(&b["status"]).is_some_and(|st| st != "ACTIVE") {
                continue;
            }
            if let (Some(used), Some(limit)) = (
                first(b, &["currentUsageWithPrecision", "currentUsage"]),
                first(b, &["usageLimitWithPrecision", "usageLimit"]).filter(|l| *l > 0.),
            ) {
                bonus_idx += 1;
                let base_label = string(&b["displayName"]).unwrap_or("Bonus");
                let label = if bonus_idx == 1 || base_label != "Bonus" {
                    base_label.to_owned()
                } else {
                    format!("Bonus {bonus_idx}")
                };
                s.bars.push(credit_bar(
                    &label,
                    used,
                    limit,
                    epoch(&b["expiresAt"]).or_else(|| epoch(&b["expiryDate"])),
                ));
            }
        }
        let Some(limit) =
            first(item, &["usageLimitWithPrecision", "usageLimit"]).filter(|l| *l > 0.)
        else {
            continue;
        };
        let total = first(item, &["currentUsageWithPrecision", "currentUsage"]).unwrap_or(0.);
        let over = first(item, &["currentOveragesWithPrecision", "currentOverages"]).unwrap_or(0.);
        let name = string(&item["displayNamePlural"]).unwrap_or("Credits");
        let mut b = credit_bar(name, (total - over).max(0.), limit, reset);
        if over > 0. {
            b.detail = Some(format!(
                "{} + {} extra",
                b.detail.unwrap_or_default(),
                credits(over)
            ));
        }
        s.bars.push(b);
    }
    // Monthly plan credits first, then trial/bonus pools.
    s.bars
        .sort_by_key(|b| b.label == "Trial" || b.label == "Bonus" || b.label.starts_with("Bonus "));
    if s.bars.is_empty() {
        s.note = Some("No active credit pools".into());
    }
    s.status = if !s.bars.is_empty()
        && s.bars.iter().all(|b| b.used_percent >= 100.)
        && v["overageConfiguration"]["overageStatus"] != "ENABLED"
    {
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
    fn free_plan_credits() {
        let mut s = snapshot(ProviderId::Kiro);
        parse(&json!({"nextDateReset":1798761600.0,"overageConfiguration":{"overageStatus":"DISABLED"},
            "subscriptionInfo":{"subscriptionTitle":"KIRO FREE"},
            "usageBreakdownList":[{"bonuses":[{"status":"ACTIVE","currentUsage":120,"usageLimit":500,"expiresAt":1799000000}],
              "currentOverages":0,"currentUsageWithPrecision":12.5,"displayNamePlural":"Credits",
              "freeTrialInfo":null,"nextDateReset":1798761600.0,"usageLimitWithPrecision":50.0}]}), &mut s).unwrap();
        assert_eq!(s.plan.as_deref(), Some("Free"));
        assert_eq!(s.bars[0].label, "Credits");
        assert_eq!(s.bars[0].used_percent, 25.);
        assert_eq!(s.bars[0].detail.as_deref(), Some("12.50/50 credits"));
        assert_eq!(s.bars[0].resets_at.unwrap().timestamp(), 1798761600);
        assert_eq!(s.bars[1].label, "Bonus");
        assert_eq!(s.bars[1].detail.as_deref(), Some("120/500 credits"));
        assert_eq!(s.status, ProviderStatus::Connected);
        assert!(parse(&json!({}), &mut snapshot(ProviderId::Kiro)).is_err());

        // An exhausted bonus pool does not rate-limit Kiro while monthly credits still remain,
        // and multiple unnamed bonuses get distinct animation labels.
        let mut partial = snapshot(ProviderId::Kiro);
        parse(
            &json!({
                "overageConfiguration": {"overageStatus": "DISABLED"},
                "usageBreakdownList": [{
                    "currentUsageWithPrecision": 10.0,
                    "usageLimitWithPrecision": 50.0,
                    "displayNamePlural": "Credits",
                    "bonuses": [
                        {"status": "ACTIVE", "currentUsage": 100, "usageLimit": 100},
                        {"status": "ACTIVE", "currentUsage": 20, "usageLimit": 100}
                    ]
                }]
            }),
            &mut partial,
        )
        .unwrap();
        assert_eq!(partial.status, ProviderStatus::Connected);
        assert_eq!(partial.bars[1].label, "Bonus");
        assert_eq!(partial.bars[2].label, "Bonus 2");
    }
    #[test]
    fn token_expiry() {
        let now = Utc::now();
        let t = json!({"expires_at": (now + chrono::Duration::minutes(5)).to_rfc3339()});
        assert!(fresh(&t, now));
        assert!(!fresh(&t, now + chrono::Duration::minutes(5)));
        assert!(!fresh(&Value::Null, now));
    }

    #[test]
    fn epoch_parses_seconds_millis_and_iso8601() {
        assert_eq!(epoch(&json!(1798761600.0)).unwrap().timestamp(), 1798761600);
        assert_eq!(
            epoch(&json!(1798761600000.0)).unwrap().timestamp(),
            1798761600
        );
        assert_eq!(
            epoch(&json!("2027-01-01T00:00:00Z")).unwrap().timestamp(),
            1798761600
        );
        assert!(epoch(&Value::Null).is_none());
    }
}
