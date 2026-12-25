use super::*;
use chrono::{Local, NaiveDate};
use serde::Deserialize;
use serde_json::json;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    path::PathBuf,
    sync::{
        atomic::{AtomicU64, Ordering},
        Mutex, OnceLock,
    },
};
use std::{os::windows::process::CommandExt, process::Command};

const MAX_HTTP_BODY: u64 = 2 * 1024 * 1024;

#[derive(Default, Clone)]
struct TranscriptCounts {
    daily_tokens: HashMap<NaiveDate, u64>,
    active_days: HashSet<NaiveDate>,
}

static TRANSCRIPT_CACHE: logs::LogCache<TranscriptCounts> = logs::LogCache::new();

fn parse_transcript(path: &Path) -> Option<TranscriptCounts> {
    let mut counts = TranscriptCounts::default();
    let ok = logs::scan(path, "_tokens\"", |row| {
        let Some(ts) = epoch(&row["created_at"]).or_else(|| epoch(&row["timestamp"])) else {
            return;
        };
        let total = [
            "input_tokens",
            "cache_read_tokens",
            "cache_creation_tokens",
            "output_tokens",
            "thinking_tokens",
        ]
        .iter()
        .filter_map(|k| row[k].as_u64())
        .fold(0u64, u64::saturating_add);
        if total == 0 {
            return;
        }
        let day = logs::local_date(ts);
        let entry = counts.daily_tokens.entry(day).or_default();
        *entry = entry.saturating_add(total);
        counts.active_days.insert(day);
    });
    ok.then_some(counts)
}

fn has_nonempty_file(path: &Path) -> bool {
    path.metadata().is_ok_and(|m| m.is_file() && m.len() > 0)
}

fn is_selected_transcript(path: &Path) -> bool {
    match path.file_name().and_then(|n| n.to_str()) {
        Some("transcript.jsonl") => {
            has_nonempty_file(path) || !path.with_file_name("transcript_full.jsonl").is_file()
        }
        Some("transcript_full.jsonl") => {
            !has_nonempty_file(&path.with_file_name("transcript.jsonl"))
        }
        _ => false,
    }
}

fn scan_antigravity_logs(roots: &[PathBuf], today: NaiveDate) -> TokenSummary {
    let all_counts = TRANSCRIPT_CACHE.collect(roots, 4, is_selected_transcript, parse_transcript);
    if all_counts.is_empty() {
        return TokenSummary::default();
    }
    let mut summary = TokenSummary::default();
    for tc in &all_counts {
        for (&day, &tokens) in &tc.daily_tokens {
            logs::add_date(&mut summary, today, day, tokens);
        }
        if tc.active_days.contains(&today) {
            summary.today_sessions = summary.today_sessions.saturating_add(1);
        }
    }
    summary
}

fn capped_response(r: std::result::Result<ureq::Response, ureq::Error>) -> Result<Value> {
    use std::io::Read;
    let r = r.map_err(|err| match err {
        ureq::Error::Status(401 | 403, _) => "Account access denied",
        ureq::Error::Status(429, _) => "Too many requests",
        _ => "Usage service unavailable",
    })?;
    if !(200..300).contains(&r.status()) {
        return Err("Usage service unavailable");
    }
    let mut body = Vec::new();
    r.into_reader()
        .take(MAX_HTTP_BODY + 1)
        .read_to_end(&mut body)
        .map_err(|_| INVALID)?;
    if body.len() as u64 > MAX_HTTP_BODY {
        return Err(INVALID);
    }
    serde_json::from_slice(&body).map_err(|_| INVALID)
}

#[derive(Deserialize, PartialEq, Eq, Hash, Clone)]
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
/// Google ended this client's personal sign-in (Gemini CLI moved users to Antigravity).
pub(super) const UNSUPPORTED: &str = "Google no longer supports this sign-in";
static CACHE: OnceLock<Mutex<HashMap<Config, Cached>>> = OnceLock::new();
fn read_oauth_config(path: &Path) -> Option<Config> {
    serde_json::from_value::<Config>(read(path)?).ok().filter(|c| {
        !c.client_id.trim().is_empty()
            && !c.refresh_token.trim().is_empty()
            && !c.client_secret.trim().is_empty()
    })
}

fn discover_legacy_config(home: &Path) -> Option<Config> {
    read_oauth_config(&home.join(".gemini/antigravity/acp_token.json"))
}
impl Cached {
    fn valid(&self, config: &Config, now: i64) -> bool {
        self.config == *config && self.expires.saturating_sub(now) > 60
    }
}
fn access_with_refresh(a: &Agent, c: &Config, force_refresh: bool) -> Result<(String, bool)> {
    if !matches!(
        c.token_uri.as_str(),
        "https://oauth2.googleapis.com/token"
            | "https://accounts.google.com/o/oauth2/token"
            | "https://www.googleapis.com/oauth2/v4/token"
    ) {
        return Err("Unrecognized Google token endpoint");
    }
    let cache_lock = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let now = Utc::now().timestamp();
    if !force_refresh {
        let cache = cache_lock.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(hit) = cache.get(c).filter(|entry| entry.valid(c, now)) {
            return Ok((hit.access.clone(), true));
        }
    }
    let resp = a.post(&c.token_uri).send_form(&[
        ("client_id", &c.client_id),
        ("client_secret", &c.client_secret),
        ("refresh_token", &c.refresh_token),
        ("grant_type", "refresh_token"),
    ]);
    let data = match resp {
        Err(ureq::Error::Status(400 | 401 | 403, _)) => {
            cache_lock.lock().unwrap_or_else(|e| e.into_inner()).remove(c);
            return Err(EXPIRED);
        }
        other => capped_response(other).map_err(|e| {
            if e == "Account access denied" {
                cache_lock.lock().unwrap_or_else(|e| e.into_inner()).remove(c);
                EXPIRED
            } else {
                e
            }
        })?,
    };
    let token = string(&data["access_token"])
        .and_then(balance::clean_token)
        .ok_or(INVALID)?
        .to_owned();
    if let Some(ttl) = data["expires_in"].as_i64().filter(|n| *n > 60) {
        let mut cache = cache_lock.lock().unwrap_or_else(|e| e.into_inner());
        cache.insert(
            c.clone(),
            Cached {
                config: c.clone(),
                access: token.clone(),
                expires: now.saturating_add(ttl),
            },
        );
    }
    Ok((token, false))
}

fn google_with_oauth(a: &Agent, c: Config, s: &mut ProviderSnapshot) -> Result<()> {
    let (token, from_cache) = access_with_refresh(a, &c, false)?;
    match google(a, &token, s) {
        Err(EXPIRED) if from_cache => {
            if let Some(lock) = CACHE.get() {
                lock.lock().unwrap_or_else(|e| e.into_inner()).remove(&c);
            }
            let (fresh, _) = access_with_refresh(a, &c, true)?;
            google(a, &fresh, s)
        }
        other => other,
    }
}
fn last_bars_file() -> Option<std::path::PathBuf> {
    dirs::config_dir().map(|d| d.join("Hoversage").join("antigravity_last.json"))
}

