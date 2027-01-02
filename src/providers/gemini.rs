use super::*;
use chrono::{Local, NaiveDate};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::SystemTime;

const MAX_CHAT_FILE_BYTES: u64 = 32 * 1024 * 1024;

struct CachedChat {
    len: u64,
    modified: SystemTime,
    tz_offset_secs: i32,
    session_id: String,
    daily_tokens: HashMap<NaiveDate, u64>,
}

static CHAT_CACHE: OnceLock<Mutex<HashMap<PathBuf, Arc<CachedChat>>>> = OnceLock::new();

fn gemini_dir(home: &Path, real_home: bool) -> PathBuf {
    if real_home {
        if let Some(dir) = std::env::var_os("GEMINI_CLI_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .filter(|p| t3::is_safe_local_path(p))
        {
            return dir.join(".gemini");
        }
    }
    home.join(".gemini")
}

fn token_u64(v: &Value) -> Option<u64> {
    v.as_u64()
        .or_else(|| number(v).filter(|n| *n >= 0.0 && *n <= u64::MAX as f64).map(|n| n as u64))
}

fn parse_chat_file(
    path: &Path,
    len: u64,
    modified: SystemTime,
    tz_offset_secs: i32,
    days: &logs::LocalDayTable,
) -> Option<CachedChat> {
    let v = read(path)?;
    let session_id = string(&v["sessionId"])
        .map(str::to_owned)
        .unwrap_or_else(|| path.to_string_lossy().into_owned());
    let fallback_ts = epoch(&v["lastUpdated"]).or_else(|| epoch(&v["startTime"]));
    let mut daily_tokens: HashMap<NaiveDate, u64> = HashMap::new();
    for msg in v["messages"].as_array().into_iter().flatten() {
        let Some(ts) = epoch(&msg["timestamp"]).or(fallback_ts) else {
            continue;
        };
        let tok = &msg["tokens"];
        if !tok.is_object() {
            continue;
        }
        let total = token_u64(&tok["total"])
            .filter(|&n| n > 0)
            .unwrap_or_else(|| {
                ["input", "output", "cached", "thoughts", "tool"]
                    .iter()
                    .filter_map(|k| token_u64(&tok[k]))
                    .fold(0u64, u64::saturating_add)
            });
        if total > 0 {
            let day = days.date_for_utc_secs(ts.timestamp());
            let entry = daily_tokens.entry(day).or_default();
            *entry = entry.saturating_add(total);
        }
    }
    Some(CachedChat {
        len,
        modified,
        tz_offset_secs,
        session_id,
        daily_tokens,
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
    const MAX_CACHED_CHATS: usize = 4096;
    let mut stamps = Vec::new();
    for proj in projects.flatten() {
        if !proj
            .file_type()
            .is_ok_and(|t| t.is_dir() || (t.is_symlink() && proj.path().is_dir()))
        {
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
            if modified < cutoff || len == 0 || len > MAX_CHAT_FILE_BYTES {
                continue;
            }
            stamps.push((path, len, modified));
        }
    }
    if stamps.len() > MAX_CACHED_CHATS {
        stamps.sort_unstable_by(|a, b| b.2.cmp(&a.2).then_with(|| b.0.cmp(&a.0)));
        stamps.truncate(MAX_CACHED_CHATS);
    }

    let current_tz = logs::local_tz_offset_secs();
    let cache_lock = CHAT_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut active = HashSet::with_capacity(stamps.len());
    let mut hits = Vec::with_capacity(stamps.len());
    let mut to_parse = Vec::new();
    {
        let cache = cache_lock.lock().unwrap_or_else(|e| e.into_inner());
        for (path, len, modified) in stamps {
            if let Some(hit) = cache
                .get(&path)
                .filter(|c| c.len == len && c.modified == modified && c.tz_offset_secs == current_tz)
            {
                active.insert(path);
                hits.push(Arc::clone(hit));
            } else {
                to_parse.push((path, len, modified));
            }
        }
    }

    let mut newly_parsed = Vec::with_capacity(to_parse.len());
    if !to_parse.is_empty() {
        let days = logs::LocalDayTable::for_today(today);
        for (path, len, modified) in to_parse {
            if let Some(chat) = parse_chat_file(&path, len, modified, current_tz, &days) {
                let chat = Arc::new(chat);
                active.insert(path.clone());
                hits.push(Arc::clone(&chat));
                newly_parsed.push((path, chat));
            }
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
    let mut today_sessions = HashSet::new();
    for chat in &hits {
        for (&day, &tokens) in &chat.daily_tokens {
            logs::add_date(&mut summary, today, day, tokens);
        }
        if chat.daily_tokens.contains_key(&today) {
            today_sessions.insert(chat.session_id.as_str());
        }
    }
    summary.today_sessions = u32::try_from(today_sessions.len()).unwrap_or(u32::MAX);
    summary
}

fn discover_client_roots(
    data_dir: Option<&Path>,
    local_dir: Option<&Path>,
    home_dir: Option<&Path>,
    env: impl Fn(&str) -> Option<std::ffi::OsString>,
) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    let mut push_unique = |p: PathBuf| {
        if !roots.contains(&p) {
            roots.push(p);
        }
    };
    let abs_env = |key: &str| {
        env(key)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .filter(|p| t3::is_safe_local_path(p))
    };
    if let Some(prefix) = abs_env("NPM_CONFIG_PREFIX").or_else(|| abs_env("npm_config_prefix")) {
        push_unique(prefix.join("node_modules/@google"));
    }
    if let Some(data) = data_dir {
        push_unique(data.join("npm/node_modules/@google"));
    }
    if let Some(p) = abs_env("PNPM_HOME") {
        push_unique(p.join("global/5/node_modules/@google"));
        push_unique(p.join("node_modules/@google"));
    }
    if let Some(local) = local_dir {
        push_unique(local.join("pnpm/global/5/node_modules/@google"));
        push_unique(local.join("Yarn/Data/global/node_modules/@google"));
        push_unique(local.join("Volta/tools/image/packages/@google/gemini-cli/node_modules/@google"));
    }
    if let Some(bun) = abs_env("BUN_INSTALL") {
        push_unique(bun.join("install/global/node_modules/@google"));
    }
    if let Some(home) = home_dir {
        push_unique(home.join(".bun/install/global/node_modules/@google"));
        push_unique(home.join(".volta/tools/image/packages/@google/gemini-cli/node_modules/@google"));
    }
    if let Some(volta) = abs_env("VOLTA_HOME") {
        push_unique(volta.join("tools/image/packages/@google/gemini-cli/node_modules/@google"));
    }
    if let Some(fnm) = abs_env("FNM_MULTISHELL_PATH") {
        push_unique(fnm.join("node_modules/@google"));
    }
    if let Some(scoop) = abs_env("SCOOP").or_else(|| home_dir.map(|h| h.join("scoop"))) {
        for app in ["nodejs", "nodejs-lts", "gemini-cli"] {
            push_unique(scoop.join("apps").join(app).join("current/node_modules/@google"));
        }
    }
    if let Some(nvm) = abs_env("NVM_SYMLINK") {
        push_unique(nvm.join("node_modules/@google"));
    }
    if let Some(pf) = abs_env("ProgramFiles") {
        push_unique(pf.join("nodejs/node_modules/@google"));
    }
    if let Some(path_var) = env("PATH").filter(|v| !v.is_empty()) {
        for dir in std::env::split_paths(&path_var).filter(|d| t3::is_safe_local_path(d)) {
            push_unique(dir.join("node_modules/@google"));
            if let Some(parent) = dir.parent() {
                push_unique(parent.join("node_modules/@google"));
                push_unique(parent.join("lib/node_modules/@google"));
            }
        }
    }
    roots
}

enum ClientCache {
    Empty,
    Found(String, String),
    Missing(Instant),
}

static CLIENT: Mutex<ClientCache> = Mutex::new(ClientCache::Empty);

/// Gemini CLI's own OAuth client, read from its installed code (needed to renew its login).
/// Caches a found client indefinitely and backs off misses for 5 minutes so installing
/// Gemini CLI after Hoversage starts still works without rescanning PATH every poll.
fn client() -> Option<(String, String)> {
    const MISS_BACKOFF: Duration = Duration::from_secs(5 * 60);
    {
        let cache = CLIENT.lock().unwrap_or_else(|e| e.into_inner());
        match &*cache {
            ClientCache::Found(id, secret) => return Some((id.clone(), secret.clone())),
            ClientCache::Missing(at) if at.elapsed() < MISS_BACKOFF => return None,
            _ => {}
        }
    }
    let data = crate::win_util::data_dir();
    let local = crate::win_util::data_local_dir();
    let home = crate::win_util::home_dir();
    let roots = discover_client_roots(
        data.as_deref(),
        local.as_deref(),
        home.as_deref(),
        |k| std::env::var_os(k),
    );
    let dirs: Vec<_> = roots
        .iter()
        .flat_map(|root| {
            [
                root.join("gemini-cli/bundle"),
                root.join("gemini-cli/node_modules/@google/gemini-cli-core/dist/src/code_assist"),
                root.join("gemini-cli/node_modules/@google/gemini-cli-core/dist/code_assist"),
                root.join("gemini-cli/dist/src/code_assist"),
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
        })
        .find_map(|p| {
            use std::io::Read as _;
            let file = std::fs::File::open(&p).ok()?;
            let meta = file.metadata().ok()?;
            if !meta.is_file() || meta.len() > MAX_CHAT_FILE_BYTES {
                return None;
            }
            let mut buf = Vec::new();
            file.take(MAX_CHAT_FILE_BYTES + 1).read_to_end(&mut buf).ok()?;
            if buf.len() as u64 > MAX_CHAT_FILE_BYTES {
                return None;
            }
            let js = String::from_utf8(buf).ok()?;
            client_from(&js)
        });
    let mut cache = CLIENT.lock().unwrap_or_else(|e| e.into_inner());
    match found {
        Some((id, secret)) => {
            *cache = ClientCache::Found(id.clone(), secret.clone());
            Some((id, secret))
        }
        None => {
            *cache = ClientCache::Missing(Instant::now());
            None
        }
    }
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

/// Renewed access token or failure backoff, kept in memory only (the CLI owns and rewrites its own file).
enum RenewCache {
    Valid {
        refresh: String,
        token: String,
        exp_ms: i64,
    },
    Rejected {
        refresh: String,
        at: Instant,
    },
    RateLimited(Instant),
}

const OAUTH_REJECT_BACKOFF: Duration = Duration::from_secs(30 * 60);
const OAUTH_RATE_LIMIT_BACKOFF: Duration = Duration::from_secs(5 * 60);

static RENEWED: Mutex<Option<RenewCache>> = Mutex::new(None);

pub(super) fn clear_backoff() {
    let mut cache = RENEWED.lock().unwrap_or_else(|e| e.into_inner());
    if !matches!(cache.as_ref(), Some(RenewCache::Valid { .. })) {
        *cache = None;
    }
    let mut client_cache = CLIENT.lock().unwrap_or_else(|e| e.into_inner());
    if matches!(*client_cache, ClientCache::Missing(_)) {
        *client_cache = ClientCache::Empty;
    }
}

fn renew(a: &Agent, refresh: &str, now: i64, force: bool) -> Result<(String, bool)> {
    let refresh = balance::clean_token(refresh).ok_or(EXPIRED)?;
    {
        let cache = RENEWED.lock().unwrap_or_else(|e| e.into_inner());
        match cache.as_ref() {
            Some(RenewCache::Valid {
                refresh: r,
                token,
                exp_ms,
            }) if !force && r == refresh && *exp_ms > now.saturating_add(60_000) => {
                return Ok((token.clone(), false));
            }
            Some(RenewCache::Rejected { refresh: r, at })
                if r == refresh && at.elapsed() < OAUTH_REJECT_BACKOFF =>
            {
                return Err(EXPIRED);
            }
            Some(RenewCache::RateLimited(at)) if at.elapsed() < OAUTH_RATE_LIMIT_BACKOFF => {
                return Err("Too many requests");
            }
            _ => {}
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
            http::Error::Status(400 | 401 | 403, _) => {
                *RENEWED.lock().unwrap_or_else(|e| e.into_inner()) = Some(RenewCache::Rejected {
                    refresh: refresh.to_owned(),
                    at: Instant::now(),
                });
                EXPIRED
            }
            http::Error::Status(429, _) => {
                *RENEWED.lock().unwrap_or_else(|e| e.into_inner()) =
                    Some(RenewCache::RateLimited(Instant::now()));
                "Too many requests"
            }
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
    *RENEWED.lock().unwrap_or_else(|e| e.into_inner()) = Some(RenewCache::Valid {
        refresh: refresh.to_owned(),
        token: token.clone(),
        exp_ms: now.saturating_add(ttl.saturating_mul(1000)),
    });
    Ok((token, true))
}

fn finish_local_only(s: &mut ProviderSnapshot, mode: &str) {
    if s.status == ProviderStatus::NotDetected
        && s.local_tokens.as_ref().is_some_and(TokenSummary::has_any)
    {
        let sessions = s.local_tokens.as_ref().map_or(0, |t| t.today_sessions);
        s.note = Some(format!("Sessions {sessions} today · {mode}"));
        s.status = ProviderStatus::Connected;
    }
}

pub(super) fn fetch_local_tokens_only(home: &Path, s: &mut ProviderSnapshot) {
    let real_home = crate::win_util::home_dir().is_some_and(|h| h == home);
    let dir = gemini_dir(home, real_home);
    let tok = scan_gemini_chats(&dir, Local::now().date_naive());
    if tok.has_any() {
        s.local_tokens = Some(tok);
        s.status = ProviderStatus::Connected;
    }
}

pub(super) fn fetch(a: &Agent, home: &Path, s: &mut ProviderSnapshot) -> Result<()> {
    let real_home = crate::win_util::home_dir().is_some_and(|h| h == home);
    let dir = gemini_dir(home, real_home);
    let tok = scan_gemini_chats(&dir, Local::now().date_naive());
    if tok.has_any() {
        s.local_tokens = Some(tok);
    }
    if !google_login(&read(&dir.join("settings.json")).unwrap_or_default()) {
        finish_local_only(s, "API key mode");
        return Ok(());
    }
    let creds = read(&dir.join("oauth_creds.json")).unwrap_or_default();
    let now = Utc::now().timestamp_millis();
    let refresh = string(&creds["refresh_token"]).and_then(balance::clean_token);
    let (token, fresh_renew) = match current(&creds, now) {
        Some(t) => (t.to_owned(), false),
        None => match refresh {
            Some(r) => renew(a, r, now, false)?,
            None => {
                finish_local_only(s, "local CLI");
                return Ok(());
            }
        },
    };
    let call_google = |tok: &str, snap: &mut ProviderSnapshot| match antigravity::google(a, tok, snap) {
        Err(antigravity::UNSUPPORTED) => {
            snap.note = Some("Google ended personal sign-in; usage is in Antigravity".into());
            snap.status = ProviderStatus::Connected;
            Ok(())
        }
        r => r,
    };
    match call_google(&token, s) {
        Err(EXPIRED) | Err("Account access denied") if !fresh_renew => {
            if let Some(r) = refresh {
                let (new_tok, _) = renew(a, r, Utc::now().timestamp_millis(), true)?;
                call_google(&new_tok, s).map_err(|e| {
                    if e == EXPIRED || e == "Account access denied" {
                        *RENEWED.lock().unwrap_or_else(|e| e.into_inner()) =
                            Some(RenewCache::Rejected {
                                refresh: r.to_owned(),
                                at: Instant::now(),
                            });
                        EXPIRED
                    } else {
                        e
                    }
                })
            } else {
                Err(EXPIRED)
            }
        }
        Err(EXPIRED) | Err("Account access denied") => {
            if let Some(r) = refresh {
                *RENEWED.lock().unwrap_or_else(|e| e.into_inner()) = Some(RenewCache::Rejected {
                    refresh: r.to_owned(),
                    at: Instant::now(),
                });
            }
            Err(EXPIRED)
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
        let cached = scan_gemini_chats(&root, today);
        assert_eq!((cached.today_tokens, cached.today_sessions), (185, 1));
        let tomorrow = scan_gemini_chats(&root, today.succ_opt().unwrap());
        assert_eq!((tomorrow.today_tokens, tomorrow.today_sessions), (0, 0));
        std::fs::write(chats.join("b.json"), "{}").unwrap();
        assert_eq!(scan_gemini_chats(&root, today).today_tokens, 170);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn discovers_windows_package_manager_roots_and_shows_api_key_local_tokens() {
        let roots = discover_client_roots(
            Some(Path::new(r"C:\Users\u\AppData\Roaming")),
            Some(Path::new(r"C:\Users\u\AppData\Local")),
            Some(Path::new(r"C:\Users\u")),
            |k| match k {
                "VOLTA_HOME" => Some(r"C:\Volta".into()),
                "FNM_MULTISHELL_PATH" => Some(r"C:\fnm\shell".into()),
                "SCOOP" => Some(r"D:\Scoop".into()),
                "PATH" => Some(r"C:\tools\bin;relative\ignored".into()),
                _ => None,
            },
        );
        assert!(roots.contains(&PathBuf::from(
            r"C:\Volta\tools\image\packages\@google\gemini-cli\node_modules\@google"
        )));
        assert!(roots.contains(&PathBuf::from(r"C:\fnm\shell\node_modules\@google")));
        assert!(roots.contains(&PathBuf::from(
            r"D:\Scoop\apps\nodejs\current\node_modules\@google"
        )));
        assert!(roots.contains(&PathBuf::from(r"C:\tools\lib\node_modules\@google")));

        let home = std::env::temp_dir().join(format!(
            "hs-gemini-apikey-{}-{}",
            std::process::id(),
            Utc::now().timestamp_nanos_opt().unwrap()
        ));
        let chats = home.join(".gemini/tmp/proj/chats");
        std::fs::create_dir_all(&chats).unwrap();
        let now_utc = Utc::now();
        std::fs::write(
            home.join(".gemini/settings.json"),
            json!({"security": {"auth": {"selectedType": "gemini-api-key"}}}).to_string(),
        )
        .unwrap();
        std::fs::write(
            chats.join("chat.json"),
            json!({
                "sessionId": "s-api",
                "lastUpdated": now_utc.to_rfc3339(),
                "messages": [{"tokens": {"input": "12", "output": 8.0}}]
            })
            .to_string(),
        )
        .unwrap();

        let mut s = snapshot(ProviderId::GeminiCli);
        fetch(agent(), &home, &mut s).unwrap();
        assert_eq!(s.status, ProviderStatus::Connected);
        assert_eq!(s.note.as_deref(), Some("Sessions 1 today · API key mode"));
        assert_eq!(s.local_tokens.unwrap().today_tokens, 20);
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn forced_renew_still_respects_rejected_and_rate_limit_backoffs() {
        let now_ms = Utc::now().timestamp_millis();
        *RENEWED.lock().unwrap_or_else(|e| e.into_inner()) = Some(RenewCache::Rejected {
            refresh: "revoked-refresh-tok".into(),
            at: Instant::now(),
        });
        assert_eq!(
            renew(agent(), "revoked-refresh-tok", now_ms, true),
            Err(EXPIRED)
        );

        *RENEWED.lock().unwrap_or_else(|e| e.into_inner()) =
            Some(RenewCache::RateLimited(Instant::now()));
        assert_eq!(
            renew(agent(), "any-refresh-tok", now_ms, true),
            Err("Too many requests")
        );

        clear_backoff();
    }
}
