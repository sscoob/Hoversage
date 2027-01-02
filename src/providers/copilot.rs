use super::*;
use chrono::NaiveDate;
use std::{
    env,
    io::Read,
    path::PathBuf,
    process::{Command, Stdio},
    time::Instant,
};

const MAX_CLI_STDOUT: u64 = 4096;

fn stored_token(v: &Value) -> Option<&str> {
    v.as_object()?
        .iter()
        .filter(|(host, _)| {
            host.split(':')
                .next()
                .is_some_and(|h| h.eq_ignore_ascii_case("github.com"))
        })
        .find_map(|(_, entry)| string(&entry["oauth_token"]).and_then(balance::clean_token))
}

#[cfg(windows)]
fn gh_candidates(
    home: Option<&Path>,
    env_fn: impl Fn(&str) -> Option<std::ffi::OsString>,
) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    let mut push = |p: PathBuf| {
        if !candidates.contains(&p) {
            candidates.push(p);
        }
    };
    if let Some(path) = env_fn("PATH") {
        for dir in env::split_paths(&path).filter(|d| t3::is_safe_local_path(d)) {
            push(dir.join("gh.exe"));
        }
    }
    let safe_env = |var: &str| {
        env_fn(var)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .filter(|p| t3::is_safe_local_path(p))
    };
    for var in ["ProgramFiles", "ProgramFiles(x86)"] {
        if let Some(pf) = safe_env(var) {
            push(pf.join("GitHub CLI").join("gh.exe"));
        }
    }
    if let Some(l) = safe_env("LOCALAPPDATA") {
        push(l.join("Programs").join("GitHub CLI").join("gh.exe"));
        push(l.join("Microsoft").join("WinGet").join("Links").join("gh.exe"));
    }
    if let Some(scoop) = safe_env("SCOOP").or_else(|| home.map(|h| h.join("scoop"))) {
        push(scoop.join("shims").join("gh.exe"));
        push(scoop.join("apps/gh/current/bin/gh.exe"));
    }
    if let Some(pd) = safe_env("ProgramData") {
        push(pd.join("chocolatey/bin/gh.exe"));
    }
    candidates
}

#[cfg(windows)]
type GhCacheEntry = (Option<PathBuf>, Instant);

#[cfg(windows)]
static GH_EXE: OnceLock<Mutex<Option<GhCacheEntry>>> = OnceLock::new();

#[cfg(windows)]
fn find_gh_exe() -> Option<PathBuf> {
    let lock = GH_EXE.get_or_init(|| Mutex::new(None));
    {
        let guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((path, at)) = guard.as_ref() {
            let ttl = if path.is_some() { 300 } else { 600 };
            if at.elapsed() < Duration::from_secs(ttl)
                && path.as_ref().is_none_or(|p| p.is_file())
            {
                return path.clone();
            }
        }
    }
    let home = crate::win_util::home_dir();
    let found = gh_candidates(home.as_deref(), |k| env::var_os(k))
        .into_iter()
        .find(|p| p.is_file());
    *lock.lock().unwrap_or_else(|e| e.into_inner()) = Some((found.clone(), Instant::now()));
    found
}

#[cfg(not(windows))]
fn find_gh_exe() -> Option<PathBuf> {
    Some(PathBuf::from("gh"))
}

enum GhTokenCache {
    Token(String, Instant),
    Unavailable(Instant),
    Rejected(Instant),
}

enum GhTokenResult {
    Token { value: String, from_cache: bool },
    Unavailable,
    Rejected,
}

const GH_TOKEN_TTL: Duration = Duration::from_secs(30 * 60);
const GH_FAIL_BACKOFF: Duration = Duration::from_secs(30 * 60);

fn gh_cache() -> &'static Mutex<Option<GhTokenCache>> {
    static CACHE: OnceLock<Mutex<Option<GhTokenCache>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