fn load_last_bars(v: &Value) -> HashMap<String, Vec<UsageBar>> {
    if let Ok(map) = serde_json::from_value::<HashMap<String, Vec<UsageBar>>>(v.clone()) {
        return map;
    }
    // Backward compatibility with v0.5.0/v0.6.0 single-account array format.
    if let Ok(bars) = serde_json::from_value::<Vec<UsageBar>>(v.clone()) {
        let mut map = HashMap::new();
        map.insert(ProviderId::Antigravity.as_str().to_string(), bars);
        return map;
    }
    HashMap::new()
}

fn last_bars_map() -> &'static Mutex<HashMap<String, Vec<UsageBar>>> {
    LAST_BARS.get_or_init(|| {
        Mutex::new(
            last_bars_file()
                .and_then(|f| read(&f))
                .map(|v| load_last_bars(&v))
                .unwrap_or_default(),
        )
    })
}

fn prune_last_bars(map: &mut HashMap<String, Vec<UsageBar>>) {
    let prefix = format!("{}:", ProviderId::Antigravity.as_str());
    let has_scoped = map.keys().any(|k| k.starts_with(&prefix));
    if has_scoped {
        map.remove(ProviderId::Antigravity.as_str());
    }
    map.retain(|_, bars| !bars.is_empty());
}

fn persist_last_bars() {
    static PERSIST_LOCK: Mutex<()> = Mutex::new(());
    let Some(f) = last_bars_file() else { return };
    let _persist = PERSIST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let serialized = {
        let mut map = last_bars_map().lock().unwrap_or_else(|e| e.into_inner());
        prune_last_bars(&mut map);
        serde_json::to_vec(&*map).ok()
    };
    if let Some(json) = serialized {
        let _ = crate::config::write_atomic(&f, &json);
    }
}

fn bars_eq(a: &[UsageBar], b: &[UsageBar]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(x, y)| {
            x.label == y.label
                && x.used_percent.to_bits() == y.used_percent.to_bits()
                && x.resets_at == y.resets_at
                && x.window_seconds == y.window_seconds
                && x.detail == y.detail
        })
}

fn merge_last_bars(s: &mut ProviderSnapshot, result: Result<()>) -> (Result<()>, bool) {
    let key = s.key();
    if result.is_ok() && s.status == ProviderStatus::NotDetected {
        let removed = last_bars_map()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&key)
            .is_some();
        return (Ok(()), removed);
    }
    let changed = {
        let mut map = last_bars_map().lock().unwrap_or_else(|e| e.into_inner());
        let entry = map.entry(key).or_default();
        let prev = entry.clone();
        fill_from_last(s, entry, result.is_ok(), Utc::now());
        !bars_eq(&prev, entry)
    };
    let final_res = if s.bars.is_empty() || result == Err(EXPIRED) {
        result
    } else {
        Ok(())
    };
    (final_res, changed)
}

fn has_profile_auth(profile_dir: &Path) -> bool {
    let acp = profile_dir.join("antigravity-acp");
    acp.join("antigravity-oauth-token").is_file() || acp.join("acp_token.json").is_file()
}

/// Fetch all Antigravity accounts: every signed-in T3 Code profile in parallel, or the
/// standalone desktop/CLI account when no T3 Code profiles exist.
pub(super) fn fetch_all(
    a: &Agent,
    home: &Path,
    skip_accounts: &HashSet<String>,
) -> Vec<(ProviderSnapshot, bool)> {
    let profiles: Vec<_> = t3::discover_profiles(home, "antigravity", &["antigravity"], "antigravity")
        .into_iter()
        .filter(|p| skip_accounts.contains(&format!("antigravity:{}", p.id)) || has_profile_auth(&p.dir))
        .collect();

    if profiles.is_empty() {
        let mut s = snapshot(ProviderId::Antigravity);
        if skip_accounts.contains(&s.key()) {
            return vec![(s, false)];
        }
        let result = fetch_standalone(a, home, &mut s);
        let (final_res, changed) = merge_last_bars(&mut s, result);
        if changed {
            persist_last_bars();
        }
        return vec![finish_probe(s, final_res)];
    }

    let multi = profiles.len() > 1;
    let mut any_bars_changed = false;
    let netstat_cache: OnceLock<Option<String>> = OnceLock::new();
    let results: Vec<(ProviderSnapshot, bool, bool)> = std::thread::scope(|scope| {
        let netstat_cache = &netstat_cache;
        let jobs: Vec<_> = profiles
            .into_iter()
            .enumerate()
            .map(|(idx, profile)| {
                let label = profile.display_name.clone().unwrap_or_else(|| {
                    if multi {
                        format!("Antigravity #{}", idx + 1)
                    } else {
                        ProviderId::Antigravity.display_name().to_string()
                    }
                });
                let id = profile.id.clone();
                let mut s = snapshot_account(ProviderId::Antigravity, id.clone(), label.clone());
                let skipped = skip_accounts.contains(&s.key());
                let handle = scope.spawn(move || {
                    if skipped {
                        return (s, false, false);
                    }
                    let result = fetch_t3_profile(a, home, &profile, netstat_cache, &mut s);
                    let (final_res, changed) = merge_last_bars(&mut s, result);
                    let (shown, fresh) = finish_probe(s, final_res);
                    (shown, fresh, changed)
                });
                (id, label, handle)
            })
            .collect();
        jobs.into_iter()
            .map(|(id, label, j)| match j.join() {
                Ok(res) => res,
                Err(_) => {
                    let mut s = snapshot_account(ProviderId::Antigravity, id, label);
                    s.status = ProviderStatus::Error;
                    s.note = Some("Usage probe failed".into());
                    (s, false, false)
                }
            })
            .collect()
    });

    let mut out = Vec::with_capacity(results.len());
    for (shown, fresh, changed) in results {
        any_bars_changed |= changed;
        out.push((shown, fresh));
    }
    if any_bars_changed {
        persist_last_bars();
    }
    if out.is_empty() {
        vec![(snapshot(ProviderId::Antigravity), false)]
    } else {
        out
    }
}

fn profile_brain_roots(home: &Path, profile: &t3::T3Profile) -> Vec<PathBuf> {
    let mut roots = vec![profile.dir.join("antigravity-acp/brain")];
    if profile.is_primary {
        roots.push(home.join(".gemini/antigravity/brain"));
    }
    roots
}

