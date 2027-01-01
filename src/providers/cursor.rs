use super::*;

// Cursor's dashboard session cookie combines the user's ID and the local app JWT.
fn user_id(token: &str) -> Option<String> {
    if !token
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
    {
        return None;
    }
    let mut parts = token.split('.');
    let (Some(hdr), Some(mid), Some(sig), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return None;
    };
    if hdr.is_empty() || mid.is_empty() || sig.is_empty() {
        return None;
    }
    let payload = decode_base64url(mid)?;
    let claims: Value = serde_json::from_slice(&payload).ok()?;
    let id = claims["sub"].as_str()?.rsplit('|').next()?;
    (!id.is_empty()
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b)))
    .then(|| id.to_owned())
}

type CursorDbStamp = (
    u64,
    std::time::SystemTime,
    Option<(u64, std::time::SystemTime)>,
);

enum CursorAuthCache {
    Valid {
        stamp: Option<CursorDbStamp>,
        token: String,
        user_id: String,
        fetched: Instant,
    },
    Empty {
        stamp: Option<CursorDbStamp>,
    },
    Rejected {
        stamp: Option<CursorDbStamp>,
        token: String,
        at: Instant,
    },
}

const CURSOR_AUTH_TTL: Duration = Duration::from_secs(15 * 60);
const CURSOR_REJECT_BACKOFF: Duration = Duration::from_secs(30 * 60);

static CURSOR_AUTH_CACHE: OnceLock<Mutex<Option<CursorAuthCache>>> = OnceLock::new();

