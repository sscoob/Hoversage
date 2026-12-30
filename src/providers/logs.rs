use super::*;
use chrono::{Local, NaiveDate, TimeZone};
#[cfg(not(test))]
use serde::Deserialize;
use serde::{de::DeserializeOwned, Serialize};
use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    fs,
    io::{BufRead, BufReader, ErrorKind, Read, Seek, SeekFrom},
    path::PathBuf,
    sync::{Arc, Mutex, OnceLock},
    time::{SystemTime, UNIX_EPOCH},
};

const MAX_LINE_BYTES: usize = 32 * 1024 * 1024;
const MAX_RECENT_FILES: usize = 4096;
#[cfg(not(test))]
const MAX_DISK_CACHE_BYTES: u64 = 12 * 1024 * 1024;
const HEAD_HASH_BYTES: usize = 4096;
const UTF8_BOM: &[u8] = b"\xEF\xBB\xBF";

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct FileStamp {
    pub path: PathBuf,
    pub len: u64,
    pub modified: SystemTime,
}

struct CachedEntry<T> {
    len: u64,
    modified: SystemTime,
    head_hash: u64,
    head_len: u16,
    parsed_offset: u64,
    data: Arc<T>,
}

struct CacheInner<T> {
    #[cfg(not(test))]
    loaded_disk: bool,
    tz_offset_secs: Option<i32>,
    dirty: bool,
    entries: HashMap<PathBuf, CachedEntry<T>>,
}

impl<T> Default for CacheInner<T> {
    fn default() -> Self {
        Self {
            #[cfg(not(test))]
            loaded_disk: false,
            tz_offset_secs: None,
            dirty: false,
            entries: HashMap::new(),
        }
    }
}

#[cfg(not(test))]
#[derive(Serialize, Deserialize)]
struct DiskEntry<T> {
    path: PathBuf,
    len: u64,
    mtime_secs: u64,
    mtime_nanos: u32,
    head_hash: u64,
    #[serde(default)]
    head_len: u16,
    parsed_offset: u64,
    data: T,
}

#[cfg(not(test))]
#[derive(Serialize, Deserialize)]
struct DiskCacheFile<T> {
    version: u32,
    #[serde(default)]
    tz_offset_secs: Option<i32>,
    entries: Vec<DiskEntry<T>>,
}

#[cfg(not(test))]
const DISK_CACHE_VERSION: u32 = 2;

pub(super) fn local_tz_offset_secs() -> i32 {
    Local::now().offset().local_minus_utc()
}

#[cfg(not(test))]
fn disk_cache_path(name: &str) -> Option<PathBuf> {
    crate::win_util::data_local_dir().map(|d| d.join("Hoversage").join(format!("scan_{name}.json")))
}

#[cfg(not(test))]
fn system_time_parts(t: SystemTime) -> Option<(u64, u32)> {
    let dur = t.duration_since(UNIX_EPOCH).ok()?;
    Some((dur.as_secs(), dur.subsec_nanos()))
}

#[cfg_attr(test, allow(dead_code))]
fn system_time_from_parts(secs: u64, nanos: u32) -> Option<SystemTime> {
    (nanos < 1_000_000_000)
        .then(|| UNIX_EPOCH.checked_add(Duration::new(secs, nanos)))
        .flatten()
}

/// FNV-1a 64-bit hash over the first `max_bytes` (up to 4 KiB) of a file.
/// Returns `(hash, bytes_hashed)` so incremental append checks hash the exact prior prefix length.
pub(super) fn file_head_hash_n(path: &Path, max_bytes: usize) -> Option<(u64, u16)> {
    let mut file = File::open(path).ok()?;
    let cap = max_bytes.min(HEAD_HASH_BYTES);
    let mut buf = [0u8; HEAD_HASH_BYTES];
    let mut total = 0usize;
    while total < cap {
        match file.read(&mut buf[total..cap]) {
            Ok(0) => break,
            Ok(n) => total += n,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(_) => return None,
        }
    }
    Some((fnv1a64(&buf[..total]), total as u16))
}

pub(super) fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// Precomputed 32-entry table of local midnight UTC timestamps for `[today - 30d ..= today + 1d]`.
/// Replaces per-line Win32 timezone conversions with ~2 ns binary search.
pub(super) struct LocalDayTable {
    bounds: [(i64, NaiveDate); 32],
}

impl LocalDayTable {
    pub(super) fn new(today: NaiveDate) -> Self {
        let midnight = |d: NaiveDate| -> i64 {
            (0..=3)
                .find_map(|hour| {
                    let dt = d.and_hms_opt(hour, 0, 0)?;
                    Local.from_local_datetime(&dt).earliest()
                })
                .map(|t| t.timestamp())
                .unwrap_or_else(|| d.and_hms_opt(0, 0, 0).unwrap().and_utc().timestamp())
        };
        let bounds = std::array::from_fn(|i| {
            let offset = i as i64 - 30;
            let day = today + chrono::Duration::days(offset);
            (midnight(day), day)
        });
        Self { bounds }
    }

    /// Cached per-calendar-day + local-offset table so repeated log scans skip 32× Win32 TZ lookups (~5.7 ms)
    /// while invalidating immediately if the user changes Windows timezone at runtime.
    pub(super) fn for_today(today: NaiveDate) -> Arc<Self> {
        type DayTableCache = Mutex<Option<((NaiveDate, i32), Arc<LocalDayTable>)>>;
        static DAY_TABLE: OnceLock<DayTableCache> = OnceLock::new();
        let key = (today, Local::now().offset().local_minus_utc());
        let lock = DAY_TABLE.get_or_init(|| Mutex::new(None));
        {
            let guard = lock.lock().unwrap_or_else(|e| e.into_inner());
            if let Some((cached_key, ref table)) = *guard {
                if cached_key == key {
                    return Arc::clone(table);
                }
            }
        }
        let table = Arc::new(Self::new(today));
        *lock.lock().unwrap_or_else(|e| e.into_inner()) = Some((key, Arc::clone(&table)));
        table
    }

    #[inline]
    pub(super) fn date_for_utc_secs(&self, utc_secs: i64) -> NaiveDate {
        if utc_secs >= self.bounds[0].0 && utc_secs < self.bounds[31].0 {
            let idx = self.bounds.partition_point(|&(ts, _)| ts <= utc_secs);
            return self.bounds[idx.saturating_sub(1)].1;
        }
        DateTime::from_timestamp(utc_secs, 0)
            .map(local_date)
            .unwrap_or(self.bounds[0].1)
    }
}

