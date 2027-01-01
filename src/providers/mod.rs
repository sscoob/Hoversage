mod antigravity;
mod balance;
mod claude;
mod cline;
mod codex;
mod copilot;
mod cursor;
mod gemini;
mod kiro;
mod localdb;
mod logs;
mod roo;
mod sqlite;
mod t3;
mod vibe;

use crate::types::*;
use chrono::{DateTime, Utc};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    fs::File,
    io::Read,
    path::Path,
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};
use crate::http::{self, Agent};

type Result<T> = std::result::Result<T, &'static str>;
const INVALID: &str = "Unrecognized usage response";
/// The provider's own app owns the login and refreshes it the next time it runs.
const EXPIRED: &str = "Sign-in expired";

fn agent() -> &'static Agent {
    static AGENT: Agent = Agent::new(
        Duration::from_secs(5),
        Duration::from_secs(8),
        Duration::from_secs(15),
    );
    &AGENT
}

fn response(r: std::result::Result<http::Response, http::Error>) -> Result<Value> {
    let r = r.map_err(|err| match err {
        http::Error::Status(401 | 403, _) => "Account access denied",
        http::Error::Status(429, _) => "Too many requests",
        _ => "Usage service unavailable",
    })?;
    if !(200..300).contains(&r.status()) {
        return Err("Usage service unavailable");
    }
    let body = r.body();
    if body.len() > 4 * 1024 * 1024 {
        return Err(INVALID);
    }
    serde_json::from_slice(body).map_err(|_| INVALID)
}

fn auth<'a>(req: http::Request<'a>, token: &str, user_agent: &str) -> http::Request<'a> {
    req.set("Authorization", &format!("Bearer {token}"))
        .set("User-Agent", user_agent)
        .set("Accept", "application/json")
}

fn read(path: &Path) -> Option<Value> {
    let file = File::open(path).ok()?;
    let meta = file.metadata().ok()?;
    const MAX_JSON_BYTES: u64 = 32 * 1024 * 1024;
    if !meta.is_file() || meta.len() > MAX_JSON_BYTES {
        return None;
    }
    serde_json::from_reader(std::io::BufReader::new(file.take(MAX_JSON_BYTES + 1))).ok()
}
fn string(v: &Value) -> Option<&str> {
    v.as_str().filter(|s| !s.trim().is_empty())
}
fn number(v: &Value) -> Option<f64> {
    v.as_f64()
        .or_else(|| v.as_str()?.trim().parse().ok())
        .filter(|n| n.is_finite())
}
fn date(v: &Value) -> Option<DateTime<Utc>> {
    v.as_str()?.trim().parse().ok()
}
fn epoch(v: &Value) -> Option<DateTime<Utc>> {
    number(v)
        .filter(|n| *n > 0.0)
        .and_then(|n| {
            let secs = if n >= 1e15 {
                n / 1_000_000.0
            } else if n > 1e12 {
                n / 1_000.0
            } else {
                n
            };
            if !secs.is_finite() || secs <= 0.0 || secs > 253_402_300_799.0 {
                return None;
            }
            DateTime::from_timestamp(secs as i64, 0)
        })
        .or_else(|| date(v))
}
fn title_case(raw: &str) -> String {
    let mut out = String::new();
    for (i, w) in raw.split_whitespace().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        let mut c = w.chars();
        if let Some(f) = c.next() {
            out.extend(f.to_uppercase());
            out.extend(c.flat_map(char::to_lowercase));
        }
    }
    out
}
fn clamp_percent(used: f64) -> f64 {
    if used.is_finite() {
        used.clamp(0., 100.)
    } else {
        0.
    }
}

/// Zero-dependency RFC 4648 base64url (no padding) decoder for local JWT claims.
fn decode_base64url(input: &str) -> Option<Vec<u8>> {
    let bytes = input.as_bytes();
    if bytes.len() % 4 == 1 {
        return None;
    }
    let val = |b: u8| -> Option<u32> {
        match b {
            b'A'..=b'Z' => Some((b - b'A') as u32),
            b'a'..=b'z' => Some((b - b'a' + 26) as u32),
            b'0'..=b'9' => Some((b - b'0' + 52) as u32),
            b'-' => Some(62),
            b'_' => Some(63),
            _ => None,
        }
    };
    let mut out = Vec::with_capacity((bytes.len() * 3) / 4);
    let (chunks, rem) = bytes.as_chunks::<4>();
    for c in chunks {
        let v = (val(c[0])? << 18) | (val(c[1])? << 12) | (val(c[2])? << 6) | val(c[3])?;
        out.push((v >> 16) as u8);
        out.push((v >> 8) as u8);
        out.push(v as u8);
    }
    match rem.len() {
        0 => {}
        2 => {
            let v1 = val(rem[1])?;
            if (v1 & 0x0f) != 0 {
                return None;
            }
            let v = (val(rem[0])? << 18) | (v1 << 12);
            out.push((v >> 16) as u8);
        }
        3 => {
            let v2 = val(rem[2])?;
            if (v2 & 0x03) != 0 {
                return None;
            }
            let v = (val(rem[0])? << 18) | (val(rem[1])? << 12) | (v2 << 6);
            out.push((v >> 16) as u8);
            out.push((v >> 8) as u8);
        }
        _ => return None,
    }
    Some(out)
}

#[cfg(test)]
fn encode_base64url(input: impl AsRef<[u8]>) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let bytes = input.as_ref();
    let mut out = String::with_capacity((bytes.len() * 4).div_ceil(3));
    let (chunks, rem) = bytes.as_chunks::<3>();
    for c in chunks {
        let v = (u32::from(c[0]) << 16) | (u32::from(c[1]) << 8) | u32::from(c[2]);
        out.push(TABLE[((v >> 18) & 63) as usize] as char);
        out.push(TABLE[((v >> 12) & 63) as usize] as char);
        out.push(TABLE[((v >> 6) & 63) as usize] as char);
        out.push(TABLE[(v & 63) as usize] as char);
    }
    match rem.len() {
        1 => {
            let v = u32::from(rem[0]) << 16;
            out.push(TABLE[((v >> 18) & 63) as usize] as char);
            out.push(TABLE[((v >> 12) & 63) as usize] as char);
        }
        2 => {
            let v = (u32::from(rem[0]) << 16) | (u32::from(rem[1]) << 8);
            out.push(TABLE[((v >> 18) & 63) as usize] as char);
            out.push(TABLE[((v >> 12) & 63) as usize] as char);
            out.push(TABLE[((v >> 6) & 63) as usize] as char);
        }
        _ => {}
    }
    out
}