fn fetch_t3_profile(
    a: &Agent,
    home: &Path,
    profile: &t3::T3Profile,
    netstat_cache: &OnceLock<Option<String>>,
    s: &mut ProviderSnapshot,
) -> Result<()> {
    let brain_roots = profile_brain_roots(home, profile);
    let tok = scan_antigravity_logs(&brain_roots, Local::now().date_naive());
    if tok.has_any() {
        s.local_tokens = Some(tok);
    }
    let expected = profile_expected_email(&profile.dir);
    // Fast path: reuse an already-running T3 Code `agy` daemon for this profile (`cli_*.json` / `hub_*.json`).
    if daemon_quota(
        a,
        &profile.dir.join("antigravity-acp/daemon"),
        expected.as_deref(),
        netstat_cache,
        s,
    )
    .is_some()
    {
        return Ok(());
    }
    if profile.is_primary {
        if let Some(email) = expected.as_deref() {
            if desktop_quota(a, home, Some(email), netstat_cache, s).is_some() {
                return Ok(());
            }
        }
    }
    let key = s.key();
    if headless_profile_quota(a, home, &profile.dir, &key, expected.as_deref(), s).is_some() {
        return Ok(());
    }
    if let Some(config) = read_oauth_config(&profile.dir.join("antigravity-acp/acp_token.json")) {
        return google_with_oauth(a, config, s);
    }
    Err("Antigravity quota unavailable")
}

fn fetch_standalone(a: &Agent, home: &Path, s: &mut ProviderSnapshot) -> Result<()> {
    if !home.is_dir() {
        return Ok(());
    }
    let tok = scan_antigravity_logs(
        &[home.join(".gemini/antigravity/brain")],
        Local::now().date_naive(),
    );
    if tok.has_any() {
        s.local_tokens = Some(tok);
    }
    let netstat_cache: OnceLock<Option<String>> = OnceLock::new();
    if desktop_quota(a, home, None, &netstat_cache, s).is_some()
        || headless_standalone_quota(a, home, s).is_some()
    {
        Ok(())
    } else if let Some(config) = discover_legacy_config(home) {
        google_with_oauth(a, config, s)
    } else if signed_in() && agy_exe(home).is_some() {
        Err("Antigravity quota unavailable")
    } else {
        Ok(())
    }
}

/// Last good quota bars per account key.
static LAST_BARS: OnceLock<Mutex<HashMap<String, Vec<UsageBar>>>> = OnceLock::new();
const BAR_ORDER: [&str; 4] = [
    "Gemini · 5h",
    "Gemini · Weekly",
    "Claude & GPT · 5h",
    "Claude & GPT · Weekly",
];

