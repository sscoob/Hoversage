use crate::config::{write_atomic, AppConfig};
use chrono::{Days, NaiveDate};
use std::{collections::BTreeMap, fs, io, path::Path};

#[derive(Default)]
struct History(BTreeMap<NaiveDate, u64>);

impl History {
    fn load(path: &Path) -> io::Result<Self> {
        match fs::read(path) {
            Ok(bytes) => Ok(Self(serde_json::from_slice(&bytes).unwrap_or_default())),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e),
        }
    }

    fn record_today(&mut self, today: NaiveDate, total: u64) -> bool {
        // A refresh from before midnight can acquire the lock after a newer one.
        let newest = self
            .0
            .last_key_value()
            .map_or(today, |(&day, _)| day.max(today));
        let before = self.0.len();
        self.0.retain(|day, _| (newest - *day).num_days() < 30);
        let pruned = before != self.0.len();
        if (newest - today).num_days() >= 30 || self.0.get(&today).is_some_and(|&v| v >= total) {
            return pruned;
        }
        self.0.insert(today, total);
        true
    }

    fn last_n_days(&self, today: NaiveDate, n: usize) -> Vec<(String, u64)> {
        (0..n)
            .rev()
            .filter_map(|i| today.checked_sub_days(Days::new(i as u64)))
            .map(|day| (day.to_string(), self.0.get(&day).copied().unwrap_or(0)))
            .collect()
    }

    fn update(path: &Path, today: NaiveDate, total: u64) -> io::Result<Self> {
        // Lock a stable sibling: the data file itself is replaced on each write.
        fs::create_dir_all(path.parent().unwrap())?;
        let lock = fs::File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path.with_extension("lock"))?;
        lock.lock()?;
        let mut history = Self::load(path)?;
        if history.record_today(today, total) {
            write_atomic(path, &serde_json::to_vec(&history.0)?)?;
        }
        Ok(history)
    }
}

pub fn week(today: NaiveDate, total: Option<u64>) -> Vec<(String, u64)> {
    let path = AppConfig::config_path().map(|p| p.with_file_name("daily_tokens.json"));
    let result = path
        .as_ref()
        .ok_or_else(|| io::Error::other("Missing config directory"))
        .and_then(|p| match total {
            Some(value) => History::update(p, today, value),
            None => History::load(p),
        });
    result
        .unwrap_or_else(|err| {
            eprintln!("Could not access daily token history: {err}");
            let mut history = path
                .as_ref()
                .and_then(|p| History::load(p).ok())
                .unwrap_or_default();
            if let Some(value) = total {
                history.record_today(today, value);
            }
            history
        })
        .last_n_days(today, 7)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peak_retention_and_calendar_gaps() {
        let day = NaiveDate::from_ymd_opt(2024, 3, 1).unwrap();
        let mut h = History::default();
        for days in [30, 29, 2, 0] {
            assert!(h.record_today(day - Days::new(days), 10));
        }
        assert_eq!(h.0.len(), 3);
        assert!(!h.record_today(day - Days::new(2), 1));
        assert!(!h.record_today(day - Days::new(30), 20));
        assert_eq!(h.0[&day], 10);
        assert!(!h.record_today(day, 3));
        assert!(!h.record_today(day, 10));
        assert!(h.record_today(day, 11));
        assert_eq!(
            h.last_n_days(day, 3),
            [
                ("2024-02-28".into(), 10),
                ("2024-02-29".into(), 0),
                ("2024-03-01".into(), 11)
            ]
        );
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
                scope.spawn(move || History::update(path, day, value).unwrap());
            }
        });
        assert_eq!(History::load(&path).unwrap().0[&day], 99);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn corrupt_and_missing_history_recover_with_atomic_roundtrip() {
        let dir = std::env::temp_dir().join(format!("hs-history-{}", std::process::id()));
        let path = dir.join("daily_tokens.json");
        let day = NaiveDate::from_ymd_opt(2026, 1, 1).unwrap();
        assert!(History::load(&path).unwrap().0.is_empty());
        write_atomic(&path, b"{").unwrap();
        History::update(&path, day, 15).unwrap();
        let original = br#"{ "2026-01-01": 15 }"#;
        fs::write(&path, original).unwrap();
        History::update(&path, day, 3).unwrap();
        assert_eq!(fs::read(&path).unwrap(), original);
        History::update(&path, day, 20).unwrap();
        assert_eq!(History::load(&path).unwrap().0[&day], 20);
        fs::remove_dir_all(dir).unwrap();
    }
}
