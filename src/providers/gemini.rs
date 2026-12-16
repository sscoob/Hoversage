use super::*;
use chrono::{Local, NaiveDate};
use std::path::PathBuf;
use std::time::SystemTime;

struct CachedChat {
    len: u64,
    modified: SystemTime,
    daily_tokens: HashMap<NaiveDate, u64>,
    active_days: HashSet<NaiveDate>,
}

static CHAT_CACHE: OnceLock<Mutex<HashMap<PathBuf, CachedChat>>> = OnceLock::new();

fn scan_gemini_chats(gemini_dir: &Path, today: NaiveDate) -> TokenSummary {
    let tmp_dir = gemini_dir.join("tmp");
    let Ok(projects) = std::fs::read_dir(&tmp_dir) else {
        return TokenSummary::default();
    };
    let cutoff = SystemTime::now()
        .checked_sub(Duration::from_secs(31 * 86400))
        .unwrap_or(SystemTime::UNIX_EPOCH);
    let cache_lock = CHAT_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut active = HashSet::new();
    let mut summary = TokenSummary::default();
    let mut cache = cache_lock.lock().unwrap_or_else(|e| e.into_inner());
    for proj in projects.flatten() {
        let chats_dir = proj.path().join("chats");
        let Ok(files) = std::fs::read_dir(&chats_dir) else {
            continue;
        };
        for file in files.flatten() {
            let path = file.path();
            if path.extension().is_none_or(|e| e != "json") {
                continue;
            }
            let Ok(meta) = file.metadata() else { continue };
            let Ok(modified) = meta.modified() else { continue };
            if modified < cutoff {
                continue;
            }
            let len = meta.len();
            active.insert(path.clone());
            if !cache
                .get(&path)
                .is_some_and(|c| c.len == len && c.modified == modified)
            {
                let Some(v) = read(&path) else { continue };
                let mut daily_tokens: HashMap<NaiveDate, u64> = HashMap::new();
                let mut active_days = HashSet::new();
                for msg in v["messages"].as_array().into_iter().flatten() {
                    let Some(ts) = date(&msg["timestamp"]) else {
                        continue;
                    };
                    let tok = &msg["tokens"];
                    if !tok.is_object() {
                        continue;
                    }
                    let total = tok["total"].as_u64().unwrap_or_else(|| {
                        ["input", "output", "cached", "thoughts", "tool"]
                            .iter()
                            .filter_map(|k| tok[k].as_u64())
                            .fold(0u64, u64::saturating_add)
                    });
                    if total > 0 {
                        let day = logs::local_date(ts);
                        let entry = daily_tokens.entry(day).or_default();
                        *entry = entry.saturating_add(total);
                        active_days.insert(day);
                    }
                }
                cache.insert(
                    path.clone(),
                    CachedChat {
                        len,
                        modified,
                        daily_tokens,
                        active_days,
                    },
                );
            }
            if let Some(hit) = cache.get(&path) {
                for (&day, &tokens) in &hit.daily_tokens {
                    logs::add_date(&mut summary, today, day, tokens);
                }
                if hit.active_days.contains(&today) {
                    summary.today_sessions = summary.today_sessions.saturating_add(1);
                }
            }
        }
    }
    cache.retain(|p, _| !p.starts_with(&tmp_dir) || active.contains(p));
    summary
}

/// Gemini CLI's own OAuth client, read from its installed code (needed to renew its login).
/// Only caches a found client so installing Gemini CLI after Hoversage starts still works.
fn client() -> Option<(String, String)> {
    static CLIENT: Mutex<Option<(String, String)>> = Mutex::new(None);
    {
        let cache = CLIENT.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(hit) = cache.as_ref() {
            return Some(hit.clone());
        }
    }
    let mut roots = Vec::new();
    if let Some(data) = dirs::data_dir() {
        roots.push(data.join("npm/node_modules/@google"));
    }
    if let Some(local) = dirs::data_local_dir() {
        roots.push(local.join("pnpm/global/5/node_modules/@google"));
    }
    if let Some(home) = dirs::home_dir() {
        roots.push(home.join(".bun/install/global/node_modules/@google"));
    }
    let dirs: Vec<_> = roots
        .iter()
        .flat_map(|root| {
            [
                root.join("gemini-cli/bundle"),
                root.join("gemini-cli/node_modules/@google/gemini-cli-core/dist/src/code_assist"),
                root.join("gemini-cli-core/dist/src/code_assist"),
            ]
        })
        .collect();
    let found = dirs
        .iter()
        .flat_map(|d| std::fs::read_dir(d).into_iter().flatten().flatten())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "js"))
        .find_map(|p| client_from(&std::fs::read_to_string(p).ok()?))?;
    *CLIENT.lock().unwrap_or_else(|e| e.into_inner()) = Some(found.clone());
    Some(found)
}

