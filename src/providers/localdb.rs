//! OpenCode and Kilo record every reply's tokens and cost in their own SQLite database.
use super::*;
use chrono::{Local, TimeZone};

fn data_dir(home: &Path, real_home: bool) -> std::path::PathBuf {
    if real_home {
        if let Some(xdg) = std::env::var_os("XDG_DATA_HOME")
            .filter(|v| !v.is_empty())
            .map(std::path::PathBuf::from)
            .filter(|p| t3::is_safe_local_path(p))
        {
            return xdg;
        }
    }
    home.join(".local/share")
}

/// Local midnight today, 6 days before (7d), 29 days before (30d), and tomorrow, in Unix ms.
/// Falls back to the first valid local hour on dates where DST springs forward at 00:00.
fn windows(now: DateTime<Local>) -> Option<(i64, i64, i64, i64)> {
    let midnight = |d: chrono::NaiveDate| {
        (0..=3)
            .find_map(|hour| {
                let dt = d.and_hms_opt(hour, 0, 0)?;
                Local.from_local_datetime(&dt).earliest()
            })
            .map(|t| t.timestamp_millis())
    };
    let today = now.date_naive();
    Some((
        midnight(today)?,
        midnight(today - chrono::Duration::days(6))?,
        midnight(today - chrono::Duration::days(29))?,
        midnight(today + chrono::Duration::days(1))?,
    ))
}

fn sql(table: &str, today: i64, week: i64, month: i64, tomorrow: i64) -> String {
    let ts_ms = "case when time_created>=1000000000000000 then time_created/1000 \
                 when time_created<1000000000000 then time_created*1000 \
                 else time_created end";
    // Disjoint range bounds on the raw column allow SQLite to use any index on `time_created`
    // (seconds, ms, or us) instead of scanning the full table.
    let range_hint = if month >= 1_000_000_000_000 {
        let month_s = month / 1000;
        let tomorrow_s = tomorrow.saturating_add(999) / 1000;
        let month_us = month.saturating_mul(1000);
        let tomorrow_us = tomorrow.saturating_mul(1000);
        format!(
            "((time_created>={month} and time_created<{tomorrow}) \
             or (time_created>={month_s} and time_created<{tomorrow_s}) \
             or (time_created>={month_us} and time_created<{tomorrow_us})) and "
        )
    } else {
        String::new()
    };
    // Extract `$.tokens` once per matching row and compute component sums once (avoids 13x full JSON parses).
    format!(
        "select coalesce(sum(case when t>={today} then tok end),0)||'|'||\
         coalesce(sum(case when t>={week} then tok end),0)||'|'||coalesce(sum(tok),0)||'|'||\
         count(distinct case when t>={today} and tok>0 then sid end)||'|'||\
         coalesce(sum(case when t>={week} then cost end),0) from \
         (select t,sid,case when parts>0 then parts else tot end tok,cost from \
         (select t,sid,\
         max(0,cast(coalesce(json_extract(tj,'$.input'),0) as integer))+\
         max(0,cast(coalesce(json_extract(tj,'$.output'),0) as integer))+\
         max(0,cast(coalesce(json_extract(tj,'$.reasoning'),0) as integer))+\
         max(0,cast(coalesce(json_extract(tj,'$.cache.read'),0) as integer))+\
         max(0,cast(coalesce(json_extract(tj,'$.cache.write'),0) as integer)) parts,\
         max(0,cast(coalesce(json_extract(tj,'$.total'),0) as integer)) tot,\
         cost from \
         (select ({ts_ms}) t,session_id sid,\
         json_extract(data,'$.tokens') tj,\
         max(0.0,cast(coalesce(json_extract(data,'$.cost'),0) as real)) cost \
         from {table} \
         where {range_hint}typeof(time_created) in ('integer','real') \
         and ({ts_ms})>={month} and ({ts_ms})<{tomorrow} \
         and json_valid(data) and json_type(data,'$.tokens')='object')))"
    )
}

fn parse_u64(v: &str) -> Option<u64> {
    v.parse::<u64>().ok().or_else(|| {
        v.parse::<f64>()
            .ok()
            .filter(|n| n.is_finite() && *n >= 0.)
            .map(|n| n as u64)
    })
}

