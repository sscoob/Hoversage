//! OpenCode and Kilo record every reply's tokens and cost in their own SQLite database.
use super::*;
use chrono::{Local, TimeZone};

fn data_dir(home: &Path, real_home: bool) -> std::path::PathBuf {
    if real_home {
        if let Some(xdg) = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
            return std::path::PathBuf::from(xdg);
        }
    }
    home.join(".local/share")
}

/// Local midnight today, 6 days before (7d), 29 days before (30d), and tomorrow, in Unix ms.
fn windows(now: DateTime<Local>) -> Option<(i64, i64, i64, i64)> {
    let midnight = |d: chrono::NaiveDate| {
        Local
            .from_local_datetime(&d.and_hms_opt(0, 0, 0)?)
            .earliest()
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
    let tok_field = |p: &str| format!("max(0,cast(coalesce(json_extract(data,'$.{p}'),0) as integer))");
    let cost_field = "max(0.0,cast(coalesce(json_extract(data,'$.cost'),0) as real))";
    let ts_ms = "case when time_created>=1000000000000000 then time_created/1000 \
                 when time_created<1000000000000 then time_created*1000 \
                 else time_created end";
    format!(
        "select coalesce(sum(case when t>={today} then tok end),0)||'|'||\
         coalesce(sum(case when t>={week} then tok end),0)||'|'||coalesce(sum(tok),0)||'|'||\
         count(distinct case when t>={today} then sid end)||'|'||\
         coalesce(sum(case when t>={week} then cost end),0) from \
         (select ({ts_ms}) t,session_id sid,{}+{}+{}+{}+{} tok,{cost_field} cost from {table} \
         where typeof(time_created) in ('integer','real') \
         and ({ts_ms})>={month} and ({ts_ms})<{tomorrow} \
         and json_valid(data) and json_type(data,'$.tokens')='object')",
        tok_field("tokens.input"),
        tok_field("tokens.output"),
        tok_field("tokens.reasoning"),
        tok_field("tokens.cache.read"),
        tok_field("tokens.cache.write"),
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

pub(super) fn fetch(home: &Path, app: &str, s: &mut ProviderSnapshot) -> Result<()> {
    let real_home = dirs::home_dir().is_some_and(|h| h == home);
    let db = data_dir(home, real_home).join(app).join(format!("{app}.db"));
    if !db.is_file() {
        if app == "kilo" && real_home {
            return roo::fetch_extension("kilocode.kilo-code", "Kilo", s);
        }
        return Ok(());
    }
    let (today, week, month, tomorrow) = windows(Local::now()).ok_or(INVALID)?;
    let row = ["session_message", "message"]
        .iter()
        .find_map(|t| sqlite::query_one(&db, &sql(t, today, week, month, tomorrow)))
        .ok_or("Usage database unavailable")?;
    parse(&row, s)?;
    if app == "kilo" && real_home {
        let mut ext = snapshot(ProviderId::Kilo);
        if roo::fetch_extension("kilocode.kilo-code", "Kilo", &mut ext).is_ok()
            && ext.status == ProviderStatus::Connected
        {
            let db_empty = s.local_tokens.as_ref().is_none_or(|t| !t.has_any());
            if let Some(ext_tokens) = ext.local_tokens.take() {
                roo::merge_tokens(&mut s.local_tokens, ext_tokens);
            }
            if db_empty {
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
}
