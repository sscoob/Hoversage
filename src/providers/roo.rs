use super::*;
use chrono::{Local, NaiveDate};
use serde::{
    de::{SeqAccess, Visitor},
    Deserialize,
};
use std::{fmt, fs, path::PathBuf, time::SystemTime};

const MAX_TASK_FILE_BYTES: u64 = 128 * 1024 * 1024;
const MAX_CACHED_TASKS: usize = 4096;

pub(super) fn clean_usd(n: f64) -> f64 {
    if !n.is_finite() || n < 0.005 {
        0.0
    } else {
        n
    }
}

pub(super) fn merge_tokens(dst: &mut Option<TokenSummary>, extra: TokenSummary) {
    if !extra.has_any() {
        return;
    }
    match dst {
        Some(existing) => {
            existing.today_tokens = existing.today_tokens.saturating_add(extra.today_tokens);
            existing.week_tokens = existing.week_tokens.saturating_add(extra.week_tokens);
            existing.month_tokens = existing.month_tokens.saturating_add(extra.month_tokens);
            existing.today_sessions = existing.today_sessions.saturating_add(extra.today_sessions);
        }
        None => *dst = Some(extra),
    }
}

fn parse_ts_number(n: f64) -> Option<DateTime<Utc>> {
    if !n.is_finite() || n <= 0.0 {
        return None;
    }
    let ms = if n >= 1e15 {
        n / 1000.0
    } else if n >= 1e12 {
        n
    } else {
        n * 1000.0
    };
    if ms > i64::MAX as f64 {
        return None;
    }
    DateTime::from_timestamp_millis(ms as i64)
}

#[derive(Default)]
struct FlexTs(Option<DateTime<Utc>>);

impl<'de> Deserialize<'de> for FlexTs {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Self, D::Error> {
        struct TsVisitor;
        impl<'de> Visitor<'de> for TsVisitor {
            type Value = FlexTs;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("a timestamp number, ISO-8601 string, or null")
            }
            fn visit_none<E: serde::de::Error>(self) -> std::result::Result<Self::Value, E> {
                Ok(FlexTs(None))
            }
            fn visit_unit<E: serde::de::Error>(self) -> std::result::Result<Self::Value, E> {
                Ok(FlexTs(None))
            }
            fn visit_i64<E: serde::de::Error>(self, v: i64) -> std::result::Result<Self::Value, E> {
                Ok(FlexTs(parse_ts_number(v as f64)))
            }
            fn visit_u64<E: serde::de::Error>(self, v: u64) -> std::result::Result<Self::Value, E> {
                Ok(FlexTs(parse_ts_number(v as f64)))
            }
            fn visit_f64<E: serde::de::Error>(self, v: f64) -> std::result::Result<Self::Value, E> {
                Ok(FlexTs(parse_ts_number(v)))
            }
            fn visit_str<E: serde::de::Error>(self, v: &str) -> std::result::Result<Self::Value, E> {
                let s = v.trim();
                let parsed = s
                    .parse::<f64>()
                    .ok()
                    .and_then(parse_ts_number)
                    .or_else(|| s.parse::<DateTime<Utc>>().ok());
                Ok(FlexTs(parsed))
            }
        }
        deserializer.deserialize_any(TsVisitor)
    }
}

fn de_opt_u64<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<Option<u64>, D::Error> {
    let v = Option::<Value>::deserialize(deserializer)?;
    Ok(v.and_then(|val| {
        val.as_u64()
            .or_else(|| number(&val).filter(|n| *n >= 0.).map(|n| n as u64))
    }))
}

fn de_opt_f64<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<Option<f64>, D::Error> {
    let v = Option::<Value>::deserialize(deserializer)?;
    Ok(v.and_then(|val| number(&val)))
}

#[derive(Default)]
struct Day {
    tokens: u64,
    spend: f64,
}

#[derive(Default)]
struct Task(HashMap<NaiveDate, Day>);

#[derive(Deserialize)]
struct Event {
    #[serde(default)]
    ts: FlexTs,
    say: Option<String>,
    text: Option<String>,
    #[serde(rename = "contextCondense")]
    condense: Option<Metrics>,
}

