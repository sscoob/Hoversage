//! Discovery of multi-account provider profiles managed by T3 Code (`~/.t3/userdata/`).
//! Maps hashed profile directories (`sha256(instance_id)`) back to their display names in
//! `~/.t3/userdata/settings.json`, without external crypto dependencies.
use super::*;
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone)]
pub(super) struct T3Profile {
    /// Stable instance identifier (T3 instance key when matched, else directory hash).
    pub id: String,
    /// User-chosen display name from T3 Code (e.g. "Antigravity Personal", "Antigravity Work").
    pub display_name: Option<String>,
    /// Isolated profile root directory (`~/.t3/userdata/providers/<driver>/<hash>`).
    pub dir: PathBuf,
    /// True when this is the default/primary instance key for the driver.
    pub is_primary: bool,
}

/// A hidden row has no credential path. Keep it in Settings so the user can restore it.
type Target = (ProviderSnapshot, Option<PathBuf>);

pub(super) fn dir_account_key(dir: &Path) -> String {
    let resolved = fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    let mut s = resolved.to_string_lossy().into_owned();
    if cfg!(windows) {
        s = s.replace('/', "\\").to_ascii_lowercase();
        if let Some(stripped) = s.strip_prefix(r"\\?\") {
            s = stripped.to_owned();
        }
        while s.len() > 3 && s.ends_with('\\') {
            s.pop();
        }
    }
    format!("dir:{s}")
}

/// Read a JSON credential file, retrying once briefly if it exists but fails to parse
/// (e.g. a concurrent non-atomic rewrite by a provider CLI).
pub(super) fn read_stable_json(path: &Path) -> Option<Value> {
    if let Some(val) = read(path) {
        return Some(val);
    }
    if path.is_file() {
        std::thread::sleep(Duration::from_millis(25));
        return read(path);
    }
    None
}

pub(super) fn account_targets(
    id: ProviderId,
    default_dir: PathBuf,
    profiles: impl Iterator<Item = T3Profile>,
    hidden: &HashSet<String>,
    aliases: &HashMap<String, Vec<String>>,
    credential_dir: impl Fn(&Path) -> Option<PathBuf>,
    token: impl Fn(&Path) -> Option<String>,
) -> Vec<Target> {
    let mut default = snapshot(id);
    let default_hidden = hidden.contains(id.as_str());
    let default_token = (!default_hidden).then(|| token(&default_dir)).flatten();
    let default_included = default_hidden || default_token.is_some();
    let mut seen: HashMap<String, usize> = HashMap::new();
    let mut targets: Vec<Target> = Vec::new();
    if !default_hidden {
        default.profile_aliases = Some(Vec::new());
    }
    let mut profile_ids = HashSet::new();
    for profile in profiles {
        if profile_ids.contains(&profile.id) {
            continue;
        }
        let label = profile.display_name.clone().unwrap_or_else(|| {
            let offset = if default_included { 2 } else { 1 };
            format!("{} #{}", id.display_name(), targets.len() + offset)
        });
        let mut row = snapshot_account(id, profile.id.clone(), label);
        let key = row.key();
        if aliases
            .iter()
            .any(|(owner, group)| hidden.contains(owner) && group.contains(&key))
        {
            continue;
        }
        if hidden.contains(&row.key()) {
            profile_ids.insert(profile.id);
            targets.push((row, None));
            continue;
        }
        // With a hidden default we cannot compare its token. Only probe profiles previously
        // identified as distinct accounts, so a copy of the default cannot bypass its toggle.
        if default_hidden
            && !aliases.contains_key(id.as_str())
            && !last_good()
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .contains_key(&row.key())
        {
            continue;
        }
        let Some(path) = credential_dir(&profile.dir) else {
            continue;
        };
        let Some(key) = token(&path) else { continue };
        profile_ids.insert(profile.id);
        if default_token.as_ref() == Some(&key) {
            default
                .profile_aliases
                .get_or_insert_with(Vec::new)
                .push(row.key());
            if default.account_label.is_none() {
                if let Some(label) = profile.display_name {
                    default.name = label.clone();
                    default.account_label = Some(label);
                }
            }
        } else if let Some(&idx) = seen.get(&key) {
            targets[idx]
                .0
                .profile_aliases
                .get_or_insert_with(Vec::new)
                .push(row.key());
        } else {
            seen.insert(key, targets.len());
            row.profile_aliases = Some(Vec::new());
            targets.push((row, Some(path)));
        }
    }
    if default_hidden || default_token.is_some() || targets.is_empty() {
        targets.insert(0, (default, (!default_hidden).then_some(default_dir)));
    }
    targets
}

