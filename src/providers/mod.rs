mod antigravity;
mod claude;
mod codex;
mod copilot;
mod gemini;
mod logs;

use crate::types::*;
use chrono::{DateTime, Utc};
use serde_json::Value;
use std::{fs::File, path::Path, time::Duration};
use ureq::Agent;

type Result<T> = std::result::Result<T, &'static str>;
const INVALID: &str = "Unrecognized usage response";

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
    };
    if let Err(msg) = result {
        s.status = ProviderStatus::Error;
        s.note = Some(msg.into());
    }
    s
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
    fn absent_files_are_not_detected() {
        let a = agent();
        let dir = std::env::temp_dir().join(format!("hoversage-absent-{}", std::process::id()));
        assert!(!dir.exists());
        for id in [
            ProviderId::Claude,
            ProviderId::Codex,
            ProviderId::Antigravity,
            ProviderId::GeminiCli,
        ] {
            assert_eq!(probe(id, &a, &dir).status, ProviderStatus::NotDetected);
        }
    }
}