/// Fast ASCII RFC 3339 parser for `"YYYY-MM-DDTHH:MM:SS(.frac)?(Z|±HH:MM)"`.
/// Avoids chrono's generic parser overhead on the 99.9% hot path.
#[inline]
pub(super) fn parse_rfc3339_utc_secs(raw: &str) -> Option<i64> {
    let b = raw.as_bytes();
    if b.len() < 20 {
        return raw.trim().parse::<DateTime<Utc>>().ok().map(|d| d.timestamp());
    }
    if b[4] != b'-' || b[7] != b'-' || (b[10] != b'T' && b[10] != b't' && b[10] != b' ')
        || b[13] != b':'
        || b[16] != b':'
    {
        return raw.trim().parse::<DateTime<Utc>>().ok().map(|d| d.timestamp());
    }
    let d4 = |o: usize| -> Option<i32> {
        let a = b[o].wrapping_sub(b'0');
        let c = b[o + 1].wrapping_sub(b'0');
        let d = b[o + 2].wrapping_sub(b'0');
        let e = b[o + 3].wrapping_sub(b'0');
        (a < 10 && c < 10 && d < 10 && e < 10)
            .then(|| a as i32 * 1000 + c as i32 * 100 + d as i32 * 10 + e as i32)
    };
    let d2 = |o: usize| -> Option<u32> {
        let a = b[o].wrapping_sub(b'0');
        let c = b[o + 1].wrapping_sub(b'0');
        (a < 10 && c < 10).then(|| a as u32 * 10 + c as u32)
    };
    let (year, month, day, hour, min, sec) = (d4(0)?, d2(5)?, d2(8)?, d2(11)?, d2(14)?, d2(17)?);
    let mut i = 19;
    if i < b.len() && b[i] == b'.' {
        i += 1;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
    }
    let tz_offset: i64 = if i == b.len() - 1 && (b[i] == b'Z' || b[i] == b'z') {
        0
    } else if i + 6 == b.len() && (b[i] == b'+' || b[i] == b'-') && b[i + 3] == b':' {
        let sign = if b[i] == b'+' { 1i64 } else { -1i64 };
        let th = d2(i + 1)? as i64;
        let tm = d2(i + 4)? as i64;
        if th > 23 || tm > 59 {
            return None;
        }
        sign * (th * 3600 + tm * 60)
    } else {
        return raw.trim().parse::<DateTime<Utc>>().ok().map(|d| d.timestamp());
    };
    let naive = NaiveDate::from_ymd_opt(year, month, day)?.and_hms_opt(hour, min, sec)?;
    Some(naive.and_utc().timestamp() - tz_offset)
}

/// Zero-DOM serde deserializer for `Option<u64>` that tolerates floats (`100.0`), numeric strings
/// (`"100"`), and ignores malformed/negative values (`Ok(None)`) instead of failing the JSONL row.
pub(super) fn de_flex_u64<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<Option<u64>, D::Error> {
    struct FlexU64Visitor;
    impl<'de> serde::de::Visitor<'de> for FlexU64Visitor {
        type Value = Option<u64>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("a non-negative integer, float, numeric string, or null")
        }
        fn visit_none<E: serde::de::Error>(self) -> std::result::Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_unit<E: serde::de::Error>(self) -> std::result::Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_u64<E: serde::de::Error>(self, v: u64) -> std::result::Result<Self::Value, E> {
            Ok(Some(v))
        }
        fn visit_i64<E: serde::de::Error>(self, v: i64) -> std::result::Result<Self::Value, E> {
            Ok(u64::try_from(v).ok())
        }
        fn visit_f64<E: serde::de::Error>(self, v: f64) -> std::result::Result<Self::Value, E> {
            Ok((v.is_finite() && v >= 0.0 && v <= u64::MAX as f64).then_some(v as u64))
        }
        fn visit_str<E: serde::de::Error>(self, v: &str) -> std::result::Result<Self::Value, E> {
            let s = v.trim();
            if let Ok(u) = s.parse::<u64>() {
                return Ok(Some(u));
            }
            Ok(s.parse::<f64>()
                .ok()
                .filter(|n| n.is_finite() && *n >= 0.0 && *n <= u64::MAX as f64)
                .map(|n| n as u64))
        }
        fn visit_bool<E: serde::de::Error>(self, _: bool) -> std::result::Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_seq<A: serde::de::SeqAccess<'de>>(
            self,
            mut seq: A,
        ) -> std::result::Result<Self::Value, A::Error> {
            while seq.next_element::<serde::de::IgnoredAny>()?.is_some() {}
            Ok(None)
        }
        fn visit_map<A: serde::de::MapAccess<'de>>(
            self,
            mut map: A,
        ) -> std::result::Result<Self::Value, A::Error> {
            while map
                .next_entry::<serde::de::IgnoredAny, serde::de::IgnoredAny>()?
                .is_some()
            {}
            Ok(None)
        }
    }
    deserializer.deserialize_any(FlexU64Visitor)
}

/// Zero-DOM serde deserializer for `Option<f64>` that tolerates integers, floats, numeric strings,
/// and ignores malformed/non-finite values (`Ok(None)`) instead of failing the JSONL row.
pub(super) fn de_flex_f64<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<Option<f64>, D::Error> {
    struct FlexF64Visitor;
    impl<'de> serde::de::Visitor<'de> for FlexF64Visitor {
        type Value = Option<f64>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("a finite number, numeric string, or null")
        }
        fn visit_none<E: serde::de::Error>(self) -> std::result::Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_unit<E: serde::de::Error>(self) -> std::result::Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_u64<E: serde::de::Error>(self, v: u64) -> std::result::Result<Self::Value, E> {
            Ok(Some(v as f64))
        }
        fn visit_i64<E: serde::de::Error>(self, v: i64) -> std::result::Result<Self::Value, E> {
            Ok(Some(v as f64))
        }
        fn visit_f64<E: serde::de::Error>(self, v: f64) -> std::result::Result<Self::Value, E> {
            Ok(v.is_finite().then_some(v))
        }
        fn visit_str<E: serde::de::Error>(self, v: &str) -> std::result::Result<Self::Value, E> {
            Ok(v.trim().parse::<f64>().ok().filter(|n| n.is_finite()))
        }
        fn visit_bool<E: serde::de::Error>(self, _: bool) -> std::result::Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_seq<A: serde::de::SeqAccess<'de>>(
            self,
            mut seq: A,
        ) -> std::result::Result<Self::Value, A::Error> {
            while seq.next_element::<serde::de::IgnoredAny>()?.is_some() {}
            Ok(None)
        }
        fn visit_map<A: serde::de::MapAccess<'de>>(
            self,
            mut map: A,
        ) -> std::result::Result<Self::Value, A::Error> {
            while map
                .next_entry::<serde::de::IgnoredAny, serde::de::IgnoredAny>()?
                .is_some()
            {}
            Ok(None)
        }
    }
    deserializer.deserialize_any(FlexF64Visitor)
}

