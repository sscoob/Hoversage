use super::*;
use chrono::{Local, NaiveDate};
use serde::{
    de::{SeqAccess, Visitor},
    Deserialize,
};
use std::{fmt, fs, path::PathBuf, time::SystemTime};

#[derive(Default)]
struct Day {
    tokens: u64,
    spend: f64,
}

#[derive(Default)]
struct Task(HashMap<NaiveDate, Day>);

#[derive(Deserialize)]
struct Event {
    ts: Option<i64>,
    say: Option<String>,
    text: Option<String>,
    #[serde(rename = "contextCondense")]
    condense: Option<Metrics>,
}

#[derive(Default, Deserialize)]
struct Metrics {
    #[serde(rename = "tokensIn")]
    input: Option<u64>,
    #[serde(rename = "tokensOut")]
    output: Option<u64>,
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
        day.spend += metrics
            .cost
            .filter(|c| c.is_finite() && *c >= 0.)
            .unwrap_or(0.);
    }
}

impl<'de> Visitor<'de> for Task {
    type Value = Self;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a Roo Code UI event array")
    }

    fn visit_seq<A: SeqAccess<'de>>(
        mut self,
        mut events: A,
    ) -> std::result::Result<Self, A::Error> {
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
                    if let Some(ts) = event.ts.and_then(DateTime::from_timestamp_millis) {
                        pending.push((logs::local_date(ts), metrics()));
                    }
                }
                Some("api_req_finished") => {
                    let end = metrics();
                    if let Some((date, start)) = pending.pop() {
                        self.record(
                            date,
                            Metrics {
                                input: end.input.or(start.input),
                                output: end.output.or(start.output),
                                cost: end.cost.or(start.cost),
                            },
                        );
                    } else if let Some(ts) = event.ts.and_then(DateTime::from_timestamp_millis) {
                        self.record(logs::local_date(ts), end);
                    }
                }
                Some("condense_context") => {
                    if let (Some(ts), Some(metrics)) = (
                        event.ts.and_then(DateTime::from_timestamp_millis),
                        event.condense,
                    ) {
                        self.record(logs::local_date(ts), metrics);
                    }
                }
                _ => {}
            }
        }
        for (date, metrics) in pending {
            self.record(date, metrics);
        }
        Ok(self)
    }
}

fn parse(reader: impl std::io::Read) -> Result<Task> {
    use serde::Deserializer;
    let mut deserializer = serde_json::Deserializer::from_reader(reader);
    let task = (&mut deserializer)
        .deserialize_seq(Task::default())
        .map_err(|_| INVALID)?;
    deserializer.end().map_err(|_| INVALID)?;
    Ok(task)
}

struct CachedTask {
    modified: SystemTime,
    size: u64,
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
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, CachedTask>>> = OnceLock::new();
    let Some(root) = dirs::config_dir() else {
        return Ok(());
    };
    let mut cache = CACHE
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    scan(&root, ext_id, name, Local::now().date_naive(), &mut cache, s)
}

fn scan(
    root: &Path,
    ext_id: &str,
    name: &'static str,
    today: NaiveDate,
    cache: &mut HashMap<PathBuf, CachedTask>,
    s: &mut ProviderSnapshot,
) -> Result<()> {
    let mut summary = TokenSummary::default();
    let mut spend = 0.;
    let mut today_spend = 0.;
    let mut week_sessions = 0u64;
    let mut detected = false;
    // An editor migration can leave two copies of a task. Use the newest copy.
    let mut files = HashMap::new();
    let mut unreadable = 0u32;
    let mut ext_roots = Vec::new();
    for host in ["Code", "Code - Insiders", "Cursor", "Windsurf", "VSCodium"] {
        let dir = root
            .join(host)
            .join("User/globalStorage")
            .join(ext_id)
            .join("tasks");
        ext_roots.push(dir.clone());
        let entries = match fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => {
                return Err(match name {
                    "Roo Code" => "Cannot read Roo Code tasks",
                    "Cline" => "Cannot read Cline tasks",
                    _ => "Cannot read extension tasks",
                });
            }
        };
        detected = true;
        for entry in entries.flatten() {
            if !entry.file_type().is_ok_and(|t| t.is_dir()) {
                continue;
            }
            let path = entry.path().join("ui_messages.json");
            let Ok(meta) = path.metadata() else { continue };
            let modified = meta.modified().map_err(|_| INVALID)?;
            if modified
                .elapsed()
                .is_ok_and(|age| age > Duration::from_secs(31 * 86400))
            {
                continue;
            }
            let current = files
                .entry(entry.file_name())
                .or_insert_with(|| (modified, meta.len(), path.clone()));
            if modified > current.0 {
                *current = (modified, meta.len(), path);
            }
        }
    }
    let mut active = HashSet::new();
    for (modified, size, path) in files.into_values() {
        if !cache
            .get(&path)
            .is_some_and(|c| c.modified == modified && c.size == size)
        {
            let Some(task) = File::open(&path)
                .ok()
                .and_then(|file| parse(std::io::BufReader::new(file)).ok())
            else {
                unreadable = unreadable.saturating_add(1);
                continue;
            };
            cache.insert(
                path.clone(),
                CachedTask {
                    modified,
                    size,
                    task,
                },
            );
        }
        let mut this_week = false;
        for (&date, day) in &cache[&path].task.0 {
            if logs::add_date(&mut summary, today, date, day.tokens) {
                summary.today_sessions = summary.today_sessions.saturating_add(1);
                today_spend += day.spend;
            }
            if (0..7).contains(&(today - date).num_days()) {
                spend += day.spend;
                this_week = true;
            }
        }
        week_sessions += u64::from(this_week);
        active.insert(path);
    }
    cache.retain(|p, _| !ext_roots.iter().any(|r| p.starts_with(r)) || active.contains(p));
    if detected {
        if unreadable > 0 && active.is_empty() {
            return Err(match name {
                "Roo Code" => "Roo Code task data unavailable",
                "Cline" => "Cline task data unavailable",
                _ => "Extension task data unavailable",
            });
        }
        let partial = if unreadable > 0 {
            format!(" · {unreadable} unreadable")
        } else {
            String::new()
        };
        if s.note.is_none() {
            s.note = Some(format!(
                "Tasks {} today / {week_sessions} in 7d · ${today_spend:.2} today{partial}",
                summary.today_sessions
            ));
        }
        s.local_tokens = Some(summary);
        if s.badge.is_none() {
            s.badge = Some(format!("${spend:.2} this week"));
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
}
