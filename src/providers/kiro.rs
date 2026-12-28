use super::*;
use std::{
    path::PathBuf,
    process::{Command, Stdio},
    time::Instant,
};

fn dir() -> Option<PathBuf> {
    Some(crate::win_util::data_local_dir()?.join("Kiro-Cli"))
}

fn token(db: &Path) -> Option<Value> {
    if !db.is_file() {
        return None;
    }
    let now = Utc::now();
    let mut fallback = None;
    for k in ["kirocli:social:token", "kirocli:odic:token"] {
        let Some(raw) = sqlite::query_one(db, &format!("select value from auth_kv where key='{k}'"))
        else {
            continue;
        };
        let Ok(v) = serde_json::from_str::<Value>(&raw) else {
            continue;
        };
        let has_access = string(&v["access_token"])
            .and_then(balance::clean_token)
            .is_some();
        if has_access && fresh(&v, now) {
            return Some(v);
        }
        if fallback.is_none()
            && (has_access
                || string(&v["refresh_token"]).is_some()
                || epoch(&v["expires_at"]).is_some())
        {
            fallback = Some(v);
        }
    }
    fallback
}

fn fresh(t: &Value, now: DateTime<Utc>) -> bool {
    epoch(&t["expires_at"]).is_some_and(|e| e - now > chrono::Duration::seconds(60))
}