/// Zero-DOM serde deserializer for RFC 3339 strings or Unix epoch numbers (s / ms / µs) -> UTC secs.
pub(super) fn de_flex_utc_secs<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<Option<i64>, D::Error> {
    fn from_num(n: f64) -> Option<i64> {
        if !n.is_finite() || n <= 0.0 {
            return None;
        }
        let secs = if n >= 1e15 {
            n / 1_000_000.0
        } else if n > 1e12 {
            n / 1_000.0
        } else {
            n
        };
        (secs.is_finite() && secs > 0.0 && secs <= 253_402_300_799.0).then_some(secs as i64)
    }
    struct FlexTsVisitor;
    impl<'de> serde::de::Visitor<'de> for FlexTsVisitor {
        type Value = Option<i64>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("an RFC 3339 timestamp, Unix epoch number, or null")
        }
        fn visit_none<E: serde::de::Error>(self) -> std::result::Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_unit<E: serde::de::Error>(self) -> std::result::Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_u64<E: serde::de::Error>(self, v: u64) -> std::result::Result<Self::Value, E> {
            Ok(from_num(v as f64))
        }
        fn visit_i64<E: serde::de::Error>(self, v: i64) -> std::result::Result<Self::Value, E> {
            Ok(from_num(v as f64))
        }
        fn visit_f64<E: serde::de::Error>(self, v: f64) -> std::result::Result<Self::Value, E> {
            Ok(from_num(v))
        }
        fn visit_str<E: serde::de::Error>(self, v: &str) -> std::result::Result<Self::Value, E> {
            Ok(parse_rfc3339_utc_secs(v).or_else(|| v.trim().parse::<f64>().ok().and_then(from_num)))
        }
        fn visit_bool<E: serde::de::Error>(self, _: bool) -> std::result::Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_seq<A: serde::de::SeqAccess<'de>>(
            self,
            mut seq: A,
        ) -> std::result::Result<Self::Value, A::Error> {
            while seq.next_element::<serde::de::IgnoredAny>()?.is_some() {}
            Ok(None)
        }
        fn visit_map<A: serde::de::MapAccess<'de>>(
            self,
            mut map: A,
        ) -> std::result::Result<Self::Value, A::Error> {
            while map
                .next_entry::<serde::de::IgnoredAny, serde::de::IgnoredAny>()?
                .is_some()
            {}
            Ok(None)
        }
    }
    deserializer.deserialize_any(FlexTsVisitor)
}

/// Zero-DOM serde deserializer for `Option<Cow<'de, str>>` that returns `Ok(None)` on
/// null/non-string JSON values (numbers, bools, arrays, objects) instead of failing the row.
pub(super) fn de_flex_opt_cow_str<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<Option<Cow<'de, str>>, D::Error> {
    struct FlexCowStrVisitor;
    impl<'de> serde::de::Visitor<'de> for FlexCowStrVisitor {
        type Value = Option<Cow<'de, str>>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("a string or null")
        }
        fn visit_none<E: serde::de::Error>(self) -> std::result::Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_unit<E: serde::de::Error>(self) -> std::result::Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_borrowed_str<E: serde::de::Error>(
            self,
            v: &'de str,
        ) -> std::result::Result<Self::Value, E> {
            Ok(Some(Cow::Borrowed(v)))
        }
        fn visit_str<E: serde::de::Error>(self, v: &str) -> std::result::Result<Self::Value, E> {
            Ok(Some(Cow::Owned(v.to_owned())))
        }
        fn visit_string<E: serde::de::Error>(
            self,
            v: String,
        ) -> std::result::Result<Self::Value, E> {
            Ok(Some(Cow::Owned(v)))
        }
        fn visit_bool<E: serde::de::Error>(self, _: bool) -> std::result::Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_i64<E: serde::de::Error>(self, _: i64) -> std::result::Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_u64<E: serde::de::Error>(self, _: u64) -> std::result::Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_f64<E: serde::de::Error>(self, _: f64) -> std::result::Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_seq<A: serde::de::SeqAccess<'de>>(
            self,
            mut seq: A,
        ) -> std::result::Result<Self::Value, A::Error> {
            while seq.next_element::<serde::de::IgnoredAny>()?.is_some() {}
            Ok(None)
        }
        fn visit_map<A: serde::de::MapAccess<'de>>(
            self,
            mut map: A,
        ) -> std::result::Result<Self::Value, A::Error> {
            while map
                .next_entry::<serde::de::IgnoredAny, serde::de::IgnoredAny>()?
                .is_some()
            {}
            Ok(None)
        }
    }
    deserializer.deserialize_any(FlexCowStrVisitor)
}

/// Thread-safe per-file `(len, modified)` + incremental byte-offset tailing cache
/// shared across JSONL-based providers, with optional persisted disk backing.
pub(super) struct LogCache<T> {
    inner: OnceLock<Mutex<CacheInner<T>>>,
    #[cfg(not(test))]
    disk_load_once: std::sync::Once,
    #[cfg(not(test))]
    persist_lock: Mutex<()>,
}

impl<T> LogCache<T> {
    pub(super) const fn new() -> Self {
        Self {
            inner: OnceLock::new(),
            #[cfg(not(test))]
            disk_load_once: std::sync::Once::new(),
            #[cfg(not(test))]
            persist_lock: Mutex::new(()),
        }
    }

    #[cfg(test)]
    pub(super) fn collect(
        &self,
        roots: &[PathBuf],
        depth: usize,
        filter: impl Fn(&Path) -> bool,
        mut parse: impl FnMut(&Path) -> Option<T>,
    ) -> Vec<Arc<T>> {
        self.collect_with_pruning(roots, depth, |_, _| false, filter, move |p, _| {
            parse(p).map(|data| (data, 0))
        })
    }

    fn collect_with_pruning(
        &self,
        roots: &[PathBuf],
        depth: usize,
        skip_dir: impl Fn(&Path, usize) -> bool,
        filter: impl Fn(&Path) -> bool,
        parse: impl FnMut(&Path, Option<(&T, u64)>) -> Option<(T, u64)>,
    ) -> Vec<Arc<T>> {
        let (stamps, seen_paths) = gather_stamps(roots, depth, &skip_dir, &filter);
        self.collect_from_stamps(roots, stamps, seen_paths, parse)
    }

