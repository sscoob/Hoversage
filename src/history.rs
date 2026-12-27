use crate::config::{write_atomic, AppConfig};
use crate::types::ProviderSnapshot;
use chrono::{Days, NaiveDate};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    time::SystemTime,
};

type DaysMap = BTreeMap<NaiveDate, u64>;

#[derive(Default, Clone, Serialize, Deserialize)]
struct History {
    days: DaysMap,
    #[serde(default)]
    accounts: BTreeMap<String, DaysMap>,
}

struct CachedHistory {
    path: PathBuf,
    stamp: Option<(u64, SystemTime)>,
    history: History,
}

static HISTORY_CACHE: OnceLock<Mutex<Option<CachedHistory>>> = OnceLock::new();

fn file_stamp(path: &Path) -> Option<(u64, SystemTime)> {
    let m = fs::metadata(path).ok()?;
    Some((m.len(), m.modified().ok()?))
}

fn record_peak(days: &mut DaysMap, today: NaiveDate, value: u64) -> bool {
    if days.get(&today).is_some_and(|&old| old >= value) {
        return false;
    }
    days.insert(today, value);
    true
}

const MAX_HISTORY_BYTES: u64 = 4 * 1024 * 1024;

impl History {
    fn load(path: &Path) -> io::Result<Self> {
        match fs::metadata(path) {
            Ok(meta) if meta.len() > MAX_HISTORY_BYTES => return Ok(Self::default()),
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e),
        }
        match fs::read(path) {
            Ok(bytes) => Ok(serde_json::from_slice(&bytes).unwrap_or_else(|_| Self {
                // v0.18 stored a flat map. Migrate lazily on the next changed write.
                days: serde_json::from_slice(&bytes).unwrap_or_default(),
                accounts: BTreeMap::new(),
            })),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e),
        }
    }

    fn record_today(&mut self, today: NaiveDate, total: u64, accounts: &[(String, u64)]) -> bool {
        // Allow up to 30 days ahead so stale refreshes older than the 30-day window are still
        // ignored, while pruning far-future clock skew so it cannot permanently lock out history.
        let max_allowed = today.checked_add_days(Days::new(30)).unwrap_or(today);
        // Compute newest valid date in a single pass before pruning.
        let newest = self
            .days
            .keys()
            .rev()
            .find(|&&d| d <= max_allowed)
            .copied()
            .map_or(today, |d| d.max(today).min(max_allowed));
        let recent = |day: NaiveDate| day <= max_allowed && (newest - day).num_days() < 30;
        let mut changed = false;
        for days in std::iter::once(&mut self.days).chain(self.accounts.values_mut()) {
            let before = days.len();
            days.retain(|&day, _| recent(day));
            changed |= before != days.len();
        }
        let acct_before = self.accounts.len();
        self.accounts.retain(|_, days| !days.is_empty());
        changed |= acct_before != self.accounts.len();
        if recent(today) {
            changed |= record_peak(&mut self.days, today, total);
            for (key, count) in accounts {
                if let Some(days) = self.accounts.get_mut(key) {
                    changed |= record_peak(days, today, *count);
                } else {
                    let mut days = DaysMap::new();
                    days.insert(today, *count);
                    self.accounts.insert(key.clone(), days);
                    changed = true;
                }
            }
        }
        changed
    }

    fn would_change(&self, today: NaiveDate, total: u64, accounts: &[(String, u64)]) -> bool {
        let max_allowed = today.checked_add_days(Days::new(30)).unwrap_or(today);
        if self.days.last_key_value().is_some_and(|(&d, _)| d > max_allowed) {
            return true;
        }
        let newest = self
            .days
            .last_key_value()
            .map_or(today, |(&d, _)| d.max(today).min(max_allowed));
        if self
            .days
            .first_key_value()
            .is_some_and(|(&d, _)| (newest - d).num_days() >= 30)
        {
            return true;
        }
        if self.accounts.values().any(|days| {
            days.is_empty()
                || days.last_key_value().is_some_and(|(&d, _)| d > max_allowed)
                || days
                    .first_key_value()
                    .is_some_and(|(&d, _)| (newest - d).num_days() >= 30)
        }) {
            return true;
        }
        if (newest - today).num_days() >= 30 {
            return false;
        }
        if self.days.get(&today).is_none_or(|&old| old < total) {
            return true;
        }
        for (key, count) in accounts {
            if self
                .accounts
                .get(key)
                .and_then(|d| d.get(&today))
                .is_none_or(|&old| old < *count)
            {
                return true;
            }
        }
        false
    }

    fn last_n_days(days: &DaysMap, today: NaiveDate, n: usize) -> Vec<(NaiveDate, u64)> {
        let mut out = Vec::with_capacity(n);
        for i in (0..n).rev() {
            if let Some(day) = today.checked_sub_days(Days::new(i as u64)) {
                out.push((day, days.get(&day).copied().unwrap_or(0)));
            }
        }
        out
    }

    fn load_cached(path: &Path) -> io::Result<Self> {
        let stamp = file_stamp(path);
        let lock = HISTORY_CACHE.get_or_init(|| Mutex::new(None));
        if let Some(ref st) = stamp {
            let guard = lock.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(hit) = guard.as_ref() {
                if hit.path == path && hit.stamp.as_ref() == Some(st) {
                    return Ok(hit.history.clone());
                }
            }
        }
        let history = Self::load(path)?;
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        *guard = Some(CachedHistory {
            path: path.to_path_buf(),
            stamp,
            history: history.clone(),
        });
        Ok(history)
    }

    fn update(
        path: &Path,
        today: NaiveDate,
        total: u64,
        accounts: &[(String, u64)],
    ) -> io::Result<Self> {
        // Fast path: if file metadata is unchanged and incoming peaks don't exceed cached peaks,
        // skip opening/locking/parsing/writing completely.
        let pre_stamp = file_stamp(path);
        let cache_lock = HISTORY_CACHE.get_or_init(|| Mutex::new(None));
        if let Some(ref st) = pre_stamp {
            let guard = cache_lock.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(hit) = guard.as_ref() {
                if hit.path == path
                    && hit.stamp.as_ref() == Some(st)
                    && !hit.history.would_change(today, total, accounts)
                {
                    return Ok(hit.history.clone());
                }
            }
        }
        // Lock a stable sibling: the data file itself is replaced on each write.
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent)?;
        }
        let lock = fs::File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path.with_extension("lock"))?;
        lock.lock()?;
        let mut history = Self::load(path)?;
        if history.record_today(today, total, accounts) {
            write_atomic(path, &serde_json::to_vec(&history)?)?;
        }
        let post_stamp = file_stamp(path);
        *cache_lock.lock().unwrap_or_else(|e| e.into_inner()) = Some(CachedHistory {
            path: path.to_path_buf(),
            stamp: post_stamp,
            history: history.clone(),
        });
        Ok(history)
    }
}