fn bar(label: &str, used: f64, resets_at: Option<DateTime<Utc>>) -> UsageBar {
    UsageBar {
        window_seconds: None,
        label: label.into(),
        used_percent: clamp_percent(used),
        resets_at,
        detail: None,
    }
}
fn snapshot(id: ProviderId) -> ProviderSnapshot {
    ProviderSnapshot {
        id,
        account_id: None,
        account_label: None,
        nickname: None,
        profile_aliases: None,
        name: id.display_name().into(),
        status: ProviderStatus::NotDetected,
        plan: None,
        badge: None,
        bars: vec![],
        daily_tokens: Vec::new(),
        local_tokens: None,
        note: None,
        fetched_at: Utc::now(),
    }
}

fn snapshot_account(id: ProviderId, account_id: String, display_name: String) -> ProviderSnapshot {
    ProviderSnapshot {
        id,
        account_id: Some(account_id),
        account_label: Some(display_name.clone()),
        nickname: None,
        profile_aliases: None,
        name: display_name,
        status: ProviderStatus::NotDetected,
        plan: None,
        badge: None,
        bars: vec![],
        daily_tokens: Vec::new(),
        local_tokens: None,
        note: None,
        fetched_at: Utc::now(),
    }
}

fn snapshot_content_eq(a: &ProviderSnapshot, b: &ProviderSnapshot) -> bool {
    a.status == b.status
        && a.plan == b.plan
        && a.badge == b.badge
        && a.note == b.note
        && a.name == b.name
        && a.account_label == b.account_label
        && a.profile_aliases == b.profile_aliases
        && a.bars.len() == b.bars.len()
        && a.bars.iter().zip(&b.bars).all(|(x, y)| {
            x.label == y.label
                && (x.used_percent - y.used_percent).abs() < 0.05
                && x.resets_at == y.resets_at
                && x.window_seconds == y.window_seconds
                && x.detail == y.detail
        })
        && a.local_tokens.map(|t| (t.today_tokens, t.week_tokens, t.month_tokens, t.today_sessions))
            == b.local_tokens
                .map(|t| (t.today_tokens, t.week_tokens, t.month_tokens, t.today_sessions))
}

fn finish_probe(mut s: ProviderSnapshot, result: Result<()>) -> (ProviderSnapshot, bool) {
    if let Err(msg) = result {
        s.status = ProviderStatus::Error;
        s.note = Some(msg.into());
    }
    let fresh = matches!(
        s.status,
        ProviderStatus::Connected | ProviderStatus::RateLimited
    );
    let mut cache = last_good().lock().unwrap_or_else(|e| e.into_inner());
    let key = s.key();
    let meaningful_change = if fresh {
        cache.get(&key).is_none_or(|prev| {
            !snapshot_content_eq(prev, &s)
                || (s.fetched_at - prev.fetched_at) >= chrono::Duration::minutes(5)
        })
    } else {
        false
    };
    let removed = s.status == ProviderStatus::NotDetected && cache.remove(&key).is_some();
    // Cache fallback can replace the login error with cached numbers or an offline hint.
    let expired = s.status == ProviderStatus::Error && s.note.as_deref() == Some(EXPIRED);
    let mut shown = with_last_good(s, &mut cache, Utc::now());
    if expired {
        shown.status = ProviderStatus::Expired;
    }
    (shown, meaningful_change || removed)
}

/// Clear transient CLI/process retry backoffs on explicit user manual refresh.
/// Preserves remote API 429 rate-limit backoffs (e.g. Claude) so manual refresh stays polite.
pub fn clear_transient_backoffs() {
    antigravity::clear_backoff();
    copilot::clear_backoff();
    cursor::clear_auth_cache();
    gemini::clear_backoff();
    kiro::clear_backoff();
}

fn probe(
    id: ProviderId,
    a: &Agent,
    home: &Path,
    skip_accounts: &HashSet<String>,
    aliases: &HashMap<String, Vec<String>>,
) -> Vec<(ProviderSnapshot, bool)> {
    match id {
        ProviderId::Antigravity => antigravity::fetch_all(a, home, skip_accounts),
        ProviderId::Claude => claude::fetch_all(a, home, skip_accounts, aliases),
        ProviderId::Codex => codex::fetch_all(a, home, skip_accounts, aliases),
        _ => {
            let mut s = snapshot(id);
            if skip_accounts.contains(&s.key()) {
                return vec![(s, false)];
            }
            let result = match id {
                ProviderId::Copilot => copilot::fetch(a, home, &mut s),
                ProviderId::GeminiCli => gemini::fetch(a, home, &mut s),
                ProviderId::Kiro => kiro::fetch(a, home, &mut s),
                ProviderId::Cursor => cursor::fetch(a, &mut s),
                ProviderId::RooCode => roo::fetch(&mut s),
                ProviderId::OpenRouter
                | ProviderId::DeepSeek
                | ProviderId::Moonshot
                | ProviderId::SiliconFlow
                | ProviderId::Zai
                | ProviderId::Synthetic
                | ProviderId::Novita
                | ProviderId::Venice
                | ProviderId::NanoGpt
                | ProviderId::Chutes
                | ProviderId::MiniMax
                | ProviderId::Requesty
                | ProviderId::Hyperbolic => balance::fetch(a, &mut s),
                ProviderId::Cline => cline::fetch(a, home, &mut s),
                ProviderId::MistralVibe => vibe::fetch(a, home, &mut s),
                ProviderId::OpenCode => localdb::fetch(home, "opencode", &mut s),
                ProviderId::Kilo => localdb::fetch(home, "kilo", &mut s),
                ProviderId::Antigravity | ProviderId::Claude | ProviderId::Codex => unreachable!(),
            };
            vec![finish_probe(s, result)]
        }
    }
}

