use super::*;

fn settings(home: &Path) -> Option<Value> {
    let dir = std::env::var_os("CLINE_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| home.join(".cline"));
    read(&dir.join("data/settings/providers.json"))
}

pub(super) fn fetch(a: &Agent, home: &Path, s: &mut ProviderSnapshot) -> Result<()> {
    let real_home = dirs::home_dir().is_some_and(|h| h == home);
    let Some(v) = settings(home) else {
        return if real_home {
            roo::fetch_extension("saoudrizwan.claude-dev", "Cline", s)
        } else {
            Ok(())
        };
    };
    let login = &v["providers"]["cline"]["settings"]["auth"];
    let Some(token) = string(&login["accessToken"]) else {
        return if real_home {
            roo::fetch_extension("saoudrizwan.claude-dev", "Cline", s)
        } else {
            Ok(())
        };
    };
    // The Cline app refreshes its own login; an expired token means Cline has not run since.
    if number(&login["expiresAt"])
        .is_some_and(|ms| ms <= (Utc::now().timestamp_millis() + 30_000) as f64)
    {
        return Err(EXPIRED);
    }
    let user = [
        &login["metadata"]["userInfo"]["clineUserId"],
        &login["accountId"],
    ]
    .into_iter()
    .find_map(string)
    .filter(|u| {
        u.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    })
    .ok_or(INVALID)?;
    let token = if token.starts_with("workos:") {
        token.to_owned()
    } else {
        format!("workos:{token}")
    };
    let data = response(
        auth(
            a.get(&format!(
                "https://api.cline.bot/api/v1/users/{user}/balance"
            )),
            &token,
            "Hoversage",
        )
        .call(),
    )
    .map_err(|e| {
        if e == "Account access denied" {
            EXPIRED
        } else {
            e
        }
    })?;
    parse(&data, s)?;
    if real_home {
        let _ = roo::fetch_extension("saoudrizwan.claude-dev", "Cline", s);
    }
    Ok(())
}

fn parse(v: &Value, s: &mut ProviderSnapshot) -> Result<()> {
    // Same scale as the Cline app: balance / 100 / 10_000 = USD.
    let raw = number(&v["data"]["balance"]).ok_or(INVALID)?;
    s.badge = Some(format!("${:.2} credits", raw / 1_000_000.));
    s.note = Some("Pay-as-you-go balance".into());
    s.status = ProviderStatus::Connected;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn balance_in_dollars() {
        let mut s = snapshot(ProviderId::Cline);
        parse(
            &json!({"data":{"balance":12_345_678},"success":true}),
            &mut s,
        )
        .unwrap();
        assert_eq!(s.badge.as_deref(), Some("$12.35 credits"));
        let mut s = snapshot(ProviderId::Cline);
        parse(&json!({"data":{"balance":0}}), &mut s).unwrap();
        assert_eq!(s.badge.as_deref(), Some("$0.00 credits"));
        assert!(parse(&json!({"data":null}), &mut snapshot(ProviderId::Cline)).is_err());
    }
}
