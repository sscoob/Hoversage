//! OpenCode and Kilo record every reply's tokens and cost in their own SQLite database.
use super::*;
use chrono::{Local, TimeZone};

fn data_dir(home: &Path) -> std::path::PathBuf {
    std::env::var_os("XDG_DATA_HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| home.join(".local/share"))
}

/// Local midnight today and six days before it, in Unix milliseconds.
fn windows(now: DateTime<Local>) -> Option<(i64, i64)> {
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
    ))
}

fn sql(table: &str, today: i64, week: i64) -> String {
    let n = |p: &str| format!("coalesce(json_extract(data,'$.{p}'),0)");
    format!(
        "select coalesce(sum(case when t>={today} then tok end),0)||'|'||coalesce(sum(tok),0)||'|'||\
         count(distinct case when t>={today} then sid end)||'|'||coalesce(sum(cost),0) from \
         (select time_created t,session_id sid,{}+{}+{}+{}+{} tok,{} cost from {table} \
         where time_created>={week} and json_valid(data) and json_type(data,'$.tokens')='object')",
        n("tokens.input"),
        n("tokens.output"),
        n("tokens.reasoning"),
        n("tokens.cache.read"),
        n("tokens.cache.write"),
        n("cost"),
    )
}

fn parse(row: &str, s: &mut ProviderSnapshot) -> Result<()> {
    let f: Vec<_> = row.split('|').collect();
    let [today, week, sessions, cost] = f[..] else {
        return Err(INVALID);
    };
    let int = |v: &str| {
        v.parse::<f64>()
            .ok()
            .filter(|n| n.is_finite() && *n >= 0.)
            .map(|n| n as u64)
    };
    let tokens = TokenSummary {
        today_tokens: int(today).ok_or(INVALID)?,
        week_tokens: int(week).ok_or(INVALID)?,
        today_sessions: int(sessions).ok_or(INVALID)? as u32,
    };
    let cost: f64 = cost
        .parse::<f64>()
        .ok()
        .filter(|n| n.is_finite() && *n >= 0.)
        .ok_or(INVALID)?;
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
    let db = data_dir(home).join(app).join(format!("{app}.db"));
    if !db.is_file() {
        if app == "kilo" && dirs::home_dir().is_some_and(|h| h == home) {
            return roo::fetch_extension("kilocode.kilo-code", "Kilo", s);
        }
        return Ok(());
    }
    let (today, week) = windows(Local::now()).ok_or(INVALID)?;
    let row = ["session_message", "message"]
        .iter()
        .find_map(|t| sqlite::query_one(&db, &sql(t, today, week)))
        .ok_or("Usage database unavailable")?;
    parse(&row, s)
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
        let (today, week) = windows(Local::now()).unwrap();
        assert!(today > week && today - week >= 6 * 86_400_000 - 3_600_000);
        let now = Utc::now().timestamp_millis();
        let rows = format!(
            "with message(time_created,session_id,data) as (values \
             ({now},'a','{{\"tokens\":{{\"input\":10,\"output\":5,\"reasoning\":1,\"cache\":{{\"read\":100,\"write\":2}}}},\"cost\":0.25}}'),\
             ({now},'b','{{\"role\":\"user\"}}'),\
             ({},'a','{{\"tokens\":{{\"input\":7,\"output\":0,\"cache\":{{}}}},\"cost\":0}}'),\
             ({},'c','{{\"tokens\":{{\"input\":999}},\"cost\":9}}')) ",
            week + 1,
            week - 1
        );
        let row = sqlite::query_one(
            std::path::Path::new(":memory:"),
            &(rows + &sql("message", today, week)),
        )
        .unwrap();
        let mut s = snapshot(ProviderId::OpenCode);
        parse(&row, &mut s).unwrap();
        let t = s.local_tokens.unwrap();
        assert_eq!(
            (t.today_tokens, t.week_tokens, t.today_sessions),
            (118, 125, 1)
        );
        assert_eq!(s.badge.as_deref(), Some("$0.25 this week"));
        let mut s = snapshot(ProviderId::Kilo);
        parse("0|0|0|0", &mut s).unwrap();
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
}