pub(super) fn probe_targets(
    targets: Vec<Target>,
    fetch: impl Fn(&Path, &mut ProviderSnapshot) -> Result<()> + Sync,
) -> Vec<(ProviderSnapshot, bool)> {
    let mut out: Vec<Option<(ProviderSnapshot, bool)>> = vec![None; targets.len()];
    let mut active = Vec::new();
    for (idx, (row, path)) in targets.into_iter().enumerate() {
        if let Some(p) = path {
            active.push((idx, row, p));
        } else {
            out[idx] = Some((row, false));
        }
    }
    if active.len() == 1 {
        let (idx, mut row, path) = active.pop().unwrap();
        let mut fallback = row.clone();
        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
            let result = fetch(&path, &mut row);
            finish_probe(row, result)
        }))
        .unwrap_or_else(|_| {
            fallback.status = ProviderStatus::Error;
            fallback.note = Some("Provider check failed".into());
            (fallback, false)
        });
        out[idx] = Some(res);
    } else if !active.is_empty() {
        let done: Vec<(usize, (ProviderSnapshot, bool))> = std::thread::scope(|scope| {
            let fetch = &fetch;
            let jobs: Vec<_> = active
                .into_iter()
                .map(|(idx, mut row, path)| {
                    let fallback = row.clone();
                    let handle = scope.spawn(move || {
                        let result = fetch(&path, &mut row);
                        finish_probe(row, result)
                    });
                    (idx, fallback, handle)
                })
                .collect();
            jobs.into_iter()
                .map(|(idx, mut fallback, job)| {
                    let res = job.join().unwrap_or_else(|_| {
                        fallback.status = ProviderStatus::Error;
                        fallback.note = Some("Provider check failed".into());
                        (fallback, false)
                    });
                    (idx, res)
                })
                .collect()
        });
        for (idx, res) in done {
            out[idx] = Some(res);
        }
    }
    out.into_iter().flatten().collect()
}

#[derive(Debug, Clone)]
struct InstanceMeta {
    key: String,
    display_name: Option<String>,
    enabled: bool,
    home_path: Option<PathBuf>,
}

pub(super) fn is_safe_local_path(path: &Path) -> bool {
    use std::path::{Component, Prefix};
    let mut comps = path.components();
    let Some(first) = comps.next() else {
        return false;
    };
    let valid_root = match first {
        Component::Prefix(p) => {
            matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
                && matches!(comps.next(), Some(Component::RootDir))
        }
        Component::RootDir => !cfg!(windows),
        _ => false,
    };
    valid_root && comps.all(|c| !matches!(c, Component::ParentDir | Component::Prefix(_)))
}

fn resolve_home_path(home: &Path, raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let resolved = if trimmed == "~" {
        home.to_path_buf()
    } else if let Some(rest) = trimmed
        .strip_prefix("~/")
        .or_else(|| trimmed.strip_prefix("~\\"))
    {
        home.join(rest)
    } else {
        PathBuf::from(trimmed)
    };
    is_safe_local_path(&resolved).then_some(resolved)
}

/// Pure-Rust FIPS 180-4 SHA-256 returning lowercase 64-char hex (zero external crates).
pub(super) fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for (i, word) in chunk.as_chunks::<4>().0.iter().enumerate() {
            w[i] = u32::from_be_bytes(*word);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (slot, val) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *slot = slot.wrapping_add(val);
        }
    }

    let mut out = String::with_capacity(64);
    for word in h {
        use std::fmt::Write;
        let _ = write!(&mut out, "{word:08x}");
    }
    out
}

