mod antigravity;
mod claude;
mod cline;
mod codex;
mod copilot;
mod gemini;
mod kiro;
mod localdb;
mod logs;
mod sqlite;
mod vibe;

use crate::types::*;
use chrono::{DateTime, Utc};
use serde_json::Value;
use std::{
    collections::HashMap,
    fs::File,
    path::Path,
    sync::{Mutex, OnceLock},
    time::Duration,
};
use ureq::Agent;

type Result<T> = std::result::Result<T, &'static str>;
const INVALID: &str = "Unrecognized usage response";
/// The provider's own app owns the login and refreshes it the next time it runs.
const EXPIRED: &str = "Sign-in expired";

fn agent() -> Agent {
    ureq::AgentBuilder::new()
        .redirects(0)
        .timeout_connect(Duration::from_secs(5))
        .timeout_read(Duration::from_secs(8))
        .timeout(Duration::from_secs(15))
        .build()
}

fn response(r: std::result::Result<ureq::Response, ureq::Error>) -> Result<Value> {
    let r = r.map_err(|err| match err {
        ureq::Error::Status(401 | 403, _) => "Account access denied",
        ureq::Error::Status(429, _) => "Too many requests",
        _ => "Usage service unavailable",
    })?;
    if !(200..300).contains(&r.status()) {
        return Err("Usage service unavailable");
    }
    r.into_json().map_err(|_| INVALID)
}

fn auth(req: ureq::Request, token: &str, user_agent: &str) -> ureq::Request {
    req.set("Authorization", &format!("Bearer {token}"))
        .set("User-Agent", user_agent)
        .set("Accept", "application/json")
}

fn read(path: &Path) -> Option<Value> {
    serde_json::from_reader(std::io::BufReader::new(File::open(path).ok()?)).ok()
}
fn string(v: &Value) -> Option<&str> {
    v.as_str().filter(|s| !s.trim().is_empty())
}
fn number(v: &Value) -> Option<f64> {
    v.as_f64()
        .or_else(|| v.as_str()?.parse().ok())
        .filter(|n| n.is_finite())
}
fn date(v: &Value) -> Option<DateTime<Utc>> {
    v.as_str()?.parse().ok()
}
fn bar(label: &str, used: f64, resets_at: Option<DateTime<Utc>>) -> UsageBar {
    UsageBar {
        label: label.into(),
        used_percent: used.clamp(0., 100.),
        resets_at,
        detail: None,
    }
}
fn snapshot(id: ProviderId) -> ProviderSnapshot {
    ProviderSnapshot {
        id,
        name: id.display_name().into(),
        status: ProviderStatus::NotDetected,
        plan: None,
        badge: None,
        bars: vec![],
        local_tokens: None,
        note: None,
        fetched_at: Utc::now(),
    }
}

fn probe(id: ProviderId, a: &Agent, home: &Path) -> ProviderSnapshot {
    let mut s = snapshot(id);
    let result = match id {
        ProviderId::Claude => claude::fetch(a, home, &mut s),
        ProviderId::Codex => codex::fetch(a, home, &mut s),
        ProviderId::Antigravity => antigravity::fetch(a, home, &mut s),
        ProviderId::Copilot => copilot::fetch(a, home, &mut s),
        ProviderId::GeminiCli => gemini::fetch(a, home, &mut s),
        ProviderId::Kiro => kiro::fetch(a, home, &mut s),
        ProviderId::Cline => cline::fetch(a, home, &mut s),
        ProviderId::MistralVibe => vibe::fetch(a, home, &mut s),
        ProviderId::OpenCode => localdb::fetch(home, "opencode", &mut s),
        ProviderId::Kilo => localdb::fetch(home, "kilo", &mut s),
    };
    if let Err(msg) = result {
        s.status = ProviderStatus::Error;
        s.note = Some(msg.into());
    }
    // Persisted (usage numbers only, never tokens) so a restart during an outage still shows data.
    let file = dirs::config_dir().map(|d| d.join("Hoversage").join("last_good.json"));
    let mut cache = LAST_GOOD
        .get_or_init(|| {
            Mutex::new(
                file.as_ref()
                    .and_then(|f| read(f))
                    .map(|v| load_cache(&v))
                    .unwrap_or_default(),
            )
        })
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let fresh = matches!(
        s.status,
        ProviderStatus::Connected | ProviderStatus::RateLimited
    );
    let shown = with_last_good(s, &mut cache, Utc::now());
    if fresh {
        if let (Some(f), Ok(json)) = (&file, serde_json::to_vec(&*cache)) {
            let _ = crate::config::write_atomic(f, &json);
        }
    }
    shown
}