/// Keep windows missing from this fetch on screen until their reset time passes.
fn fill_from_last(
    s: &mut ProviderSnapshot,
    last: &mut Vec<UsageBar>,
    ok: bool,
    now: DateTime<Utc>,
) {
    if !ok {
        s.bars.clear();
    }
    let mut kept = false;
    for old in last.iter() {
        if old.resets_at.is_some_and(|r| r > now) && !s.bars.iter().any(|b| b.label == old.label) {
            s.bars.push(old.clone());
            kept = true;
        }
    }
    s.bars.sort_by_key(|b| {
        BAR_ORDER
            .iter()
            .position(|l| *l == b.label)
            .unwrap_or(BAR_ORDER.len())
    });
    if kept {
        s.note = Some(if ok {
            "Some limits from last sync".into()
        } else {
            "Limits from last sync".into()
        });
        if !ok {
            s.status = ProviderStatus::Stale;
        } else if !s.bars.is_empty() {
            s.status = if s.bars.iter().all(|b| b.used_percent >= 100.0) {
                ProviderStatus::RateLimited
            } else {
                ProviderStatus::Connected
            };
        }
    }
    if ok || kept {
        *last = s.bars.clone();
    }
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Hub {
    pid: u32,
    http_port: u16,
    csrf_token: String,
}

fn netstat() -> Option<String> {
    let netstat = Path::new(&std::env::var_os("SystemRoot")?).join("System32/netstat.exe");
    let output = Command::new(netstat)
        .args(["-ano", "-p", "TCP"])
        .creation_flags(0x08000000) // CREATE_NO_WINDOW
        .output()
        .ok()?;
    Some(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn jwt_email(jwt: &str) -> Option<String> {
    use base64::Engine;
    let payload = jwt.split('.').nth(1)?.trim_end_matches('=');
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(payload)
        .ok()?;
    let claims: Value = serde_json::from_slice(&bytes).ok()?;
    string(&claims["email"]).map(|e| e.trim().to_owned())
}

fn profile_expected_email(profile_dir: &Path) -> Option<String> {
    let raw = t3::read_stable_json(&profile_dir.join("antigravity-acp/antigravity-oauth-token"))?;
    string(&raw["id_token_email"])
        .map(|e| e.trim().to_owned())
        .or_else(|| string(&raw["id_token"]).and_then(jwt_email))
        .or_else(|| string(&raw["token"]["id_token"]).and_then(jwt_email))
}

fn email_matches(expected: Option<&str>, actual: Option<&str>) -> bool {
    match expected {
        None => true,
        Some(want) => actual.is_some_and(|got| got.trim().eq_ignore_ascii_case(want.trim())),
    }
}

/// Ask a running Antigravity language server for the same quota summary its UI shows.
/// When `expected_email` is provided, rejects any response whose authenticated `userStatus.email`
/// does not match, guaranteeing one account's quota can never leak into another account's card.
fn ls_quota(
    a: &Agent,
    addr: &str,
    csrf: Option<&str>,
    expected_email: Option<&str>,
    s: &mut ProviderSnapshot,
) -> bool {
    let clean_csrf = match csrf {
        Some(raw) => match balance::clean_token(raw) {
            Some(tok) => Some(tok),
            None => return false,
        },
        None => None,
    };
    let rpc = |method, body| {
        let url = format!("http://{addr}/exa.language_server_pb.LanguageServerService/{method}");
        let mut req = a.post(&url).timeout(Duration::from_secs(4));
        if let Some(csrf) = clean_csrf {
            req = req.set("x-codeium-csrf-token", csrf);
        }
        capped_response(req.send_json(body))
    };
    let status = rpc("GetUserStatus", json!({})).ok();
    if expected_email.is_some() {
        let actual = status
            .as_ref()
            .and_then(|st| string(&st["userStatus"]["email"]));
        if !email_matches(expected_email, actual) {
            return false;
        }
    }
    let Ok(data) = rpc("RetrieveUserQuotaSummary", json!({"request":{}})) else {
        return false;
    };
    let bars = summary_bars(&data["response"]);
    if bars.is_empty() {
        return false;
    }
    s.bars = bars;
    s.status = if s.bars.iter().all(|b| b.used_percent >= 100.0) {
        ProviderStatus::RateLimited
    } else {
        ProviderStatus::Connected
    };
    if let Some(status) = status {
        let user = &status["userStatus"];
        s.plan = string(&user["userTier"]["name"])
            .or_else(|| string(&user["planStatus"]["planInfo"]["planName"]))
            .map(|v| v.trim_start_matches("Google ").to_owned());
    }
    true
}

fn is_daemon_discovery_file(name: &str) -> bool {
    (name.starts_with("hub_") || name.starts_with("cli_")) && name.ends_with(".json")
}

fn snapshot_daemon_files(daemon_dir: &Path) -> HashMap<std::ffi::OsString, Option<std::time::SystemTime>> {
    let Ok(dir) = fs::read_dir(daemon_dir) else {
        return HashMap::new();
    };
    dir.flatten()
        .filter(|f| is_daemon_discovery_file(&f.file_name().to_string_lossy()))
        .map(|f| {
            let mtime = f.metadata().and_then(|m| m.modified()).ok();
            (f.file_name(), mtime)
        })
        .collect()
}

fn find_pid_hub_file(
    daemon_dir: &Path,
    pid: u32,
    pre_existing: &HashMap<std::ffi::OsString, Option<std::time::SystemTime>>,
) -> Option<(PathBuf, Hub)> {
    let dir = fs::read_dir(daemon_dir).ok()?;
    let mut files: Vec<_> = dir
        .flatten()
        .filter(|f| is_daemon_discovery_file(&f.file_name().to_string_lossy()))
        .collect();
    files.sort_by_key(|f| std::cmp::Reverse(f.metadata().and_then(|m| m.modified()).ok()));
    for file in files {
        let name = file.file_name();
        let mtime = file.metadata().and_then(|m| m.modified()).ok();
        if let Some(prev_mtime) = pre_existing.get(&name) {
            if *prev_mtime == mtime {
                continue;
            }
        }
        let path = file.path();
        let Some(hub) = read(&path).and_then(|v| serde_json::from_value::<Hub>(v).ok()) else {
            continue;
        };
        if hub.pid == pid && hub.http_port != 0 {
            return Some((path, hub));
        }
    }
    None
}

fn daemon_quota(
    a: &Agent,
    daemon_dir: &Path,
    expected_email: Option<&str>,
    netstat_cache: &OnceLock<Option<String>>,
    s: &mut ProviderSnapshot,
) -> Option<()> {
    let dir = fs::read_dir(daemon_dir).ok()?;
    let mut files: Vec<_> = dir
        .flatten()
        .filter(|f| is_daemon_discovery_file(&f.file_name().to_string_lossy()))
        .collect();
    if files.is_empty() {
        return None;
    }
    // Closed hubs/CLIs leave discovery files behind. Only send the credential
    // to the loopback listener still owned by that file's process.
    let listeners = netstat_cache.get_or_init(netstat).as_deref()?;
    files.sort_by_key(|f| std::cmp::Reverse(f.metadata().and_then(|m| m.modified()).ok()));
    for file in files {
        let Some(hub) = read(&file.path()).and_then(|v| serde_json::from_value::<Hub>(v).ok())
        else {
            continue;
        };
        if hub.pid == 0 || hub.http_port == 0 {
            continue;
        }
        let addr = format!("127.0.0.1:{}", hub.http_port);
        let csrf = (!hub.csrf_token.is_empty()).then_some(hub.csrf_token.as_str());
        if owns_listener(listeners, &addr, hub.pid) && ls_quota(a, &addr, csrf, expected_email, s)
        {
            return Some(());
        }
    }
    None
}

fn desktop_quota(
    a: &Agent,
    home: &Path,
    expected_email: Option<&str>,
    netstat_cache: &OnceLock<Option<String>>,
    s: &mut ProviderSnapshot,
) -> Option<()> {
    daemon_quota(
        a,
        &home.join(".gemini/antigravity/daemon"),
        expected_email,
        netstat_cache,
        s,
    )
}

/// Newest Antigravity CLI (`agy`), as installed by T3 Code or on PATH.
fn agy_exe(home: &Path) -> Option<std::path::PathBuf> {
    let mut found: Vec<_> = fs::read_dir(home.join(".t3/tools/antigravity-acp/win32-x64/versions"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path().join("agy.exe"))
        .filter(|p| p.is_file())
        .collect();
    found.sort_by_key(|p| std::cmp::Reverse(p.metadata().and_then(|m| m.modified()).ok()));
    found.into_iter().next().or_else(|| {
        std::env::var_os("PATH").and_then(|paths| {
            std::env::split_paths(&paths)
                .filter(|d| d.is_absolute())
                .map(|d| d.join("agy.exe"))
                .find(|p| p.is_file())
        })
    })
}

/// Antigravity's own Google sign-in, which `agy` reads from Credential Manager.
fn signed_in() -> bool {
    use windows::{
        core::w,
        Win32::Security::Credentials::{CredFree, CredReadW, CREDENTIALW, CRED_TYPE_GENERIC},
    };
    unsafe {
        let mut p: *mut CREDENTIALW = std::ptr::null_mut();
        if CredReadW(w!("gemini:antigravity"), CRED_TYPE_GENERIC, 0, &mut p).is_err() || p.is_null()
        {
            return false;
        }
        CredFree(p as *const _);
        true
    }
}

/// Kills the child when dropped, and with Hoversage itself (job object) if it exits first.
struct Headless {
    child: std::process::Child,
    _job: Option<windows::Win32::Foundation::HANDLE>,
}
impl Drop for Headless {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some(job) = self._job {
            unsafe {
                let _ = windows::Win32::Foundation::CloseHandle(job);
            }
        }
    }
}
pub(super) fn kill_on_close(child: &std::process::Child) -> Option<windows::Win32::Foundation::HANDLE> {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::{
        Foundation::HANDLE,
        System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
            SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        },
    };
    unsafe {
        let job = CreateJobObjectW(None, None).ok()?;
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let ok = SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            &info as *const _ as *const _,
            std::mem::size_of_val(&info) as u32,
        )
        .is_ok()
            && AssignProcessToJobObject(job, HANDLE(child.as_raw_handle())).is_ok();
        if !ok {
            let _ = windows::Win32::Foundation::CloseHandle(job);
            return None;
        }
        Some(job)
    }
}

static RETRY_AT: OnceLock<Mutex<HashMap<String, std::time::Instant>>> = OnceLock::new();
static LOG_SEQ: AtomicU64 = AtomicU64::new(0);

pub(super) fn clear_backoff() {
    if let Some(lock) = RETRY_AT.get() {
        lock.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }
}

fn retry_blocked(key: &str) -> bool {
    RETRY_AT
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(key)
        .is_some_and(|t| std::time::Instant::now() < *t)
}

fn mark_retry_backoff(key: &str) {
    RETRY_AT
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(
            key.to_owned(),
            std::time::Instant::now() + Duration::from_secs(10 * 60),
        );
}

#[allow(clippy::too_many_arguments)]
fn spawn_agy_quota(
    a: &Agent,
    exe: &Path,
    gemini_dir: &Path,
    app_data_dir: &str,
    log_file: &Path,
    work_dir: &Path,
    force_file_storage: bool,
    expected_email: Option<&str>,
    s: &mut ProviderSnapshot,
) -> Option<()> {
    use std::io::Write;
    use std::process::Stdio;

    let mut cmd = Command::new(exe);
    cmd.arg("acp")
        .arg("--gemini-dir")
        .arg(gemini_dir)
        .args(["--app-data-dir", app_data_dir])
        .arg("--log-file")
        .arg(log_file)
        .current_dir(work_dir)
        .env("AGY_CLI_DISABLE_AUTO_UPDATE", "true")
        // Strip inherited Antigravity/Gemini env vars so a parent harness never overrides the target profile.
        .env_remove("ANTIGRAVITY_GEMINI_DIR")
        .env_remove("ANTIGRAVITY_APP_DATA_DIR")
        .env_remove("ANTIGRAVITY_LS_ADDRESS")
        .env_remove("ANTIGRAVITY_CSRF_TOKEN")
        .env_remove("GEMINI_HOME")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(0x08000000); // CREATE_NO_WINDOW

    if force_file_storage {
        // Force agy's composite_token_storage to read `<gemini_dir>/<app_data_dir>/antigravity-oauth-token`
        // instead of the shared Windows Credential Manager (`gemini:antigravity`) entry.
        // agy 1.6.1+ checks `AGY_CLI_FORCE_FILE_TOKEN_STORAGE`; older builds check `AGY_ACP_FORCE_FILE_STORAGE`.
        cmd.env("AGY_CLI_FORCE_FILE_TOKEN_STORAGE", "1")
            .env("AGY_ACP_FORCE_FILE_STORAGE", "1")
            .env("SSH_CONNECTION", "127.0.0.1 0 127.0.0.1 0");
    } else {
        cmd.env_remove("AGY_CLI_FORCE_FILE_TOKEN_STORAGE")
            .env_remove("AGY_ACP_FORCE_FILE_STORAGE")
            .env_remove("SSH_CONNECTION")
            .env_remove("SSH_CLIENT")
            .env_remove("SSH_TTY");
    }

    let daemon_dir = gemini_dir.join(app_data_dir).join("daemon");
    let pre_existing_hubs = snapshot_daemon_files(&daemon_dir);
    let child = cmd.spawn().ok()?;
    let job = kill_on_close(&child);
    let mut h = Headless { child, _job: job };
    let pid = h.child.id();
    let mut stdin = h.child.stdin.take()?;
    stdin
        .write_all(concat!(
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":1,"clientCapabilities":{}}}"#,
            "\n",
            r#"{"jsonrpc":"2.0","id":2,"method":"authenticate","params":{"methodId":"oauth-personal"}}"#,
            "\n"
        ).as_bytes())
        .ok()?;
    stdin.flush().ok()?;
    let mut own_hub_file: Option<PathBuf> = None;
    let mut found = None;
    let start = std::time::Instant::now();
    let mut last_netstat: Option<std::time::Instant> = None;
    while start.elapsed() < Duration::from_secs(25) {
        std::thread::sleep(Duration::from_millis(350));
        if matches!(h.child.try_wait(), Ok(Some(_))) {
            break;
        }
        // agy 1.6.1+ writes `<gemini_dir>/<app_data_dir>/daemon/cli_<port>.json` with a mandatory CSRF token.
        if let Some((path, hub)) = find_pid_hub_file(&daemon_dir, pid, &pre_existing_hubs) {
            own_hub_file = Some(path);
            let addr = format!("127.0.0.1:{}", hub.http_port);
            let csrf = (!hub.csrf_token.is_empty()).then_some(hub.csrf_token.as_str());
            if ls_quota(a, &addr, csrf, expected_email, s) {
                found = Some(());
                break;
            }
            continue;
        }
        // Fallback for older agy builds that expose an unauthenticated loopback listener without a discovery file.
        // Wait 2s for modern discovery files first and throttle netstat spawns to once every 2s.
        if start.elapsed() >= Duration::from_secs(2)
            && last_netstat.is_none_or(|t| t.elapsed() >= Duration::from_secs(2))
        {
            last_netstat = Some(std::time::Instant::now());
            if let Some(listeners) = netstat() {
                for addr in listening(&listeners, pid) {
                    if ls_quota(a, &addr, None, expected_email, s) {
                        found = Some(());
                        break;
                    }
                }
                if found.is_some() {
                    break;
                }
            }
        }
    }
    drop(stdin);
    drop(h);
    if let Some(path) = own_hub_file {
        let _ = fs::remove_file(path);
    }
    found
}

fn agy_scratch_dir() -> Option<std::path::PathBuf> {
    let base_dir = dirs::data_local_dir()?.join("Hoversage").join("agy");
    if let Ok(entries) = fs::read_dir(&base_dir) {
        let stale_cutoff = std::time::SystemTime::now()
            .checked_sub(Duration::from_secs(3600))
            .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
        for entry in entries.flatten() {
            let name = entry.file_name();
            if name.to_string_lossy().starts_with("pid-")
                && entry
                    .metadata()
                    .and_then(|m| m.modified())
                    .is_ok_and(|t| t < stale_cutoff)
            {
                let _ = fs::remove_dir_all(entry.path());
            }
        }
    }
    let seq = LOG_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = base_dir.join(format!("pid-{}-{seq}", std::process::id()));
    fs::create_dir_all(&dir).ok()?;
    Some(dir)
}

/// Start a short-lived hidden `agy` against an existing T3 Code Antigravity profile directory.
/// Tokens stay inside the profile's own file (never copied or written by Hoversage); logs go
/// to an ephemeral temp file that is deleted immediately when done.
fn headless_profile_quota(
    a: &Agent,
    home: &Path,
    profile_dir: &Path,
    retry_key: &str,
    expected_email: Option<&str>,
    s: &mut ProviderSnapshot,
) -> Option<()> {
    if retry_blocked(retry_key) {
        return None;
    }
    let exe = agy_exe(home)?;
    let scratch = agy_scratch_dir()?;
    let log_file = scratch.join("agy.log");
    let ok = spawn_agy_quota(
        a,
        &exe,
        profile_dir,
        "antigravity-acp",
        &log_file,
        &scratch,
        true,
        expected_email,
        s,
    );
    let _ = fs::remove_dir_all(&scratch);
    if ok.is_none() {
        mark_retry_backoff(retry_key);
    }
    ok
}

/// Without T3 profiles or the desktop app, start a private, hidden `agy` language server using
/// Antigravity's Windows Credential Manager login.
fn headless_standalone_quota(a: &Agent, home: &Path, s: &mut ProviderSnapshot) -> Option<()> {
    let retry_key = ProviderId::Antigravity.as_str();
    if retry_blocked(retry_key) {
        return None;
    }
    let exe = agy_exe(home)?;
    if !signed_in() {
        return None;
    }
    let scratch = agy_scratch_dir()?;
    let log_file = scratch.join("agy.log");
    let ok = spawn_agy_quota(
        a, &exe, &scratch, "agy", &log_file, &scratch, false, None, s,
    );
    let _ = fs::remove_dir_all(&scratch);
    if ok.is_none() {
        mark_retry_backoff(retry_key);
    }
    ok
}

fn parse_tcp_listener(line: &str) -> Option<(&str, u32)> {
    let mut f = line.split_whitespace();
    let proto = f.next()?;
    let local = f.next()?;
    let foreign = f.next()?;
    let _state = f.next()?;
    let pid = f.next()?;
    if f.next().is_some() || proto != "TCP" || foreign != "0.0.0.0:0" {
        return None;
    }
    Some((local, pid.parse().ok()?))
}

/// Loopback ports a process listens on.
fn listening(listeners: &str, pid: u32) -> Vec<String> {
    listeners
        .lines()
        .filter_map(parse_tcp_listener)
        .filter(|(local, row_pid)| *row_pid == pid && local.starts_with("127.0.0.1:"))
        .map(|(local, _)| local.to_owned())
        .collect()
}

fn owns_listener(listeners: &str, addr: &str, pid: u32) -> bool {
    listeners
        .lines()
        .filter_map(parse_tcp_listener)
        .any(|(local, row_pid)| row_pid == pid && local == addr)
}

/// Tightest Gemini model quota from fetchAvailableModels (the shared 5h pool).
fn gemini_5h(data: &Value) -> Option<UsageBar> {
    data["models"]
        .as_object()?
        .iter()
        .filter(|(m, _)| m.starts_with("gemini-"))
        .filter_map(|(_, v)| pool("gemini", &v["quotaInfo"]))
        .max_by(|a, b| a.used.total_cmp(&b.used))
        .map(|p| bar("Gemini · 5h", p.used, p.reset))
}

fn summary_bars(data: &Value) -> Vec<UsageBar> {
    let mut bars = Vec::new();
    for group in data["groups"].as_array().into_iter().flatten() {
        let Some(name) = string(&group["displayName"]).map(str::trim) else {
            continue;
        };
        let family = match name {
            "Gemini Models" => "Gemini",
            "Claude and GPT models" => "Claude & GPT",
            other if !other.is_empty() && other.len() <= 48 && !other.chars().any(char::is_control) => other,
            _ => "Quota",
        };
        let Some(buckets) = group["buckets"].as_array() else {
            continue;
        };
        for (window, label, window_secs) in [("5h", "5h", 5 * 3600i64), ("weekly", "Weekly", 7 * 86400i64)] {
            if let Some((fraction, reset)) = buckets.iter().find_map(|v| {
                if v["window"] != window || v["disabled"] == true {
                    return None;
                }
                Some((number(&v["remainingFraction"])?, epoch(&v["resetTime"])))
            }) {
                let mut b = bar(
                    &format!("{family} · {label}"),
                    (1. - fraction) * 100.,
                    reset,
                );
                b.window_seconds = Some(window_secs);
                bars.push(b);
            }
        }
    }
    bars
}

pub(super) fn google(a: &Agent, token: &str, s: &mut ProviderSnapshot) -> Result<()> {
    let ua = if s.id == ProviderId::Antigravity {
        "antigravity/1.0"
    } else {
        "gemini-cli"
    };
    load(s, |method, body| {
        let url = format!("https://cloudcode-pa.googleapis.com/v1internal:{method}");
        capped_response(auth(a.post(&url), token, ua).send_json(body)).map_err(|e| {
            if e == "Account access denied" {
                EXPIRED
            } else {
                e
            }
        })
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
    let unsupported = info["ineligibleTiers"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|t| t["reasonCode"] == "UNSUPPORTED_CLIENT");
    let id = string(project)
        .or_else(|| string(&project["id"]))
        .ok_or(if unsupported {
            UNSUPPORTED
        } else {
            "Google project unavailable"
        })?;
    let body = json!({"project":id});
    if s.id == ProviderId::Antigravity {
        s.bars = summary_bars(&post("retrieveUserQuotaSummary", body.clone())?);
        // The cloud summary only lists Claude & GPT; Gemini's 5h pool is on the model list.
        if !s.bars.iter().any(|b| b.label.starts_with("Gemini")) {
            if let Some(b) = post("fetchAvailableModels", body)
                .ok()
                .and_then(|m| gemini_5h(&m))
            {
                s.bars.insert(0, b);
            }
        }
        if s.bars.is_empty() {
            return Err("Antigravity quota summary unavailable");
        }
        s.status = if s.bars.iter().all(|b| b.used_percent >= 100.0) {
            ProviderStatus::RateLimited
        } else {
            ProviderStatus::Connected
        };
        return Ok(());
    }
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
    s.status = if s.bars.iter().all(|b| b.used_percent >= 100.0) {
        ProviderStatus::RateLimited
    } else {
        ProviderStatus::Connected
    };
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
        reset: epoch(&v["resetTime"]),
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
        let mut s = snapshot(ProviderId::GeminiCli);
        let mut calls = vec![];
        load(&mut s, |method, body| {
                calls.push(method.to_owned());
                if method == "loadCodeAssist" {
                    let expected = json!({"ideType":"IDE_UNSPECIFIED","pluginType":"GEMINI"});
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
    #[test]
    fn unsupported_personal_sign_in_is_reported() {
        let mut s = snapshot(ProviderId::GeminiCli);
        let r = load(&mut s, |_, _| {
            Ok(
                json!({"ineligibleTiers":[{"reasonCode":"UNSUPPORTED_CLIENT","tierId":"free-tier"}]}),
            )
        });
        assert_eq!(r, Err(UNSUPPORTED));
    }
    #[test]
    fn desktop_summary_matches_each_model_window() {
        let bucket = |window, fraction| json!({"window":window,"remainingFraction":fraction,"resetTime":"2026-12-05T10:45:11Z"});
        let groups = json!({"groups":[
            {"displayName":"Gemini Models","buckets":[bucket("weekly",0.33),bucket("5h",0.73)]},
            {"displayName":"Claude and GPT models","buckets":[bucket("weekly",0.54),bucket("5h",0.09)]}
        ]});
        let bars = summary_bars(&groups);
        assert_eq!(
            bars.iter()
                .map(|b| (b.label.as_str(), b.used_percent.round() as i32))
                .collect::<Vec<_>>(),
            [
                ("Gemini · 5h", 27),
                ("Gemini · Weekly", 67),
                ("Claude & GPT · 5h", 91),
                ("Claude & GPT · Weekly", 46)
            ]
        );
        assert!(bars.iter().all(|b| b.resets_at.is_some()));
        let mut s = snapshot(ProviderId::Antigravity);
        load(&mut s, |method, _| match method {
            "loadCodeAssist" => Ok(json!({"cloudaicompanionProject":"fixture"})),
            "retrieveUserQuotaSummary" => Ok(json!({"groups":[groups["groups"][1]]})),
            "fetchAvailableModels" => Ok(json!({"models":{
                "gemini-3-flash":{"quotaInfo":{"remainingFraction":0.6,"resetTime":"2026-12-05T10:46:34Z"}},
                "tab_flash":{"quotaInfo":{"remainingFraction":0.1}},
                "claude-x":{"quotaInfo":{"remainingFraction":0.1}}}})),
            _ => panic!("unexpected endpoint"),
        })
        .unwrap();
        assert_eq!(s.bars.len(), 3);
        assert_eq!(s.bars[0].label, "Gemini · 5h");
        assert!((s.bars[0].used_percent - 40.).abs() < 1e-9);
        assert_eq!(s.bars[1].label, "Claude & GPT · 5h");
    }
    #[test]
    fn missing_gemini_windows_come_from_last_sync() {
        let now = Utc::now();
        let soon = Some(now + chrono::Duration::hours(1));
        let mut last = vec![
            bar("Gemini · 5h", 30., soon),
            bar(
                "Gemini · Weekly",
                70.,
                Some(now - chrono::Duration::hours(1)),
            ),
            bar("Claude & GPT · 5h", 50., soon),
        ];
        let mut s = snapshot(ProviderId::Antigravity);
        s.status = ProviderStatus::Connected;
        s.bars = vec![bar("Claude & GPT · 5h", 91., soon)];
        fill_from_last(&mut s, &mut last, true, now);
        let labels: Vec<_> = s
            .bars
            .iter()
            .map(|b| (b.label.as_str(), b.used_percent))
            .collect();
        // Fresh value wins, expired window is dropped, live one is kept in order
        assert_eq!(labels, [("Gemini · 5h", 30.), ("Claude & GPT · 5h", 91.)]);
        assert!(s.note.is_some());
        // A failed fetch still shows unexpired windows, marked stale
        let mut s = snapshot(ProviderId::Antigravity);
        fill_from_last(&mut s, &mut last, false, now);
        assert_eq!((s.bars.len(), s.status), (2, ProviderStatus::Stale));
    }
    #[test]
    fn stale_hub_cannot_match_a_reused_port() {
        let row = " TCP 127.0.0.1:12345   0.0.0.0:0   LISTENING   5432";
        assert!(owns_listener(row, "127.0.0.1:12345", 5432));
        assert!(!owns_listener(row, "127.0.0.1:12345", 7777));
        let rows = "  TCP    127.0.0.1:56608        0.0.0.0:0              LISTENING       17608\n  TCP    192.168.1.2:56626  172.217.119.4:443      ESTABLISHED     17608\n  TCP    127.0.0.1:56609        0.0.0.0:0              LISTENING       9";
        assert_eq!(listening(rows, 17608), ["127.0.0.1:56608"]);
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
    fn email_identity_verification_blocks_cross_account_leaks() {
        assert!(email_matches(None, None));
        assert!(email_matches(None, Some("any@example.com")));
        assert!(email_matches(
            Some("Alice@Example.com"),
            Some("alice@example.com ")
        ));
        assert!(!email_matches(
            Some("alice@example.com"),
            Some("bob@example.com")
        ));
        assert!(!email_matches(Some("alice@example.com"), None));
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

        // prune_last_bars drops superseded bare "antigravity" when scoped keys exist
        let mut map = HashMap::from([
            ("antigravity".to_string(), vec![bar("Gemini · 5h", 20.0, None)]),
            (
                "antigravity:work".to_string(),
                vec![bar("Gemini · 5h", 40.0, None)],
            ),
            ("antigravity:empty".to_string(), vec![]),
        ]);
        prune_last_bars(&mut map);
        assert_eq!(map.len(), 1);
        assert!(map.contains_key("antigravity:work"));
    }

    #[test]
    fn jwt_email_extracts_claim_and_ignores_invalid_tokens() {
        use base64::Engine;
        let payload = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .encode(r#"{"email":"  Alice@Example.com "}"#);
        let jwt = format!("header.{payload}.sig");
        assert_eq!(jwt_email(&jwt).as_deref(), Some("Alice@Example.com"));
        assert_eq!(jwt_email("not-a-jwt"), None);
        assert_eq!(jwt_email("a.!!!.c"), None);
    }

    #[test]
    fn bars_eq_detects_identical_and_changed_bars() {
        let now = Utc::now();
        let a = vec![bar("Gemini · 5h", 25.0, Some(now))];
        let b = vec![bar("Gemini · 5h", 25.0, Some(now))];
        let c = vec![bar("Gemini · 5h", 26.0, Some(now))];
        assert!(bars_eq(&a, &b));
        assert!(!bars_eq(&a, &c));
    }

    #[test]
    fn capped_response_handles_auth_and_oversized_bodies() {
        let unauth = ureq::Response::new(401, "Unauthorized", "").unwrap();
        assert_eq!(
            capped_response(Err(ureq::Error::Status(401, unauth))),
            Err("Account access denied")
        );
        let ok = ureq::Response::new(200, "OK", r#"{"ok":true}"#).unwrap();
        assert_eq!(capped_response(Ok(ok)).unwrap()["ok"], true);
        let big = "a".repeat((MAX_HTTP_BODY as usize) + 16);
        let huge = ureq::Response::new(200, "OK", &big).unwrap();
        assert_eq!(capped_response(Ok(huge)), Err(INVALID));
    }

    #[test]
    fn transcript_full_fallback_avoids_double_counting_and_tracks_updates() {
        let root = std::env::temp_dir().join(format!(
            "hs-ag-transcripts-{}-{}",
            std::process::id(),
            Utc::now().timestamp_nanos_opt().unwrap()
        ));
        let now = Utc::now();
        let today = logs::local_date(now);
        let line = |n: u64| {
            json!({
                "created_at": now,
                "input_tokens": n,
                "output_tokens": 1
            })
            .to_string()
        };

        // Case 1: Only transcript_full.jsonl exists -> fallback counts it.
        let logs_a = root.join("conv-a/.system_generated/logs");
        fs::create_dir_all(&logs_a).unwrap();
        let full_a = logs_a.join("transcript_full.jsonl");
        fs::write(&full_a, format!("{}\n", line(10))).unwrap();
        let sum1 = scan_antigravity_logs(std::slice::from_ref(&root), today);
        assert_eq!((sum1.today_tokens, sum1.today_sessions), (11, 1));

        // Case 2: Both transcript.jsonl and transcript_full.jsonl exist -> only transcript.jsonl counts.
        let trans_a = logs_a.join("transcript.jsonl");
        fs::write(&trans_a, format!("{}\n", line(10))).unwrap();
        let sum2 = scan_antigravity_logs(std::slice::from_ref(&root), today);
        assert_eq!((sum2.today_tokens, sum2.today_sessions), (11, 1));

        // Case 3: Duplicate root in slice does not double-count.
        let sum3 = scan_antigravity_logs(&[root.clone(), root.join(".")], today);
        assert_eq!((sum3.today_tokens, sum3.today_sessions), (11, 1));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn profile_brain_roots_only_includes_standalone_for_primary() {
        let home = PathBuf::from("home");
        let primary = t3::T3Profile {
            id: "antigravity".into(),
            display_name: Some("Antigravity ME".into()),
            dir: PathBuf::from("p1"),
            is_primary: true,
        };
        let secondary = t3::T3Profile {
            id: "antigravity_antigravity_divy".into(),
            display_name: Some("Antigravity DIVY".into()),
            dir: PathBuf::from("p2"),
            is_primary: false,
        };
        assert_eq!(
            profile_brain_roots(&home, &primary),
            vec![
                PathBuf::from("p1/antigravity-acp/brain"),
                PathBuf::from("home/.gemini/antigravity/brain")
            ]
        );
        assert_eq!(
            profile_brain_roots(&home, &secondary),
            vec![PathBuf::from("p2/antigravity-acp/brain")]
        );
    }

    #[test]
    fn profile_expected_email_reads_nested_token_id_token() {
        use base64::Engine;
        let root = std::env::temp_dir().join(format!(
            "hs-ag-email-{}-{}",
            std::process::id(),
            Utc::now().timestamp_nanos_opt().unwrap()
        ));
        let acp = root.join("antigravity-acp");
        fs::create_dir_all(&acp).unwrap();
        let payload = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .encode(r#"{"email":"divy@example.com"}"#);
        let jwt = format!("h.{payload}.s");
        fs::write(
            acp.join("antigravity-oauth-token"),
            json!({"token": {"id_token": jwt}}).to_string(),
        )
        .unwrap();
        assert_eq!(
            profile_expected_email(&root).as_deref(),
            Some("divy@example.com")
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn daemon_discovery_finds_cli_and_hub_files_by_pid_with_csrf() {
        assert!(is_daemon_discovery_file("cli_56093.json"));
        assert!(is_daemon_discovery_file("hub_12345.json"));
        assert!(!is_daemon_discovery_file("other.json"));
        assert!(!is_daemon_discovery_file("cli_56093.txt"));

        let root = std::env::temp_dir().join(format!(
            "hs-ag-daemon-{}-{}",
            std::process::id(),
            Utc::now().timestamp_nanos_opt().unwrap()
        ));
        fs::create_dir_all(&root).unwrap();
        fs::write(
            root.join("cli_56091.json"),
            json!({"pid": 1111, "httpPort": 56091, "csrfToken": "tok-a"}).to_string(),
        )
        .unwrap();
        fs::write(
            root.join("cli_56092.json"),
            json!({"pid": 2222, "httpPort": 0, "csrfToken": "tok-zero"}).to_string(),
        )
        .unwrap();
        fs::write(
            root.join("cli_56093.json"),
            json!({"pid": 3333, "httpPort": 56093, "csrfToken": "tok-live"}).to_string(),
        )
        .unwrap();

        let empty = HashMap::new();
        let (path, hub) = find_pid_hub_file(&root, 3333, &empty).expect("matches live cli discovery");
        assert_eq!(path.file_name().and_then(|n| n.to_str()), Some("cli_56093.json"));
        assert_eq!(hub.http_port, 56093);
        assert_eq!(hub.csrf_token, "tok-live");
        assert!(find_pid_hub_file(&root, 2222, &empty).is_none());
        assert!(find_pid_hub_file(&root, 9999, &empty).is_none());
        // Pre-existing unchanged discovery files from a prior PID are rejected.
        let pre = snapshot_daemon_files(&root);
        assert!(find_pid_hub_file(&root, 3333, &pre).is_none());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn exhausted_quota_sets_rate_limited_and_sanitizes_group_labels() {
        let mut s = snapshot(ProviderId::Antigravity);
        load(&mut s, |method, _| match method {
            "loadCodeAssist" => Ok(json!({
                "currentTier": {"name": "Google AI Pro"},
                "cloudaicompanionProject": "proj-1"
            })),
            "retrieveUserQuotaSummary" => Ok(json!({
                "groups": [
                    {
                        "displayName": "Bad\nName",
                        "buckets": [{"window": "5h", "remainingFraction": 0.0}]
                    },
                    {
                        "displayName": "Gemini Models",
                        "buckets": [{"window": "5h", "remainingFraction": 0.0}]
                    }
                ]
            })),
            _ => Err(INVALID),
        })
        .unwrap();
        assert_eq!(s.status, ProviderStatus::RateLimited);
        assert_eq!(s.bars[0].label, "Quota · 5h");
        assert_eq!(s.bars[1].label, "Gemini · 5h");
    }

    #[test]
    fn merge_last_bars_preserves_expired_error_even_with_cached_bars() {
        let key = format!("ag-exp-test-{}", std::process::id());
        let mut s = snapshot_account(ProviderId::Antigravity, key.clone(), "Test".into());
        s.status = ProviderStatus::Connected;
        s.bars.push(UsageBar {
            label: "Gemini · 5h".into(),
            used_percent: 40.0,
            resets_at: Some(Utc::now() + chrono::Duration::hours(2)),
            window_seconds: None,
            detail: None,
        });
        let (res1, _) = merge_last_bars(&mut s, Ok(()));
        assert!(res1.is_ok());

        let mut expired = snapshot_account(ProviderId::Antigravity, key, "Test".into());
        let (res2, _) = merge_last_bars(&mut expired, Err(EXPIRED));
        assert_eq!(res2, Err(EXPIRED));
        assert_eq!(expired.bars.len(), 1);
    }

    #[test]
    fn fill_from_last_recomputes_rate_limited_when_restored_bar_is_available() {
        let now = Utc::now();
        let mut last = vec![UsageBar {
            label: "Gemini · 5h".into(),
            used_percent: 25.0,
            resets_at: Some(now + chrono::Duration::hours(2)),
            window_seconds: None,
            detail: None,
        }];
        let mut s = snapshot(ProviderId::Antigravity);
        s.status = ProviderStatus::RateLimited;
        s.bars.push(UsageBar {
            label: "Claude & GPT · 5h".into(),
            used_percent: 100.0,
            resets_at: Some(now + chrono::Duration::hours(2)),
            window_seconds: None,
            detail: None,
        });
        fill_from_last(&mut s, &mut last, true, now);
        assert_eq!(s.status, ProviderStatus::Connected);
        assert_eq!(s.bars.len(), 2);
    }
}