#[derive(Debug, Clone)]
struct ParsedInstanceEntry {
    driver: String,
    hash: String,
    meta: InstanceMeta,
}

struct SettingsCache {
    path: PathBuf,
    stamp: Option<(u64, std::time::SystemTime)>,
    entries: Vec<ParsedInstanceEntry>,
}

static SETTINGS_CACHE: OnceLock<Mutex<Option<SettingsCache>>> = OnceLock::new();

fn load_all_instance_entries(home: &Path) -> Vec<ParsedInstanceEntry> {
    let settings_path = home.join(".t3/userdata/settings.json");
    let stamp = fs::metadata(&settings_path)
        .ok()
        .and_then(|m| Some((m.len(), m.modified().ok()?)));
    let lock = SETTINGS_CACHE.get_or_init(|| Mutex::new(None));
    {
        let guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(hit) = guard.as_ref() {
            if hit.path == settings_path && hit.stamp == stamp {
                return hit.entries.clone();
            }
        }
    }
    let mut entries = Vec::new();
    let parsed = read_stable_json(&settings_path);
    if let Some(settings) = &parsed {
        if let Some(instances) = settings["providerInstances"].as_object() {
            for (key, val) in instances {
                if key.trim().is_empty() {
                    continue;
                }
                let Some(driver) = string(&val["driver"]) else {
                    continue;
                };
                let display_name = string(&val["displayName"]).map(|s| s.trim().to_owned());
                let enabled = val["enabled"].as_bool().unwrap_or(true);
                let home_path = val
                    .pointer("/config/homePath")
                    .or_else(|| val.pointer("/config/configDir"))
                    .or_else(|| val.pointer("/homePath"))
                    .and_then(string)
                    .and_then(|raw| resolve_home_path(home, raw));
                let hash = sha256_hex(key.as_bytes());
                entries.push(ParsedInstanceEntry {
                    driver: driver.to_owned(),
                    hash,
                    meta: InstanceMeta {
                        key: key.clone(),
                        display_name,
                        enabled,
                        home_path,
                    },
                });
            }
        }
    }
    // Do not poison SETTINGS_CACHE with empty profiles on a transient read/parse failure;
    // reuse the last valid parsed entries for this settings.json when available.
    if parsed.is_some() || !settings_path.is_file() {
        *lock.lock().unwrap_or_else(|e| e.into_inner()) = Some(SettingsCache {
            path: settings_path,
            stamp,
            entries: entries.clone(),
        });
    } else {
        let guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(hit) = guard.as_ref().filter(|h| h.path == settings_path) {
            return hit.entries.clone();
        }
    }
    entries
}

/// Check if any enabled T3 profile for `driver_names` has a key or display name matching `q_lower`.
pub(super) fn has_profile_matching_query(home: &Path, driver_names: &[&str], q_lower: &str) -> bool {
    load_all_instance_entries(home).into_iter().any(|e| {
        e.meta.enabled
            && driver_names.contains(&e.driver.as_str())
            && (e.meta.key.to_lowercase().contains(q_lower)
                || e.meta
                    .display_name
                    .as_deref()
                    .is_some_and(|n| n.to_lowercase().contains(q_lower)))
    })
}

fn load_instance_meta(home: &Path, driver_names: &[&str]) -> HashMap<String, InstanceMeta> {
    let mut by_hash = HashMap::new();
    for entry in load_all_instance_entries(home) {
        if driver_names.contains(&entry.driver.as_str()) {
            by_hash.insert(entry.hash, entry.meta);
        }
    }
    by_hash
}