/// Entry by entry, so a provider this build does not know (another version wrote it)
/// is skipped instead of discarding the whole cache.
fn load_cache(v: &Value) -> HashMap<ProviderId, ProviderSnapshot> {
    v.as_object()
        .into_iter()
        .flatten()
        .filter_map(|(k, s)| {
            let id = serde_json::from_value(Value::String(k.clone())).ok()?;
            let snapshot: ProviderSnapshot = serde_json::from_value(s.clone()).ok()?;
            (snapshot.id == id).then_some((id, snapshot))
        })
        .collect()
}

/// Last successful snapshot per provider, so a brief outage or rate limit shows
/// the previous numbers (marked Cached) instead of an empty error card.
static LAST_GOOD: OnceLock<Mutex<HashMap<ProviderId, ProviderSnapshot>>> = OnceLock::new();
const CACHE_HOURS: i64 = 6;

fn with_last_good(
    s: ProviderSnapshot,
    cache: &mut HashMap<ProviderId, ProviderSnapshot>,
    now: DateTime<Utc>,
) -> ProviderSnapshot {
    match s.status {
        ProviderStatus::Connected | ProviderStatus::RateLimited => {
            cache.insert(s.id, s.clone());
            s
        }
        ProviderStatus::Error => match cache.get(&s.id) {
            // An expired login means the app has not run since, so the last numbers still
            // hold until one of their windows resets.
            Some(old)
                if if s.note.as_deref() == Some(EXPIRED) {
                    old.bars.iter().all(|b| b.resets_at.is_none_or(|r| r > now))
                } else {
                    now - old.fetched_at < chrono::Duration::hours(CACHE_HOURS)
                } =>
            {
                let mut old = old.clone();
                old.status = ProviderStatus::Stale;
                old.note = Some(format!(
                    "Last synced {} ago",
                    format_elapsed(now, old.fetched_at)
                ));
                old.local_tokens = s.local_tokens.or(old.local_tokens);
                old
            }
            _ if s.note.as_deref() == Some(EXPIRED) => ProviderSnapshot {
                status: ProviderStatus::NotDetected,
                note: Some(format!("Open {} once to sync", s.id.short_name())),
                ..s
            },
            _ => s,
        },
        _ => s,
    }
}