#[derive(Default, Deserialize)]
struct Metrics {
    #[serde(default, rename = "tokensIn", deserialize_with = "de_opt_u64")]
    input: Option<u64>,
    #[serde(default, rename = "tokensOut", deserialize_with = "de_opt_u64")]
    output: Option<u64>,
    #[serde(default, deserialize_with = "de_opt_f64")]
    cost: Option<f64>,
}

impl Task {
    fn record(&mut self, date: NaiveDate, metrics: Metrics) {
        if metrics.input.is_none() && metrics.output.is_none() && metrics.cost.is_none() {
            return;
        }
        let day = self.0.entry(date).or_default();
        // Roo's input count already includes cache reads and writes.
        day.tokens = day
            .tokens
            .saturating_add(metrics.input.unwrap_or(0))
            .saturating_add(metrics.output.unwrap_or(0));
        let next = day.spend
            + metrics
                .cost
                .filter(|c| c.is_finite() && *c >= 0.)
                .unwrap_or(0.);
        if next.is_finite() {
            day.spend = next;
        }
    }
}

struct TaskVisitor<'a>(&'a logs::LocalDayTable);

impl<'de> Visitor<'de> for TaskVisitor<'_> {
    type Value = Task;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a Roo Code UI event array")
    }

    fn visit_seq<A: SeqAccess<'de>>(
        self,
        mut events: A,
    ) -> std::result::Result<Task, A::Error> {
        let mut task = Task::default();
        let mut pending: Vec<(NaiveDate, Metrics)> = Vec::new();
        while let Some(event) = events.next_element::<Event>()? {
            let metrics = || {
                event
                    .text
                    .as_deref()
                    .and_then(|text| serde_json::from_str::<Metrics>(text).ok())
                    .unwrap_or_default()
            };
            match event.say.as_deref() {
                Some("api_req_started") => {
                    if let Some(ts) = event.ts.0 {
                        pending.push((self.0.date_for_utc_secs(ts.timestamp()), metrics()));
                    }
                }
                Some("api_req_finished") => {
                    let end = metrics();
                    if let Some((date, start)) = pending.pop() {
                        task.record(
                            date,
                            Metrics {
                                input: end.input.or(start.input),
                                output: end.output.or(start.output),
                                cost: end.cost.or(start.cost),
                            },
                        );
                    } else if let Some(ts) = event.ts.0 {
                        task.record(self.0.date_for_utc_secs(ts.timestamp()), end);
                    }
                }
                Some("condense_context") => {
                    if let (Some(ts), Some(metrics)) = (event.ts.0, event.condense) {
                        task.record(self.0.date_for_utc_secs(ts.timestamp()), metrics);
                    }
                }
                _ => {}
            }
        }
        for (date, metrics) in pending {
            task.record(date, metrics);
        }
        Ok(task)
    }
}

fn parse_with_days(reader: impl std::io::Read, days: &logs::LocalDayTable) -> Result<Task> {
    use serde::Deserializer;
    let mut deserializer = serde_json::Deserializer::from_reader(reader);
    let task = (&mut deserializer)
        .deserialize_seq(TaskVisitor(days))
        .map_err(|_| INVALID)?;
    deserializer.end().map_err(|_| INVALID)?;
    Ok(task)
}

#[cfg(test)]
fn parse(reader: impl std::io::Read) -> Result<Task> {
    let days = logs::LocalDayTable::for_today(Local::now().date_naive());
    parse_with_days(reader, &days)
}

struct CachedTask {
    modified: SystemTime,
    size: u64,
    tz_offset_secs: i32,
    task: Task,
}

pub(super) fn fetch(s: &mut ProviderSnapshot) -> Result<()> {
    fetch_extension("rooveterinaryinc.roo-cline", "Roo Code", s)
}