    fn collect_from_stamps(
        &self,
        roots: &[PathBuf],
        stamps: Vec<FileStamp>,
        seen_paths: HashSet<PathBuf>,
        mut parse: impl FnMut(&Path, Option<(&T, u64)>) -> Option<(T, u64)>,
    ) -> Vec<Arc<T>> {
        let cache_lock = self.inner.get_or_init(|| Mutex::new(CacheInner::default()));
        let current_tz = local_tz_offset_secs();
        if stamps.is_empty() {
            let mut inner = cache_lock.lock().unwrap_or_else(|e| e.into_inner());
            if inner.tz_offset_secs.is_some_and(|tz| tz != current_tz) && !inner.entries.is_empty() {
                inner.entries.clear();
                inner.dirty = true;
            }
            inner.tz_offset_secs = Some(current_tz);
            let before = inner.entries.len();
            inner
                .entries
                .retain(|path, _| !roots.iter().any(|r| path.starts_with(r)));
            if inner.entries.len() != before {
                inner.dirty = true;
            }
            return Vec::new();
        }

        type PrevSnap<T> = (Arc<T>, u64, u16, u64);
        let mut to_parse: Vec<(FileStamp, Option<PrevSnap<T>>)> = Vec::new();
        let mut results = Vec::with_capacity(stamps.len());
        {
            let mut inner = cache_lock.lock().unwrap_or_else(|e| e.into_inner());
            if inner.tz_offset_secs.is_some_and(|tz| tz != current_tz) && !inner.entries.is_empty() {
                inner.entries.clear();
                inner.dirty = true;
            }
            inner.tz_offset_secs = Some(current_tz);
            for stamp in stamps {
                if let Some(hit) = inner.entries.get(&stamp.path) {
                    if hit.len == stamp.len && hit.modified == stamp.modified {
                        results.push(Arc::clone(&hit.data));
                        continue;
                    }
                    if stamp.len >= hit.parsed_offset && hit.parsed_offset > 0 && hit.head_len > 0 {
                        to_parse.push((
                            stamp,
                            Some((
                                Arc::clone(&hit.data),
                                hit.head_hash,
                                hit.head_len,
                                hit.parsed_offset,
                            )),
                        ));
                        continue;
                    }
                }
                to_parse.push((stamp, None));
            }
        }

        let mut newly_parsed = Vec::with_capacity(to_parse.len());
        for (stamp, prev) in to_parse {
            let verified_prev = prev.as_ref().and_then(|(arc, prev_hash, prev_hlen, off)| {
                let (h, got_len) = file_head_hash_n(&stamp.path, *prev_hlen as usize)?;
                (got_len == *prev_hlen && h == *prev_hash)
                    .then_some((arc.as_ref(), *off, *prev_hash, *prev_hlen))
            });
            let prev_ref = verified_prev.map(|(data, off, _, _)| (data, off));
            if let Some((data, parsed_offset)) = parse(&stamp.path, prev_ref) {
                let target_hlen = (parsed_offset as usize).min(HEAD_HASH_BYTES) as u16;
                // Reuse the already-verified 4 KiB head hash on append hits instead of re-opening.
                let (new_hash, new_hlen) = match verified_prev {
                    Some((_, _, h, hl)) if hl == target_hlen && hl > 0 => (h, hl),
                    _ if parsed_offset > 0 => {
                        file_head_hash_n(&stamp.path, target_hlen as usize).unwrap_or((0, 0))
                    }
                    _ => (0, 0),
                };
                let data = Arc::new(data);
                results.push(Arc::clone(&data));
                newly_parsed.push((stamp, new_hash, new_hlen, parsed_offset, data));
            }
        }

        {
            let mut inner = cache_lock.lock().unwrap_or_else(|e| e.into_inner());
            if inner.tz_offset_secs == Some(current_tz) {
                if !newly_parsed.is_empty() {
                    inner.dirty = true;
                }
                for (stamp, head_hash, head_len, parsed_offset, data) in newly_parsed {
                    inner.entries.insert(
                        stamp.path,
                        CachedEntry {
                            len: stamp.len.max(parsed_offset),
                            modified: stamp.modified,
                            head_hash,
                            head_len,
                            parsed_offset,
                            data,
                        },
                    );
                }
                let before = inner.entries.len();
                inner.entries.retain(|path, _| {
                    !roots.iter().any(|r| path.starts_with(r)) || seen_paths.contains(path)
                });
                if inner.entries.len() != before {
                    inner.dirty = true;
                }
            }
        }

        results
    }

    #[cfg(test)]
    pub(super) fn contains(&self, path: &Path) -> bool {
        self.inner
            .get()
            .is_some_and(|m| m.lock().unwrap_or_else(|e| e.into_inner()).entries.contains_key(path))
    }
}

impl<T: Clone + Default + Serialize + DeserializeOwned> LogCache<T> {
    /// Incremental byte-offset tailing collect with optional persisted disk cache across restarts.
    /// `disk_name` is skipped under `#[cfg(test)]` so unit tests & benchmarks stay 100% isolated.
    pub(super) fn collect_incremental(
        &self,
        disk_name: Option<&str>,
        roots: &[PathBuf],
        depth: usize,
        skip_dir: impl Fn(&Path, usize) -> bool,
        filter: impl Fn(&Path) -> bool,
        mut update: impl FnMut(&Path, u64, &mut T) -> Option<u64>,
    ) -> Vec<Arc<T>> {
        #[cfg(not(test))]
        if let Some(name) = disk_name {
            self.ensure_disk_loaded(name);
        }
        #[cfg(test)]
        let _ = disk_name;

        self.collect_with_pruning(roots, depth, skip_dir, filter, |path, prev| {
            let (mut state, start_offset) = match prev {
                Some((prev_data, offset)) => (prev_data.clone(), offset),
                None => (T::default(), 0),
            };
            let new_offset = update(path, start_offset, &mut state)?;
            Some((state, new_offset))
        })
    }