/// Discover all active T3 Code profile directories for a provider driver across one or more
/// hashed provider directory names, plus the configured display name for `primary_key`.
/// Parses `settings.json` once, deduplicates, and sorts `primary_key` first then alphabetically.
pub(super) fn discover_profiles_with_primary(
    home: &Path,
    dir_names: &[&str],
    driver_names: &[&str],
    primary_key: &str,
) -> (Vec<T3Profile>, Option<String>) {
    let meta = load_instance_meta(home, driver_names);
    let primary_name = meta
        .values()
        .find(|m| m.enabled && m.key == primary_key)
        .and_then(|m| m.display_name.as_ref())
        .filter(|name| !name.is_empty())
        .cloned();
    let mut profiles = Vec::new();
    let mut found_keys = HashSet::new();

    for dir_name in dir_names {
        let root = home.join(".t3/userdata/providers").join(dir_name);
        let Ok(entries) = fs::read_dir(&root) else {
            continue;
        };
        for entry in entries.flatten() {
            let is_dir = entry
                .file_type()
                .is_ok_and(|k| k.is_dir() || (k.is_symlink() && entry.path().is_dir()));
            if !is_dir {
                continue;
            }
            let hash = entry.file_name().to_string_lossy().to_ascii_lowercase();
            let dir = entry.path();
            if let Some(m) = meta.get(&hash) {
                found_keys.insert(m.key.clone());
                if !m.enabled {
                    continue;
                }
                let effective_dir = m
                    .home_path
                    .as_ref()
                    .filter(|p| p.is_dir())
                    .cloned()
                    .unwrap_or(dir);
                profiles.push(T3Profile {
                    id: m.key.clone(),
                    display_name: m.display_name.clone(),
                    dir: effective_dir,
                    is_primary: m.key == primary_key,
                });
            } else if hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()) {
                profiles.push(T3Profile {
                    id: hash,
                    display_name: None,
                    dir,
                    is_primary: false,
                });
            }
        }
    }

    for m in meta.values() {
        if !m.enabled || found_keys.contains(&m.key) {
            continue;
        }
        let Some(dir) = m.home_path.as_ref().filter(|p| p.is_dir()) else {
            continue;
        };
        profiles.push(T3Profile {
            id: m.key.clone(),
            display_name: m.display_name.clone(),
            dir: dir.clone(),
            is_primary: m.key == primary_key,
        });
    }

    profiles.sort_by(|a, b| {
        b.is_primary
            .cmp(&a.is_primary)
            .then_with(|| {
                a.display_name
                    .as_deref()
                    .unwrap_or(&a.id)
                    .to_ascii_lowercase()
                    .cmp(
                        &b.display_name
                            .as_deref()
                            .unwrap_or(&b.id)
                            .to_ascii_lowercase(),
                    )
            })
            .then_with(|| a.id.cmp(&b.id))
    });
    let mut seen_ids = HashSet::with_capacity(profiles.len());
    profiles.retain(|p| seen_ids.insert(p.id.clone()));
    (profiles, primary_name)
}