/// Scan Cline/Roo/Kilo-compatible VS Code extension `tasks/*/ui_messages.json` across editors.
pub(super) fn fetch_extension(
    ext_id: &str,
    name: &'static str,
    s: &mut ProviderSnapshot,
) -> Result<()> {
    let Some(root) = crate::win_util::config_dir() else {
        return Ok(());
    };
    let roots: Vec<PathBuf> = [
        "Code",
        "Code - Insiders",
        "Cursor",
        "Windsurf",
        "VSCodium",
        "Antigravity",
        "Kiro",
        "Trae",
        "Void",
    ]
    .into_iter()
    .map(|host| root.join(host).join("User/globalStorage").join(ext_id).join("tasks"))
    .collect();
    scan_task_roots(&roots, name, Local::now().date_naive(), s)
}

pub(super) fn scan_task_roots(
    roots: &[PathBuf],
    name: &'static str,
    today: NaiveDate,
    s: &mut ProviderSnapshot,
) -> Result<()> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, CachedTask>>> = OnceLock::new();
    let cache = CACHE.get_or_init(Mutex::default);
    scan_roots_locked(roots, name, today, cache, s)
}

#[cfg(test)]
fn scan(
    root: &Path,
    ext_id: &str,
    name: &'static str,
    today: NaiveDate,
    cache: &mut HashMap<PathBuf, CachedTask>,
    s: &mut ProviderSnapshot,
) -> Result<()> {
    let roots: Vec<PathBuf> = [
        "Code",
        "Code - Insiders",
        "Cursor",
        "Windsurf",
        "VSCodium",
        "Antigravity",
        "Kiro",
        "Trae",
        "Void",
    ]
    .into_iter()
    .map(|host| root.join(host).join("User/globalStorage").join(ext_id).join("tasks"))
    .collect();
    let mutex = Mutex::new(std::mem::take(cache));
    let res = scan_roots_locked(&roots, name, today, &mutex, s);
    *cache = mutex.into_inner().unwrap_or_else(|e| e.into_inner());
    res
}