    /// Incremental collect using pre-discovered `FileStamp`s (for known layouts like Antigravity
    /// `<brain>/<conv>/.system_generated/logs/transcript*.jsonl`, avoiding deep tree walks).
    pub(super) fn collect_stamps_incremental(
        &self,
        disk_name: Option<&str>,
        roots: &[PathBuf],
        mut stamps: Vec<FileStamp>,
        mut update: impl FnMut(&Path, u64, &mut T) -> Option<u64>,
    ) -> Vec<Arc<T>> {
        #[cfg(not(test))]
        if let Some(name) = disk_name {
            self.ensure_disk_loaded(name);
        }
        #[cfg(test)]
        let _ = disk_name;

        if stamps.len() > MAX_RECENT_FILES {
            stamps.sort_unstable_by(|a, b| {
                b.modified.cmp(&a.modified).then_with(|| b.path.cmp(&a.path))
            });
            stamps.truncate(MAX_RECENT_FILES);
        }
        let seen_paths: HashSet<PathBuf> = stamps.iter().map(|s| s.path.clone()).collect();
        self.collect_from_stamps(roots, stamps, seen_paths, |path, prev| {
            let (mut state, start_offset) = match prev {
                Some((prev_data, offset)) => (prev_data.clone(), offset),
                None => (T::default(), 0),
            };
            let new_offset = update(path, start_offset, &mut state)?;
            Some((state, new_offset))
        })
    }

    #[cfg(not(test))]
    fn ensure_disk_loaded(&self, name: &str) {
        self.disk_load_once.call_once(|| {
            let cache_lock = self.inner.get_or_init(|| Mutex::new(CacheInner::default()));
            let current_tz = local_tz_offset_secs();
            let loaded = disk_cache_path(name)
                .filter(|p| {
                    fs::metadata(p).is_ok_and(|m| m.is_file() && m.len() <= MAX_DISK_CACHE_BYTES)
                })
                .and_then(|p| fs::read(p).ok())
                .and_then(|bytes| serde_json::from_slice::<DiskCacheFile<T>>(&bytes).ok())
                .filter(|f| {
                    f.version == DISK_CACHE_VERSION && f.tz_offset_secs == Some(current_tz)
                });
            let mut inner = cache_lock.lock().unwrap_or_else(|e| e.into_inner());
            inner.loaded_disk = true;
            inner.tz_offset_secs = Some(current_tz);
            if let Some(file) = loaded {
                let cutoff = SystemTime::now()
                    .checked_sub(Duration::from_secs(32 * 86400))
                    .unwrap_or(UNIX_EPOCH);
                for entry in file.entries.into_iter().take(MAX_RECENT_FILES) {
                    let Some(modified) =
                        system_time_from_parts(entry.mtime_secs, entry.mtime_nanos)
                    else {
                        continue;
                    };
                    if modified < cutoff
                        || entry.head_len as usize > HEAD_HASH_BYTES
                        || entry.parsed_offset > entry.len
                    {
                        continue;
                    }
                    inner.entries.entry(entry.path).or_insert_with(|| CachedEntry {
                        len: entry.len,
                        modified,
                        head_hash: entry.head_hash,
                        head_len: entry.head_len,
                        parsed_offset: entry.parsed_offset,
                        data: Arc::new(entry.data),
                    });
                }
            }
        });
    }

    #[cfg(not(test))]
    pub(super) fn persist_disk_if_dirty(&self, name: &str) {
        let Some(cache_lock) = self.inner.get() else {
            return;
        };
        let _persist_guard = self.persist_lock.lock().unwrap_or_else(|e| e.into_inner());
        let snapshot: Option<DiskCacheFile<T>> = {
            let mut inner = cache_lock.lock().unwrap_or_else(|e| e.into_inner());
            if !inner.dirty {
                return;
            }
            inner.dirty = false;
            let tz_offset_secs = inner.tz_offset_secs.or_else(|| Some(local_tz_offset_secs()));
            let mut entries: Vec<DiskEntry<T>> = inner
                .entries
                .iter()
                .filter_map(|(path, e)| {
                    let (mtime_secs, mtime_nanos) = system_time_parts(e.modified)?;
                    Some(DiskEntry {
                        path: path.clone(),
                        len: e.len,
                        mtime_secs,
                        mtime_nanos,
                        head_hash: e.head_hash,
                        head_len: e.head_len,
                        parsed_offset: e.parsed_offset,
                        data: (*e.data).clone(),
                    })
                })
                .collect();
            if entries.len() > MAX_RECENT_FILES {
                entries.sort_unstable_by(|a, b| {
                    b.mtime_secs
                        .cmp(&a.mtime_secs)
                        .then_with(|| b.mtime_nanos.cmp(&a.mtime_nanos))
                });
                entries.truncate(MAX_RECENT_FILES);
            }
            Some(DiskCacheFile {
                version: DISK_CACHE_VERSION,
                tz_offset_secs,
                entries,
            })
        };
        if let (Some(path), Some(mut file)) = (disk_cache_path(name), snapshot) {
            let mut sorted = false;
            while let Ok(bytes) = serde_json::to_vec(&file) {
                if (bytes.len() as u64) <= MAX_DISK_CACHE_BYTES {
                    if crate::config::write_atomic(&path, &bytes).is_err() {
                        let mut inner = cache_lock.lock().unwrap_or_else(|e| e.into_inner());
                        inner.dirty = true;
                    }
                    break;
                }
                if file.entries.len() <= 1 {
                    break;
                }
                if !sorted {
                    file.entries.sort_unstable_by(|a, b| {
                        b.mtime_secs
                            .cmp(&a.mtime_secs)
                            .then_with(|| b.mtime_nanos.cmp(&a.mtime_nanos))
                    });
                    sorted = true;
                }
                let next_len = file.entries.len() / 2;
                file.entries.truncate(next_len);
            }
        }
    }

    #[cfg(test)]
    pub(super) fn persist_disk_if_dirty(&self, _name: &str) {}
}

fn gather_stamps(
    roots: &[PathBuf],
    depth: usize,
    skip_dir: &impl Fn(&Path, usize) -> bool,
    filter: &impl Fn(&Path) -> bool,
) -> (Vec<FileStamp>, HashSet<PathBuf>) {
    let mut seen_roots = HashSet::new();
    let mut seen_paths = HashSet::new();
    let mut stamps = Vec::new();
    for root in roots {
        if !root.is_dir() {
            continue;
        }
        if roots.len() > 1 {
            if let Ok(canon) = fs::canonicalize(root) {
                if !seen_roots.insert(canon) {
                    continue;
                }
            }
        }
        for stamp in recent_pruned(root, depth, skip_dir) {
            if filter(&stamp.path) && seen_paths.insert(stamp.path.clone()) {
                stamps.push(stamp);
            }
        }
    }
    if stamps.len() > MAX_RECENT_FILES {
        stamps.sort_unstable_by(|a, b| b.modified.cmp(&a.modified).then_with(|| b.path.cmp(&a.path)));
        stamps.truncate(MAX_RECENT_FILES);
        seen_paths = stamps.iter().map(|s| s.path.clone()).collect();
    }
    (stamps, seen_paths)
}