fn prune_last_good(cache: &mut HashMap<String, ProviderSnapshot>, now: DateTime<Utc>) {
    let max_age = chrono::Duration::days(7);
    cache.retain(|_, s| now - s.fetched_at < max_age);
    // Claude and Codex keep the unscoped default alongside T3 profiles.
    if cache
        .values()
        .any(|s| s.id == ProviderId::Antigravity && s.account_id.is_some())
    {
        cache.remove(ProviderId::Antigravity.as_str());
    }
}

fn prune_stale_accounts(
    cache: &mut HashMap<String, ProviderSnapshot>,
    id: ProviderId,
    returned_keys: &HashSet<String>,
    skip_accounts: &HashSet<String>,
) -> bool {
    let before = cache.len();
    cache.retain(|k, s| s.id != id || returned_keys.contains(k) || skip_accounts.contains(k));
    cache.len() != before
}

fn persist_last_good() {
    let Some(f) = cache_file() else { return };
    let _guard = PERSIST_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let serialized = {
        let mut cache = last_good().lock().unwrap_or_else(|e| e.into_inner());
        prune_last_good(&mut cache, Utc::now());
        serde_json::to_vec(&*cache).ok()
    };
    if let Some(json) = serialized {
        let _ = crate::config::write_atomic(&f, &json);
    }
}

// Persisted (usage numbers only, never tokens) so a restart during an outage still shows data.
fn cache_file() -> Option<std::path::PathBuf> {
    crate::win_util::config_dir().map(|d| d.join("Hoversage").join("last_good.json"))
}

fn last_good() -> &'static Mutex<HashMap<String, ProviderSnapshot>> {
    LAST_GOOD.get_or_init(|| {
        Mutex::new(
            cache_file()
                .and_then(|f| read(&f))
                .map(|v| load_cache(&v))
                .unwrap_or_default(),
        )
    })
}

/// Last saved numbers, shown the moment Hoversage starts while the first sync runs.
/// Anything older than a few minutes is marked Cached so it never passes as live.
pub fn cached_report(
    skip: &HashSet<ProviderId>,
    skip_accounts: &HashSet<String>,
) -> Option<UsageReport> {
    let now = Utc::now();
    let cache = last_good().lock().unwrap_or_else(|e| e.into_inner());
    let mut providers = Vec::new();
    for &id in ProviderId::all() {
        if skip.contains(&id) {
            continue;
        }
        let mut group: Vec<&ProviderSnapshot> = cache
            .values()
            .filter(|s| {
                s.id == id
                    && !skip_accounts.contains(&s.key())
                    && now - s.fetched_at < chrono::Duration::hours(CACHE_HOURS)
            })
            .collect();
        // If multi-account entries exist for this provider, drop any stale legacy single-account entry.
        if id == ProviderId::Antigravity && group.iter().any(|s| s.account_id.is_some()) {
            group.retain(|s| s.account_id.is_some());
        }
        group.sort_by(|a, b| {
            let a_default = a.account_id.is_none();
            let b_default = b.account_id.is_none();
            let a_primary = a.account_id.as_deref() == Some(id.as_str());
            let b_primary = b.account_id.as_deref() == Some(id.as_str());
            b_default
                .cmp(&a_default)
                .then_with(|| b_primary.cmp(&a_primary))
                .then_with(|| {
                    a.name
                        .to_ascii_lowercase()
                        .cmp(&b.name.to_ascii_lowercase())
                })
                .then_with(|| a.key().cmp(&b.key()))
        });
        for s in group {
            let had_bars = !s.bars.is_empty();
            let shown = fresh_or_cached(s.clone(), now);
            if had_bars && shown.bars.is_empty() && shown.badge.is_none() {
                continue;
            }
            providers.push(shown);
        }
    }
    let updated_at = providers.iter().map(|s| s.fetched_at).min()?;
    Some(UsageReport {
        daily_tokens: crate::history::populate(
            chrono::Local::now().date_naive(),
            &mut providers,
            false,
        ),
        providers,
        updated_at,
    })
}

fn fresh_or_cached(mut s: ProviderSnapshot, now: DateTime<Utc>) -> ProviderSnapshot {
    // Windows that already reset no longer show their old numbers.
    s.bars.retain(|b| b.resets_at.is_none_or(|r| r > now));
    if s.fetched_at.with_timezone(&chrono::Local).date_naive()
        != now.with_timezone(&chrono::Local).date_naive()
    {
        s.local_tokens = None;
    }
    if now - s.fetched_at >= chrono::Duration::minutes(10) {
        s.status = ProviderStatus::Stale;
        s.note = Some(format!(
            "Last synced {} ago",
            format_elapsed(now, s.fetched_at)
        ));
    }
    s
}

/// Inspect a cached `last_good` snapshot for `key` if it is still within `CACHE_HOURS` and has
/// at least one unexpired bar (or badge). Returns `(fetched_at, plan)`.
fn last_good_info(key: &str, now: DateTime<Utc>) -> Option<(DateTime<Utc>, Option<String>)> {
    let cache = last_good().lock().unwrap_or_else(|e| e.into_inner());
    let old = cache.get(key)?;
    if now - old.fetched_at >= chrono::Duration::hours(CACHE_HOURS) {
        return None;
    }
    let has_unexpired = old.bars.iter().any(|b| b.resets_at.is_none_or(|r| r > now));
    (has_unexpired || old.badge.is_some()).then(|| (old.fetched_at, old.plan.clone()))
}

/// Entry by entry, so a provider this build does not know (another version wrote it)
/// is skipped instead of discarding the whole cache. Supports both legacy `ProviderId` keys
/// and multi-account `"provider:account_id"` keys.
fn load_cache(v: &Value) -> HashMap<String, ProviderSnapshot> {
    v.as_object()
        .into_iter()
        .flatten()
        .filter_map(|(k, s)| {
            let mut snapshot: ProviderSnapshot = serde_json::from_value(s.clone()).ok()?;
            for b in &mut snapshot.bars {
                b.used_percent = clamp_percent(b.used_percent);
            }
            let expected = snapshot.key();
            (expected == *k || (snapshot.account_id.is_none() && snapshot.id.as_str() == *k))
                .then_some((expected, snapshot))
        })
        .collect()
}