pub fn fetch_all() -> UsageReport {
    let a = agent();
    let home = dirs::home_dir();
    let providers = std::thread::scope(|scope| {
        let jobs: Vec<_> = ProviderId::all()
            .iter()
            .map(|&id| {
                (
                    id,
                    scope.spawn({
                        let a = &a;
                        let home = &home;
                        move || {
                            home.as_ref()
                                .map_or_else(|| snapshot(id), |p| probe(id, a, p))
                        }
                    }),
                )
            })
            .collect();
        jobs.into_iter()
            .map(|(id, j)| {
                j.join().unwrap_or_else(|_| {
                    let mut s = snapshot(id);
                    s.status = ProviderStatus::Error;
                    s.note = Some("Provider check failed".into());
                    s
                })
            })
            .collect()
    });
    UsageReport {
        providers,
        updated_at: Utc::now(),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn errors_fall_back_to_last_good_snapshot() {
        let mut cache = HashMap::new();
        let now = Utc::now();
        let mut good = snapshot(ProviderId::Claude);
        good.status = ProviderStatus::Connected;
        good.bars.push(bar("5h Session", 40., None));
        with_last_good(good, &mut cache, now);
        let mut bad = snapshot(ProviderId::Claude);
        bad.status = ProviderStatus::Error;
        let shown = with_last_good(bad.clone(), &mut cache, now);
        assert_eq!((shown.status, shown.bars.len()), (ProviderStatus::Stale, 1));
        let later = now + chrono::Duration::hours(CACHE_HOURS + 1);
        assert_eq!(
            with_last_good(bad, &mut cache, later).status,
            ProviderStatus::Error
        );
    }

    #[test]
    fn persisted_snapshot_survives_rate_limit_and_invalid_response_after_restart() {
        let now = Utc::now();
        let id = ProviderId::Claude;
        let mut good = snapshot(id);
        good.status = ProviderStatus::Connected;
        good.bars.push(bar("5h Session", 42.0, None));
        let on_disk = serde_json::to_vec(&HashMap::from([(id, good)])).unwrap();
        let mut reloaded = load_cache(&serde_json::from_slice(&on_disk).unwrap());
        let limited = ureq::Response::new(429, "Too Many Requests", "").unwrap();
        let reasons = [
            response(Err(ureq::Error::Status(429, limited))).unwrap_err(),
            response(ureq::Response::new(200, "OK", "<html>unavailable")).unwrap_err(),
        ];
        assert_eq!(reasons, ["Too many requests", INVALID]);
        for reason in reasons {
            let mut bad = snapshot(id);
            bad.status = ProviderStatus::Error;
            bad.note = Some(reason.into());
            let shown = with_last_good(bad, &mut reloaded, now);
            assert_eq!(shown.status, ProviderStatus::Stale);
            assert_eq!(shown.bars[0].used_percent, 42.0);
        }
    }
    #[test]
    fn cache_skips_unknown_providers() {
        let mut good = snapshot(ProviderId::Kiro);
        good.status = ProviderStatus::Connected;
        let mut v = serde_json::to_value(HashMap::from([(ProviderId::Kiro, good)])).unwrap();
        v["future_tool"] = serde_json::json!({"id": "future_tool"});
        v["cline"] = v["kiro"].clone();
        let cache = load_cache(&v);
        assert_eq!(cache.len(), 1);
        assert!(cache.contains_key(&ProviderId::Kiro));
    }
    #[test]
    fn expired_sign_in_keeps_data_until_a_reset() {
        let mut cache = HashMap::new();
        let now = Utc::now();
        let mut expired = snapshot(ProviderId::Kiro);
        expired.status = ProviderStatus::Error;
        expired.note = Some(EXPIRED.into());
        let shown = with_last_good(expired.clone(), &mut cache, now);
        assert_eq!(shown.status, ProviderStatus::NotDetected);
        assert_eq!(shown.note.as_deref(), Some("Open Kiro once to sync"));
        let mut good = snapshot(ProviderId::Kiro);
        good.status = ProviderStatus::Connected;
        good.bars
            .push(bar("Credits", 10., Some(now + chrono::Duration::days(3))));
        with_last_good(good, &mut cache, now);
        let day2 = now + chrono::Duration::days(2);
        assert_eq!(
            with_last_good(expired.clone(), &mut cache, day2).status,
            ProviderStatus::Stale
        );
        let day4 = now + chrono::Duration::days(4);
        assert_eq!(
            with_last_good(expired, &mut cache, day4).status,
            ProviderStatus::NotDetected
        );
    }
    #[test]
    fn absent_files_are_not_detected() {
        let a = agent();
        let dir = std::env::temp_dir().join(format!("hoversage-absent-{}", std::process::id()));
        assert!(!dir.exists());
        for id in [
            ProviderId::Claude,
            ProviderId::Codex,
            ProviderId::Antigravity,
            ProviderId::GeminiCli,
            ProviderId::Cline,
        ] {
            assert_eq!(probe(id, &a, &dir).status, ProviderStatus::NotDetected);
        }
    }

    #[test]
    fn expired_sign_in_does_not_show_a_reset_quota_from_the_recent_cache() {
        let now = Utc::now();
        let mut good = snapshot(ProviderId::Kiro);
        good.status = ProviderStatus::Connected;
        good.bars.push(bar("Credits", 80., Some(now)));
        let mut cache = HashMap::from([(good.id, good)]);
        let mut expired = snapshot(ProviderId::Kiro);
        expired.status = ProviderStatus::Error;
        expired.note = Some(EXPIRED.into());
        let result = with_last_good(expired, &mut cache, now);
        assert_eq!(result.status, ProviderStatus::NotDetected);
        assert!(result.bars.is_empty());
    }
}