#[cfg(test)]
pub(super) fn recent(root: &Path, depth: usize) -> Vec<FileStamp> {
    recent_pruned(root, depth, &|_, _| false)
}

pub(super) fn recent_pruned(
    root: &Path,
    depth: usize,
    skip_dir: &impl Fn(&Path, usize) -> bool,
) -> Vec<FileStamp> {
    let mut files: Vec<FileStamp> = Vec::new();
    let mut visited_raw_dirs: Vec<PathBuf> = vec![root.to_path_buf()];
    let mut seen_dirs: HashSet<PathBuf> = HashSet::new();
    let mut seen_files: HashSet<PathBuf> = HashSet::new();
    let mut has_symlink = false;
    let mut dirs = vec![(root.to_path_buf(), depth)];
    let cutoff = SystemTime::now()
        .checked_sub(Duration::from_secs(31 * 86400))
        .unwrap_or(SystemTime::UNIX_EPOCH);

    let activate_canonical = |has_symlink: &mut bool,
                              visited_raw_dirs: &mut Vec<PathBuf>,
                              seen_dirs: &mut HashSet<PathBuf>,
                              seen_files: &mut HashSet<PathBuf>,
                              files: &[FileStamp]| {
        if *has_symlink {
            return;
        }
        *has_symlink = true;
        for d in visited_raw_dirs.drain(..) {
            if let Ok(c) = fs::canonicalize(&d) {
                seen_dirs.insert(c);
            }
        }
        for f in files {
            if let Ok(c) = fs::canonicalize(&f.path) {
                seen_files.insert(c);
            }
        }
    };

    while let Some((dir, levels)) = dirs.pop() {
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let path = entry.path();
            let is_symlink = kind.is_symlink();
            if (kind.is_dir() || (is_symlink && path.is_dir())) && levels > 0 {
                if skip_dir(&path, levels) {
                    continue;
                }
                if is_symlink {
                    activate_canonical(
                        &mut has_symlink,
                        &mut visited_raw_dirs,
                        &mut seen_dirs,
                        &mut seen_files,
                        &files,
                    );
                }
                if has_symlink {
                    let Ok(canon) = fs::canonicalize(&path) else {
                        continue;
                    };
                    if !seen_dirs.insert(canon) {
                        continue;
                    }
                } else {
                    visited_raw_dirs.push(path.clone());
                }
                dirs.push((path, levels - 1));
            } else if (kind.is_file() || (is_symlink && path.is_file()))
                && path
                    .extension()
                    .and_then(|v| v.to_str())
                    .is_some_and(|v| v.eq_ignore_ascii_case("jsonl"))
            {
                if is_symlink {
                    activate_canonical(
                        &mut has_symlink,
                        &mut visited_raw_dirs,
                        &mut seen_dirs,
                        &mut seen_files,
                        &files,
                    );
                }
                if has_symlink
                    && fs::canonicalize(&path)
                        .ok()
                        .is_some_and(|canon| !seen_files.insert(canon))
                {
                    continue;
                }
                let meta = if is_symlink {
                    fs::metadata(&path)
                } else {
                    entry.metadata()
                };
                if let Ok(meta) = meta {
                    if let Ok(modified) = meta.modified() {
                        if modified >= cutoff {
                            files.push(FileStamp {
                                path,
                                len: meta.len(),
                                modified,
                            });
                        }
                    }
                }
            }
        }
    }
    files.sort_unstable_by(|a, b| b.modified.cmp(&a.modified).then_with(|| b.path.cmp(&a.path)));
    if files.len() > MAX_RECENT_FILES {
        files.truncate(MAX_RECENT_FILES);
    }
    files
}

