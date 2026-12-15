use super::*;
use chrono::NaiveDate;
use std::{
    env,
    path::PathBuf,
    process::{Command, Stdio},
    time::Instant,
};

fn stored_token(v: &Value) -> Option<&str> {
    v.as_object()?
        .iter()
        .filter(|(host, _)| host.split(':').next() == Some("github.com"))
        .find_map(|(_, entry)| string(&entry["oauth_token"]))
}
fn token(home: &Path) -> Option<String> {
    for key in ["GITHUB_TOKEN", "GH_TOKEN"] {
        if let Ok(value) = env::var(key) {
            let trimmed = value.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_owned());
            }
        }
    }
    let dirs = [
        env::var_os("APPDATA").map(|p| PathBuf::from(p).join("GitHub Copilot")),
        env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("github-copilot")),
        Some(home.join(".config/github-copilot")),
    ];
    for dir in dirs.into_iter().flatten() {
        for file in ["apps.json", "hosts.json"] {
            if let Some(value) = read(&dir.join(file)).as_ref().and_then(stored_token) {
                return Some(value.into());
            }
        }
    }
    let mut cmd = Command::new("gh");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let mut child = cmd
        .args(["auth", "token", "--hostname", "github.com"])
        .env("GH_PROMPT_DISABLED", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(25));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    let output = child.wait_with_output().ok()?;
    if !output.status.success() {
        return None;
    }
    let value = std::str::from_utf8(&output.stdout).ok()?.trim();
    (!value.is_empty()).then(|| value.to_owned())
}
pub(super) fn fetch(a: &Agent, home: &Path, s: &mut ProviderSnapshot) -> Result<()> {
    let Some(token) = token(home) else {
        return Ok(());
    };
    let data = response(
        auth(
            a.get("https://api.github.com/copilot_internal/user"),
            &token,
            concat!("Hoversage/", env!("CARGO_PKG_VERSION")),
        )
        .call(),
    )?;
    parse(&data, s)
}
fn parse(v: &Value, s: &mut ProviderSnapshot) -> Result<()> {
    s.plan = [&v["access_type_sku"], &v["copilot_plan"]]
        .into_iter()
        .filter_map(string)
        .find_map(|p| {
            let p = p.to_ascii_lowercase();
            if p.contains("free") {
                Some("Free")
            } else if p.contains("enterprise") {
                Some("Enterprise")
            } else if p.contains("business") {
                Some("Business")
            } else if p.contains("pro_plus") {
                Some("Pro+")
            } else if p.contains("individual") || p == "pro" {
                Some("Pro")
            } else {
                None
            }
        })
        .map(str::to_owned);
    let reset = [&v["quota_reset_date_utc"], &v["quota_reset_date"]]
        .into_iter()
        .find_map(|v| {
            date(v).or_else(|| {
                Some(
                    NaiveDate::parse_from_str(v.as_str()?, "%Y-%m-%d")
                        .ok()?
                        .and_hms_opt(0, 0, 0)?
                        .and_utc(),
                )
            })
        });
    let quotas = v["quota_snapshots"].as_object().ok_or(INVALID)?;
    for (key, label) in [
        ("premium_interactions", "Premium"),
        ("chat", "Chat"),
        ("completions", "Completions"),
    ] {
        let Some(q) = quotas.get(key) else { continue };
        if q["has_quota"] != true || q["unlimited"] == true {
            continue;
        }
        let Some(entitlement) = q["entitlement"].as_u64().filter(|n| *n > 0) else {
            continue;
        };
        let Some(p) = number(&q["percent_remaining"]) else {
            continue;
        };
        let mut b = bar(label, 100. - p, reset);
        b.detail = q["remaining"]
            .as_u64()
            .map(|r| format!("{r}/{entitlement} left"));
        s.bars.push(b);
    }
    if s.bars.is_empty() && !quotas.is_empty() && quotas.values().any(|q| q["unlimited"] == true) {
        let mut b = bar("Copilot", 0., reset);
        b.detail = Some("Unlimited".into());
        s.bars.push(b);
    } else if s.bars.is_empty() {
        if quotas.is_empty() {
            return Err(INVALID);
        }
        s.note = Some("No active quota limits".into());
    }
    s.status = ProviderStatus::Connected;
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn quotas_and_date_only() {
        let mut s = snapshot(ProviderId::Copilot);
        parse(&json!({"access_type_sku":"free_limited_copilot","quota_reset_date":"2026-12-01","quota_snapshots":{"premium_interactions":{"has_quota":true,"entitlement":20,"remaining":5,"percent_remaining":25},"chat":{"unlimited":true},"completions":{"has_quota":false}}}),&mut s).unwrap();
        assert_eq!(s.plan.as_deref(), Some("Free"));
        assert_eq!(s.bars.len(), 1);
        assert_eq!(s.bars[0].used_percent, 75.);
        assert_eq!(s.bars[0].detail.as_deref(), Some("5/20 left"));
        assert!(s.bars[0].resets_at.is_some());
    }
    #[test]
    fn unlimited_and_host_selection() {
        let mut s = snapshot(ProviderId::Copilot);
        parse(
            &json!({"quota_snapshots":{"chat":{"unlimited":true}}}),
            &mut s,
        )
        .unwrap();
        assert_eq!(s.bars[0].detail.as_deref(), Some("Unlimited"));
        assert_eq!(
            stored_token(
                &json!({"elsewhere":{"oauth_token":"other"},"github.com:app":{"oauth_token":"fixture"}})
            ),
            Some("fixture")
        );
        assert!(stored_token(&json!({})).is_none());
    }
}