fn parse(row: &str, s: &mut ProviderSnapshot) -> Result<()> {
    let f: Vec<_> = row.split('|').collect();
    let [today, week, month, sessions, cost] = f[..] else {
        return Err(INVALID);
    };
    let tokens = TokenSummary {
        today_tokens: parse_u64(today).ok_or(INVALID)?,
        week_tokens: parse_u64(week).ok_or(INVALID)?,
        month_tokens: parse_u64(month).ok_or(INVALID)?,
        today_sessions: u32::try_from(parse_u64(sessions).ok_or(INVALID)?).unwrap_or(u32::MAX),
    };
    let cost = roo::clean_usd(
        cost.parse::<f64>()
            .ok()
            .filter(|n| n.is_finite())
            .ok_or(INVALID)?,
    );
    if cost >= 0.005 {
        s.badge = Some(format!("${cost:.2} this week"));
    }
    s.note = Some(if tokens.week_tokens == 0 {
        "No usage in the last 7 days".into()
    } else if cost < 0.005 {
        "Free models, no cost this week".into()
    } else {
        "Pay-as-you-go spend".into()
    });
    s.local_tokens = Some(tokens);
    s.status = ProviderStatus::Connected;
    Ok(())
}

fn query_usage_with(
    s: &mut ProviderSnapshot,
    mut run_table: impl FnMut(&str) -> Option<String>,
) -> Result<()> {
    let mut fallback: Option<ProviderSnapshot> = None;
    for table in ["session_message", "message"] {
        let Some(row) = run_table(table) else {
            continue;
        };
        let mut probe = s.clone();
        if parse(&row, &mut probe).is_err() {
            continue;
        }
        let has_usage = probe.local_tokens.as_ref().is_some_and(TokenSummary::has_any)
            || probe.badge.is_some();
        if has_usage {
            *s = probe;
            return Ok(());
        }
        if fallback.is_none() {
            fallback = Some(probe);
        }
    }
    if let Some(empty) = fallback {
        *s = empty;
        return Ok(());
    }
    Err("Usage database unavailable")
}

fn parse_week_spend(badge: &str) -> Option<f64> {
    let num = badge.strip_prefix('$')?.strip_suffix(" this week")?;
    let val = num.parse::<f64>().ok()?;
    (val.is_finite() && val >= 0.0).then_some(val)
}

type DbStamp = (
    u64,
    std::time::SystemTime,
    Option<(u64, std::time::SystemTime)>,
    chrono::NaiveDate,
    i32,
);

#[derive(Clone)]
struct CachedDbUsage {
    stamp: DbStamp,
    tokens: Option<TokenSummary>,
    badge: Option<String>,
    note: Option<String>,
}

static DB_CACHE: OnceLock<Mutex<HashMap<std::path::PathBuf, CachedDbUsage>>> = OnceLock::new();

fn db_stamp(db: &Path, today: chrono::NaiveDate, tz_offset_secs: i32) -> Option<DbStamp> {
    let m = std::fs::metadata(db).ok()?;
    let mut wal_os = db.as_os_str().to_os_string();
    wal_os.push("-wal");
    let wal = std::fs::metadata(std::path::PathBuf::from(wal_os))
        .ok()
        .and_then(|wm| Some((wm.len(), wm.modified().ok()?)));
    Some((m.len(), m.modified().ok()?, wal, today, tz_offset_secs))
}