fn aws_region(arn: Option<&str>) -> &str {
    arn.and_then(|a| a.split(':').nth(3))
        .filter(|r| {
            !r.is_empty()
                && r.len() <= 32
                && !r.starts_with('-')
                && !r.ends_with('-')
                && r.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
        .unwrap_or("us-east-1")
}

/// At most every 30 minutes, so a dead login does not spawn kiro-cli each poll.
static LAST_REFRESH: std::sync::Mutex<Option<Instant>> = std::sync::Mutex::new(None);

pub(super) fn clear_backoff() {
    *LAST_REFRESH.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

fn kiro_exe_candidates(
    dir: &Path,
    home: Option<&Path>,
    env_fn: impl Fn(&str) -> Option<std::ffi::OsString>,
) -> Vec<PathBuf> {
    let mut candidates = vec![dir.join("kiro-cli.exe")];
    let mut push = |p: PathBuf| {
        if !candidates.contains(&p) {
            candidates.push(p);
        }
    };
    if let Some(path) = env_fn("PATH").filter(|v| !v.is_empty()) {
        for pdir in std::env::split_paths(&path).filter(|d| t3::is_safe_local_path(d)) {
            push(pdir.join("kiro-cli.exe"));
        }
    }
    if let Some(h) = home {
        push(h.join(".cargo/bin/kiro-cli.exe"));
    }
    if let Some(scoop) = env_fn("SCOOP")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .filter(|p| t3::is_safe_local_path(p))
        .or_else(|| home.map(|h| h.join("scoop")))
    {
        push(scoop.join("shims/kiro-cli.exe"));
    }
    candidates
}

fn find_kiro_exe(dir: &Path) -> Option<PathBuf> {
    let home = crate::win_util::home_dir();
    kiro_exe_candidates(dir, home.as_deref(), |k| std::env::var_os(k))
        .into_iter()
        .find(|p| p.is_file())
}

/// Let kiro-cli refresh its own expired login (it owns and rewrites the token).
/// Returns `true` if `kiro-cli` ran and exited cleanly; records a 30-minute backoff on failure.
fn refresh(dir: &Path) -> bool {
    {
        let last = LAST_REFRESH.lock().unwrap_or_else(|e| e.into_inner());
        if last.is_some_and(|t| t.elapsed() < Duration::from_secs(30 * 60)) {
            return false;
        }
    }
    let Some(exe) = find_kiro_exe(dir) else {
        *LAST_REFRESH.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
        return false;
    };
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
        *LAST_REFRESH.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
        return false;
    };
    let job = super::antigravity::kill_on_close(&child);
    let mut exit_ok = false;
    let mut finished = false;
    {
        #[cfg(windows)]
        let signaled = {
            use std::os::windows::io::AsRawHandle;
            use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
            use windows::Win32::System::Threading::WaitForSingleObject;
            unsafe { WaitForSingleObject(HANDLE(child.as_raw_handle()), 15_000) == WAIT_OBJECT_0 }
        };
        #[cfg(not(windows))]
        let signaled = true;
        if signaled {
            if let Ok(status) = child.wait() {
                finished = true;
                exit_ok = status.success();
            }
        }
    }
    if let Some(handle) = job {
        unsafe {
            let _ = windows::Win32::Foundation::CloseHandle(handle);
        }
    }
    if !finished {
        let _ = child.kill();
        let _ = child.wait();
    }
    if !exit_ok {
        *LAST_REFRESH.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
    }
    exit_ok
}

fn mark_refresh_failed() {
    *LAST_REFRESH.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
}

fn clear_refresh_backoff() {
    *LAST_REFRESH.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

pub(super) fn fetch(a: &Agent, _home: &Path, s: &mut ProviderSnapshot) -> Result<()> {
    let Some(dir) = dir() else { return Ok(()) };
    let db = dir.join("data.sqlite3");
    let Some(mut t) = token(&db) else {
        return Ok(());
    };
    if !fresh(&t, Utc::now()) {
        if refresh(&dir) {
            t = token(&db).ok_or_else(|| {
                mark_refresh_failed();
                EXPIRED
            })?;
            if !fresh(&t, Utc::now()) {
                mark_refresh_failed();
                return Err(EXPIRED);
            }
            clear_refresh_backoff();
        } else {
            return Err(EXPIRED);
        }
    }
    let access = string(&t["access_token"])
        .and_then(balance::clean_token)
        .ok_or(EXPIRED)?;
    let arn = string(&t["profile_arn"])
        .and_then(balance::clean_token)
        .map(str::to_owned)
        .or_else(|| {
            let raw = sqlite::query_one(
                &db,
                "select value from state where key='api.codewhisperer.profile'",
            )?;
            let parsed = serde_json::from_str::<Value>(&raw).ok()?;
            string(&parsed["arn"])
                .and_then(balance::clean_token)
                .map(str::to_owned)
        });
    let region = aws_region(arn.as_deref());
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
        balance::bounded_response(req.call())
    };
    let data = match call_api(access) {
        Err("Account access denied") => {
            if !refresh(&dir) {
                return Err(EXPIRED);
            }
            let refreshed = token(&db).ok_or_else(|| {
                mark_refresh_failed();
                EXPIRED
            })?;
            let new_access = string(&refreshed["access_token"])
                .and_then(balance::clean_token)
                .ok_or_else(|| {
                    mark_refresh_failed();
                    EXPIRED
                })?;
            if new_access == access {
                mark_refresh_failed();
                return Err(EXPIRED);
            }
            let res = call_api(new_access).map_err(|e| {
                if e == "Account access denied" {
                    mark_refresh_failed();
                    EXPIRED
                } else {
                    e
                }
            })?;
            clear_refresh_backoff();
            res
        }
        other => other?,
    };
    parse(&data, s)
}

fn credits(n: f64) -> String {
    if !n.is_finite() || n.abs() < 0.005 {
        return "0".into();
    }
    if (n - n.round()).abs() < 0.005 && n.abs() <= 9e15 {
        format!("{:.0}", n.round())
    } else {
        format!("{n:.2}")
    }
}
fn first(v: &Value, keys: &[&str]) -> Option<f64> {
    keys.iter().find_map(|k| number(&v[*k]))
}
fn credit_bar(label: &str, used: f64, limit: f64, reset: Option<DateTime<Utc>>) -> UsageBar {
    let used = used.max(0.0);
    let mut b = bar(label, used / limit * 100., reset);
    b.detail = Some(format!("{}/{} credits", credits(used), credits(limit)));
    b
}

fn parse(v: &Value, s: &mut ProviderSnapshot) -> Result<()> {
    let list = v["usageBreakdownList"].as_array().ok_or(INVALID)?;
    s.plan = string(&v["subscriptionInfo"]["subscriptionTitle"])
        .filter(|t| t.len() <= 48 && t.chars().all(|c| !c.is_control()))
        .map(|t| {
            let normalized = t.trim().replace('_', " ");
            let stripped = normalized
                .strip_prefix("KIRO ")
                .or_else(|| normalized.strip_prefix("Kiro "))
                .or_else(|| normalized.strip_prefix("kiro "))
                .unwrap_or(&normalized);
            title_case(stripped)
        });
    let mut main_bars: Vec<UsageBar> = Vec::new();
    let mut extra_bars: Vec<UsageBar> = Vec::new();
    let mut bonus_idx = 0usize;
    for item in list {
        let reset = epoch(&item["nextDateReset"]).or_else(|| epoch(&v["nextDateReset"]));
        let trial = &item["freeTrialInfo"];
        if string(&trial["freeTrialStatus"]) == Some("ACTIVE") {
            if let (Some(used), Some(limit)) = (
                first(trial, &["currentUsageWithPrecision", "currentUsage"]),
                first(trial, &["usageLimitWithPrecision", "usageLimit"]).filter(|l| *l > 0.),
            ) {
                let label = if extra_bars.iter().any(|b| b.label == "Trial") {
                    format!("Trial #{}", extra_bars.len() + 1)
                } else {
                    "Trial".to_owned()
                };
                extra_bars.push(credit_bar(
                    &label,
                    used,
                    limit,
                    epoch(&trial["freeTrialExpiry"]),
                ));
            }
        }
        for b in item["bonuses"].as_array().into_iter().flatten() {
            if string(&b["status"]).is_some_and(|st| st != "ACTIVE") {
                continue;
            }
            if let (Some(used), Some(limit)) = (
                first(b, &["currentUsageWithPrecision", "currentUsage"]),
                first(b, &["usageLimitWithPrecision", "usageLimit"]).filter(|l| *l > 0.),
            ) {
                bonus_idx += 1;
                let base_label = string(&b["displayName"])
                    .map(str::trim)
                    .filter(|l| !l.is_empty() && l.len() <= 48 && !l.chars().any(char::is_control))
                    .unwrap_or("Bonus");
                let mut label = if bonus_idx == 1 || base_label != "Bonus" {
                    base_label.to_owned()
                } else {
                    format!("Bonus {bonus_idx}")
                };
                if main_bars
                    .iter()
                    .chain(extra_bars.iter())
                    .any(|existing| existing.label == label)
                {
                    label = format!("{base_label} {bonus_idx}");
                }
                extra_bars.push(credit_bar(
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
        let total = first(item, &["currentUsageWithPrecision", "currentUsage"])
            .unwrap_or(0.)
            .max(0.);
        let over = first(item, &["currentOveragesWithPrecision", "currentOverages"])
            .unwrap_or(0.)
            .max(0.);
        let base_name = string(&item["displayNamePlural"])
            .map(str::trim)
            .filter(|l| !l.is_empty() && l.len() <= 48 && !l.chars().any(char::is_control))
            .unwrap_or("Credits");
        let name = if main_bars.iter().any(|b| b.label == base_name) {
            format!("{base_name} #{}", main_bars.len() + 1)
        } else {
            base_name.to_owned()
        };
        let mut b = credit_bar(&name, (total - over).max(0.), limit, reset);
        if over >= 0.005 {
            b.detail = Some(format!(
                "{} + {} extra",
                b.detail.unwrap_or_default(),
                credits(over)
            ));
        }
        main_bars.push(b);
    }
    // Monthly plan credits first, then trial/bonus pools.
    main_bars.extend(extra_bars);
    s.bars = main_bars;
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

    #[test]
    fn credits_clamping_region_validation_and_custom_bonus_ordering() {
        assert_eq!(credits(-0.0), "0");
        assert_eq!(credits(-0.001), "0");
        assert_eq!(credits(f64::NAN), "0");
        assert_eq!(credits(f64::INFINITY), "0");
        assert_eq!(credits(1e20), "100000000000000000000.00");

        assert_eq!(aws_region(Some("arn:aws:q:eu-west-1:123:profile/a")), "eu-west-1");
        assert_eq!(aws_region(Some("arn:aws:q:us-east-1.evil.com:123:p")), "us-east-1");
        assert_eq!(aws_region(Some("arn:aws:q:-bad-:123:p")), "us-east-1");

        let mut s = snapshot(ProviderId::Kiro);
        parse(
            &json!({
                "usageBreakdownList": [
                    {
                        "displayNamePlural": "Credits",
                        "currentUsageWithPrecision": 10.0,
                        "currentOveragesWithPrecision": 0.001,
                        "usageLimitWithPrecision": 50.0,
                        "bonuses": [
                            {"status": "ACTIVE", "displayName": "Welcome Gift", "currentUsage": -2.0, "usageLimit": 100.0}
                        ]
                    },
                    {
                        "displayNamePlural": "Credits",
                        "currentUsageWithPrecision": 5.0,
                        "usageLimitWithPrecision": 25.0,
                        "bonuses": [
                            {"status": "ACTIVE", "currentUsage": 1.0, "usageLimit": 10.0}
                        ]
                    }
                ]
            }),
            &mut s,
        )
        .unwrap();
        assert_eq!(s.bars[0].label, "Credits");
        assert_eq!(s.bars[0].detail.as_deref(), Some("10/50 credits"));
        assert_eq!(s.bars[1].label, "Credits #2");
        assert_eq!(s.bars[2].label, "Welcome Gift");
        assert_eq!(s.bars[2].used_percent, 0.0);
        assert_eq!(s.bars[2].detail.as_deref(), Some("0/100 credits"));
        assert_eq!(s.bars[3].label, "Bonus 2");
    }

    #[test]
    fn formats_mixed_case_plans_and_discovers_windows_cli_fallbacks() {
        let mut s = snapshot(ProviderId::Kiro);
        parse(
            &json!({
                "subscriptionInfo": {"subscriptionTitle": "Kiro_Pro_Plus"},
                "usageBreakdownList": []
            }),
            &mut s,
        )
        .unwrap();
        assert_eq!(s.plan.as_deref(), Some("Pro Plus"));
        assert_eq!(s.note.as_deref(), Some("No active credit pools"));

        let cands = kiro_exe_candidates(
            Path::new(r"C:\Users\u\AppData\Local\Kiro-Cli"),
            Some(Path::new(r"C:\Users\u")),
            |k| match k {
                "PATH" => Some(r"C:\Tools\bin".into()),
                "SCOOP" => Some(r"D:\Scoop".into()),
                _ => None,
            },
        );
        assert_eq!(
            cands[0],
            PathBuf::from(r"C:\Users\u\AppData\Local\Kiro-Cli\kiro-cli.exe")
        );
        assert!(cands.contains(&PathBuf::from(r"C:\Tools\bin\kiro-cli.exe")));
        assert!(cands.contains(&PathBuf::from(r"C:\Users\u\.cargo/bin/kiro-cli.exe")));
        assert!(cands.contains(&PathBuf::from(r"D:\Scoop\shims/kiro-cli.exe")));
    }
}