/// Only a completed pass records samples. Cached reports are read-only.
pub fn populate(
    today: NaiveDate,
    providers: &mut [ProviderSnapshot],
    record: bool,
) -> Vec<(NaiveDate, u64)> {
    let path = AppConfig::config_path().map(|p| p.with_file_name("daily_tokens.json"));
    populate_at(path.as_deref(), today, providers, record)
}

fn populate_at(
    path: Option<&Path>,
    today: NaiveDate,
    providers: &mut [ProviderSnapshot],
    record: bool,
) -> Vec<(NaiveDate, u64)> {
    let local_offset = *chrono::Local::now().offset();
    let samples: Vec<_> = if record {
        providers
            .iter()
            .filter(|p| p.fetched_at.with_timezone(&local_offset).date_naive() == today)
            .filter_map(|p| Some((p.key(), p.local_tokens.as_ref()?.today_tokens)))
            .collect()
    } else {
        Vec::new()
    };
    let total = samples
        .iter()
        .fold(0u64, |sum, (_, count)| sum.saturating_add(*count));
    let history = path
        .ok_or_else(|| io::Error::other("Missing config directory"))
        .and_then(|p| {
            if record {
                History::update(p, today, total, &samples)
            } else {
                History::load_cached(p)
            }
        })
        .unwrap_or_else(|err| {
            eprintln!("Could not access daily token history: {err}");
            let mut history = path.and_then(|p| History::load(p).ok()).unwrap_or_default();
            if record {
                history.record_today(today, total, &samples);
            }
            history
        });
    for provider in providers {
        provider.daily_tokens = provider
            .with_key(|k| history.accounts.get(k))
            .map(|days| History::last_n_days(days, today, 30))
            .unwrap_or_default();
    }
    History::last_n_days(&history.days, today, 30)
}