/// Returns `Ok(Some((within_limit, terminated_with_newline, bytes_consumed)))`, or `Ok(None)` at EOF.
fn read_bounded_line<R: BufRead>(
    reader: &mut R,
    buf: &mut Vec<u8>,
    limit: usize,
) -> std::io::Result<Option<(bool, bool, usize)>> {
    buf.clear();
    let mut consumed = 0usize;
    loop {
        let remaining = limit.saturating_add(1).saturating_sub(buf.len());
        if remaining == 0 {
            break;
        }
        match reader.take(remaining as u64).read_until(b'\n', buf) {
            Ok(0) => {
                return Ok(if buf.is_empty() {
                    None
                } else {
                    Some((true, buf.ends_with(b"\n"), consumed))
                });
            }
            Ok(n) => {
                consumed += n;
                if buf.ends_with(b"\n") {
                    return Ok(Some((true, true, consumed)));
                }
                if buf.len() <= limit {
                    return Ok(Some((true, false, consumed)));
                }
                break;
            }
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    loop {
        let chunk = match reader.fill_buf() {
            Ok([]) => return Ok(Some((false, false, consumed))),
            Ok(b) => b,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        if let Some(pos) = memchr::memchr(b'\n', chunk) {
            let take = pos + 1;
            reader.consume(take);
            consumed += take;
            return Ok(Some((false, true, consumed)));
        }
        let len = chunk.len();
        reader.consume(len);
        consumed += len;
    }
}

#[cfg(test)]
#[inline]
pub(super) fn bytes_contains(haystack: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() {
        return true;
    }
    memchr::memmem::find(haystack, needle).is_some()
}

/// SIMD-accelerated incremental JSONL line scanner.
/// Seeks to `start_offset`, skips lines lacking `needle` via AVX2/SSE2 `memchr::memmem`,
/// and passes matching raw line slices to `accept` (enabling zero-DOM typed deserialization).
/// Returns `Some(safe_next_offset)` on success (0 if the final line lacked `\n` so appends re-parse cleanly).
pub(super) fn scan_lines_from(
    path: &Path,
    start_offset: u64,
    needle: &str,
    mut accept: impl FnMut(&[u8]),
) -> Option<u64> {
    let mut file = File::open(path).ok()?;
    if start_offset > 0 {
        file.seek(SeekFrom::Start(start_offset)).ok()?;
    }
    let mut reader = BufReader::with_capacity(64 * 1024, file);
    let mut line = Vec::with_capacity(8192);
    let finder = memchr::memmem::Finder::new(needle.as_bytes());
    let mut first = start_offset == 0;
    let mut pos = start_offset;
    let mut all_terminated = true;
    loop {
        let (within_limit, terminated, bytes_read) =
            match read_bounded_line(&mut reader, &mut line, MAX_LINE_BYTES) {
                Ok(Some(v)) => v,
                Ok(None) => return Some(if all_terminated { pos } else { 0 }),
                Err(_) => return None,
            };
        pos = pos.saturating_add(bytes_read as u64);
        if !terminated {
            all_terminated = false;
        }
        if !within_limit {
            first = false;
            continue;
        }
        let slice = if first {
            first = false;
            line.strip_prefix(UTF8_BOM).unwrap_or(&line)
        } else {
            &line
        };
        if needle.is_empty() || finder.find(slice).is_some() {
            accept(slice);
        }
    }
}

#[cfg(test)]
fn scan_with_limit(
    path: &Path,
    needle: &str,
    limit: usize,
    mut accept: impl FnMut(Value),
) -> bool {
    let Ok(file) = File::open(path) else {
        return false;
    };
    let mut reader = BufReader::with_capacity(64 * 1024, file);
    let mut line = Vec::with_capacity(4096);
    let finder = memchr::memmem::Finder::new(needle.as_bytes());
    let mut first = true;
    loop {
        let within_limit = match read_bounded_line(&mut reader, &mut line, limit) {
            Ok(Some((ok, _, _))) => ok,
            Ok(None) => return true,
            Err(_) => return false,
        };
        if !within_limit {
            first = false;
            continue;
        }
        let slice = if first {
            first = false;
            line.strip_prefix(UTF8_BOM).unwrap_or(&line)
        } else {
            &line
        };
        if needle.is_empty() || finder.find(slice).is_some() {
            if let Ok(row) = serde_json::from_slice(slice) {
                accept(row)
            }
        }
    }
}

/// Stream a JSONL file, calling `accept` for each valid JSON line containing `needle`.
/// Returns `false` if the file could not be opened or hit a read error.
#[cfg(test)]
pub(super) fn scan(path: &Path, needle: &str, accept: impl FnMut(Value)) -> bool {
    scan_with_limit(path, needle, MAX_LINE_BYTES, accept)
}

pub(super) fn add_date(
    summary: &mut TokenSummary,
    today: NaiveDate,
    date: NaiveDate,
    tokens: u64,
) -> bool {
    let days = (today - date).num_days();
    if (0..30).contains(&days) {
        summary.month_tokens = summary.month_tokens.saturating_add(tokens);
    }
    if (0..7).contains(&days) {
        summary.week_tokens = summary.week_tokens.saturating_add(tokens);
    }
    if days == 0 {
        summary.today_tokens = summary.today_tokens.saturating_add(tokens);
    }
    days == 0
}

pub(super) fn local_date(ts: DateTime<Utc>) -> NaiveDate {
    ts.with_timezone(&Local).date_naive()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn streams_recent_files_and_skips_damaged_lines() {
        let root = std::env::temp_dir().join(format!(
            "hoversage-scan-{}-{}",
            std::process::id(),
            Utc::now().timestamp_nanos_opt().unwrap()
        ));
        fs::create_dir(&root).unwrap();
        let new = root.join("new.jsonl");
        let old = root.join("old.jsonl");
        fs::write(
            &new,
            b"unrelated\n{broken usage\n{\"usage\":2}\n{\"usage\":3}",
        )
        .unwrap();
        let file = File::create(&old).unwrap();
        file.set_modified(SystemTime::now() - Duration::from_secs(35 * 86400))
            .unwrap();
        drop(file);
        let files = recent(&root, 1);
        let mut values = vec![];
        for stamp in &files {
            scan(&stamp.path, "usage", |v| values.push(v["usage"].as_u64()));
        }
        fs::remove_file(new).unwrap();
        fs::remove_file(old).unwrap();
        fs::remove_dir(&root).unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(values, [Some(2), Some(3)]);
        assert!(!scan(&root.join("missing.jsonl"), "usage", |_| {}));
    }

    #[test]
    fn bounded_scan_handles_bom_and_skips_oversized_lines() {
        let root = std::env::temp_dir().join(format!(
            "hoversage-bounded-{}-{}",
            std::process::id(),
            Utc::now().timestamp_nanos_opt().unwrap()
        ));
        fs::create_dir(&root).unwrap();
        let file = root.join("mixed.jsonl");
        let mut bytes = b"\xEF\xBB\xBF{\"usage\":1}\r\n".to_vec();
        bytes.extend_from_slice(b"{\"usage\":\"");
        bytes.extend_from_slice(&[b'a'; 128]);
        bytes.extend_from_slice(b"\"}\n");
        bytes.extend_from_slice(b"\xFF\xFEusage\n");
        bytes.extend_from_slice(b"{\"usage\":9}\n");
        fs::write(&file, bytes).unwrap();

        let mut values = Vec::new();
        assert!(scan_with_limit(&file, "usage", 64, |v| {
            values.push(v["usage"].as_u64());
        }));
        let _ = fs::remove_dir_all(&root);
        assert_eq!(values, [Some(1), Some(9)]);
    }

    #[test]
    fn log_cache_invalidates_on_change_skips_failed_reads_and_evicts_deleted() {
        let root = std::env::temp_dir().join(format!(
            "hoversage-logcache-{}-{}",
            std::process::id(),
            Utc::now().timestamp_nanos_opt().unwrap()
        ));
        fs::create_dir(&root).unwrap();
        let path = root.join("session.jsonl");
        fs::write(&path, b"{\"n\":1}\n").unwrap();

        let cache: LogCache<u64> = LogCache::new();
        let roots = [root.clone()];

        // Transient failure (`None`) must not poison the cache.
        let r0 = cache.collect(&roots, 1, |_| true, |_| None);
        assert!(r0.is_empty());
        assert!(!cache.contains(&path));

        let mut parses = 0usize;
        let r1 = cache.collect(&roots, 1, |_| true, |p| {
            parses += 1;
            let mut sum = 0u64;
            scan(p, "n", |v| sum += v["n"].as_u64().unwrap_or(0)).then_some(sum)
        });
        assert_eq!(r1.iter().map(|v| **v).collect::<Vec<_>>(), [1]);
        assert_eq!(parses, 1);

        // Cache hit without re-parsing.
        let r2 = cache.collect(&roots, 1, |_| true, |_| {
            parses += 1;
            Some(999)
        });
        assert_eq!(r2.iter().map(|v| **v).collect::<Vec<_>>(), [1]);
        assert_eq!(parses, 1);

        // Appending changes length, invalidating cache.
        fs::write(&path, b"{\"n\":1}\n{\"n\":4}\n").unwrap();
        let r3 = cache.collect(&roots, 1, |_| true, |p| {
            parses += 1;
            let mut sum = 0u64;
            scan(p, "n", |v| sum += v["n"].as_u64().unwrap_or(0)).then_some(sum)
        });
        assert_eq!(r3.iter().map(|v| **v).collect::<Vec<_>>(), [5]);
        assert_eq!(parses, 2);

        // Deleting the file evicts it cleanly.
        fs::remove_file(&path).unwrap();
        let r4 = cache.collect(&roots, 1, |_| true, |_| Some(0));
        assert!(r4.is_empty());
        assert!(!cache.contains(&path));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn incremental_tail_reads_only_appended_bytes_and_handles_rewrite() {
        let root = std::env::temp_dir().join(format!(
            "hoversage-tail-{}-{}",
            std::process::id(),
            Utc::now().timestamp_nanos_opt().unwrap()
        ));
        fs::create_dir(&root).unwrap();
        let path = root.join("tail.jsonl");
        fs::write(&path, b"{\"n\":10}\n{\"n\":20}\n").unwrap();

        let cache: LogCache<u64> = LogCache::new();
        let roots = [root.clone()];
        let mut seen_offsets = Vec::new();
        let run = |seen_offsets: &mut Vec<u64>| {
            cache.collect_incremental(
                None,
                &roots,
                1,
                |_, _| false,
                |_| true,
                |p, offset, sum| {
                    seen_offsets.push(offset);
                    scan_lines_from(p, offset, "\"n\"", |slice| {
                        if let Ok(v) = serde_json::from_slice::<Value>(slice) {
                            *sum += v["n"].as_u64().unwrap_or(0);
                        }
                    })
                },
            )
        };

        assert_eq!(*run(&mut seen_offsets)[0], 30);
        assert_eq!(seen_offsets, [0]);

        // Append: must seek directly to offset 18 without re-reading earlier bytes!
        let mut f = fs::OpenOptions::new().append(true).open(&path).unwrap();
        std::io::Write::write_all(&mut f, b"{\"n\":5}\n").unwrap();
        drop(f);
        assert_eq!(*run(&mut seen_offsets)[0], 35);
        assert_eq!(seen_offsets, [0, 18]);

        // Full rewrite with different prefix: head_hash mismatch forces clean full re-parse from 0!
        fs::write(&path, b"{\"n\":99}\n{\"n\":1}\n{\"n\":2}\n{\"n\":3}\n").unwrap();
        assert_eq!(*run(&mut seen_offsets)[0], 105);
        assert_eq!(seen_offsets, [0, 18, 0]);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn fast_rfc3339_and_local_day_table_match_chrono() {
        let today = Local::now().date_naive();
        let table = LocalDayTable::new(today);
        for raw in [
            "2026-12-26T15:04:05Z",
            "2026-12-26T15:04:05.123456Z",
            "2026-12-26T23:04:05+08:00",
            "2026-12-01T00:00:00-05:00",
            "2024-02-29T12:34:56Z",
        ] {
            let expected: DateTime<Utc> = raw.parse().unwrap();
            let got = parse_rfc3339_utc_secs(raw).unwrap();
            assert_eq!(got, expected.timestamp(), "raw={raw}");
            assert_eq!(table.date_for_utc_secs(got), local_date(expected), "raw={raw}");
        }
    }

    #[test]
    fn add_date_enforces_calendar_windows_and_saturates() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 16).unwrap();
        let mut s = TokenSummary::default();
        assert!(add_date(&mut s, today, today, 10));
        assert!(!add_date(&mut s, today, today - chrono::Duration::days(6), 20));
        assert!(!add_date(&mut s, today, today - chrono::Duration::days(7), 30));
        assert!(!add_date(&mut s, today, today - chrono::Duration::days(29), 40));
        assert!(!add_date(&mut s, today, today - chrono::Duration::days(30), 50));
        assert!(!add_date(&mut s, today, today + chrono::Duration::days(1), 60));
        assert_eq!((s.today_tokens, s.week_tokens, s.month_tokens), (10, 30, 100));

        add_date(&mut s, today, today, u64::MAX);
        assert_eq!(s.today_tokens, u64::MAX);
        assert_eq!(s.week_tokens, u64::MAX);
        assert_eq!(s.month_tokens, u64::MAX);
    }

    #[test]
    fn bytes_contains_and_duplicate_roots_work_accurately() {
        assert!(bytes_contains(b"hello", b""));
        assert!(bytes_contains(b"x\"usage\":1", b"\"usage\""));
        assert!(!bytes_contains(b"\"usag", b"\"usage\""));
        assert!(!bytes_contains(b"\"usage", b"\"usage\""));
        assert!(bytes_contains(b"\xFF\"_tokens\":5", b"_tokens\""));
        assert!(!bytes_contains(b"ab", b"abc"));

        let root = std::env::temp_dir().join(format!(
            "hoversage-duproots-{}-{}",
            std::process::id(),
            Utc::now().timestamp_nanos_opt().unwrap()
        ));
        fs::create_dir(&root).unwrap();
        fs::write(root.join("a.jsonl"), b"{\"usage\":7}\n").unwrap();

        let cache: LogCache<u64> = LogCache::new();
        let dup_roots = [root.clone(), root.join(".")];
        let vals = cache.collect(&dup_roots, 1, |_| true, |p| {
            let mut sum = 0u64;
            scan(p, "\"usage\"", |v| sum = sum.saturating_add(v["usage"].as_u64().unwrap_or(0)))
                .then_some(sum)
        });
        let _ = fs::remove_dir_all(&root);
        assert_eq!(vals.iter().map(|v| **v).collect::<Vec<_>>(), [7]);
    }

    #[test]
    fn system_time_from_parts_rejects_bad_nanos_and_overflow() {
        assert!(system_time_from_parts(1_700_000_000, 999_999_999).is_some());
        assert!(system_time_from_parts(1_700_000_000, 1_000_000_000).is_none());
        assert!(system_time_from_parts(u64::MAX, 0).is_none());
    }

    #[test]
    fn de_flex_opt_cow_str_tolerates_non_string_values() {
        #[derive(serde::Deserialize)]
        struct Row<'a> {
            #[serde(default, borrow, deserialize_with = "de_flex_opt_cow_str")]
            id: Option<Cow<'a, str>>,
        }
        let s: Row = serde_json::from_str(r#"{"id":"abc"}"#).unwrap();
        assert_eq!(s.id.as_deref(), Some("abc"));
        for bad in [
            r#"{"id":123}"#,
            r#"{"id":true}"#,
            r#"{"id":null}"#,
            r#"{"id":["x"]}"#,
            r#"{"id":{"k":1}}"#,
        ] {
            let r: Row = serde_json::from_str(bad).unwrap();
            assert!(r.id.is_none(), "bad={bad}");
        }
    }
}
