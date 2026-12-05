use super::*;
use serde::Deserialize;
use serde_json::json;
use std::{
    collections::BTreeMap,
    fs,
    sync::{Mutex, OnceLock},
};

#[derive(Deserialize, PartialEq)]
struct Config {
    client_id: String,
    client_secret: String,
    refresh_token: String,
    token_uri: String,
}
struct Cached {
    config: Config,
    access: String,
    expires: i64,
}
static CACHE: OnceLock<Mutex<Option<Cached>>> = OnceLock::new();
fn discover(home: &Path) -> Option<Config> {
    let mut paths: Vec<_> = fs::read_dir(home.join(".t3/userdata/providers/antigravity"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path().join("antigravity-acp/acp_token.json"))
        .collect();
    paths.sort();
    paths.push(home.join(".gemini/antigravity/acp_token.json"));
    paths.into_iter().find_map(|p| {
        serde_json::from_value::<Config>(read(&p)?)
            .ok()
            .filter(|c| {
                !c.client_id.is_empty()
                    && !c.refresh_token.is_empty()
                    && !c.client_secret.is_empty()
            })
    })
}
impl Cached {
    fn valid(&self, config: &Config, now: i64) -> bool {
        self.config == *config && self.expires.saturating_sub(now) > 60
    }
}
fn access(a: &Agent, c: Config) -> Result<String> {
    if !matches!(
        c.token_uri.as_str(),
        "https://oauth2.googleapis.com/token"
            | "https://accounts.google.com/o/oauth2/token"
            | "https://www.googleapis.com/oauth2/v4/token"
    ) {
        return Err("Unrecognized Google token endpoint");
    }
    let mut cache = CACHE
        .get_or_init(|| Mutex::new(None))
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let now = Utc::now().timestamp();
    if let Some(hit) = cache.as_ref().filter(|entry| entry.valid(&c, now)) {
        return Ok(hit.access.clone());
    }
    let data = response(a.post(&c.token_uri).send_form(&[
        ("client_id", &c.client_id),
        ("client_secret", &c.client_secret),
        ("refresh_token", &c.refresh_token),
        ("grant_type", "refresh_token"),
    ]))?;
    let token = string(&data["access_token"]).ok_or(INVALID)?.to_owned();
    if let Some(ttl) = data["expires_in"].as_i64().filter(|n| *n > 60) {
        *cache = Some(Cached {
            config: c,
            access: token.clone(),
            expires: now.saturating_add(ttl),
        });
    }
    Ok(token)
}
pub(super) fn fetch(a: &Agent, home: &Path, s: &mut ProviderSnapshot) -> Result<()> {
    let Some(config) = discover(home) else {
        return Ok(());
    };
    google(a, &access(a, config)?, s)
}
pub(super) fn google(a: &Agent, token: &str, s: &mut ProviderSnapshot) -> Result<()> {
    let ua = if s.id == ProviderId::Antigravity {
        "antigravity/1.0"
    } else {
        "gemini-cli"
    };
    load(s, |method, body| {
        let url = format!("https://cloudcode-pa.googleapis.com/v1internal:{method}");
        response(auth(a.post(&url), token, ua).send_json(body))
    })
}

fn load(
    s: &mut ProviderSnapshot,
    mut post: impl FnMut(&str, Value) -> Result<Value>,
) -> Result<()> {
    let metadata = if s.id == ProviderId::Antigravity {
        json!({"ideType":"ANTIGRAVITY"})
    } else {
        json!({"ideType":"IDE_UNSPECIFIED","pluginType":"GEMINI"})
    };
    let info = post("loadCodeAssist", json!({"metadata":metadata}))?;
    s.plan = [&info["paidTier"]["name"], &info["currentTier"]["name"]]
        .into_iter()
        .find_map(string)
        .map(|v| {
            if v == "Antigravity" {
                "Free"
            } else {
                v.strip_prefix("Google ").unwrap_or(v)
            }
            .to_owned()
        });
    let project = &info["cloudaicompanionProject"];
    let id = string(project)
        .or_else(|| string(&project["id"]))
        .ok_or("Google project unavailable")?;
    let body = json!({"project":id});
    let quota = post("retrieveUserQuota", body.clone())?;
    let mut rows = vec![];
    if let Some(buckets) = quota["buckets"].as_array() {
        for bucket in buckets {
            if let Some(row) = pool(string(&bucket["modelId"]).unwrap_or("Model"), bucket) {
                rows.push(row)
            }
        }
    }
    if rows.is_empty() {
        let data = post("fetchAvailableModels", body)?;
        if let Some(models) = data["models"].as_object() {
            for (model, info) in models {
                if let Some(row) = pool(model, &info["quotaInfo"]) {
                    rows.push(row)
                }
            }
        }
    }
    s.bars = group(rows);
    if s.bars.is_empty() {
        return Err("Google quota unavailable");
    }
    s.status = ProviderStatus::Connected;
    Ok(())
}
struct Pool {
    model: String,
    used: f64,
    reset: Option<DateTime<Utc>>,
}
fn pool(model: &str, v: &Value) -> Option<Pool> {
    let fraction = number(&v["remainingFraction"])?;
    Some(Pool {
        model: model.to_lowercase(),
        used: ((1. - fraction) * 100.).clamp(0., 100.),
        reset: date(&v["resetTime"]),
    })
}
fn group(rows: Vec<Pool>) -> Vec<UsageBar> {
    let has_public = rows.iter().any(|r| !r.model.starts_with("tab_"));
    let mut known: BTreeMap<&str, UsageBar> = BTreeMap::new();
    let mut other: BTreeMap<(u64, Option<DateTime<Utc>>), UsageBar> = BTreeMap::new();
    for r in rows {
        let m = &r.model;
        if has_public && m.starts_with("tab_") {
            continue;
        }
        let family = if m.starts_with("claude-") {
            Some("Claude Pool")
        } else if m.starts_with("gemini-")
            && (m.contains("flash") || m.starts_with("gemini-4-hydrogen"))
        {
            Some("Gemini Flash Pool")
        } else if m.starts_with("gemini-") && (m.contains("pro") || m.starts_with("gemini-4-neon"))
        {
            Some("Gemini Pro Pool")
        } else {
            None
        };
        if let Some(label) = family {
            let b = known
                .entry(label)
                .or_insert_with(|| bar(label, r.used, r.reset));
            if r.used > b.used_percent || (r.used == b.used_percent && r.reset > b.resets_at) {
                *b = bar(label, r.used, r.reset);
            }
        } else {
            let label = m
                .split(['-', '_'])
                .filter(|p| !p.is_empty())
                .map(|p| {
                    let mut chars = p.chars();
                    match chars.next() {
                        Some(c) => format!("{}{}", c.to_uppercase(), chars.as_str()),
                        None => String::new(),
                    }
                })
                .collect::<Vec<_>>()
                .join(" ");
            let b = other
                .entry((r.used.to_bits(), r.reset))
                .or_insert_with(|| bar(&label, r.used, r.reset));
            if label < b.label {
                b.label = label;
            }
        }
    }
    known.into_values().chain(other.into_values()).collect()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn google_workflow_uses_project_and_falls_back_to_models() {
        for id in [ProviderId::Antigravity, ProviderId::GeminiCli] {
            let mut s = snapshot(id);
            let mut calls = vec![];
            load(&mut s, |method, body| {
                calls.push(method.to_owned());
                if method == "loadCodeAssist" {
                    let expected = if id == ProviderId::GeminiCli {
                        json!({"ideType":"IDE_UNSPECIFIED","pluginType":"GEMINI"})
                    } else { json!({"ideType":"ANTIGRAVITY"}) };
                    assert_eq!(body["metadata"], expected);
                    return Ok(json!({"paidTier":{"name":"Google AI Pro"},"currentTier":{"name":"Antigravity"},"cloudaicompanionProject":"fixture"}));
                }
                assert_eq!(body, json!({"project":"fixture"}));
                Ok(match method {
                    "retrieveUserQuota" => json!({"buckets":[]}),
                    "fetchAvailableModels" => json!({"models":{"gemini-flash":{"quotaInfo":{"remainingFraction":0.75}}}}),
                    _ => panic!("Unexpected method"),
                })
            }).unwrap();
            assert_eq!(
                calls,
                [
                    "loadCodeAssist",
                    "retrieveUserQuota",
                    "fetchAvailableModels"
                ]
            );
            assert_eq!(s.plan.as_deref(), Some("AI Pro"));
            assert_eq!(s.bars[0].used_percent, 25.);
            assert_eq!(s.status, ProviderStatus::Connected);
        }
    }
    #[test]
    fn families_dedupe_and_preview_filter() {
        let mut rows = vec![];
        for (model, f) in [
            ("claude-a", 0.5),
            ("claude-b", 0.25),
            ("gemini-4-neon", 1.),
            ("gemini-3-pro", 1.),
            ("gemini-4-hydrogen", 0.),
            ("gemini-flash", 0.),
            ("tab_preview", 0.),
            ("other-model", 0.75),
            ("alias", 0.75),
        ] {
            let b =
                json!({"modelId":model,"remainingFraction":f,"resetTime":"2026-12-06T00:00:00Z"});
            rows.push(pool(b["modelId"].as_str().unwrap(), &b).unwrap());
        }
        let bars = group(rows);
        assert_eq!(bars.len(), 4);
        assert_eq!(
            (bars[0].label.as_str(), bars[0].used_percent),
            ("Claude Pool", 75.)
        );
        assert!(bars.iter().all(|b| b.resets_at.is_some()));
        assert_eq!(bars[1].used_percent, 100.);
        assert_eq!(bars[2].used_percent, 0.);
        assert_eq!(
            group(vec![
                pool("tab_only", &json!({"remainingFraction":1})).unwrap()
            ])
            .len(),
            1
        );
    }
    #[test]
    fn cache_expiry_and_identity() {
        let config = || Config {
            client_id: "fixture".into(),
            client_secret: String::new(),
            refresh_token: String::new(),
            token_uri: String::new(),
        };
        let hit = Cached {
            config: config(),
            access: String::new(),
            expires: 100,
        };
        assert!(hit.valid(&config(), 39));
        assert!(!hit.valid(&config(), 40));
        let mut other = config();
        other.client_id.push('2');
        assert!(!hit.valid(&other, 0));
    }
}