fn client_from(js: &str) -> Option<(String, String)> {
    let constant = |name: &str| {
        let rest = &js[js.find(&format!("{name} = \""))? + name.len() + 4..];
        let v = &rest[..rest.find('"')?];
        (!v.is_empty() && v.len() < 200).then(|| v.to_owned())
    };
    Some((
        constant("OAUTH_CLIENT_ID")?,
        constant("OAUTH_CLIENT_SECRET")?,
    ))
}

fn current(creds: &Value, now: i64) -> Option<&str> {
    if creds["expiry_date"].as_i64()? <= now + 60_000 {
        return None;
    }
    string(&creds["access_token"])
}

/// Only "Login with Google" has a Code Assist quota; API key and Vertex AI modes do not.
fn google_login(settings: &Value) -> bool {
    let kind = &settings["security"]["auth"]["selectedType"];
    let kind = if kind.is_null() {
        &settings["selectedAuthType"]
    } else {
        kind
    };
    string(kind).is_none_or(|k| k == "oauth-personal")
}

/// Renewed access token, kept in memory only (the CLI owns and rewrites its own file).
static RENEWED: Mutex<Option<(String, String, i64)>> = Mutex::new(None);

fn renew(a: &Agent, refresh: &str, now: i64) -> Result<String> {
    {
        let cache = RENEWED.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((r, token, exp)) = cache.as_ref() {
            if r == refresh && *exp > now + 60_000 {
                return Ok(token.clone());
            }
        }
    }
    let (id, secret) = client().ok_or(EXPIRED)?;
    let data = response(a.post("https://oauth2.googleapis.com/token").send_form(&[
        ("client_id", id.as_str()),
        ("client_secret", secret.as_str()),
        ("refresh_token", refresh),
        ("grant_type", "refresh_token"),
    ]))
    .map_err(|e| {
        if e == "Usage service unavailable" {
            e
        } else {
            EXPIRED
        }
    })?;
    let token = string(&data["access_token"]).ok_or(INVALID)?.to_owned();
    let ttl = data["expires_in"].as_i64().unwrap_or(0);
    *RENEWED.lock().unwrap_or_else(|e| e.into_inner()) =
        Some((refresh.to_owned(), token.clone(), now + ttl * 1000));
    Ok(token)
}

pub(super) fn fetch(a: &Agent, home: &Path, s: &mut ProviderSnapshot) -> Result<()> {
    let dir = home.join(".gemini");
    let tok = scan_gemini_chats(&dir, Local::now().date_naive());
    if tok.has_any() {
        s.local_tokens = Some(tok);
    }
    if !google_login(&read(&dir.join("settings.json")).unwrap_or_default()) {
        return Ok(());
    }
    let creds = read(&dir.join("oauth_creds.json")).unwrap_or_default();
    let now = Utc::now().timestamp_millis();
    let token = match current(&creds, now) {
        Some(t) => t.to_owned(),
        None => match string(&creds["refresh_token"]) {
            Some(r) => renew(a, r, now)?,
            None => return Ok(()),
        },
    };
    match antigravity::google(a, &token, s) {
        Err(antigravity::UNSUPPORTED) => {
            s.note = Some("Google ended personal sign-in; usage is in Antigravity".into());
            Ok(())
        }
        r => r,
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn expiry_in_milliseconds() {
        let v = json!({"expiry_date":1730000000000i64,"access_token":"fixture"});
        assert!(current(&v, 1730000000000).is_none());
        assert!(current(&v, 1729999000000).is_some());
        assert!(current(&Value::Null, 0).is_none());
    }
    #[test]
    fn client_is_read_from_gemini_cli_code() {
        let js = r#"var x=1;const OAUTH_CLIENT_ID = "id-1.apps";
const OAUTH_CLIENT_SECRET = "s-2";"#;
        assert_eq!(client_from(js), Some(("id-1.apps".into(), "s-2".into())));
        assert_eq!(client_from("const OAUTH_CLIENT_ID = \"a\";"), None);
    }
    #[test]
    fn only_google_login_has_a_quota() {
        assert!(google_login(&Value::Null));
        assert!(google_login(
            &json!({"security":{"auth":{"selectedType":"oauth-personal"}}})
        ));
        assert!(!google_login(
            &json!({"security":{"auth":{"selectedType":"gemini-api-key"}}})
        ));
        assert!(!google_login(&json!({"selectedAuthType":"vertex-ai"})));
    }
}
