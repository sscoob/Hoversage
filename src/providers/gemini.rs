use super::*;
use chrono::{Local, NaiveDate};
use std::path::PathBuf;
use std::time::SystemTime;

const MAX_CHAT_FILE_BYTES: u64 = 32 * 1024 * 1024;

#[derive(Clone)]
struct CachedChat {
    len: u64,
    modified: SystemTime,
    session_id: String,
    daily_tokens: HashMap<NaiveDate, u64>,
    active_days: HashSet<NaiveDate>,
}

static CHAT_CACHE: OnceLock<Mutex<HashMap<PathBuf, CachedChat>>> = OnceLock::new();

fn parse_chat_file(path: &Path, len: u64, modified: SystemTime) -> Option<CachedChat> {
    let v = read(path)?;
    let session_id = string(&v["sessionId"])
        .map(str::to_owned)
        .unwrap_or_else(|| path.to_string_lossy().into_owned());
    let mut daily_tokens: HashMap<NaiveDate, u64> = HashMap::new();
    let mut active_days = HashSet::new();
    for msg in v["messages"].as_array().into_iter().flatten() {
        let Some(ts) = epoch(&msg["timestamp"]) else {
            continue;
        };
        let tok = &msg["tokens"];
        if !tok.is_object() {
            continue;
        }
        let total = tok["total"]
            .as_u64()
            .filter(|&n| n > 0)
            .unwrap_or_else(|| {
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
    Some(CachedChat {
        len,
        modified,
        session_id,
        daily_tokens,
        active_days,
    })
}

fn scan_gemini_chats(gemini_dir: &Path, today: NaiveDate) -> TokenSummary {
    let tmp_dir = gemini_dir.join("tmp");
    let Ok(projects) = std::fs::read_dir(&tmp_dir) else {
        if let Some(cache_lock) = CHAT_CACHE.get() {
            let mut cache = cache_lock.lock().unwrap_or_else(|e| e.into_inner());
            cache.retain(|p, _| !p.starts_with(&tmp_dir));
        }
        return TokenSummary::default();
    };
    let cutoff = SystemTime::now()
        .checked_sub(Duration::from_secs(31 * 86400))
        .unwrap_or(SystemTime::UNIX_EPOCH);
    let mut stamps = Vec::new();
    let mut active = HashSet::new();
    for proj in projects.flatten() {
        if !proj.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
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
            if !meta.is_file() {
                continue;
            }
            let Ok(modified) = meta.modified() else { continue };
            let len = meta.len();
            if modified < cutoff || len > MAX_CHAT_FILE_BYTES {
                continue;
            }
            active.insert(path.clone());
            stamps.push((path, len, modified));
        }
    }

    let cache_lock = CHAT_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut hits = Vec::with_capacity(stamps.len());
    let mut to_parse = Vec::new();
    {
        let cache = cache_lock.lock().unwrap_or_else(|e| e.into_inner());
        for (path, len, modified) in stamps {
            if let Some(hit) = cache
                .get(&path)
                .filter(|c| c.len == len && c.modified == modified)
            {
                hits.push(hit.clone());
            } else {
                to_parse.push((path, len, modified));
            }
        }
    }

    let mut newly_parsed = Vec::with_capacity(to_parse.len());
    for (path, len, modified) in to_parse {
        if let Some(chat) = parse_chat_file(&path, len, modified) {
            hits.push(chat.clone());
            newly_parsed.push((path, chat));
        }
    }

    {
        let mut cache = cache_lock.lock().unwrap_or_else(|e| e.into_inner());
        for (path, chat) in newly_parsed {
            cache.insert(path, chat);
        }
        cache.retain(|p, _| !p.starts_with(&tmp_dir) || active.contains(p));
    }

    let mut summary = TokenSummary::default();
    let mut today_sessions: HashSet<String> = HashSet::new();
    for chat in hits {
        for (&day, &tokens) in &chat.daily_tokens {
            logs::add_date(&mut summary, today, day, tokens);
        }
        if chat.active_days.contains(&today) {
            today_sessions.insert(chat.session_id);
        }
    }
    summary.today_sessions = today_sessions.len() as u32;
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
    if let Some(nvm) = std::env::var_os("NVM_SYMLINK") {
        roots.push(PathBuf::from(nvm).join("node_modules/@google"));
    }
    if let Some(pf) = std::env::var_os("ProgramFiles") {
        roots.push(PathBuf::from(pf).join("nodejs/node_modules/@google"));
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
        .filter(|p| {
            p.extension()
                .and_then(|x| x.to_str())
                .is_some_and(|x| matches!(x, "js" | "mjs" | "cjs"))
                && std::fs::metadata(p)
                    .is_ok_and(|m| m.is_file() && m.len() <= MAX_CHAT_FILE_BYTES)
        })
        .find_map(|p| client_from(&std::fs::read_to_string(p).ok()?))?;
    *CLIENT.lock().unwrap_or_else(|e| e.into_inner()) = Some(found.clone());
    Some(found)
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'$'
}

fn extract_js_const(js: &str, name: &str) -> Option<String> {
    let bytes = js.as_bytes();
    let mut start = 0;
    while let Some(rel) = js[start..].find(name) {
        let idx = start + rel;
        start = idx + name.len();
        if idx > 0 && is_ident_byte(bytes[idx - 1]) {
            continue;
        }
        let mut i = start;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'=' {
            continue;
        }
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || (bytes[i] != b'"' && bytes[i] != b'\'') {
            continue;
        }
        let quote = bytes[i];
        i += 1;
        let val_start = i;
        while i < bytes.len() && bytes[i] != quote {
            if bytes[i] == b'\\' || bytes[i] < 0x20 {
                i = bytes.len();
                break;
            }
            i += 1;
        }
        if i < bytes.len() && bytes[i] == quote {
            let v = &js[val_start..i];
            if !v.is_empty() && v.len() < 200 {
                return Some(v.to_owned());
            }
        }
    }
    None
}

fn client_from(js: &str) -> Option<(String, String)> {
    Some((
        extract_js_const(js, "OAUTH_CLIENT_ID")?,
        extract_js_const(js, "OAUTH_CLIENT_SECRET")?,
    ))
}

fn current(creds: &Value, now: i64) -> Option<&str> {
    let exp = number(&creds["expiry_date"])?;
    if exp <= now.saturating_add(60_000) as f64 {
        return None;
    }
    string(&creds["access_token"]).and_then(balance::clean_token)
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

fn renew(a: &Agent, refresh: &str, now: i64, force: bool) -> Result<(String, bool)> {
    let refresh = balance::clean_token(refresh).ok_or(EXPIRED)?;
    if !force {
        let cache = RENEWED.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((r, token, exp)) = cache.as_ref() {
            if r == refresh && *exp > now.saturating_add(60_000) {
                return Ok((token.clone(), false));
            }
        }
    }
    let (id, secret) = client().ok_or(EXPIRED)?;
    let resp = a
        .post("https://oauth2.googleapis.com/token")
        .send_form(&[
            ("client_id", id.as_str()),
            ("client_secret", secret.as_str()),
            ("refresh_token", refresh),
            ("grant_type", "refresh_token"),
        ])
        .map_err(|err| match err {
            ureq::Error::Status(400 | 401 | 403, _) => {
                let mut cache = RENEWED.lock().unwrap_or_else(|e| e.into_inner());
                if cache.as_ref().is_some_and(|(r, _, _)| r == refresh) {
                    *cache = None;
                }
                EXPIRED
            }
            ureq::Error::Status(429, _) => "Too many requests",
            _ => "Usage service unavailable",
        })?;
    if !(200..300).contains(&resp.status()) {
        return Err("Usage service unavailable");
    }
    let data = balance::read_json_body(resp)?;
    let token = string(&data["access_token"])
        .and_then(balance::clean_token)
        .ok_or(INVALID)?
        .to_owned();
    let ttl = number(&data["expires_in"])
        .map(|v| v.clamp(0.0, 30.0 * 86_400.0) as i64)
        .unwrap_or(0);
    *RENEWED.lock().unwrap_or_else(|e| e.into_inner()) = Some((
        refresh.to_owned(),
        token.clone(),
        now.saturating_add(ttl.saturating_mul(1000)),
    ));
    Ok((token, true))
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
    let refresh = string(&creds["refresh_token"]).and_then(balance::clean_token);
    let (token, fresh_renew) = match current(&creds, now) {
        Some(t) => (t.to_owned(), false),
        None => match refresh {
            Some(r) => renew(a, r, now, false)?,
            None => return Ok(()),
        },
    };
    let call_google = |tok: &str, snap: &mut ProviderSnapshot| match antigravity::google(a, tok, snap) {
        Err(antigravity::UNSUPPORTED) => {
            snap.note = Some("Google ended personal sign-in; usage is in Antigravity".into());
            Ok(())
        }
        r => r,
    };
    match call_google(&token, s) {
        Err("Account access denied") if !fresh_renew => {
            if let Some(r) = refresh {
                let (new_tok, _) = renew(a, r, now, true)?;
                call_google(&new_tok, s).map_err(|e| {
                    if e == "Account access denied" {
                        EXPIRED
                    } else {
                        e
                    }
                })
            } else {
                Err(EXPIRED)
            }
        }
        Err("Account access denied") => Err(EXPIRED),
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
        let trimmed = json!({"expiry_date":1730000000000.0,"access_token":"  tok \n"});
        assert_eq!(current(&trimmed, 1729999000000), Some("tok"));
        let bad = json!({"expiry_date":1730000000000i64,"access_token":"bad\ntok"});
        assert!(current(&bad, 1729999000000).is_none());
    }
    #[test]
    fn client_is_read_from_gemini_cli_code() {
        let js = r#"var x=1;const OAUTH_CLIENT_ID = "id-1.apps";
const OAUTH_CLIENT_SECRET = "s-2";"#;
        assert_eq!(client_from(js), Some(("id-1.apps".into(), "s-2".into())));
        assert_eq!(client_from("const OAUTH_CLIENT_ID = \"a\";"), None);
        let minified = r#"var FAKE_OAUTH_CLIENT_ID="wrong";OAUTH_CLIENT_ID='min-id',OAUTH_CLIENT_SECRET="min-sec";"#;
        assert_eq!(
            client_from(minified),
            Some(("min-id".into(), "min-sec".into()))
        );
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

    #[test]
    fn scan_gemini_chats_dedupes_sessions_and_sums_components() {
        let root = std::env::temp_dir().join(format!(
            "hs-gemini-{}-{}",
            std::process::id(),
            Utc::now().timestamp_nanos_opt().unwrap()
        ));
        let chats = root.join("tmp/proj1/chats");
        std::fs::create_dir_all(&chats).unwrap();
        let now_utc = Utc::now();
        let today = logs::local_date(now_utc);
        let ts = now_utc.to_rfc3339();
        let chat1 = json!({
            "sessionId": "s1",
            "messages": [
                {"timestamp": ts, "tokens": {"total": 120}},
                {"timestamp": now_utc.timestamp_millis(), "tokens": {"total": 0, "input": 30, "output": 20}}
            ]
        });
        let chat2 = json!({
            "sessionId": "s1",
            "messages": [
                {"timestamp": ts, "tokens": {"input": 10, "output": 5}}
            ]
        });
        std::fs::write(chats.join("a.json"), chat1.to_string()).unwrap();
        std::fs::write(chats.join("b.json"), chat2.to_string()).unwrap();
        let summary = scan_gemini_chats(&root, today);
        assert_eq!(summary.today_tokens, 185);
        assert_eq!(summary.today_sessions, 1);
        let _ = std::fs::remove_dir_all(&root);
    }
}