fn scan_roots_locked(
    roots: &[PathBuf],
    name: &'static str,
    today: NaiveDate,
    cache_mutex: &Mutex<HashMap<PathBuf, CachedTask>>,
    s: &mut ProviderSnapshot,
) -> Result<()> {
    let mut summary = TokenSummary::default();
    let mut spend = 0.;
    let mut today_spend = 0.;
    let mut week_sessions = 0u64;
    let mut detected = false;
    let mut read_error = false;
    // An editor migration can leave two copies of a task. Use the newest (tie-break largest) copy.
    let mut files = HashMap::new();
    let mut unreadable = 0u32;
    for dir in roots {
        let entries = match fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => {
                read_error = true;
                continue;
            }
        };
        detected = true;
        for entry in entries.flatten() {
            if !entry
                .file_type()
                .is_ok_and(|t| t.is_dir() || (t.is_symlink() && entry.path().is_dir()))
            {
                continue;
            }
            let path = entry.path().join("ui_messages.json");
            let Ok(meta) = path.metadata() else { continue };
            if !meta.is_file() {
                continue;
            }
            let Ok(modified) = meta.modified() else {
                continue;
            };
            if modified
                .elapsed()
                .is_ok_and(|age| age > Duration::from_secs(31 * 86400))
            {
                continue;
            }
            let len = meta.len();
            let current = files
                .entry(entry.file_name())
                .or_insert_with(|| (modified, len, path.clone()));
            if (modified, len) > (current.0, current.1) {
                *current = (modified, len, path);
            }
        }
    }
    let mut file_list: Vec<_> = files.into_values().collect();
    if file_list.len() > MAX_CACHED_TASKS {
        file_list.sort_unstable_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
        file_list.truncate(MAX_CACHED_TASKS);
    }
    let current_tz = logs::local_tz_offset_secs();
    let mut misses = Vec::new();
    let mut active = HashSet::new();
    {
        let cache = cache_mutex.lock().unwrap_or_else(|e| e.into_inner());
        for (modified, size, path) in &file_list {
            if *size == 0 {
                continue;
            }
            if *size > MAX_TASK_FILE_BYTES {
                unreadable = unreadable.saturating_add(1);
                continue;
            }
            if cache
                .get(path)
                .is_some_and(|c| c.modified == *modified && c.size == *size && c.tz_offset_secs == current_tz)
            {
                active.insert(path.clone());
            } else {
                misses.push((*modified, *size, path.clone()));
            }
        }
    }
    let mut parsed_misses = Vec::with_capacity(misses.len());
    if !misses.is_empty() {
        let days = logs::LocalDayTable::for_today(today);
        for (modified, size, path) in misses {
            use std::io::Read as _;
            let Some(task) = File::open(&path).ok().and_then(|file| {
                let meta = file.metadata().ok()?;
                if !meta.is_file() || meta.len() > MAX_TASK_FILE_BYTES {
                    return None;
                }
                parse_with_days(
                    std::io::BufReader::new(file.take(MAX_TASK_FILE_BYTES + 1)),
                    &days,
                )
                .ok()
            }) else {
                unreadable = unreadable.saturating_add(1);
                continue;
            };
            active.insert(path.clone());
            parsed_misses.push((
                path,
                CachedTask {
                    modified,
                    size,
                    tz_offset_secs: current_tz,
                    task,
                },
            ));
        }
    }
    {
        let mut cache = cache_mutex.lock().unwrap_or_else(|e| e.into_inner());
        for (path, entry) in parsed_misses {
            cache.insert(path, entry);
        }
        for path in &active {
            let Some(cached) = cache.get(path) else {
                continue;
            };
            let mut this_week = false;
            for (&date, day) in &cached.task.0 {
                if logs::add_date(&mut summary, today, date, day.tokens) {
                    if day.tokens > 0 || day.spend > 0.0 {
                        summary.today_sessions = summary.today_sessions.saturating_add(1);
                    }
                    if (today_spend + day.spend).is_finite() {
                        today_spend += day.spend;
                    }
                }
                if (0..7).contains(&(today - date).num_days()) {
                    if (spend + day.spend).is_finite() {
                        spend += day.spend;
                    }
                    if day.tokens > 0 || day.spend > 0.0 {
                        this_week = true;
                    }
                }
            }
            week_sessions += u64::from(this_week);
        }
        cache.retain(|p, _| !roots.iter().any(|r| p.starts_with(r)) || active.contains(p));
    }
    if !detected && read_error {
        return Err(match name {
            "Roo Code" => "Cannot read Roo Code tasks",
            "Cline" => "Cannot read Cline tasks",
            _ => "Cannot read extension tasks",
        });
    }
    if detected {
        if unreadable > 0 && active.is_empty() {
            return Err(match name {
                "Roo Code" => "Roo Code task data unavailable",
                "Cline" => "Cline task data unavailable",
                _ => "Extension task data unavailable",
            });
        }
        let today_spend = clean_usd(today_spend);
        let spend = clean_usd(spend);
        let has_existing_cli_tokens = s.local_tokens.as_ref().is_some_and(TokenSummary::has_any);
        let ext_is_empty = !summary.has_any() && spend == 0.0 && unreadable == 0;
        let partial = if unreadable > 0 {
            format!(" · {unreadable} unreadable")
        } else {
            String::new()
        };
        if !(ext_is_empty && has_existing_cli_tokens) {
            if s.note.is_none() {
                s.note = Some(format!(
                    "Tasks {} today / {week_sessions} in 7d · ${today_spend:.2} today{partial}",
                    summary.today_sessions
                ));
            }
            if s.badge.is_none() {
                s.badge = Some(format!("${spend:.2} this week"));
            }
        }
        if s.local_tokens.is_none() {
            s.local_tokens = Some(summary);
        } else {
            merge_tokens(&mut s.local_tokens, summary);
        }
        if s.status == ProviderStatus::NotDetected {
            s.status = ProviderStatus::Connected;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn editor_migration_and_midnight_do_not_double_count() {
        let root = std::env::temp_dir().join(format!(
            "hs-roo-{}-{}",
            std::process::id(),
            Utc::now().timestamp_nanos_opt().unwrap()
        ));
        let ts = Utc::now();
        let today = logs::local_date(ts);
        let mut cache = HashMap::new();
        let mut s = snapshot(ProviderId::RooCode);
        scan(
            &root,
            "rooveterinaryinc.roo-cline",
            "Roo Code",
            today,
            &mut cache,
            &mut s,
        )
        .unwrap();
        assert_eq!(s.status, ProviderStatus::NotDetected);
        for editor in ["Code", "Cursor"] {
            let dir = root
                .join(editor)
                .join("User/globalStorage/rooveterinaryinc.roo-cline/tasks/copied");
            fs::create_dir_all(&dir).unwrap();
            let data = json!([{"ts":ts.timestamp_millis(),"say":"api_req_started","text":json!({"tokensIn":4,"cost":0.25}).to_string()}]);
            fs::write(dir.join("ui_messages.json"), data.to_string()).unwrap();
        }
        scan(
            &root,
            "rooveterinaryinc.roo-cline",
            "Roo Code",
            today,
            &mut cache,
            &mut s,
        )
        .unwrap();
        assert_eq!(cache.len(), 1);
        assert_eq!(s.local_tokens.as_ref().unwrap().today_sessions, 1);
        s.badge = None;
        s.note = None;
        s.local_tokens = None;
        scan(
            &root,
            "rooveterinaryinc.roo-cline",
            "Roo Code",
            today.succ_opt().unwrap(),
            &mut cache,
            &mut s,
        )
        .unwrap();
        let totals = s.local_tokens.unwrap();
        assert_eq!((totals.today_tokens, totals.week_tokens), (0, 4));
        assert_eq!(s.badge.as_deref(), Some("$0.25 this week"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn counts_only_metered_requests_by_local_event_day() {
        let ts = Utc::now();
        let cost = json!({"tokensIn":2,"tokensOut":3,"cacheReads":4,"cost":0.25}).to_string();
        let data = json!([{"ts":ts.timestamp_millis(),"say":"text","text":cost},{"ts":ts.timestamp_millis(),"say":"api_req_started","text":cost}]);
        let task = parse(data.to_string().as_bytes()).unwrap();
        let day = &task.0[&logs::local_date(ts)];
        assert_eq!((day.tokens, day.spend), (5, 0.25));
        let split = json!([
            {"ts":ts.timestamp_millis(),"say":"api_req_started","text":cost},
            {"say":"api_req_finished","text":"{\"cost\":0.50}"},
            {"ts":ts.timestamp_millis(),"say":"condense_context","contextCondense":{"cost":0.125}}
        ]);
        let task = parse(split.to_string().as_bytes()).unwrap();
        let day = &task.0[&logs::local_date(ts)];
        assert_eq!((day.tokens, day.spend), (5, 0.625));
        assert!(parse(b"[".as_slice()).is_err());
    }

    #[test]
    fn handles_flexible_timestamps_empty_files_and_merges_existing_tokens() {
        let ts = Utc::now();
        let ts_s = ts.timestamp();
        let ts_iso = ts.to_rfc3339();
        let data = json!([
            {"ts": ts_s as f64, "say": "api_req_started", "text": json!({"tokensIn": 10.0, "tokensOut": "5", "cost": -3.0}).to_string()},
            {"ts": ts_iso, "say": "api_req_started", "text": json!({"tokensIn": 7, "cost": 0.5}).to_string()},
        ]);
        let task = parse(data.to_string().as_bytes()).unwrap();
        let day = &task.0[&logs::local_date(ts)];
        assert_eq!((day.tokens, day.spend), (22, 0.5));

        let root = std::env::temp_dir().join(format!(
            "hs-roo-merge-{}-{}",
            std::process::id(),
            Utc::now().timestamp_nanos_opt().unwrap()
        ));
        let empty_dir = root.join("Code/User/globalStorage/saoudrizwan.claude-dev/tasks/empty");
        let real_dir = root.join("Code/User/globalStorage/saoudrizwan.claude-dev/tasks/real");
        fs::create_dir_all(&empty_dir).unwrap();
        fs::create_dir_all(&real_dir).unwrap();
        fs::write(empty_dir.join("ui_messages.json"), b"").unwrap();
        let msg = json!([{"ts": ts.timestamp_millis(), "say": "api_req_started", "text": "{\"tokensIn\": 10, \"cost\": 0.10}"}]).to_string();
        fs::write(real_dir.join("ui_messages.json"), msg).unwrap();

        let mut cache = HashMap::new();
        let mut s = snapshot(ProviderId::Cline);
        s.local_tokens = Some(TokenSummary {
            today_tokens: 100,
            week_tokens: 100,
            month_tokens: 100,
            today_sessions: 2,
        });
        scan(
            &root,
            "saoudrizwan.claude-dev",
            "Cline",
            logs::local_date(ts),
            &mut cache,
            &mut s,
        )
        .unwrap();
        let t = s.local_tokens.unwrap();
        assert_eq!((t.today_tokens, t.today_sessions), (110, 3));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn empty_extension_dir_preserves_existing_cli_tokens_and_skips_zero_token_sessions() {
        let ts = Utc::now();
        let today = logs::local_date(ts);
        let root = std::env::temp_dir().join(format!(
            "hs-roo-cli-preserve-{}-{}",
            std::process::id(),
            ts.timestamp_nanos_opt().unwrap()
        ));
        let empty_ext = root.join("Antigravity/User/globalStorage/saoudrizwan.claude-dev/tasks");
        let zero_task = root.join("Code/User/globalStorage/rooveterinaryinc.roo-cline/tasks/zero");
        fs::create_dir_all(&empty_ext).unwrap();
        fs::create_dir_all(&zero_task).unwrap();
        fs::write(
            zero_task.join("ui_messages.json"),
            json!([{"ts": ts.timestamp_millis(), "say": "api_req_started", "text": "{\"tokensIn\":0,\"cost\":0}"}]).to_string(),
        )
        .unwrap();

        let mut cache = HashMap::new();
        let mut cline = snapshot(ProviderId::Cline);
        cline.local_tokens = Some(TokenSummary {
            today_tokens: 55,
            week_tokens: 55,
            month_tokens: 55,
            today_sessions: 1,
        });
        scan(
            &root,
            "saoudrizwan.claude-dev",
            "Cline",
            today,
            &mut cache,
            &mut cline,
        )
        .unwrap();
        assert_eq!(cline.note, None);
        assert_eq!(cline.badge, None);

        let mut roo = snapshot(ProviderId::RooCode);
        scan(
            &root,
            "rooveterinaryinc.roo-cline",
            "Roo Code",
            today,
            &mut cache,
            &mut roo,
        )
        .unwrap();
        assert_eq!(roo.local_tokens.unwrap().today_sessions, 0);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn unreadable_editor_root_does_not_abort_other_editors() {
        let ts = Utc::now();
        let today = logs::local_date(ts);
        let root = std::env::temp_dir().join(format!(
            "hs-roo-partial-root-{}-{}",
            std::process::id(),
            ts.timestamp_nanos_opt().unwrap()
        ));
        // Create a regular file where "Code/.../tasks" expects a directory so read_dir fails.
        let bad_parent = root.join("Code/User/globalStorage/rooveterinaryinc.roo-cline");
        fs::create_dir_all(&bad_parent).unwrap();
        fs::write(bad_parent.join("tasks"), b"not a directory").unwrap();

        let good_task = root.join("Cursor/User/globalStorage/rooveterinaryinc.roo-cline/tasks/t1");
        fs::create_dir_all(&good_task).unwrap();
        fs::write(
            good_task.join("ui_messages.json"),
            json!([{"ts": ts.timestamp_millis(), "say": "api_req_started", "text": "{\"tokensIn\":25,\"tokensOut\":15,\"cost\":0.01}"}]).to_string(),
        )
        .unwrap();

        let mut cache = HashMap::new();
        let mut s = snapshot(ProviderId::RooCode);
        scan(
            &root,
            "rooveterinaryinc.roo-cline",
            "Roo Code",
            today,
            &mut cache,
            &mut s,
        )
        .unwrap();
        assert_eq!(s.status, ProviderStatus::Connected);
        assert_eq!(s.local_tokens.unwrap().today_tokens, 40);
        fs::remove_dir_all(root).unwrap();
    }
}