pub(super) fn clear_backoff() {
    *gh_cache().lock().unwrap_or_else(|e| e.into_inner()) = None;
    #[cfg(windows)]
    if let Some(lock) = GH_EXE.get() {
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        if matches!(guard.as_ref(), Some((None, _))) {
            *guard = None;
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TokenSource {
    Env,
    OAuthFile,
    GhCli,
}

fn spawn_gh_token() -> Option<String> {
    let gh = find_gh_exe()?;
    let mut cmd = Command::new(gh);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let mut child = cmd
        .args(["auth", "token", "--hostname", "github.com"])
        .env("GH_PROMPT_DISABLED", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let job = super::antigravity::kill_on_close(&child);
    let stdout = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut buf = Vec::with_capacity(256);
        let _ = stdout.take(MAX_CLI_STDOUT + 1).read_to_end(&mut buf);
        buf
    });
    let status = {
        #[cfg(windows)]
        let exited = {
            use std::os::windows::io::AsRawHandle;
            use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
            use windows::Win32::System::Threading::WaitForSingleObject;
            unsafe { WaitForSingleObject(HANDLE(child.as_raw_handle()), 5_000) == WAIT_OBJECT_0 }
        };
        #[cfg(not(windows))]
        let exited = true;
        if exited {
            match child.try_wait() {
                Ok(Some(st)) => st,
                _ => match child.wait() {
                    Ok(st) => st,
                    Err(_) => {
                        if let Some(handle) = job {
                            unsafe {
                                let _ = windows::Win32::Foundation::CloseHandle(handle);
                            }
                        }
                        return None;
                    }
                },
            }
        } else {
            if let Some(handle) = job {
                unsafe {
                    let _ = windows::Win32::Foundation::CloseHandle(handle);
                }
            }
            let _ = child.kill();
            let _ = child.wait();
            // Do not block on `reader.join()` after timeout in case a detached grandchild held stdout.
            return None;
        }
    };
    if let Some(handle) = job {
        unsafe {
            let _ = windows::Win32::Foundation::CloseHandle(handle);
        }
    }
    if !status.success() {
        let _ = reader.join();
        return None;
    }
    let buf = reader.join().ok()?;
    if buf.len() as u64 > MAX_CLI_STDOUT {
        return None;
    }
    std::str::from_utf8(&buf)
        .ok()
        .and_then(balance::clean_token)
        .map(str::to_owned)
}

fn gh_token_cached(force_refresh: bool) -> GhTokenResult {
    if !force_refresh {
        let guard = gh_cache().lock().unwrap_or_else(|e| e.into_inner());
        match guard.as_ref() {
            Some(GhTokenCache::Token(t, at)) if at.elapsed() < GH_TOKEN_TTL => {
                return GhTokenResult::Token {
                    value: t.clone(),
                    from_cache: true,
                };
            }
            Some(GhTokenCache::Unavailable(at)) if at.elapsed() < GH_FAIL_BACKOFF => {
                return GhTokenResult::Unavailable;
            }
            Some(GhTokenCache::Rejected(at)) if at.elapsed() < GH_FAIL_BACKOFF => {
                return GhTokenResult::Rejected;
            }
            _ => {}
        }
    }
    let fetched = spawn_gh_token();
    let mut guard = gh_cache().lock().unwrap_or_else(|e| e.into_inner());
    match fetched {
        Some(t) => {
            *guard = Some(GhTokenCache::Token(t.clone(), Instant::now()));
            GhTokenResult::Token {
                value: t,
                from_cache: false,
            }
        }
        None => {
            *guard = Some(GhTokenCache::Unavailable(Instant::now()));
            GhTokenResult::Unavailable
        }
    }
}

fn token_with_source(home: &Path) -> Result<Option<(String, TokenSource, bool)>> {
    for var in ["GITHUB_TOKEN", "GH_TOKEN"] {
        if let Ok(value) = env::var(var) {
            if let Some(clean) = balance::clean_token(&value) {
                return Ok(Some((clean.to_owned(), TokenSource::Env, false)));
            }
        }
    }
    let dirs = [
        crate::win_util::config_dir().map(|p| p.join("GitHub Copilot")),
        crate::win_util::data_local_dir().map(|p| p.join("github-copilot")),
        Some(home.join(".config/github-copilot")),
    ];
    for dir in dirs.into_iter().flatten() {
        for file in ["apps.json", "hosts.json"] {
            if let Some(value) = read(&dir.join(file)).as_ref().and_then(stored_token) {
                return Ok(Some((value.into(), TokenSource::OAuthFile, false)));
            }
        }
    }
    match gh_token_cached(false) {
        GhTokenResult::Token { value, from_cache } => {
            Ok(Some((value, TokenSource::GhCli, from_cache)))
        }
        GhTokenResult::Unavailable => Ok(None),
        GhTokenResult::Rejected => Err(EXPIRED),
    }
}

pub(super) fn fetch(a: &Agent, home: &Path, s: &mut ProviderSnapshot) -> Result<()> {
    let Some((token, source, from_cache)) = token_with_source(home)? else {
        return Ok(());
    };
    let call = |tok: &str| {
        balance::bounded_response(
            auth(
                a.get("https://api.github.com/copilot_internal/user"),
                tok,
                concat!("Hoversage/", env!("CARGO_PKG_VERSION")),
            )
            .call(),
        )
    };
    let data = match call(&token) {
        Err("Account access denied") if source == TokenSource::GhCli => {
            if from_cache {
                match gh_token_cached(true) {
                    GhTokenResult::Token { value, .. } if value != token => match call(&value) {
                        Ok(v) => v,
                        Err("Account access denied") => {
                            *gh_cache().lock().unwrap_or_else(|e| e.into_inner()) =
                                Some(GhTokenCache::Rejected(Instant::now()));
                            return Err(EXPIRED);
                        }
                        Err(e) => return Err(e),
                    },
                    GhTokenResult::Unavailable => {
                        // `gh` logged out, missing, or timed out: preserve Unavailable backoff and report NotDetected.
                        return Ok(());
                    }
                    GhTokenResult::Token { .. } | GhTokenResult::Rejected => {
                        *gh_cache().lock().unwrap_or_else(|e| e.into_inner()) =
                            Some(GhTokenCache::Rejected(Instant::now()));
                        return Err(EXPIRED);
                    }
                }
            } else {
                *gh_cache().lock().unwrap_or_else(|e| e.into_inner()) =
                    Some(GhTokenCache::Rejected(Instant::now()));
                return Err(EXPIRED);
            }
        }
        Err("Account access denied") if source == TokenSource::OAuthFile => {
            return Err(EXPIRED);
        }
        other => other?,
    };
    parse(&data, s)
}

fn format_quota_num(n: f64) -> String {
    let n = balance::clean_zero(n.max(0.0));
    if (n - n.round()).abs() < 0.005 && n <= 9e15 {
        format!("{:.0}", n.round())
    } else {
        format!("{n:.2}")
    }
}

fn parse(v: &Value, s: &mut ProviderSnapshot) -> Result<()> {
    s.plan = [&v["access_type_sku"], &v["copilot_plan"]]
        .into_iter()
        .filter_map(string)
        .find_map(|p| {
            let p = p.trim().to_ascii_lowercase();
            if p.contains("free") {
                Some("Free")
            } else if p.contains("enterprise") {
                Some("Enterprise")
            } else if p.contains("business") {
                Some("Business")
            } else if p == "edu" || p.contains("education") || p.contains("student") {
                Some("Edu")
            } else if p.contains("pro_plus")
                || p.contains("pro-plus")
                || p.contains("pro plus")
                || p.contains("pro+")
            {
                Some("Pro+")
            } else if p.contains("individual")
                || p == "pro"
                || p.ends_with("_pro")
                || p.ends_with("-pro")
                || p.starts_with("pro_")
                || p.starts_with("pro-")
            {
                Some("Pro")
            } else {
                None
            }
        })
        .map(str::to_owned);
    let reset = [&v["quota_reset_date_utc"], &v["quota_reset_date"]]
        .into_iter()
        .find_map(|v| {
            epoch(v).or_else(|| {
                Some(
                    NaiveDate::parse_from_str(v.as_str()?.trim(), "%Y-%m-%d")
                        .ok()?
                        .and_hms_opt(0, 0, 0)?
                        .and_utc(),
                )
            })
        });
    let quotas = v["quota_snapshots"].as_object().ok_or(INVALID)?;
    for (key, label) in [
        ("premium_interactions", "Premium"),
        ("chat", "Chat"),
        ("completions", "Completions"),
    ] {
        let Some(q) = quotas.get(key) else { continue };
        if q["has_quota"] == false || q["unlimited"] == true {
            continue;
        }
        let entitlement = number(&q["entitlement"]).filter(|n| *n > 0.0);
        let remaining = number(&q["remaining"]).map(|r| r.max(0.0));
        let Some(p) = number(&q["percent_remaining"]).or_else(|| {
            entitlement
                .zip(remaining)
                .map(|(ent, rem)| rem / ent * 100.0)
        }) else {
            continue;
        };
        let mut b = bar(label, 100. - p, reset);
        b.detail = entitlement.zip(remaining).map(|(ent, rem)| {
            format!(
                "{}/{} left",
                format_quota_num(rem),
                format_quota_num(ent)
            )
        });
        s.bars.push(b);
    }
    let has_unlimited = quotas.values().any(|q| q["unlimited"] == true);
    if s.bars.is_empty() && has_unlimited {
        let mut b = bar("Copilot", 0., reset);
        b.detail = Some("Unlimited".into());
        s.bars.push(b);
    } else if s.bars.is_empty() {
        if quotas.is_empty() {
            return Err(INVALID);
        }
        s.note = Some("No active quota limits".into());
    }
    s.status = if !s.bars.is_empty()
        && !has_unlimited
        && s.bars.iter().all(|b| b.used_percent >= 100.0)
        && v["overage_permitted"] != true
    {
        ProviderStatus::RateLimited
    } else {
        ProviderStatus::Connected
    };
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn quotas_and_date_only() {
        let mut s = snapshot(ProviderId::Copilot);
        parse(&json!({"access_type_sku":"free_limited_copilot","quota_reset_date":"2026-12-01","quota_snapshots":{"premium_interactions":{"has_quota":true,"entitlement":20,"remaining":5,"percent_remaining":25},"chat":{"unlimited":true},"completions":{"has_quota":false}}}),&mut s).unwrap();
        assert_eq!(s.plan.as_deref(), Some("Free"));
        assert_eq!(s.bars.len(), 1);
        assert_eq!(s.bars[0].used_percent, 75.);
        assert_eq!(s.bars[0].detail.as_deref(), Some("5/20 left"));
        assert!(s.bars[0].resets_at.is_some());
    }
    #[test]
    fn unlimited_and_host_selection() {
        let mut s = snapshot(ProviderId::Copilot);
        parse(
            &json!({"quota_snapshots":{"chat":{"unlimited":true}}}),
            &mut s,
        )
        .unwrap();
        assert_eq!(s.bars[0].detail.as_deref(), Some("Unlimited"));
        assert_eq!(
            stored_token(
                &json!({"elsewhere":{"oauth_token":"other"},"github.com:app":{"oauth_token":"fixture"}})
            ),
            Some("fixture")
        );
        assert!(stored_token(&json!({})).is_none());
    }

    #[test]
    fn trims_tokens_and_handles_fractional_omitted_quota_and_rate_limit() {
        assert_eq!(
            stored_token(&json!({"GitHub.com:app":{"oauth_token":"  ghu_123 \n"}})),
            Some("ghu_123")
        );
        assert_eq!(
            stored_token(&json!({"github.com":{"oauth_token":"ghu\r\nbad"}})),
            None
        );

        let mut s = snapshot(ProviderId::Copilot);
        parse(
            &json!({
                "copilot_plan": "copilot_pro_plus",
                "overage_permitted": false,
                "quota_snapshots": {
                    "premium_interactions": {
                        "entitlement": 50.0,
                        "remaining": 0.0,
                        "percent_remaining": 0.0
                    }
                }
            }),
            &mut s,
        )
        .unwrap();
        assert_eq!(s.plan.as_deref(), Some("Pro+"));
        assert_eq!(s.status, ProviderStatus::RateLimited);
        assert_eq!(s.bars[0].detail.as_deref(), Some("0/50 left"));

        let mut frac = snapshot(ProviderId::Copilot);
        parse(
            &json!({
                "copilot_plan": "copilot_pro",
                "quota_snapshots": {
                    "premium_interactions": {
                        "entitlement": 300,
                        "remaining": 19.5
                    }
                }
            }),
            &mut frac,
        )
        .unwrap();
        assert_eq!(frac.plan.as_deref(), Some("Pro"));
        assert_eq!(frac.bars[0].detail.as_deref(), Some("19.50/300 left"));
        assert!((frac.bars[0].used_percent - 93.5).abs() < 1e-9);
    }

    #[test]
    fn parses_edu_plan_epoch_reset_percent_only_quota_and_windows_gh_paths() {
        let mut s = snapshot(ProviderId::Copilot);
        parse(
            &json!({
                "copilot_plan": "copilot_education",
                "quota_reset_date_utc": 1798761600_i64,
                "quota_snapshots": {
                    "premium_interactions": {
                        "has_quota": true,
                        "percent_remaining": 40.0
                    }
                }
            }),
            &mut s,
        )
        .unwrap();
        assert_eq!(s.plan.as_deref(), Some("Edu"));
        assert_eq!(s.bars.len(), 1);
        assert_eq!(s.bars[0].used_percent, 60.0);
        assert_eq!(s.bars[0].detail, None);
        assert_eq!(s.bars[0].resets_at.unwrap().timestamp(), 1798761600);

        #[cfg(windows)]
        {
            let candidates = gh_candidates(Some(Path::new(r"C:\Users\u")), |k| match k {
                "PATH" => Some(r"\\evil\share;relative\bin;C:\Tools".into()),
                "LOCALAPPDATA" => Some(r"C:\Users\u\AppData\Local".into()),
                "SCOOP" => Some(r"D:\Scoop".into()),
                "ProgramData" => Some(r"\\attacker\c$".into()),
                _ => None,
            });
            assert!(candidates.contains(&PathBuf::from(r"C:\Tools\gh.exe")));
            assert!(candidates.contains(&PathBuf::from(r"D:\Scoop\shims\gh.exe")));
            assert!(candidates.contains(&PathBuf::from(
                r"C:\Users\u\AppData\Local\Microsoft\WinGet\Links\gh.exe"
            )));
            assert!(!candidates
                .iter()
                .any(|p| p.to_string_lossy().contains("evil")
                    || p.to_string_lossy().contains("attacker")
                    || p.to_string_lossy().contains("relative")));
        }

        // Verify rejected vs unavailable gh backoff states don't conflate expired auth with NotDetected.
        *gh_cache().lock().unwrap_or_else(|e| e.into_inner()) =
            Some(GhTokenCache::Rejected(Instant::now()));
        assert!(matches!(gh_token_cached(false), GhTokenResult::Rejected));
        *gh_cache().lock().unwrap_or_else(|e| e.into_inner()) =
            Some(GhTokenCache::Unavailable(Instant::now()));
        assert!(matches!(gh_token_cached(false), GhTokenResult::Unavailable));
        clear_backoff();
    }
}