/// Last successful snapshot per provider/account, so a brief outage or rate limit shows
/// the previous numbers (marked Cached) instead of an empty error card.
static LAST_GOOD: OnceLock<Mutex<HashMap<String, ProviderSnapshot>>> = OnceLock::new();
static PERSIST_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
const CACHE_HOURS: i64 = 6;

fn with_last_good(
    s: ProviderSnapshot,
    cache: &mut HashMap<String, ProviderSnapshot>,
    now: DateTime<Utc>,
) -> ProviderSnapshot {
    let key = s.key();
    match s.status {
        ProviderStatus::Connected | ProviderStatus::RateLimited => {
            cache.insert(key, s.clone());
            s
        }
        ProviderStatus::Error => match cache.get(&key) {
            // An expired login means the app has not run since, so the last numbers still
            // hold, each until its own window resets.
            Some(old)
                if if s.note.as_deref() == Some(EXPIRED) {
                    old.bars.iter().any(|b| b.resets_at.is_none_or(|r| r > now))
                        || (old.bars.is_empty() && old.badge.is_some())
                } else {
                    now - old.fetched_at < chrono::Duration::hours(CACHE_HOURS)
                        && (old.bars.is_empty()
                            || old.bars.iter().any(|b| b.resets_at.is_none_or(|r| r > now))
                            || old.badge.is_some())
                } =>
            {
                let mut old = old.clone();
                old.name = s.name;
                old.account_id = s.account_id;
                old.account_label = s.account_label;
                old.plan = s.plan.or(old.plan);
                old.profile_aliases = s.profile_aliases.or(old.profile_aliases);
                old.bars.retain(|b| b.resets_at.is_none_or(|r| r > now));
                old.status = ProviderStatus::Stale;
                old.note = Some(format!(
                    "Last synced {} ago",
                    format_elapsed(now, old.fetched_at)
                ));
                let same_local_day = old.fetched_at.with_timezone(&chrono::Local).date_naive()
                    == now.with_timezone(&chrono::Local).date_naive();
                old.local_tokens = s
                    .local_tokens
                    .or_else(|| same_local_day.then_some(old.local_tokens).flatten());
                old
            }
            _ if s.note.as_deref() == Some(EXPIRED) => ProviderSnapshot {
                status: ProviderStatus::NotDetected,
                note: Some(format!("Open {} once to sync", s.alert_label())),
                ..s
            },
            _ => s,
        },
        _ => s,
    }
}

struct ProbeBatch {
    id: ProviderId,
    probed: bool,
    items: Vec<(ProviderSnapshot, bool)>,
}

fn partial_report(
    ids: &[ProviderId],
    batches: &HashMap<ProviderId, ProbeBatch>,
    old: &UsageReport,
) -> UsageReport {
    let mut providers = Vec::new();
    for id in ids {
        let prior = old.providers.iter().filter(|p| p.id == *id);
        let Some(batch) = batches.get(id) else {
            providers.extend(prior.cloned());
            continue;
        };
        // Keep the previous history on each replacement account until the final
        // pass has recorded today's samples.
        for (p, _) in &batch.items {
            let mut p = p.clone();
            if let Some(saved) = prior.clone().find(|q| q.account_id == p.account_id) {
                p.daily_tokens.clone_from(&saved.daily_tokens);
            }
            providers.push(p);
        }
    }
    UsageReport {
        providers,
        daily_tokens: old.daily_tokens.clone(),
        updated_at: old.updated_at,
    }
}

/// Collect in completion order but publish in registry order. A fixed deadline
/// flushes even when the remaining workers are blocked on network timeouts.
fn collect_probes(
    ids: &[ProviderId],
    previous: Option<&UsageReport>,
    mut progress: impl FnMut(UsageReport),
    run: impl Fn(ProviderId) -> (bool, Vec<(ProviderSnapshot, bool)>) + Sync,
) -> Vec<ProbeBatch> {
    use std::sync::mpsc::{channel, RecvTimeoutError};
    let mut batches = HashMap::new();
    std::thread::scope(|scope| {
        let (tx, rx) = channel();
        for &id in ids {
            let tx = tx.clone();
            let run = &run;
            scope.spawn(move || {
                let (probed, items) =
                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(id)))
                        .unwrap_or_else(|_| {
                            let mut s = snapshot(id);
                            s.status = ProviderStatus::Error;
                            s.note = Some("Provider check failed".into());
                            (false, vec![(s, false)])
                        });
                let _ = tx.send(ProbeBatch { id, probed, items });
            });
        }
        drop(tx);
        let mut deadline: Option<Instant> = None;
        while batches.len() < ids.len() {
            let next = match deadline {
                Some(end) => rx.recv_timeout(end.saturating_duration_since(Instant::now())),
                None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match next {
                Ok(batch) => {
                    batches.insert(batch.id, batch);
                    if previous.is_some() {
                        deadline.get_or_insert_with(|| Instant::now() + Duration::from_millis(150));
                    }
                }
                Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => {
                    deadline = None;
                    if let Some(old) = previous {
                        progress(partial_report(ids, &batches, old));
                    }
                }
            }
        }
    });
    ids.iter().filter_map(|id| batches.remove(id)).collect()
}

/// Providers that produce local token telemetry (`local_tokens`).
pub const LOCAL_TOKEN_PROVIDERS: &[ProviderId] = &[
    ProviderId::Claude,
    ProviderId::Codex,
    ProviderId::Antigravity,
    ProviderId::GeminiCli,
    ProviderId::Cline,
    ProviderId::RooCode,
    ProviderId::MistralVibe,
    ProviderId::OpenCode,
    ProviderId::Kilo,
];

/// Cheap check to skip spawning OS threads for API-key balance providers whose env var is unset.
fn is_inline_not_detected(id: ProviderId) -> bool {
    matches!(
        id,
        ProviderId::OpenRouter
            | ProviderId::DeepSeek
            | ProviderId::Moonshot
            | ProviderId::SiliconFlow
            | ProviderId::Zai
            | ProviderId::Synthetic
            | ProviderId::Novita
            | ProviderId::Venice
            | ProviderId::NanoGpt
            | ProviderId::Chutes
            | ProviderId::MiniMax
            | ProviderId::Requesty
            | ProviderId::Hyperbolic
    ) && !balance::has_env_key(id)
}