/// Cached and completed reports already have all dates. Pad an initial empty frame
/// so the sheet, export and CLI agree even before the first refresh.
pub fn recent(
    report: &crate::types::UsageReport,
    n: usize,
) -> std::borrow::Cow<'_, [(NaiveDate, u64)]> {
    let days = &report.daily_tokens;
    if days.len() >= n {
        return (&days[days.len() - n..]).into();
    }
    let today = report.updated_at.with_timezone(&chrono::Local).date_naive();
    let mut padded = History::last_n_days(&DaysMap::new(), today, n);
    for (date, value) in &mut padded {
        if let Some((_, count)) = days.iter().find(|(d, _)| d == date) {
            *value = *count;
        }
    }
    padded.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peak_retention_and_calendar_gaps() {
        let day = NaiveDate::from_ymd_opt(2024, 3, 1).unwrap();
        let mut h = History::default();
        for days in [30, 29, 2, 0] {
            assert!(h.record_today(day - Days::new(days), 10, &[]));
        }
        assert_eq!(h.days.len(), 3);
        assert!(!h.record_today(day - Days::new(2), 1, &[]));
        assert!(!h.record_today(day - Days::new(30), 20, &[]));
        assert_eq!(h.days[&day], 10);
        assert!(!h.record_today(day, 3, &[]));
        assert!(!h.record_today(day, 10, &[]));
        assert!(h.record_today(day, 11, &[]));
        assert_eq!(
            History::last_n_days(&h.days, day, 3),
            [
                (NaiveDate::from_ymd_opt(2024, 2, 28).unwrap(), 10),
                (NaiveDate::from_ymd_opt(2024, 2, 29).unwrap(), 0),
                (NaiveDate::from_ymd_opt(2024, 3, 1).unwrap(), 11)
            ]
        );
    }

    #[test]
    fn migrate_flat_preserves_calendar_and_prunes_inactive_accounts() {
        let dir = std::env::temp_dir().join(format!("hs-migrate-{}", std::process::id()));
        let path = dir.join("daily_tokens.json");
        let day = NaiveDate::from_ymd_opt(2026, 1, 31).unwrap();
        let legacy: DaysMap = (0..30).map(|i| (day - Days::new(i), i + 100)).collect();
        write_atomic(&path, &serde_json::to_vec(&legacy).unwrap()).unwrap();
        let mut h = History::update(
            &path,
            day,
            50,
            &[("claude:a".into(), 10), ("claude:b".into(), 40)],
        )
        .unwrap();
        assert_eq!(History::load(&path).unwrap().days, legacy);
        assert!(!h.record_today(day, 50, &[("claude:a".into(), 9)]));
        assert!(h.record_today(day, 60, &[("claude:b".into(), 50)]));
        assert_eq!(h.accounts["claude:a"][&day], 10);
        assert_eq!(h.accounts["claude:b"][&day], 50);
        assert_eq!(h.days[&day], 100);
        assert!(h.record_today(day + Days::new(29), 5, &[("claude:a".into(), 5)]));
        assert_eq!(h.accounts.len(), 2);
        assert!(h.record_today(day + Days::new(30), 0, &[]));
        assert_eq!(h.accounts.len(), 1);
        assert_eq!(h.accounts["claude:a"].len(), 1);
        assert!(!h.record_today(day, 200, &[("claude:b".into(), 200)]));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn cached_month_is_read_only_and_final_records_only_local_day_samples() {
        use crate::types::{ProviderId, ProviderStatus, TokenSummary};
        let dir = std::env::temp_dir().join(format!("hs-week-{}", std::process::id()));
        let path = dir.join("daily_tokens.json");
        let now = chrono::Utc::now();
        let day = now.with_timezone(&chrono::Local).date_naive();
        let mut providers: Vec<_> = ["work", "home", "old"]
            .into_iter()
            .map(|key| ProviderSnapshot {
                id: ProviderId::Claude,
                account_id: Some(key.into()),
                account_label: None,
                nickname: None,
                profile_aliases: None,
                name: key.into(),
                status: ProviderStatus::Connected,
                plan: None,
                badge: None,
                bars: vec![],
                note: None,
                daily_tokens: vec![],
                local_tokens: Some(TokenSummary {
                    today_tokens: 9,
                    week_tokens: 90,
                    month_tokens: 100,
                    today_sessions: 1,
                }),
                fetched_at: if key == "old" {
                    now - chrono::Duration::hours(48)
                } else {
                    now
                },
            })
            .collect();
        let cached = populate_at(Some(&path), day, &mut providers, false);
        assert!(!path.exists());
        assert_eq!(cached[29].1, 0);
        let days = populate_at(Some(&path), day, &mut providers, true);
        assert_eq!(days[29].1, 18);
        assert_eq!(providers[0].daily_tokens[29].1, 9);
        assert_eq!(providers[1].daily_tokens.len(), 30);
        assert!(providers[2].daily_tokens.is_empty());
        assert!(serde_json::to_value(&providers[0])
            .unwrap()
            .get("daily_tokens")
            .is_none());
        let saved = History::load(&path).unwrap();
        assert_eq!(saved.accounts.len(), 2);
        let pretty = serde_json::to_vec_pretty(&saved).unwrap();
        fs::write(&path, &pretty).unwrap();
        providers[0].daily_tokens.clear();
        assert_eq!(populate_at(Some(&path), day, &mut providers, false), days);
        assert_eq!(providers[0].daily_tokens[29].1, 9);
        assert_eq!(populate_at(Some(&path), day, &mut providers, true), days);
        assert_eq!(fs::read(&path).unwrap(), pretty);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn simultaneous_refreshes_preserve_the_highest_total() {
        let dir =
            std::env::temp_dir().join(format!("hs-concurrent-history-{}", std::process::id()));
        let path = dir.join("daily_tokens.json");
        let day = NaiveDate::from_ymd_opt(2026, 1, 1).unwrap();
        std::thread::scope(|scope| {
            for value in [20, 99, 1, 70] {
                let path = &path;
                scope.spawn(move || {
                    History::update(path, day, value, &[("work".into(), value)]).unwrap()
                });
            }
        });
        let saved = History::load(&path).unwrap();
        assert_eq!(saved.days[&day], 99);
        assert_eq!(saved.accounts["work"][&day], 99);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn corrupt_and_missing_history_recover_with_atomic_roundtrip() {
        let dir = std::env::temp_dir().join(format!("hs-history-{}", std::process::id()));
        let path = dir.join("daily_tokens.json");
        let day = NaiveDate::from_ymd_opt(2026, 1, 1).unwrap();
        assert!(History::load(&path).unwrap().days.is_empty());
        write_atomic(&path, b"{").unwrap();
        History::update(&path, day, 15, &[]).unwrap();
        let original = br#"{ "2026-01-01": 15 }"#;
        fs::write(&path, original).unwrap();
        History::update(&path, day, 3, &[]).unwrap();
        assert_eq!(fs::read(&path).unwrap(), original);
        History::update(&path, day, 20, &[]).unwrap();
        assert_eq!(History::load(&path).unwrap().days[&day], 20);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn future_clock_skew_is_pruned_and_does_not_lock_out_today() {
        let mut h = History::default();
        let today = NaiveDate::from_ymd_opt(2026, 5, 10).unwrap();
        let far_future = NaiveDate::from_ymd_opt(2030, 1, 1).unwrap();
        h.days.insert(far_future, 999);
        h.accounts
            .entry("work".into())
            .or_default()
            .insert(far_future, 999);

        assert!(h.record_today(today, 42, &[("work".into(), 42)]));
        assert!(!h.days.contains_key(&far_future));
        assert_eq!(h.days.get(&today).copied(), Some(42));
        assert_eq!(h.accounts["work"].get(&today).copied(), Some(42));
    }
}