pub(super) fn clear_auth_cache() {
    if let Some(lock) = CURSOR_AUTH_CACHE.get() {
        *lock.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

fn cursor_db_stamp(db: &Path) -> Option<CursorDbStamp> {
    let m = std::fs::metadata(db).ok()?;
    let mut wal_os = db.as_os_str().to_os_string();
    wal_os.push("-wal");
    let wal = std::fs::metadata(std::path::PathBuf::from(wal_os))
        .ok()
        .and_then(|wm| Some((wm.len(), wm.modified().ok()?)));
    Some((m.len(), m.modified().ok()?, wal))
}

fn load_cursor_auth(db: &Path, force_reload: bool) -> Result<Option<(String, String, bool)>> {
    let stamp = cursor_db_stamp(db);
    let lock = CURSOR_AUTH_CACHE.get_or_init(|| Mutex::new(None));
    if !force_reload {
        let guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        match guard.as_ref() {
            Some(CursorAuthCache::Valid {
                stamp: cached_stamp,
                token,
                user_id,
                fetched,
            }) if *cached_stamp == stamp && fetched.elapsed() < CURSOR_AUTH_TTL => {
                return Ok(Some((token.clone(), user_id.clone(), true)));
            }
            Some(CursorAuthCache::Empty {
                stamp: cached_stamp,
            }) if *cached_stamp == stamp => {
                return Ok(None);
            }
            Some(CursorAuthCache::Rejected {
                stamp: cached_stamp,
                at,
                ..
            }) if *cached_stamp == stamp && at.elapsed() < CURSOR_REJECT_BACKOFF => {
                return Err(EXPIRED);
            }
            _ => {}
        }
    }
    let raw_token = sqlite::query_one(
        db,
        "SELECT coalesce((SELECT value FROM ItemTable WHERE key='cursorAuth/accessToken'), '')",
    )
    .ok_or("Cursor usage database unavailable")?;
    if raw_token.trim().is_empty() {
        *lock.lock().unwrap_or_else(|e| e.into_inner()) = Some(CursorAuthCache::Empty { stamp });
        return Ok(None);
    }
    let token = balance::clean_token(&raw_token).ok_or("Invalid Cursor session")?;
    let id = user_id(token).ok_or("Invalid Cursor session")?;
    {
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        if !force_reload {
            if let Some(CursorAuthCache::Rejected {
                token: prev,
                at,
                stamp: cached_stamp,
            }) = guard.as_mut()
            {
                if prev == token && at.elapsed() < CURSOR_REJECT_BACKOFF {
                    // Unrelated state.vscdb/-wal writes changed the stamp, but the rejected token is unchanged.
                    *cached_stamp = stamp;
                    return Err(EXPIRED);
                }
            }
        }
        *guard = Some(CursorAuthCache::Valid {
            stamp,
            token: token.to_owned(),
            user_id: id.clone(),
            fetched: Instant::now(),
        });
    }
    Ok(Some((token.to_owned(), id, false)))
}

pub(super) fn fetch(a: &Agent, s: &mut ProviderSnapshot) -> Result<()> {
    let Some(root) = crate::win_util::config_dir() else {
        return Ok(());
    };
    let db = root.join("Cursor/User/globalStorage/state.vscdb");
    if !db.is_file() {
        return Ok(());
    }
    let Some((mut token, mut id, from_cache)) = load_cursor_auth(&db, false)? else {
        return Ok(());
    };
    let call_summary = |token: &str, id: &str| {
        let cookie = format!("WorkosCursorSessionToken={id}%3A%3A{token}");
        balance::bounded_response(
            a.get("https://cursor.com/api/usage-summary")
                .set("Cookie", &cookie)
                .set(
                    "User-Agent",
                    concat!("Hoversage/", env!("CARGO_PKG_VERSION")),
                )
                .set("Accept", "application/json")
                .call(),
        )
    };
    let mut summary_res = call_summary(&token, &id);
    if matches!(summary_res, Err("Account access denied")) && from_cache {
        // Retry once with a freshly loaded token from state.vscdb in case Cursor rotated it.
        match load_cursor_auth(&db, true) {
            Ok(Some((fresh_tok, fresh_id, _))) if fresh_tok != token => {
                token = fresh_tok;
                id = fresh_id;
                summary_res = call_summary(&token, &id);
            }
            Ok(None) => return Ok(()),
            _ => {}
        }
    }
    let summary = summary_res.map_err(|e| {
        if e == "Account access denied" {
            let lock = CURSOR_AUTH_CACHE.get_or_init(|| Mutex::new(None));
            *lock.lock().unwrap_or_else(|e| e.into_inner()) = Some(CursorAuthCache::Rejected {
                stamp: cursor_db_stamp(&db),
                token: token.clone(),
                at: Instant::now(),
            });
            EXPIRED
        } else {
            e
        }
    })?;
    let cookie = format!("WorkosCursorSessionToken={id}%3A%3A{token}");
    let get = |req: http::Request| {
        balance::bounded_response(
            req.set("Cookie", &cookie)
                .set(
                    "User-Agent",
                    concat!("Hoversage/", env!("CARGO_PKG_VERSION")),
                )
                .set("Accept", "application/json")
                .call(),
        )
    };
    parse_summary(s, &summary);
    if !s.bars.iter().any(|b| b.label != "On-demand") && summary["isUnlimited"] != true {
        let legacy = get(a.get("https://cursor.com/api/usage").query("user", &id));
        match legacy {
            Ok(v) => parse_requests(s, &v, parse_reset(&summary["billingCycleEnd"])),
            Err(err) if s.plan.is_none() => {
                return Err(if err == "Account access denied" {
                    EXPIRED
                } else {
                    err
                });
            }
            _ => {}
        }
    }
    if s.bars.is_empty() && s.plan.is_none() {
        return Err(INVALID);
    }
    s.status = if is_rate_limited(s, &summary) {
        ProviderStatus::RateLimited
    } else {
        ProviderStatus::Connected
    };
    Ok(())
}

fn is_rate_limited(s: &ProviderSnapshot, summary: &Value) -> bool {
    !s.bars.is_empty()
        && summary["isUnlimited"] != true
        && !has_uncapped_on_demand(summary)
        && s.bars.iter().all(|b| b.used_percent >= 100.0)
}

fn has_uncapped_on_demand(summary: &Value) -> bool {
    let od = &summary["individualUsage"]["onDemand"];
    od["enabled"] == true && number(&od["limit"]).is_none_or(|l| l <= 0.0)
}

fn parse_reset(v: &Value) -> Option<DateTime<Utc>> {
    epoch(v).or_else(|| {
        chrono::NaiveDate::parse_from_str(v.as_str()?.trim(), "%Y-%m-%d")
            .ok()?
            .and_hms_opt(0, 0, 0)
            .map(|dt| dt.and_utc())
    })
}

fn format_plan(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "free" => "Free".into(),
        "free_trial" | "free-trial" => "Free Trial".into(),
        "pro" => "Pro".into(),
        "pro_plus" | "pro-plus" | "pro+" => "Pro+".into(),
        "ultra" => "Ultra".into(),
        "business" => "Business".into(),
        "enterprise" => "Enterprise".into(),
        _ => title_case(&raw.trim().replace(['_', '-'], " ")),
    }
}

fn parse_summary(s: &mut ProviderSnapshot, v: &Value) {
    s.plan = [&v["membershipType"], &v["plan"]]
        .into_iter()
        .find_map(string)
        .filter(|p| {
            p.len() <= 32
                && p.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b" -_+".contains(&b))
        })
        .map(format_plan);
    let reset = parse_reset(&v["billingCycleEnd"]);
    for (field, label) in [
        ("plan", "Included credits"),
        ("overall", "Personal cap"),
        ("onDemand", "On-demand"),
    ] {
        let bucket = &v["individualUsage"][field];
        if bucket["enabled"] == false {
            continue;
        }
        let amount = number(&bucket["used"])
            .map(|u| u.max(0.0))
            .zip(number(&bucket["limit"]).filter(|v| *v > 0.0));
        let pct = number(&bucket["totalPercentUsed"])
            .or_else(|| amount.map(|(used, limit)| used / limit * 100.0));
        if let Some(pct) = pct {
            let mut b = bar(label, pct, reset);
            b.detail = amount.map(|(used, limit)| {
                let u = balance::clean_zero(used / 100.0);
                let l = balance::clean_zero(limit / 100.0);
                format!("${u:.2} / ${l:.2}")
            });
            s.bars.push(b);
        }
    }
    if s.bars.is_empty() && v["isUnlimited"] == true {
        s.note = Some("Unlimited plan".into());
    }
}