/// Discover all active T3 Code profile directories for a provider driver.
/// Scans both isolated hashed directories (`~/.t3/userdata/providers/<dir>/<sha256>`) and
/// `setupMode: "existing"` instances configured with `config.homePath` in `settings.json`.
/// `primary_key` (e.g. `"antigravity"`) is sorted first; others follow alphabetically by name.
pub(super) fn discover_profiles(
    home: &Path,
    dir_name: &str,
    driver_names: &[&str],
    primary_key: &str,
) -> Vec<T3Profile> {
    discover_profiles_with_primary(home, &[dir_name], driver_names, primary_key).0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_profiles_keep_a_toggle_without_reading_credentials() {
        let profile = T3Profile {
            id: "work".into(),
            dir: "work".into(),
            display_name: None,
            is_primary: false,
        };
        let targets = account_targets(
            ProviderId::Claude,
            "home".into(),
            std::iter::once(profile),
            &HashSet::from(["claude".into(), "claude:work".into()]),
            &HashMap::new(),
            |_| panic!("opened hidden directory"),
            |_| panic!("read hidden credential"),
        );
        assert_eq!(targets.len(), 2);
        assert!(targets.iter().all(|(_, path)| path.is_none()));
    }

    #[test]
    fn hidden_default_alias_never_opens_and_a_new_sibling_is_still_detected() {
        let profile = |id: &str| T3Profile {
            id: id.into(),
            dir: id.into(),
            display_name: None,
            is_primary: false,
        };
        let discover = || ["copy", "work"].into_iter().map(profile);
        let scopes = account_targets(
            ProviderId::Codex,
            "default".into(),
            discover(),
            &HashSet::new(),
            &HashMap::new(),
            |dir| Some(dir.to_owned()),
            |dir| Some(if dir == Path::new("work") { "b" } else { "a" }.to_owned()),
        );
        let mut cfg = crate::config::AppConfig::default();
        cfg.hide_account(&scopes[0].0);
        let scopes = account_targets(
            ProviderId::Codex,
            "default".into(),
            discover(),
            &cfg.hidden_accounts,
            &cfg.hidden_profile_aliases,
            |dir| {
                assert_eq!(dir, Path::new("work"));
                Some(dir.to_owned())
            },
            |dir| {
                assert_eq!(dir, Path::new("work"));
                Some("b".into())
            },
        );
        assert_eq!(scopes.len(), 2);
        assert_eq!(scopes[1].0.key(), "codex:work");
    }

    #[test]
    fn sha256_matches_t3_provider_instance_hashes() {
        assert_eq!(
            sha256_hex(b"antigravity"),
            "ac0a3dfd6dddb20962cecff6ee5fe65e19d3923be20e52c5ab52ff877f7e4c32"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn discover_profiles_maps_names_and_skips_disabled() {
        let root = std::env::temp_dir().join(format!(
            "hs-t3-profiles-{}-{}",
            std::process::id(),
            Utc::now().timestamp_nanos_opt().unwrap()
        ));
        let t3 = root.join(".t3/userdata");
        let p_root = t3.join("providers/antigravity");
        let h_main = sha256_hex(b"antigravity");
        let h_alt = sha256_hex(b"antigravity_work");
        let h_off = sha256_hex(b"antigravity_disabled");
        for h in [&h_main, &h_alt, &h_off] {
            fs::create_dir_all(p_root.join(h)).unwrap();
        }
        fs::write(
            t3.join("settings.json"),
            serde_json::json!({
                "providerInstances": {
                    "antigravity": {"driver": "antigravity", "displayName": "Antigravity Personal", "enabled": true},
                    "antigravity_work": {"driver": "antigravity", "displayName": "Antigravity Work", "enabled": true},
                    "antigravity_disabled": {"driver": "antigravity", "displayName": "Off", "enabled": false}
                }
            })
            .to_string(),
        )
        .unwrap();

        let found = discover_profiles(&root, "antigravity", &["antigravity"], "antigravity");
        let _ = fs::remove_dir_all(&root);

        assert_eq!(found.len(), 2);
        assert_eq!(found[0].id, "antigravity");
        assert_eq!(
            found[0].display_name.as_deref(),
            Some("Antigravity Personal")
        );
        assert_eq!(found[1].id, "antigravity_work");
        assert_eq!(found[1].display_name.as_deref(), Some("Antigravity Work"));
    }

    #[test]
    fn discover_profiles_handles_missing_dirs_malformed_json_and_stray_dirs() {
        let root = std::env::temp_dir().join(format!(
            "hs-t3-edge-{}-{}",
            std::process::id(),
            Utc::now().timestamp_nanos_opt().unwrap()
        ));
        assert!(discover_profiles(&root, "codex", &["codex"], "codex").is_empty());

        let t3 = root.join(".t3/userdata");
        let p_root = t3.join("providers/codex");
        let h_valid = sha256_hex(b"codex_work");
        fs::create_dir_all(p_root.join(&h_valid)).unwrap();
        fs::create_dir_all(p_root.join("not-a-hash-tmp")).unwrap();
        fs::write(p_root.join("stray-file.txt"), "x").unwrap();
        fs::write(t3.join("settings.json"), "{malformed json").unwrap();

        let found = discover_profiles(&root, "codex", &["codex"], "codex");
        let _ = fs::remove_dir_all(&root);

        assert_eq!(found.len(), 1);
        assert_eq!(found[0].id, h_valid);
        assert!(found[0].display_name.is_none());
    }

    #[test]
    fn probe_targets_turns_worker_panic_into_error_snapshot() {
        let targets = vec![(
            snapshot_account(ProviderId::Claude, "work".into(), "Work".into()),
            Some(PathBuf::from("dummy")),
        )];
        let res = probe_targets(targets, |_, _| panic!("boom"));
        assert_eq!(res.len(), 1);
        assert_eq!(res[0].0.status, ProviderStatus::Error);
        assert_eq!(res[0].0.note.as_deref(), Some("Provider check failed"));
        assert!(!res[0].1);
    }

    #[test]
    fn discover_profiles_sorts_primary_first_then_alphabetical_and_trims_names() {
        let root = std::env::temp_dir().join(format!(
            "hs-t3-sort-{}-{}",
            std::process::id(),
            Utc::now().timestamp_nanos_opt().unwrap()
        ));
        let t3 = root.join(".t3/userdata");
        let p_root = t3.join("providers/antigravity");
        let keys = [
            ("antigravity", "  Antigravity ME  "),
            ("antigravity_antigravity_joshua", "Antigravity JOSHUA"),
            ("antigravity_antigravity_alexis", "Antigravity ALEXIS"),
            ("antigravity_antigravity_divy", "Antigravity DIVY"),
            ("antigravity_antigravity_cedric", "Antigravity CEDRIC"),
        ];
        let mut instances = serde_json::Map::new();
        for (k, name) in keys {
            fs::create_dir_all(p_root.join(sha256_hex(k.as_bytes()))).unwrap();
            instances.insert(
                k.into(),
                serde_json::json!({"driver": "antigravity", "displayName": name, "enabled": true}),
            );
        }
        fs::write(
            t3.join("settings.json"),
            serde_json::json!({"providerInstances": instances}).to_string(),
        )
        .unwrap();

        let found = discover_profiles(&root, "antigravity", &["antigravity"], "antigravity");
        let _ = fs::remove_dir_all(&root);

        let names: Vec<_> = found.iter().filter_map(|p| p.display_name.as_deref()).collect();
        assert_eq!(
            names,
            [
                "Antigravity ME",
                "Antigravity ALEXIS",
                "Antigravity CEDRIC",
                "Antigravity DIVY",
                "Antigravity JOSHUA",
            ]
        );
        assert!(found[0].is_primary);
        assert!(found[1..].iter().all(|p| !p.is_primary));
    }

    #[test]
    fn account_targets_numbers_from_one_when_default_absent() {
        let profile = T3Profile {
            id: "work".into(),
            dir: "work".into(),
            display_name: None,
            is_primary: false,
        };
        let targets = account_targets(
            ProviderId::Claude,
            "missing-default".into(),
            std::iter::once(profile),
            &HashSet::new(),
            &HashMap::new(),
            |dir| Some(dir.to_owned()),
            |dir| (dir == Path::new("work")).then(|| "tok-work".into()),
        );
        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0].0.name, "Claude Code #1");
    }

    #[test]
    fn discover_profiles_reads_existing_home_path_without_hashed_root() {
        let root = std::env::temp_dir().join(format!(
            "hs-t3-homepath-{}-{}",
            std::process::id(),
            Utc::now().timestamp_nanos_opt().unwrap()
        ));
        let userdata = root.join(".t3/userdata");
        let joshua = root.join(".codex-joshua");
        let tilde_alt = root.join(".codex-alt");
        let disabled = root.join(".codex-disabled");
        fs::create_dir_all(&userdata).unwrap();
        fs::create_dir_all(&joshua).unwrap();
        fs::create_dir_all(&tilde_alt).unwrap();
        fs::create_dir_all(&disabled).unwrap();

        let settings = serde_json::json!({
            "providerInstances": {
                "codex": {
                    "driver": "codex",
                    "displayName": "Codex ME"
                },
                "codex_2": {
                    "driver": "codex",
                    "displayName": "Codex JOSHUA",
                    "enabled": true,
                    "config": {
                        "setupMode": "existing",
                        "homePath": joshua.to_string_lossy()
                    }
                },
                "codex_3": {
                    "driver": "codex",
                    "displayName": "Codex Alt",
                    "enabled": true,
                    "config": {
                        "setupMode": "existing",
                        "homePath": "~/.codex-alt"
                    }
                },
                "codex_off": {
                    "driver": "codex",
                    "displayName": "Codex Disabled",
                    "enabled": false,
                    "config": {
                        "setupMode": "existing",
                        "homePath": disabled.to_string_lossy()
                    }
                }
            }
        });
        fs::write(userdata.join("settings.json"), settings.to_string()).unwrap();

        let (found, primary_name) =
            discover_profiles_with_primary(&root, &["codex"], &["codex"], "codex");
        assert_eq!(primary_name.as_deref(), Some("Codex ME"));
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].id, "codex_3");
        assert_eq!(found[0].display_name.as_deref(), Some("Codex Alt"));
        assert_eq!(found[0].dir, tilde_alt);
        assert_eq!(found[1].id, "codex_2");
        assert_eq!(found[1].display_name.as_deref(), Some("Codex JOSHUA"));
        assert_eq!(found[1].dir, joshua);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn resolve_home_path_rejects_unc_device_relative_and_traversal() {
        let home = std::env::temp_dir();
        assert_eq!(resolve_home_path(&home, "~"), Some(home.clone()));
        assert_eq!(
            resolve_home_path(&home, "~/.codex-alt"),
            Some(home.join(".codex-alt"))
        );
        for bad in [
            "",
            "   ",
            "relative/path",
            "~/../../escape",
            "\\\\evil\\share\\codex",
            "//evil/share/codex",
            "\\\\?\\UNC\\evil\\share",
            "\\\\.\\pipe\\test",
            "C:relative\\path",
            "C:\\Users\\test\\..\\escape",
        ] {
            assert_eq!(resolve_home_path(&home, bad), None, "should reject {bad:?}");
        }
    }

    #[test]
    fn discover_profiles_with_primary_merges_and_sorts_across_dirs() {
        let root = std::env::temp_dir().join(format!(
            "hs-t3-multidir-{}-{}",
            std::process::id(),
            Utc::now().timestamp_nanos_opt().unwrap()
        ));
        let userdata = root.join(".t3/userdata");
        let hash_a = sha256_hex(b"claude_alpha");
        let hash_b = sha256_hex(b"claude_beta");
        fs::create_dir_all(userdata.join("providers/claudeAgent").join(&hash_b)).unwrap();
        fs::create_dir_all(userdata.join("providers/claude").join(&hash_a)).unwrap();
        let settings = serde_json::json!({
            "providerInstances": {
                "claudeAgent": { "driver": "claudeAgent", "displayName": "Claude ME" },
                "claude_beta": { "driver": "claudeAgent", "displayName": "Claude Beta", "enabled": true },
                "claude_alpha": { "driver": "claude", "displayName": "Claude Alpha", "enabled": true }
            }
        });
        fs::write(userdata.join("settings.json"), settings.to_string()).unwrap();

        let (found, primary) = discover_profiles_with_primary(
            &root,
            &["claudeAgent", "claude"],
            &["claudeAgent", "claude"],
            "claudeAgent",
        );
        let _ = fs::remove_dir_all(&root);

        assert_eq!(primary.as_deref(), Some("Claude ME"));
        let names: Vec<_> = found
            .iter()
            .filter_map(|p| p.display_name.as_deref())
            .collect();
        assert_eq!(names, ["Claude Alpha", "Claude Beta"]);
    }

    #[test]
    fn dir_account_key_normalizes_separators_and_case() {
        let a = dir_account_key(Path::new(r"C:\Users\TestUser\.claude\"));
        let b = dir_account_key(Path::new("c:/users/testuser/.claude"));
        assert_eq!(a, b);
    }
}