pub(super) fn fetch(home: &Path, app: &str, s: &mut ProviderSnapshot) -> Result<()> {
    let real_home = crate::win_util::home_dir().is_some_and(|h| h == home);
    let db = data_dir(home, real_home).join(app).join(format!("{app}.db"));
    if !db.is_file() {
        if app == "kilo" && real_home {
            return roo::fetch_extension("kilocode.kilo-code", "Kilo", s);
        }
        return Ok(());
    }
    let now_local = Local::now();
    let stamp = db_stamp(
        &db,
        now_local.date_naive(),
        now_local.offset().local_minus_utc(),
    );
    let mut hit_cache = false;
    if let Some(ref st) = stamp {
        let lock = DB_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
        let guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(cached) = guard.get(&db).filter(|c| c.stamp == *st) {
            s.local_tokens = cached.tokens;
            s.badge = cached.badge.clone();
            s.note = cached.note.clone();
            s.status = ProviderStatus::Connected;
            hit_cache = true;
        }
    }
    if !hit_cache {
        let (today, week, month, tomorrow) = windows(now_local).ok_or(INVALID)?;
        if let Err(err) =
            query_usage_with(s, |t| sqlite::query_one(&db, &sql(t, today, week, month, tomorrow)))
        {
            if app == "kilo"
                && real_home
                && roo::fetch_extension("kilocode.kilo-code", "Kilo", s).is_ok()
                && s.status == ProviderStatus::Connected
            {
                return Ok(());
            }
            return Err(err);
        }
        if let Some(st) = stamp {
            let lock = DB_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
            lock.lock().unwrap_or_else(|e| e.into_inner()).insert(
                db.clone(),
                CachedDbUsage {
                    stamp: st,
                    tokens: s.local_tokens,
                    badge: s.badge.clone(),
                    note: s.note.clone(),
                },
            );
        }
    }
    if app == "kilo" && real_home {
        let mut ext = snapshot(ProviderId::Kilo);
        if roo::fetch_extension("kilocode.kilo-code", "Kilo", &mut ext).is_ok()
            && ext.status == ProviderStatus::Connected
        {
            let ext_has_week_tokens = ext.local_tokens.as_ref().is_some_and(|t| t.week_tokens > 0);
            let ext_has_tokens = ext.local_tokens.as_ref().is_some_and(TokenSummary::has_any);
            let ext_spend = ext.badge.as_deref().and_then(parse_week_spend);
            let ext_has_spend = ext_spend.is_some_and(|c| c >= 0.005);
            let db_week_tokens = s.local_tokens.as_ref().map_or(0, |t| t.week_tokens);
            let db_has_tokens = s.local_tokens.as_ref().is_some_and(TokenSummary::has_any);
            let db_spend = s.badge.as_deref().and_then(parse_week_spend);

            if let Some(ext_tokens) = ext.local_tokens.take() {
                roo::merge_tokens(&mut s.local_tokens, ext_tokens);
            }
            if let (Some(ds), Some(es)) = (db_spend, ext_spend.filter(|c| *c >= 0.005)) {
                s.badge = Some(format!("${:.2} this week", ds + es));
            } else if (!db_has_tokens && (ext_has_tokens || ext_has_spend))
                || (db_week_tokens == 0 && (ext_has_week_tokens || ext_has_spend))
                || (s.badge.is_none() && ext_has_spend)
            {
                s.badge = ext.badge;
                s.note = ext.note;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sums_tokens_and_cost_from_a_real_schema() {
        let dir = std::env::temp_dir().join(format!("hs-localdb-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // winsqlite3 is opened read-only by the app, so build the fixture with a writable
        // in-memory query and only check the SQL shape and JSON support here.
        let (today, week, month, tomorrow) = windows(Local::now()).unwrap();
        assert!(tomorrow > today && today > week && week > month);
        let now = Utc::now().timestamp_millis();
        let rows = format!(
            "with message(time_created,session_id,data) as (values \
             ({now},'a','{{\"tokens\":{{\"input\":10,\"output\":5,\"reasoning\":1,\"cache\":{{\"read\":100,\"write\":2}}}},\"cost\":0.25}}'),\
             ({now},'b','{{\"role\":\"user\"}}'),\
             ({},'a','{{\"tokens\":{{\"input\":7,\"output\":0,\"cache\":{{}}}},\"cost\":0}}'),\
             ({},'c','{{\"tokens\":{{\"input\":50}},\"cost\":9}}'),\
             ({},'d','{{\"tokens\":{{\"input\":999}},\"cost\":9}}')) ",
            week + 1,
            month + 1,
            month - 1
        );
        let row = sqlite::query_one(
            std::path::Path::new(":memory:"),
            &(rows + &sql("message", today, week, month, tomorrow)),
        )
        .unwrap();
        let mut s = snapshot(ProviderId::OpenCode);
        parse(&row, &mut s).unwrap();
        let t = s.local_tokens.unwrap();
        assert_eq!(
            (t.today_tokens, t.week_tokens, t.month_tokens, t.today_sessions),
            (118, 125, 175, 1)
        );
        assert_eq!(s.badge.as_deref(), Some("$0.25 this week"));
        let mut s = snapshot(ProviderId::Kilo);
        parse("0|0|0|0|0", &mut s).unwrap();
        assert_eq!(s.badge, None);
        assert_eq!(s.note.as_deref(), Some("No usage in the last 7 days"));
        assert!(parse("1|2", &mut snapshot(ProviderId::Kilo)).is_err());
        let _ = std::fs::remove_dir_all(dir);
        assert_eq!(
            fetch(
                &std::env::temp_dir().join("hs-no-such-home"),
                "kilo",
                &mut s
            ),
            Ok(())
        );
    }

    #[test]
    fn normalizes_units_and_guards_corrupt_values() {
        let (today, week, month, tomorrow) = windows(Local::now()).unwrap();
        let now_s = Utc::now().timestamp();
        let now_us = Utc::now().timestamp_micros();
        let future_ms = tomorrow + 60_000;
        let rows = format!(
            "with message(time_created,session_id,data) as (values \
             ({now_s},'s1','{{\"tokens\":{{\"input\":10}},\"cost\":-5}}'),\
             ({now_us},'s2','{{\"tokens\":{{\"input\":20,\"output\":-99}},\"cost\":0.5}}'),\
             ({future_ms},'s3','{{\"tokens\":{{\"input\":999}},\"cost\":99}}'),\
             ('not-a-timestamp','s4','{{\"tokens\":{{\"input\":999}},\"cost\":99}}')) "
        );
        let row = sqlite::query_one(
            Path::new(":memory:"),
            &(rows + &sql("message", today, week, month, tomorrow)),
        )
        .unwrap();
        let mut s = snapshot(ProviderId::OpenCode);
        parse(&row, &mut s).unwrap();
        let t = s.local_tokens.unwrap();
        assert_eq!(
            (t.today_tokens, t.week_tokens, t.month_tokens, t.today_sessions),
            (30, 30, 30, 2)
        );
        assert_eq!(s.badge.as_deref(), Some("$0.50 this week"));

        let mut big = snapshot(ProviderId::Kilo);
        parse("9007199254740993|9007199254740993|9007199254740993|5000000000|-0.001", &mut big)
            .unwrap();
        let bt = big.local_tokens.unwrap();
        assert_eq!(bt.today_tokens, 9_007_199_254_740_993);
        assert_eq!(bt.today_sessions, u32::MAX);
        assert_eq!(big.badge, None);
    }

    #[test]
    fn falls_back_from_empty_session_message_and_handles_zero_tokens_and_total() {
        let mut s = snapshot(ProviderId::Kilo);
        query_usage_with(&mut s, |table| match table {
            "session_message" => Some("0|0|0|0|0".into()),
            "message" => Some("42|42|100|1|0.10".into()),
            _ => None,
        })
        .unwrap();
        let t = s.local_tokens.unwrap();
        assert_eq!((t.today_tokens, t.month_tokens, t.today_sessions), (42, 100, 1));
        assert_eq!(s.badge.as_deref(), Some("$0.10 this week"));

        let (today, week, month, tomorrow) = windows(Local::now()).unwrap();
        let q = sql("session_message", today, week, month, tomorrow);
        assert!(q.contains("time_created>="));

        let now = Utc::now().timestamp_millis();
        let rows = format!(
            "with message(time_created,session_id,data) as (values \
             ({now},'zero','{{\"tokens\":{{\"input\":0,\"output\":0}}}}'),\
             ({now},'tot','{{\"tokens\":{{\"total\":77}}}}')) "
        );
        let row = sqlite::query_one(Path::new(":memory:"), &(rows + &sql("message", today, week, month, tomorrow))).unwrap();
        let mut s2 = snapshot(ProviderId::OpenCode);
        parse(&row, &mut s2).unwrap();
        let t2 = s2.local_tokens.unwrap();
        assert_eq!((t2.today_tokens, t2.today_sessions), (77, 1));
        assert_eq!(parse_week_spend("$1.25 this week"), Some(1.25));
        assert_eq!(parse_week_spend("$0.00 this week"), Some(0.0));
        assert_eq!(parse_week_spend("Free models"), None);
    }
}