fn probe_local_tokens_only(
    id: ProviderId,
    home: &Path,
    skip_accounts: &HashSet<String>,
    aliases: &HashMap<String, Vec<String>>,
) -> Vec<(ProviderSnapshot, bool)> {
    match id {
        ProviderId::Claude => claude::fetch_local_tokens_only(home, skip_accounts, aliases),
        ProviderId::Codex => codex::fetch_local_tokens_only(home, skip_accounts, aliases),
        ProviderId::Antigravity => antigravity::fetch_local_tokens_only(home, skip_accounts),
        _ => {
            let mut s = snapshot(id);
            if skip_accounts.contains(&s.key()) {
                return vec![(s, false)];
            }
            match id {
                ProviderId::GeminiCli => gemini::fetch_local_tokens_only(home, &mut s),
                ProviderId::Cline => cline::fetch_local_tokens_only(home, &mut s),
                ProviderId::MistralVibe => vibe::fetch_local_tokens_only(home, &mut s),
                ProviderId::RooCode => {
                    let _ = roo::fetch(&mut s);
                }
                ProviderId::OpenCode => {
                    let _ = localdb::fetch(home, "opencode", &mut s);
                }
                ProviderId::Kilo => {
                    let _ = localdb::fetch(home, "kilo", &mut s);
                }
                _ => {}
            }
            vec![(s, false)]
        }
    }
}

/// Narrow `ProviderId::all()` to providers that can match a CLI `--provider <query>` filter
/// (checking provider ID/names, account nicknames, and T3 profile names) BEFORE spawning probes.
pub fn matching_provider_ids(
    query: &str,
    skip: &HashSet<ProviderId>,
    nicknames: &HashMap<String, String>,
    local_tokens_only: bool,
) -> Vec<ProviderId> {
    let q = query.trim().to_lowercase();
    let base: &[ProviderId] = if local_tokens_only {
        LOCAL_TOKEN_PROVIDERS
    } else {
        ProviderId::all()
    };
    if q.is_empty() {
        return base.iter().copied().filter(|id| !skip.contains(id)).collect();
    }
    let home = crate::win_util::home_dir();
    base.iter()
        .copied()
        .filter(|id| {
            if skip.contains(id) {
                return false;
            }
            let id_str = id.as_str();
            if id_str.to_lowercase().contains(&q)
                || id.display_name().to_lowercase().contains(&q)
                || id.short_name().to_lowercase().contains(&q)
            {
                return true;
            }
            if nicknames.iter().any(|(k, v)| {
                (k == id_str || k.strip_prefix(id_str).is_some_and(|r| r.starts_with(':')))
                    && (k.to_lowercase().contains(&q) || v.to_lowercase().contains(&q))
            }) {
                return true;
            }
            if let Some(ref h) = home {
                match id {
                    ProviderId::Claude => {
                        return t3::has_profile_matching_query(h, &["claudeAgent", "claude"], &q);
                    }
                    ProviderId::Codex => {
                        return t3::has_profile_matching_query(h, &["codex"], &q);
                    }
                    ProviderId::Antigravity => {
                        return t3::has_profile_matching_query(h, &["antigravity"], &q);
                    }
                    _ => {}
                }
            }
            false
        })
        .collect()
}

fn persist_all_scan_caches() {
    claude::persist_scan_cache();
    codex::persist_scan_cache();
    antigravity::persist_scan_cache();
}

/// Check every provider except `skip` and `skip_accounts` (hidden in Settings: never read or contacted).
pub fn fetch_all(
    skip: &HashSet<ProviderId>,
    skip_accounts: &HashSet<String>,
    aliases: &HashMap<String, Vec<String>>,
) -> UsageReport {
    fetch_all_streaming(skip, skip_accounts, aliases, None, |_| {})
}

/// Targeted CLI fetch: probes only `ids`, optionally using the local-tokens-only fast path
/// (zero network calls, zero subprocesses) for `--history` and `--tokens`.
pub fn fetch_selected(
    ids: &[ProviderId],
    skip_accounts: &HashSet<String>,
    aliases: &HashMap<String, Vec<String>>,
    local_only: bool,
    record_history: bool,
) -> UsageReport {
    let home = crate::win_util::home_dir();
    if local_only {
        let results = collect_probes(ids, None, |_| {}, |id| {
            home.as_ref().map_or_else(
                || (false, vec![(snapshot(id), false)]),
                |p| (true, probe_local_tokens_only(id, p, skip_accounts, aliases)),
            )
        });
        persist_all_scan_caches();
        let mut providers = Vec::new();
        for batch in results {
            for (s, _) in batch.items {
                providers.push(s);
            }
        }
        let updated_at = Utc::now();
        let today = updated_at.with_timezone(&chrono::Local).date_naive();
        return UsageReport {
            daily_tokens: crate::history::populate(today, &mut providers, record_history),
            providers,
            updated_at,
        };
    }

    let a = agent();
    let results = collect_probes(ids, None, |_| {}, |id| {
        if is_inline_not_detected(id) {
            let s = snapshot(id);
            let removed = if skip_accounts.contains(&s.key()) {
                false
            } else {
                let mut cache = last_good().lock().unwrap_or_else(|e| e.into_inner());
                cache.remove(&s.key()).is_some()
            };
            return (true, vec![(s, removed)]);
        }
        home.as_ref().map_or_else(
            || (false, vec![(snapshot(id), false)]),
            |p| (true, probe(id, a, p, skip_accounts, aliases)),
        )
    });
    let mut cache_changed = false;
    let mut providers = Vec::new();
    let mut stale_checks: Vec<(ProviderId, HashSet<String>)> = Vec::new();
    for batch in results {
        let mut keys = HashSet::with_capacity(batch.items.len());
        for (s, changed) in batch.items {
            cache_changed |= changed;
            keys.insert(s.key());
            providers.push(s);
        }
        if batch.probed {
            stale_checks.push((batch.id, keys));
        }
    }
    if !stale_checks.is_empty() {
        let mut cache = last_good().lock().unwrap_or_else(|e| e.into_inner());
        for (id, keys) in stale_checks {
            cache_changed |= prune_stale_accounts(&mut cache, id, &keys, skip_accounts);
        }
    }
    if cache_changed {
        persist_last_good();
    }
    persist_all_scan_caches();
    a.release_idle_session();
    let updated_at = Utc::now();
    let today = updated_at.with_timezone(&chrono::Local).date_naive();
    UsageReport {
        daily_tokens: crate::history::populate(today, &mut providers, record_history),
        providers,
        updated_at,
    }
}