fn parse_requests(s: &mut ProviderSnapshot, v: &Value, reset: Option<DateTime<Utc>>) {
    let d = &v["gpt-4"];
    let used = number(&d["numRequestsTotal"])
        .or_else(|| number(&d["numRequests"]))
        .map(|u| u.max(0.0));
    if let (Some(used), Some(limit)) = (used, number(&d["maxRequestUsage"]).filter(|n| *n > 0.0)) {
        let mut b = bar("Requests", used / limit * 100.0, reset);
        let u = balance::clean_zero(used);
        let l = balance::clean_zero(limit);
        b.detail = Some(format!("{u:.0} / {l:.0}"));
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
        assert_eq!(s.plan.as_deref(), Some("Pro"));
        assert_eq!(s.bars.len(), 1);
        assert_eq!(s.bars[0].used_percent, 25.);
        assert_eq!(s.bars[0].detail.as_deref(), Some("$5.00 / $20.00"));
        parse_requests(
            &mut s,
            &json!({"gpt-4":{"numRequests":1,"numRequestsTotal":50,"maxRequestUsage":500}}),
            None,
        );
        assert_eq!(s.bars[1].used_percent, 10.);

        let mut unlimited = snapshot(ProviderId::Cursor);
        parse_summary(
            &mut unlimited,
            &json!({"membershipType":"pro_plus","isUnlimited":true}),
        );
        assert_eq!(unlimited.plan.as_deref(), Some("Pro+"));
        assert_eq!(unlimited.note.as_deref(), Some("Unlimited plan"));
    }

    #[test]
    fn accepts_only_cookie_safe_subjects_and_tokens() {
        let jwt = |id| format!("h.{}.s", encode_base64url(json!({"sub":id}).to_string()));
        assert_eq!(user_id(&jwt("auth0|user_123")).as_deref(), Some("user_123"));
        assert!(user_id(&jwt("a;b")).is_none());
        assert!(user_id(&(jwt("abc") + ";")).is_none());
        assert!(user_id(&format!("h.{}", encode_base64url(json!({"sub":"u"}).to_string()))).is_none());
        assert!(user_id(&format!("{}.x", jwt("u"))).is_none());
    }

    #[test]
    fn clamps_negative_credits_and_handles_numeric_strings() {
        let mut s = snapshot(ProviderId::Cursor);
        parse_summary(
            &mut s,
            &json!({
                "membershipType": "team_starter",
                "individualUsage": {
                    "plan": {"used": -0.2, "limit": 2000}
                }
            }),
        );
        assert_eq!(s.plan.as_deref(), Some("Team Starter"));
        assert_eq!(s.bars[0].used_percent, 0.0);
        assert_eq!(s.bars[0].detail.as_deref(), Some("$0.00 / $20.00"));

        parse_requests(
            &mut s,
            &json!({"gpt-4":{"numRequestsTotal":"25","maxRequestUsage":"100"}}),
            None,
        );
        assert_eq!(s.bars[1].used_percent, 25.0);
        assert_eq!(s.bars[1].detail.as_deref(), Some("25 / 100"));
    }

    #[test]
    fn formats_hyphenated_plans_parses_epoch_reset_and_respects_uncapped_ondemand() {
        let mut s = snapshot(ProviderId::Cursor);
        let summary = json!({
            "membershipType": "pro-plus",
            "billingCycleEnd": 1798761600_i64,
            "individualUsage": {
                "plan": {"used": 2000, "limit": 2000},
                "onDemand": {"enabled": true, "used": 125}
            }
        });
        parse_summary(&mut s, &summary);
        assert_eq!(s.plan.as_deref(), Some("Pro+"));
        assert_eq!(s.bars[0].resets_at.unwrap().timestamp(), 1798761600);
        assert!(!is_rate_limited(&s, &summary));

        assert_eq!(format_plan("free-trial"), "Free Trial");
        assert_eq!(format_plan("team-enterprise"), "Team Enterprise");
    }
}