/// Progress is display-only. The return value is the sole completed report.
pub fn fetch_all_streaming(
    skip: &HashSet<ProviderId>,
    skip_accounts: &HashSet<String>,
    aliases: &HashMap<String, Vec<String>>,
    previous: Option<&UsageReport>,
    progress: impl FnMut(UsageReport),
) -> UsageReport {
    let a = agent();
    let home = crate::win_util::home_dir();
    let mut inline_batches: HashMap<ProviderId, ProbeBatch> = HashMap::new();
    let mut spawn_ids: Vec<ProviderId> = Vec::new();
    let all_ids: Vec<ProviderId> = ProviderId::all()
        .iter()
        .copied()
        .filter(|id| !skip.contains(id))
        .collect();
    for &id in &all_ids {
        // Short-circuit unset balance API providers on the coordinator thread (0 OS threads spawned).
        if is_inline_not_detected(id) {
            let s = snapshot(id);
            let removed = if skip_accounts.contains(&s.key()) {
                false
            } else {
                let mut cache = last_good().lock().unwrap_or_else(|e| e.into_inner());
                cache.remove(&s.key()).is_some()
            };
            inline_batches.insert(
                id,
                ProbeBatch {
                    id,
                    probed: true,
                    items: vec![(s, removed)],
                },
            );
        } else {
            spawn_ids.push(id);
        }
    }
    let spawned = collect_probes(&spawn_ids, previous, progress, |id| {
        home.as_ref().map_or_else(
            || (false, vec![(snapshot(id), false)]),
            |p| (true, probe(id, a, p, skip_accounts, aliases)),
        )
    });
    a.release_idle_session();
    for b in spawned {
        inline_batches.insert(b.id, b);
    }
    let results: Vec<ProbeBatch> = all_ids
        .iter()
        .filter_map(|id| inline_batches.remove(id))
        .collect();
    let mut cache_changed = false;
    let mut providers = Vec::new();
    let mut stale_checks: Vec<(ProviderId, HashSet<String>)> = Vec::new();
    for batch in results {
        let mut keys = HashSet::with_capacity(batch.items.len());
        for (s, changed) in batch.items {
            cache_changed |= changed;
            keys.insert(s.key());
            providers.push(s);
        }
        if batch.probed {
            stale_checks.push((batch.id, keys));
        }
    }
    if !stale_checks.is_empty() {
        let mut cache = last_good().lock().unwrap_or_else(|e| e.into_inner());
        for (id, keys) in stale_checks {
            cache_changed |= prune_stale_accounts(&mut cache, id, &keys, skip_accounts);
        }
    }
    if cache_changed {
        persist_last_good();
    }
    persist_all_scan_caches();
    let updated_at = Utc::now();
    let today = updated_at.with_timezone(&chrono::Local).date_naive();
    UsageReport {
        daily_tokens: crate::history::populate(today, &mut providers, true),
        providers,
        updated_at,
    }
}
#[cfg(test)]
pub(crate) fn bench_scan_claude(root: &Path, today: chrono::NaiveDate) -> TokenSummary {
    claude::scan_claude_logs(root, today)
}

#[cfg(test)]
pub(crate) fn bench_scan_codex(root: &Path, today: chrono::NaiveDate) -> TokenSummary {
    codex::scan_codex_logs(root, today).0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_base64url_validates_trailing_bits() {
        assert_eq!(decode_base64url(&encode_base64url(b"a")), Some(b"a".to_vec()));
        assert_eq!(decode_base64url(&encode_base64url(b"ab")), Some(b"ab".to_vec()));
        assert_eq!(decode_base64url(&encode_base64url(b"abc")), Some(b"abc".to_vec()));
        // "YQ" encodes 'a'; "YR" has non-zero trailing 4 bits and must be rejected.
        assert_eq!(decode_base64url("YQ"), Some(b"a".to_vec()));
        assert_eq!(decode_base64url("YR"), None);
        // "YWI" encodes "ab"; "YWJ" has non-zero trailing 2 bits and must be rejected.
        assert_eq!(decode_base64url("YWI"), Some(b"ab".to_vec()));
        assert_eq!(decode_base64url("YWJ"), None);
    }

    #[test]
    fn streaming_flushes_before_slow_probe_and_returns_once_in_registry_order() {
        use std::sync::mpsc;
        let ids = [ProviderId::Claude, ProviderId::Codex];
        let mut old = UsageReport::empty();
        old.providers.push(snapshot(ids[0]));
        old.providers
            .push(snapshot_account(ids[1], "gone".into(), "Gone".into()));
        let (release, wait) = mpsc::channel();
        let wait = Mutex::new(wait);
        let mut frames = Vec::new();
        let batches = collect_probes(
            &ids,
            Some(&old),
            |frame| {
                frames.push(frame);
                release.send(()).unwrap();
            },
            |id| {
                if id == ids[0] {
                    wait.lock()
                        .unwrap()
                        .recv_timeout(Duration::from_secs(5))
                        .unwrap();
                }
                let mut p = snapshot(id);
                p.status = ProviderStatus::Connected;
                (true, vec![(p, true)])
            },
        );
        assert_eq!(frames.len(), 1);
        let frame = &frames[0];
        assert_eq!(frame.providers.len(), 2);
        assert_eq!(frame.providers[0].status, ProviderStatus::NotDetected);
        assert_eq!(frame.providers[1].account_id, None);
        assert_eq!(frame.providers[1].status, ProviderStatus::Connected);
        assert_eq!(batches.iter().map(|b| b.id).collect::<Vec<_>>(), ids);
        assert!(batches
            .iter()
            .all(|b| b.probed && b.items[0].0.status == ProviderStatus::Connected));
        let fast = collect_probes(
            &ids[..1],
            Some(&old),
            |_| panic!("redundant progress"),
            |id| (true, vec![(snapshot(id), false)]),
        );
        assert_eq!(fast.len(), 1);
        assert!(collect_probes(&[], None, |_| panic!(), |_| unreachable!()).is_empty());
    }

    #[test]
    fn delayed_probes_merge_in_order_without_dropping_pending_accounts() {
        use std::sync::mpsc;
        let ids = [ProviderId::Claude, ProviderId::Codex, ProviderId::Kiro];
        let mut old = UsageReport::empty();
        old.providers
            .push(snapshot_account(ids[0], "kept".into(), "Kept".into()));
        old.providers.push(snapshot(ids[1]));
        old.providers[1]
            .daily_tokens
            .push((chrono::NaiveDate::from_ymd_opt(2026, 12, 17).unwrap(), 42));
        let (first, after_first) = mpsc::channel();
        let (second, after_second) = mpsc::channel();
        let gates = [Mutex::new(after_second), Mutex::new(after_first)];
        let mut frames = Vec::new();
        let batches = collect_probes(
            &ids,
            Some(&old),
            |frame| {
                frames.push(frame);
                if frames.len() == 1 {
                    first.send(()).unwrap();
                } else {
                    second.send(()).unwrap();
                }
            },
            |id| {
                if let Some(i) = ids[..2].iter().position(|&v| v == id) {
                    gates[i]
                        .lock()
                        .unwrap()
                        .recv_timeout(Duration::from_secs(5))
                        .unwrap();
                }
                let mut p = snapshot(id);
                p.status = ProviderStatus::Connected;
                (true, vec![(p, true)])
            },
        );
        assert_eq!(frames.len(), 2);
        for (i, frame) in frames.iter().enumerate() {
            assert_eq!(frame.providers[0].key(), "claude:kept");
            assert_eq!(
                frame.providers[1].daily_tokens,
                old.providers[1].daily_tokens
            );
            assert_eq!(frame.providers[2].status, ProviderStatus::Connected);
            assert_eq!(frame.live_count(&HashSet::new(), &HashSet::new()), i + 1);
        }
        assert!(batches.iter().all(|b| b.probed));
        assert_eq!(batches[0].items[0].0.key(), "claude");
    }

    #[test]
    fn registry_round_trips_settings_cache_and_distinct_defaults() {
        let mut cache = HashMap::new();
        for &id in ProviderId::all() {
            assert_eq!(serde_json::to_value(id).unwrap(), id.as_str());
            let s = snapshot(id);
            assert!(cache.insert(s.key(), s).is_none());
        }
        for id in [ProviderId::Codex, ProviderId::Claude] {
            let s = snapshot_account(id, "work".into(), "Work".into());
            cache.insert(s.key(), s);
        }
        prune_last_good(&mut cache, Utc::now());
        let restored = load_cache(&serde_json::to_value(&cache).unwrap());
        assert_eq!(restored.len(), ProviderId::all().len() + 2);
    }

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
        let on_disk = serde_json::to_vec(&HashMap::from([(good.key(), good)])).unwrap();
        let mut reloaded = load_cache(&serde_json::from_slice(&on_disk).unwrap());
        let limited = http::Response::new(429, "Too Many Requests", "").unwrap();
        let reasons = [
            response(Err(http::Error::Status(429, limited))).unwrap_err(),
            response(http::Response::new(200, "OK", "<html>unavailable")).unwrap_err(),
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
    fn startup_cache_marks_old_data_and_drops_reset_windows() {
        let now = Utc::now();
        let mut s = snapshot(ProviderId::Claude);
        s.status = ProviderStatus::Connected;
        s.bars
            .push(bar("5h", 40., Some(now - chrono::Duration::minutes(1))));
        s.bars
            .push(bar("7d", 20., Some(now + chrono::Duration::days(1))));
        let recent = fresh_or_cached(s.clone(), now);
        assert_eq!(
            (recent.status, recent.bars.len()),
            (ProviderStatus::Connected, 1)
        );
        s.fetched_at = now - chrono::Duration::minutes(30);
        let old = fresh_or_cached(s, now);
        assert_eq!(old.status, ProviderStatus::Stale);
        assert_eq!(old.note.as_deref(), Some("Last synced 30m ago"));
    }
    #[test]
    fn cache_skips_unknown_providers_and_supports_multi_account_keys() {
        let mut good = snapshot(ProviderId::Kiro);
        good.status = ProviderStatus::Connected;
        let mut acct = snapshot_account(
            ProviderId::Antigravity,
            "antigravity_alt".into(),
            "Antigravity Alt".into(),
        );
        acct.status = ProviderStatus::Connected;
        let mut v =
            serde_json::to_value(HashMap::from([(good.key(), good), (acct.key(), acct)])).unwrap();
        v["future_tool"] = serde_json::json!({"id": "future_tool"});
        v["cline"] = v["kiro"].clone();
        let cache = load_cache(&v);
        assert_eq!(cache.len(), 2);
        assert!(cache.contains_key("kiro"));
        assert!(cache.contains_key("antigravity:antigravity_alt"));
    }
    #[test]
    fn expired_sign_in_survives_display_fallback() {
        let (shown, _) = finish_probe(snapshot(ProviderId::Kiro), Err(EXPIRED));
        assert_eq!(shown.status, ProviderStatus::Expired);
        assert!(crate::report_text::is_attention_needed(&shown));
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
        // A window that already reset drops out; the others stay
        let mut two = snapshot(ProviderId::Kiro);
        two.status = ProviderStatus::Connected;
        two.bars
            .push(bar("5h", 50., Some(now + chrono::Duration::hours(1))));
        two.bars
            .push(bar("7d", 20., Some(now + chrono::Duration::days(3))));
        with_last_good(two, &mut cache, now);
        let later = with_last_good(
            expired.clone(),
            &mut cache,
            now + chrono::Duration::hours(2),
        );
        assert_eq!((later.status, later.bars.len()), (ProviderStatus::Stale, 1));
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
        let no_accts = HashSet::new();
        for id in [
            ProviderId::Claude,
            ProviderId::Codex,
            ProviderId::Antigravity,
            ProviderId::GeminiCli,
            ProviderId::Cline,
        ] {
            assert_eq!(
                probe(id, a, &dir, &no_accts, &HashMap::new())[0].0.status,
                ProviderStatus::NotDetected
            );
        }
    }

    #[test]
    fn expired_sign_in_does_not_show_a_reset_quota_from_the_recent_cache() {
        let now = Utc::now();
        let mut good = snapshot(ProviderId::Kiro);
        good.status = ProviderStatus::Connected;
        good.bars.push(bar("Credits", 80., Some(now)));
        let mut cache = HashMap::from([(good.key(), good)]);
        let mut expired = snapshot(ProviderId::Kiro);
        expired.status = ProviderStatus::Error;
        expired.note = Some(EXPIRED.into());
        let result = with_last_good(expired, &mut cache, now);
        assert_eq!(result.status, ProviderStatus::NotDetected);
        assert!(result.bars.is_empty());
    }

    #[test]
    fn bar_clamps_nan_and_prune_removes_superseded_and_old_cache_entries() {
        assert_eq!(bar("x", f64::NAN, None).used_percent, 0.0);
        assert_eq!(bar("x", 150.0, None).used_percent, 100.0);

        let now = Utc::now();
        let mut legacy = snapshot(ProviderId::Antigravity);
        legacy.status = ProviderStatus::Connected;
        legacy.fetched_at = now;
        let mut scoped = snapshot_account(
            ProviderId::Antigravity,
            "antigravity_a".into(),
            "Antigravity A".into(),
        );
        scoped.status = ProviderStatus::Connected;
        scoped.fetched_at = now;
        let mut ancient = snapshot(ProviderId::Kiro);
        ancient.status = ProviderStatus::Connected;
        ancient.fetched_at = now - chrono::Duration::days(10);

        let mut cache = HashMap::from([
            (legacy.key(), legacy),
            (scoped.key(), scoped),
            (ancient.key(), ancient),
        ]);
        prune_last_good(&mut cache, now);
        assert_eq!(cache.len(), 1);
        assert!(cache.contains_key("antigravity:antigravity_a"));

        // Non-expired error must not fall back to a Stale card whose bars have all already reset.
        let mut reset_good = snapshot(ProviderId::Claude);
        reset_good.status = ProviderStatus::Connected;
        reset_good.fetched_at = now - chrono::Duration::minutes(30);
        reset_good
            .bars
            .push(bar("5h", 80.0, Some(now - chrono::Duration::minutes(1))));
        let mut c2 = HashMap::from([(reset_good.key(), reset_good)]);
        let mut err_snap = snapshot(ProviderId::Claude);
        err_snap.status = ProviderStatus::Error;
        err_snap.note = Some("Usage service unavailable".into());
        assert_eq!(
            with_last_good(err_snap, &mut c2, now).status,
            ProviderStatus::Error
        );
    }

    #[test]
    fn prune_stale_accounts_drops_signed_out_keeps_hidden_and_other_providers() {
        let mut active = snapshot_account(ProviderId::Claude, "active".into(), "Active".into());
        active.status = ProviderStatus::Connected;
        let mut signed_out =
            snapshot_account(ProviderId::Claude, "gone".into(), "Gone".into());
        signed_out.status = ProviderStatus::Connected;
        let mut hidden_gone =
            snapshot_account(ProviderId::Claude, "hidden".into(), "Hidden".into());
        hidden_gone.status = ProviderStatus::Connected;
        let mut other = snapshot(ProviderId::Codex);
        other.status = ProviderStatus::Connected;

        let mut cache = HashMap::from([
            (active.key(), active.clone()),
            (signed_out.key(), signed_out),
            (hidden_gone.key(), hidden_gone.clone()),
            (other.key(), other.clone()),
        ]);
        let returned = HashSet::from([active.key()]);
        let skip_accounts = HashSet::from([hidden_gone.key()]);
        assert!(prune_stale_accounts(
            &mut cache,
            ProviderId::Claude,
            &returned,
            &skip_accounts
        ));
        assert!(!cache.contains_key("claude:gone"));
        assert!(cache.contains_key(&active.key()));
        assert!(cache.contains_key(&hidden_gone.key()));
        assert!(cache.contains_key(&other.key()));
        assert!(!prune_stale_accounts(
            &mut cache,
            ProviderId::Claude,
            &returned,
            &skip_accounts
        ));
    }

    #[test]
    fn load_cache_clamps_out_of_range_bars_and_epoch_rejects_nonpositive() {
        let mut s = snapshot(ProviderId::Kiro);
        s.status = ProviderStatus::Connected;
        s.bars.push(UsageBar {
            window_seconds: None,
            label: "Credits".into(),
            used_percent: 250.0,
            resets_at: None,
            detail: None,
        });
        let loaded = load_cache(&serde_json::to_value(HashMap::from([(s.key(), s)])).unwrap());
        assert_eq!(loaded["kiro"].bars[0].used_percent, 100.0);

        assert!(epoch(&serde_json::json!(0)).is_none());
        assert!(epoch(&serde_json::json!(-500)).is_none());
        assert_eq!(number(&serde_json::json!("  42.5 ")), Some(42.5));
    }

    #[test]
    fn last_good_does_not_leak_yesterday_local_tokens_across_midnight() {
        let now = Utc::now();
        let yesterday = now - chrono::Duration::hours(25);
        let mut old = snapshot(ProviderId::Claude);
        old.status = ProviderStatus::Connected;
        old.fetched_at = yesterday;
        old.bars.push(UsageBar {
            window_seconds: Some(604_800),
            label: "7d Weekly".into(),
            used_percent: 40.0,
            resets_at: Some(now + chrono::Duration::days(3)),
            detail: None,
        });
        old.local_tokens = Some(TokenSummary {
            today_tokens: 999,
            week_tokens: 2000,
            month_tokens: 5000,
            today_sessions: 3,
        });

        let mut cache = HashMap::from([(old.key(), old)]);
        let mut err = snapshot(ProviderId::Claude);
        err.status = ProviderStatus::Error;
        err.note = Some(EXPIRED.into());
        err.local_tokens = None;

        let shown = with_last_good(err, &mut cache, now);
        assert_eq!(shown.status, ProviderStatus::Stale);
        assert!(shown.local_tokens.is_none());

        let cached = fresh_or_cached(cache.remove("claude").unwrap(), now);
        assert!(cached.local_tokens.is_none());
    }
}
