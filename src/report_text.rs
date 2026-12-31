//! Plain-text views of a usage report: tray tooltip, limit alerts, clipboard & CLI summaries.
use crate::config::PercentDisplay;
use crate::types::{
    format_percent, format_reset_countdown, format_tokens, ProviderId, ProviderSnapshot,
    ProviderStatus, TokenSummary, UsageBar, UsageReport,
};
use chrono::{DateTime, Local, Utc};
use std::collections::HashSet;

fn is_visible_account(
    p: &ProviderSnapshot,
    hidden: &HashSet<ProviderId>,
    hidden_accounts: &HashSet<String>,
) -> bool {
    !hidden.contains(&p.id) && !p.in_keys(hidden_accounts)
}

fn shown(
    p: &ProviderSnapshot,
    hidden: &HashSet<ProviderId>,
    hidden_accounts: &HashSet<String>,
) -> bool {
    is_visible_account(p, hidden, hidden_accounts)
        && matches!(
            p.status,
            ProviderStatus::Connected | ProviderStatus::RateLimited | ProviderStatus::Stale
        )
}

fn non_empty(s: Option<&str>) -> Option<&str> {
    s.map(str::trim).filter(|v| !v.is_empty())
}

fn sort_percent(v: f64) -> f64 {
    if v.is_nan() {
        f64::NEG_INFINITY
    } else {
        v
    }
}

/// The bar closest to running out.
pub fn tightest(p: &ProviderSnapshot) -> Option<&UsageBar> {
    p.bars
        .iter()
        .max_by(|a, b| sort_percent(a.used_percent).total_cmp(&sort_percent(b.used_percent)))
}

/// Tray tooltip: each provider/account's tightest limit, packed to fit Windows' 127-character cap.
pub fn tooltip(
    report: &UsageReport,
    hidden: &HashSet<ProviderId>,
    hidden_accounts: &HashSet<String>,
    display: PercentDisplay,
    refreshing: bool,
) -> String {
    use std::fmt::Write;
    let mut items: Vec<String> = Vec::with_capacity(report.providers.len());
    for p in report
        .providers
        .iter()
        .filter(|p| shown(p, hidden, hidden_accounts))
    {
        let cached = if p.status == ProviderStatus::Stale {
            "*"
        } else {
            ""
        };
        let label = p.tooltip_label();
        let mut item = String::with_capacity(label.len() + 14);
        item.push_str(&label);
        item.push(' ');
        if p.status == ProviderStatus::RateLimited {
            item.push_str("limit hit");
        } else if let Some(b) = tightest(p) {
            match display {
                PercentDisplay::Used => {
                    item.push_str(format_percent(b.used_percent));
                    item.push('%');
                }
                PercentDisplay::Remaining => {
                    item.push_str(format_percent(b.remaining_percent()));
                    item.push_str("% left");
                }
            }
        } else if let Some(text) =
            non_empty(p.badge.as_deref()).or_else(|| non_empty(p.plan.as_deref()))
        {
            item.push_str(text);
        } else {
            continue;
        }
        item.push_str(cached);
        items.push(item);
    }
    if items.is_empty() {
        return if refreshing {
            "Hoversage - Syncing AI usage...".into()
        } else {
            "Hoversage - Click to view AI usage".into()
        };
    }
    // Show as many as fit; the rest become "+N". Reuse a single String buffer across attempts.
    let mut tip = String::with_capacity(140);
    for keep in (1..=items.len()).rev() {
        tip.clear();
        tip.push_str("Hoversage\n");
        let mut line_chars = 0usize;
        for item in &items[..keep] {
            let item_chars = item.chars().count();
            if line_chars > 0 && line_chars + 3 + item_chars > 34 {
                tip.push('\n');
                line_chars = 0;
            }
            if line_chars > 0 {
                tip.push_str(" · ");
                line_chars += 3;
            }
            tip.push_str(item);
            line_chars += item_chars;
        }
        if keep < items.len() {
            let _ = write!(tip, " +{}", items.len() - keep);
        }
        if tip.encode_utf16().count() <= 127 {
            return tip;
        }
    }
    format!("Hoversage\n+{} tools", items.len())
}

fn same_account(a: &ProviderSnapshot, b: &ProviderSnapshot) -> bool {
    a.id == b.id
        && a.account_id.as_deref().filter(|s| !s.is_empty())
            == b.account_id.as_deref().filter(|s| !s.is_empty())
}

fn is_hot_bar(bar: &UsageBar) -> bool {
    bar.used_percent.is_finite() && bar.used_percent >= 70.0
}

pub fn is_attention_needed(p: &ProviderSnapshot) -> bool {
    matches!(
        p.status,
        ProviderStatus::RateLimited | ProviderStatus::Expired | ProviderStatus::Error
    ) || p.bars.iter().any(is_hot_bar)
}

/// Report each newly crossed limit once, skipping first sight.
pub fn crossings(
    thresholds: &[f64],
    old: &UsageReport,
    new: &UsageReport,
    hidden: &HashSet<ProviderId>,
    hidden_accounts: &HashSet<String>,
) -> Vec<String> {
    let mut out = Vec::new();
    for p in new.providers.iter().filter(|p| {
        is_visible_account(p, hidden, hidden_accounts)
            && matches!(
                p.status,
                ProviderStatus::Connected | ProviderStatus::RateLimited
            )
    }) {
        let Some(before) = old.providers.iter().find(|o| same_account(o, p)) else {
            continue;
        };
        for b in &p.bars {
            let Some(prev) = before.bars.iter().find(|o| o.label == b.label) else {
                continue;
            };
            // A reset in between (new window) starts the count over.
            let same_window = match (prev.resets_at, b.resets_at) {
                (Some(a), Some(c)) => (a - c).num_minutes().abs() < 10,
                _ => true,
            };
            let base = if same_window && prev.used_percent.is_finite() {
                prev.used_percent
            } else {
                0.0
            };
            if b.used_percent.is_finite()
                && thresholds.iter().any(|&t| base < t && b.used_percent >= t)
            {
                if b.used_percent >= 100.0 {
                    out.push(format!("{} {}: used up", p.alert_label(), b.label));
                } else {
                    out.push(format!(
                        "{} {}: {}% used",
                        p.alert_label(),
                        b.label,
                        format_percent(b.used_percent)
                    ));
                }
            }
        }
    }
    out
}

/// Readable copy of a single provider card.
pub fn provider_summary(p: &ProviderSnapshot, now: DateTime<Utc>) -> String {
    let mut out = String::with_capacity(160);
    write_provider_summary(&mut out, p, now);
    out.truncate(out.trim_end().len());
    out
}

fn write_provider_summary(out: &mut String, p: &ProviderSnapshot, now: DateTime<Utc>) {
    use std::fmt::Write;
    out.push_str(p.display_name());
    if let Some(plan) = non_empty(p.plan.as_deref()) {
        let _ = write!(out, " ({plan})");
    }
    if p.status == ProviderStatus::Stale {
        out.push_str(" [cached]");
    }
    if p.status == ProviderStatus::RateLimited {
        out.push_str(" [limit hit]");
    }
    out.push('\n');
    if let Some(badge) = non_empty(p.badge.as_deref()) {
        let _ = writeln!(out, "  {badge}");
    }
    for b in &p.bars {
        let _ = write!(out, "  {}: {}% used", b.label, format_percent(b.used_percent));
        if let Some(d) = non_empty(b.detail.as_deref()) {
            let _ = write!(out, " ({d})");
        }
        if let Some(r) = b.resets_at {
            let _ = write!(out, ", resets in {}", format_reset_countdown(r, now));
        }
        out.push('\n');
    }
    if let Some(note) = non_empty(p.note.as_deref()) {
        let _ = writeln!(out, "  {note}");
    }
    if let Some(t) = &p.local_tokens {
        if t.has_any() {
            let _ = writeln!(
                out,
                "  Tokens: {} today, {} in 7d, {} in 30d",
                format_tokens(t.today_tokens),
                format_tokens(t.week_tokens),
                format_tokens(t.month_tokens),
            );
        }
    }
}

/// Readable copy of everything on screen, for pasting into a chat or note.
pub fn summary(
    report: &UsageReport,
    hidden: &HashSet<ProviderId>,
    hidden_accounts: &HashSet<String>,
    now: DateTime<Utc>,
) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(report.providers.len() * 140 + 96);
    let _ = writeln!(
        out,
        "AI usage, {}",
        now.with_timezone(&Local).format("%b %-d, %Y %-I:%M %p")
    );
    let mut total_today = 0u64;
    let mut total_week = 0u64;
    let mut total_month = 0u64;
    let mut token_providers = 0usize;

    for p in report
        .providers
        .iter()
        .filter(|p| shown(p, hidden, hidden_accounts))
    {
        out.push('\n');
        write_provider_summary(&mut out, p, now);
        if let Some(t) = &p.local_tokens {
            if t.has_any() {
                total_today = total_today.saturating_add(t.today_tokens);
                total_week = total_week.saturating_add(t.week_tokens);
                total_month = total_month.saturating_add(t.month_tokens);
                token_providers += 1;
            }
        }
    }
    if token_providers >= 2 {
        let _ = writeln!(
            out,
            "\nTotal tokens: {} today, {} in 7d, {} in 30d",
            format_tokens(total_today),
            format_tokens(total_week),
            format_tokens(total_month),
        );
    }
    out.truncate(out.trim_end().len());
    out
}

fn is_active_status(status: ProviderStatus) -> bool {
    matches!(
        status,
        ProviderStatus::Connected | ProviderStatus::RateLimited | ProviderStatus::Stale
    )
}

fn status_tag(status: ProviderStatus) -> &'static str {
    match status {
        ProviderStatus::Connected => "ok",
        ProviderStatus::RateLimited => "limit hit",
        ProviderStatus::Stale => "cached",
        ProviderStatus::NotDetected => "offline",
        ProviderStatus::Expired => "expired",
        ProviderStatus::Error => "error",
    }
}

fn provider_display_label(p: &ProviderSnapshot) -> std::borrow::Cow<'_, str> {
    if let Some(name) = &p.nickname {
        return std::borrow::Cow::Owned(format!("{} ({name})", p.id.display_name()));
    }
    match non_empty(p.account_label.as_deref()) {
        Some(lbl)
            if !lbl.eq_ignore_ascii_case(&p.name)
                && !contains_icase_raw(lbl, p.id.short_name()) =>
        {
            std::borrow::Cow::Owned(format!("{} ({lbl})", p.name))
        }
        Some(lbl) => std::borrow::Cow::Borrowed(lbl),
        None => std::borrow::Cow::Borrowed(&p.name),
    }
}

fn contains_icase_raw(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    if haystack.is_ascii() && needle.is_ascii() {
        let hb = haystack.as_bytes();
        let nb = needle.as_bytes();
        return nb.len() <= hb.len()
            && hb
                .windows(nb.len())
                .any(|w| w.iter().zip(nb).all(|(a, b)| a.eq_ignore_ascii_case(b)));
    }
    haystack.to_lowercase().contains(&needle.to_lowercase())
}

fn write_ascii_progress_bar(out: &mut String, used_percent: f64, width: usize) {
    const HASHES: &str = "########################";
    const DASHES: &str = "------------------------";
    let pct = if used_percent.is_nan() {
        0.0
    } else {
        used_percent.clamp(0.0, 100.0)
    };
    let filled = ((pct / 100.0) * width as f64).round() as usize;
    let filled = filled.min(width);
    let rem = width - filled;
    out.push('[');
    if filled <= HASHES.len() {
        out.push_str(&HASHES[..filled]);
    } else {
        for _ in 0..filled {
            out.push('#');
        }
    }
    if rem <= DASHES.len() {
        out.push_str(&DASHES[..rem]);
    } else {
        for _ in 0..rem {
            out.push('-');
        }
    }
    out.push(']');
}

fn contains_icase(haystack: &str, needle_lower: &str) -> bool {
    if needle_lower.is_empty() {
        return true;
    }
    if haystack.is_ascii() && needle_lower.is_ascii() {
        let hb = haystack.as_bytes();
        let nb = needle_lower.as_bytes();
        return nb.len() <= hb.len()
            && hb
                .windows(nb.len())
                .any(|w| w.eq_ignore_ascii_case(nb));
    }
    haystack.to_lowercase().contains(needle_lower)
}

pub(crate) fn matches_provider(p: &ProviderSnapshot, query: &str) -> bool {
    p.id.as_str().contains(query)
        || contains_icase(p.id.display_name(), query)
        || contains_icase(p.id.short_name(), query)
        || contains_icase(&p.name, query)
        || p.nickname
            .as_deref()
            .is_some_and(|s| contains_icase(s, query))
        || p.account_id
            .as_deref()
            .is_some_and(|s| contains_icase(s, query))
        || p.account_label
            .as_deref()
            .is_some_and(|lbl| contains_icase(lbl, query))
        || p.with_key(|k| contains_icase(k, query))
}

/// Filter a usage report by case-insensitive substring match on provider id, display name, or account label.
#[cfg(test)]
pub fn filter_report_by_provider(report: &UsageReport, query: &str) -> UsageReport {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return report.clone();
    }
    let providers = report
        .providers
        .iter()
        .filter(|p| matches_provider(p, &q))
        .cloned()
        .collect();
    UsageReport {
        providers,
        daily_tokens: report.daily_tokens.clone(),
        updated_at: report.updated_at,
    }
}

/// The CLI has already removed hidden accounts. Never attribute
/// legacy combined counts to an individual account.
pub fn history_for_query(report: &UsageReport, query: Option<&str>, n: usize) -> String {
    let recent = crate::history::recent(report, n);
    let Some(query) = query else {
        return format_history_report(&recent, None);
    };
    let q = query.trim().to_lowercase();
    let matched: Vec<_> = report
        .providers
        .iter()
        .filter(|p| matches_provider(p, &q))
        .collect();
    let days: Vec<_> = recent
        .iter()
        .map(|&(date, _)| {
            let sum = matched
                .iter()
                .filter_map(|p| p.daily_tokens.iter().find(|&&(day, _)| day == date))
                .fold(0u64, |sum, &(_, n)| sum.saturating_add(n));
            (date, sum)
        })
        .collect();
    format_history_report(&days, Some(query))
}

fn format_history_report(days: &[(chrono::NaiveDate, u64)], query: Option<&str>) -> String {
    use std::fmt::Write;
    const HASHES: &str = "########################";
    let n = days.len();
    let mut out = String::with_capacity(n * 48 + 96);
    let _ = write!(out, "Daily tokens ({n} day{})", if n == 1 { "" } else { "s" });
    if let Some(query) = query {
        out.push_str(" - ");
        out.extend(query.chars().filter(|c| !c.is_control()));
    }
    out.push('\n');
    let max = days.iter().map(|(_, n)| *n).max().unwrap_or(0).max(1);
    let mut total = 0u128;
    for &(date, tokens) in days {
        total += u128::from(tokens);
        let width = ((u128::from(tokens) * 24).div_ceil(u128::from(max)) as usize).min(24);
        let _ = writeln!(
            out,
            "{date}  {:<24}  {}",
            &HASHES[..width],
            format_tokens(tokens)
        );
    }
    let average = total.checked_div(days.len() as u128).unwrap_or(0);
    let _ = write!(out, "{n}-day total: {total}  |  Daily average: {average}");
    out
}

fn save_csv_to_user_dir(prefix: &str, csv: &str) -> std::io::Result<String> {
    let now = Local::now();
    let mut error = std::io::Error::other("Downloads and Desktop unavailable");
    for dir in [
        crate::win_util::download_dir(),
        crate::win_util::desktop_dir(),
    ]
        .into_iter()
        .flatten()
    {
        match write_csv_file(&dir, prefix, now, csv) {
            Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => error = e,
            result => return result,
        }
    }
    Err(error)
}

pub fn save_csv_snapshot(report: &UsageReport) -> std::io::Result<String> {
    save_csv_to_user_dir("hoversage", &format_csv_report(report))
}

#[cfg(test)]
fn write_csv_snapshot(
    report: &UsageReport,
    dir: &std::path::Path,
    now: DateTime<Local>,
) -> std::io::Result<String> {
    write_csv_file(dir, "hoversage", now, &format_csv_report(report))
}

pub fn save_history_csv(report: &UsageReport) -> std::io::Result<String> {
    save_csv_to_user_dir("hoversage-history", &format_history_csv(report))
}

fn format_history_csv(report: &UsageReport) -> String {
    use std::fmt::Write;
    let mut csv = String::from("date,total_tokens\r\n");
    for (date, total) in crate::history::recent(report, 30).iter() {
        write!(csv, "{date},{total}\r\n").unwrap();
    }
    csv
}

fn write_csv_file(
    dir: &std::path::Path,
    prefix: &str,
    now: DateTime<Local>,
    csv: &str,
) -> std::io::Result<String> {
    let name = format!("{prefix}-{}.csv", now.format("%Y%m%d-%H%M%S"));
    let path = dir.join(&name);
    if path.try_exists()? {
        return Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "A snapshot already exists for this second",
        ));
    }
    crate::config::write_atomic(&path, csv.as_bytes())?;
    Ok(name)
}

fn push_csv_field(out: &mut String, field: &str, neutralize: bool) {
    let starts_formula = |s: &str| {
        matches!(
            s.as_bytes().first(),
            Some(b'=' | b'+' | b'-' | b'@' | b'\t' | b'\r')
        )
    };
    let needs_prefix = neutralize && (starts_formula(field) || starts_formula(field.trim_start()));
    let needs_quote = field.bytes().any(|b| matches!(b, b',' | b'"' | b'\r' | b'\n'));
    if needs_quote {
        out.push('"');
        if needs_prefix {
            out.push('\'');
        }
        for ch in field.chars() {
            if ch == '"' {
                out.push_str("\"\"");
            } else {
                out.push(ch);
            }
        }
        out.push('"');
    } else {
        if needs_prefix {
            out.push('\'');
        }
        out.push_str(field);
    }
}

/// Export one row per account. Primary quota is the provider's first ordered bar.
pub fn format_csv_report(report: &UsageReport) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(report.providers.len() * 120 + 110);
    out.push_str("provider_id,provider,account,status,primary_pct,primary_resets_at,balance,today_tokens,week_tokens,month_tokens\r\n");
    for p in &report.providers {
        let primary = p.bars.first();
        let balance = match p.id {
            ProviderId::OpenRouter => p.badge.as_deref().filter(|s| !s.ends_with(" spent")),
            ProviderId::DeepSeek
            | ProviderId::Moonshot
            | ProviderId::SiliconFlow
            | ProviderId::Novita
            | ProviderId::Venice
            | ProviderId::NanoGpt
            | ProviderId::Chutes
            | ProviderId::Requesty
            | ProviderId::Hyperbolic
            | ProviderId::Cline => p.badge.as_deref(),
            _ => None,
        };
        push_csv_field(&mut out, p.id.as_str(), false);
        out.push(',');
        push_csv_field(
            &mut out,
            if p.nickname.is_some() {
                p.id.display_name()
            } else {
                &p.name
            },
            true,
        );
        out.push(',');
        push_csv_field(
            &mut out,
            p.nickname
                .as_deref()
                .filter(|label| !label.trim().is_empty())
                .or_else(|| {
                    p.account_label
                        .as_deref()
                        .filter(|label| !label.trim().is_empty())
                })
                .or(p.account_id.as_deref())
                .unwrap_or(""),
            true,
        );
        out.push(',');
        out.push_str(status_tag(p.status));
        out.push(',');
        if let Some(v) = primary.map(|b| b.used_percent).filter(|v| v.is_finite()) {
            let _ = write!(out, "{v}");
        }
        out.push(',');
        if let Some(dt) = primary.and_then(|b| b.resets_at) {
            let _ = write!(out, "{}", dt.to_rfc3339());
        }
        out.push(',');
        if let Some(bal) = balance {
            push_csv_field(&mut out, bal, true);
        }
        out.push(',');
        if let Some(t) = p.local_tokens.as_ref() {
            let _ = write!(out, "{},{},{}", t.today_tokens, t.week_tokens, t.month_tokens);
        } else {
            out.push_str(",,");
        }
        out.push_str("\r\n");
    }
    out
}

pub fn format_cli_resets(report: &UsageReport, now: DateTime<Utc>) -> String {
    use std::fmt::Write;
    let mut resets = Vec::new();
    for p in report
        .providers
        .iter()
        .filter(|p| is_active_status(p.status))
    {
        for bar in &p.bars {
            if let Some(at) = bar.resets_at.filter(|&at| at > now) {
                resets.push((at, p, bar));
            }
        }
    }
    if resets.is_empty() {
        return "No upcoming quota resets.".into();
    }
    resets.sort_by_key(|row| row.0);
    let today = now.with_timezone(&Local).date_naive();
    let mut out = String::with_capacity(resets.len() * 80 + 48);
    out.push_str("Upcoming quota resets · local time");
    for (at, p, bar) in resets {
        let local = at.with_timezone(&Local);
        let clock = local.format(if local.date_naive() == today {
            "%-I:%M %p"
        } else {
            "%b %-d %-I:%M %p"
        });
        let countdown = if (at - now).num_seconds() < 60 {
            "<1m".into()
        } else {
            format_reset_countdown(at, now)
        };
        let _ = write!(
            out,
            "\n  in {countdown:<8}  {clock:<16}  {} · {} · {}% used",
            provider_display_label(p),
            bar.label,
            format_percent(bar.used_percent)
        );
        if let Some(pace) = bar.pace_label(p.id, now) {
            let _ = write!(out, " ({pace})");
        }
    }
    out
}

/// Compact plain-text CLI summary of active providers, tightest bars, balances, and token totals.
pub fn format_cli_summary(report: &UsageReport, now: DateTime<Utc>, hot_only: bool) -> String {
    use std::fmt::Write;
    let active: Vec<(&ProviderSnapshot, Option<&UsageBar>)> = report
        .providers
        .iter()
        .filter(|p| hot_only || is_active_status(p.status))
        .map(|p| (p, tightest(p)))
        .collect();

    let stamp = now.with_timezone(&Local).format("%b %-d, %Y %-I:%M %p");
    if active.is_empty() {
        let message = if hot_only {
            "All limits are cool"
        } else {
            "No active providers."
        };
        return format!("Hoversage Summary · {stamp}\n{message}");
    }

    let label_width = active
        .iter()
        .filter_map(|(_, b)| *b)
        .map(|b| b.label.chars().count())
        .max()
        .unwrap_or(8)
        .clamp(8, 22);

    let kind = if hot_only { "hot" } else { "active" };
    let mut out = String::with_capacity(active.len() * 140 + 96);
    let _ = writeln!(out, "Hoversage Summary · {stamp} ({} {kind})", active.len());
    let mut total_today = 0u64;
    let mut total_week = 0u64;
    let mut total_month = 0u64;
    let mut has_any_tokens = false;

    for &(p, bar) in &active {
        out.push('\n');
        out.push_str(&provider_display_label(p));
        if let Some(plan) = non_empty(p.plan.as_deref()) {
            let _ = write!(out, " ({plan})");
        }
        let _ = write!(out, " [{}]", status_tag(p.status));
        if let Some(badge) = non_empty(p.badge.as_deref()) {
            let _ = write!(out, " · {badge}");
        }
        out.push('\n');

        if let Some(bar) = bar {
            let _ = write!(out, "  {:<label_width$}  ", bar.label);
            write_ascii_progress_bar(&mut out, bar.used_percent, 10);
            let _ = write!(out, "  {:>3}% used", format_percent(bar.used_percent));
            if let Some(detail) = non_empty(bar.detail.as_deref()) {
                let _ = write!(out, "  ({detail})");
            }
            if let Some(resets_at) = bar.resets_at {
                let _ = write!(out, "  resets in {}", format_reset_countdown(resets_at, now));
            }
            if is_hot_bar(bar) {
                if let Some(eta) = bar.pace_label(p.id, now) {
                    let _ = write!(out, " ({eta})");
                }
            }
            out.push('\n');
        }

        if (p.bars.is_empty() && non_empty(p.badge.as_deref()).is_none())
            || p.status != ProviderStatus::Connected
        {
            if let Some(note) = non_empty(p.note.as_deref()) {
                let _ = writeln!(out, "  {note}");
            }
        }

        if let Some(t) = &p.local_tokens {
            if t.has_any() {
                has_any_tokens = true;
                total_today = total_today.saturating_add(t.today_tokens);
                total_week = total_week.saturating_add(t.week_tokens);
                total_month = total_month.saturating_add(t.month_tokens);
                let _ = writeln!(
                    out,
                    "  Tokens: {} today · {} 7d · {} 30d",
                    format_tokens(t.today_tokens),
                    format_tokens(t.week_tokens),
                    format_tokens(t.month_tokens),
                );
            }
        }
    }

    if has_any_tokens {
        let _ = write!(
            out,
            "\nTotal tokens: {} today · {} 7d · {} 30d",
            format_tokens(total_today),
            format_tokens(total_week),
            format_tokens(total_month),
        );
    }

    out.truncate(out.trim_end().len());
    out
}

pub fn format_share(value: u64, total: u64) -> String {
    if total == 0 || value == 0 {
        return "0.0%".to_string();
    }
    let pct = (value as f64 / total as f64) * 100.0;
    if pct < 0.05 {
        "<0.1%".to_string()
    } else {
        format!("{pct:.1}%")
    }
}

/// Plain-text token-consumption breakdown table across providers with local token data.
pub fn format_cli_tokens(report: &UsageReport) -> String {
    use std::fmt::Write;
    struct TokenRow<'a> {
        label: std::borrow::Cow<'a, str>,
        tokens: TokenSummary,
    }

    let mut rows: Vec<TokenRow<'_>> = report
        .providers
        .iter()
        .filter_map(|p| {
            let t = p.local_tokens.filter(|t| t.has_any())?;
            Some(TokenRow {
                label: provider_display_label(p),
                tokens: t,
            })
        })
        .collect();

    if rows.is_empty() {
        return "No token usage recorded.".to_string();
    }

    rows.sort_by(|a, b| {
        b.tokens
            .month_tokens
            .cmp(&a.tokens.month_tokens)
            .then_with(|| b.tokens.today_tokens.cmp(&a.tokens.today_tokens))
            .then_with(|| b.tokens.week_tokens.cmp(&a.tokens.week_tokens))
            .then_with(|| a.label.cmp(&b.label))
    });

    let mut grand_today = 0u64;
    let mut grand_week = 0u64;
    let mut grand_month = 0u64;
    for r in &rows {
        grand_today = grand_today.saturating_add(r.tokens.today_tokens);
        grand_week = grand_week.saturating_add(r.tokens.week_tokens);
        grand_month = grand_month.saturating_add(r.tokens.month_tokens);
    }

    let share_denom = if grand_month > 0 {
        grand_month
    } else if grand_week > 0 {
        grand_week
    } else {
        grand_today
    };

    let formatted: Vec<(std::borrow::Cow<'_, str>, String, String, String, String)> = rows
        .into_iter()
        .map(|r| {
            let share_num = if grand_month > 0 {
                r.tokens.month_tokens
            } else if grand_week > 0 {
                r.tokens.week_tokens
            } else {
                r.tokens.today_tokens
            };
            (
                r.label,
                format_tokens(r.tokens.today_tokens),
                format_tokens(r.tokens.week_tokens),
                format_tokens(r.tokens.month_tokens),
                format_share(share_num, share_denom),
            )
        })
        .collect();

    let total_row = (
        "Total",
        format_tokens(grand_today),
        format_tokens(grand_week),
        format_tokens(grand_month),
        format_share(share_denom, share_denom),
    );

    let (mut name_w, mut today_w, mut week_w, mut month_w, mut share_w) = (
        "Provider".len().max(total_row.0.len()),
        "Today".len().max(total_row.1.len()),
        "7d".len().max(total_row.2.len()),
        "30d".len().max(total_row.3.len()),
        "Share".len().max(total_row.4.len()),
    );
    for (n, t, w, m, s) in &formatted {
        name_w = name_w.max(n.chars().count());
        today_w = today_w.max(t.len());
        week_w = week_w.max(w.len());
        month_w = month_w.max(m.len());
        share_w = share_w.max(s.len());
    }

    let div_len = name_w + today_w + week_w + month_w + share_w + 8;
    let mut out = String::with_capacity((formatted.len() + 5) * (div_len + 2));
    out.push_str("Token Usage Breakdown\n");
    let _ = writeln!(
        out,
        "{:<name_w$}  {:>today_w$}  {:>week_w$}  {:>month_w$}  {:>share_w$}",
        "Provider", "Today", "7d", "30d", "Share"
    );
    for _ in 0..div_len {
        out.push('-');
    }
    out.push('\n');

    for (name, today, week, month, share) in &formatted {
        let _ = writeln!(
            out,
            "{name:<name_w$}  {today:>today_w$}  {week:>week_w$}  {month:>month_w$}  {share:>share_w$}"
        );
    }

    for _ in 0..div_len {
        out.push('-');
    }
    out.push('\n');
    let _ = write!(
        out,
        "{:<name_w$}  {:>today_w$}  {:>week_w$}  {:>month_w$}  {:>share_w$}",
        total_row.0, total_row.1, total_row.2, total_row.3, total_row.4
    );

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::UsageBar;

    fn snap(id: ProviderId, status: ProviderStatus, bars: &[(&str, f64)]) -> ProviderSnapshot {
        ProviderSnapshot {
            id,
            account_id: None,
            account_label: None,
            nickname: None,
            profile_aliases: None,
            name: id.display_name().into(),
            status,
            plan: Some("Pro".into()),
            badge: None,
            bars: bars
                .iter()
                .map(|(l, u)| UsageBar {
                    window_seconds: None,
                    label: (*l).into(),
                    used_percent: *u,
                    resets_at: None,
                    detail: None,
                })
                .collect(),
            daily_tokens: Vec::new(),
            local_tokens: None,
            note: None,
            fetched_at: Utc::now(),
        }
    }
    fn report(p: Vec<ProviderSnapshot>) -> UsageReport {
        UsageReport {
            providers: p,
            daily_tokens: Vec::new(),
            updated_at: Utc::now(),
        }
    }

    #[test]
    fn history_sums_only_matching_accounts_by_date() {
        let d = |day: u32| chrono::NaiveDate::from_ymd_opt(2026, 1, day).unwrap();
        let mut all = report(vec![]);
        all.daily_tokens = (1..=7).map(|i| (d(i), 999)).collect();
        for (id, key, amount) in [
            (ProviderId::Claude, "work", 4),
            (ProviderId::Claude, "home", 9),
            (ProviderId::Kiro, "alt", 7),
        ] {
            let mut p = snap(id, ProviderStatus::Connected, &[]);
            p.account_id = Some(key.into());
            p.daily_tokens = vec![(d(7), amount), (d(1), 1)];
            all.providers.push(p);
        }
        for (query, total) in [("cLaUdE", 15), ("work", 5), ("none", 0)] {
            let chart = history_for_query(&all, Some(query), 7);
            assert!(chart.starts_with(&format!("Daily tokens (7 days) - {query}")));
            assert!(chart.contains(&format!("7-day total: {total}  |")));
        }
        assert!(history_for_query(&all, None, 7).contains("7-day total: 6993"));
        assert!(history_for_query(&all, Some("work"), 1).contains("1-day total: 4"));
    }

    #[test]
    fn history_chart_scales_bars_and_counts_missing_days_in_average() {
        let day = chrono::NaiveDate::from_ymd_opt(2026, 1, 1).unwrap();
        let days = [0, 1, 0, 1200, 0, 0, 2].map(|v| (day, v));
        let chart = format_history_report(&days, None);
        assert!(chart.is_ascii());
        let lines: Vec<_> = chart.lines().collect();
        assert!(!lines[1].contains('#'));
        assert_eq!(lines[2].matches('#').count(), 1);
        assert!(lines[4].ends_with("########################  1.2K"));
        assert_eq!(lines[8], "7-day total: 1203  |  Daily average: 171");
        assert!(format_history_report(&[], None).ends_with("Daily average: 0"));
    }

    #[test]
    fn snapshot_uses_local_timestamp_and_csv_report_bytes() {
        let dir = std::env::temp_dir().join(format!("hs-csv-{}", std::process::id()));
        let now = "2026-01-02T03:04:05Z"
            .parse::<DateTime<Utc>>()
            .unwrap()
            .with_timezone(&Local);
        let report = UsageReport::empty();
        let name = write_csv_snapshot(&report, &dir, now).unwrap();
        assert_eq!(
            name,
            format!("hoversage-{}.csv", now.format("%Y%m%d-%H%M%S"))
        );
        let file = dir.join(name);
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            format_csv_report(&report)
        );
        assert_eq!(
            write_csv_snapshot(&report, &dir, now).unwrap_err().kind(),
            std::io::ErrorKind::AlreadyExists
        );
        assert!(write_csv_snapshot(&report, &file, now).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn history_csv_has_30_calendar_days_exact_counts_and_local_filename() {
        let mut report = UsageReport::empty();
        report.updated_at = "2028-03-01T12:00:00"
            .parse::<chrono::NaiveDateTime>()
            .unwrap()
            .and_local_timezone(Local)
            .unwrap()
            .to_utc();
        report
            .daily_tokens
            .push((chrono::NaiveDate::from_ymd_opt(2028, 2, 29).unwrap(), 312_456_789));
        let csv = format_history_csv(&report);
        assert_eq!(csv.lines().count(), 31);
        assert!(csv.starts_with("date,total_tokens\r\n2028-02-01,0\r\n"));
        assert!(csv.ends_with("2028-02-29,312456789\r\n2028-03-01,0\r\n"));
        let dir = std::env::temp_dir().join(format!("hs-history-csv-{}", std::process::id()));
        let now = report.updated_at.with_timezone(&Local);
        let name = write_csv_file(&dir, "hoversage-history", now, &csv).unwrap();
        assert_eq!(name, "hoversage-history-20280301-120000.csv");
        assert_eq!(std::fs::read_to_string(dir.join(name)).unwrap(), csv);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn csv_escapes_account_fields_and_preserves_raw_values() {
        let header = "provider_id,provider,account,status,primary_pct,primary_resets_at,balance,today_tokens,week_tokens,month_tokens\r\n";
        assert_eq!(format_csv_report(&report(vec![])), header);
        let mut p = snap(
            ProviderId::OpenRouter,
            ProviderStatus::Connected,
            &[("primary", 8.25), ("other", 99.0)],
        );
        p.account_label = Some("Lab, \"A\"\r\nB".into());
        p.badge = Some("$8.42 credits".into());
        p.bars[0].resets_at = Some(DateTime::from_timestamp(0, 0).unwrap());
        p.local_tokens = Some(TokenSummary {
            week_tokens: 50,
            month_tokens: 200,
            ..Default::default()
        });
        let mut offline = snap(ProviderId::Kiro, ProviderStatus::NotDetected, &[]);
        offline.account_label = Some("  ".into());
        offline.account_id = Some("work".into());
        assert_eq!(format_csv_report(&report(vec![p, offline])), format!(
            "{header}openrouter,OpenRouter,\"Lab, \"\"A\"\"\r\nB\",ok,8.25,1970-01-01T00:00:00+00:00,$8.42 credits,0,50,200\r\nkiro,Kiro,work,offline,,,,,,\r\n"
        ));
    }

    #[test]
    fn tooltip_fits_and_shows_the_tightest_limit() {
        let all: Vec<_> = ProviderId::all()
            .iter()
            .map(|&id| snap(id, ProviderStatus::Connected, &[("a", 12.0), ("b", 88.4)]))
            .collect();
        let no_accts = HashSet::new();
        let tip = tooltip(
            &report(all),
            &HashSet::new(),
            &no_accts,
            PercentDisplay::Used,
            false,
        );
        assert!(tip.chars().count() <= 127, "{tip}");
        assert!(tip.starts_with("Hoversage\nClaude 88%"), "{tip}");
        assert!(tip.contains('+'), "{tip}");
        let one = report(vec![snap(
            ProviderId::Kiro,
            ProviderStatus::Stale,
            &[("c", 10.0)],
        )]);
        assert_eq!(
            tooltip(
                &one,
                &HashSet::new(),
                &no_accts,
                PercentDisplay::Remaining,
                false
            ),
            "Hoversage\nKiro 90% left*"
        );
        assert_eq!(
            tooltip(
                &report(vec![]),
                &HashSet::new(),
                &no_accts,
                PercentDisplay::Used,
                true
            ),
            "Hoversage - Syncing AI usage..."
        );
    }

    #[test]
    fn attention_checks_status_and_finite_bars() {
        let mut p = snap(
            ProviderId::Claude,
            ProviderStatus::Connected,
            &[("a", 69.9), ("b", 70.)],
        );
        assert!(is_attention_needed(&p));
        for value in [0., f64::NAN, f64::INFINITY] {
            p.bars[1].used_percent = value;
            assert!(!is_attention_needed(&p));
        }
        for status in [
            ProviderStatus::RateLimited,
            ProviderStatus::Expired,
            ProviderStatus::Error,
        ] {
            p.status = status;
            assert!(is_attention_needed(&p));
        }
    }

    #[test]
    fn alerts_fire_once_per_threshold() {
        let id = ProviderId::Claude;
        let at = |u| report(vec![snap(id, ProviderStatus::Connected, &[("5h", u)])]);
        let none = HashSet::new();
        let no_accts = HashSet::new();
        let standard = crate::config::AlertPreset::Standard.thresholds();
        assert_eq!(
            crossings(&[70., 90.], &at(69.), &at(70.), &none, &no_accts).len(),
            1
        );
        assert!(crossings(&[100.], &at(69.), &at(99.), &none, &no_accts).is_empty());
        assert!(crossings(standard, &at(70.0), &at(79.0), &none, &no_accts).is_empty());
        assert_eq!(
            crossings(standard, &at(79.0), &at(81.0), &none, &no_accts),
            ["Claude 5h: 81% used"]
        );
        assert!(crossings(standard, &at(81.0), &at(90.0), &none, &no_accts).is_empty());
        assert_eq!(
            crossings(standard, &at(90.0), &at(100.0), &none, &no_accts),
            ["Claude 5h: used up"]
        );
        // First sight of a provider is never an alert, nor a hidden one
        assert!(crossings(standard, &report(vec![]), &at(99.0), &none, &no_accts).is_empty());
        assert!(crossings(standard, &at(10.0), &at(99.0), &[id].into(), &no_accts).is_empty());

        // Multi-account alerts stay isolated per account
        let mut a1 = snap(
            ProviderId::Antigravity,
            ProviderStatus::Connected,
            &[("5h", 20.0)],
        );
        a1.account_id = Some("antigravity".into());
        a1.account_label = Some("Antigravity Personal".into());
        let mut a2 = snap(
            ProviderId::Antigravity,
            ProviderStatus::Connected,
            &[("5h", 85.0)],
        );
        a2.account_id = Some("antigravity_work".into());
        a2.account_label = Some("Antigravity Work".into());
        let mut a1_next = a1.clone();
        a1_next.bars[0].used_percent = 82.0;
        let alerts = crossings(
            standard,
            &report(vec![a1, a2.clone()]),
            &report(vec![a1_next, a2]),
            &none,
            &no_accts,
        );
        assert_eq!(alerts, ["Antigravity Personal 5h: 82% used"]);
    }

    #[test]
    fn summary_lists_visible_providers_and_single_provider_copy() {
        let mut s = snap(
            ProviderId::Codex,
            ProviderStatus::Connected,
            &[("7d Weekly", 41.0)],
        );
        s.bars[0].detail = Some("192/250 credits".into());
        let single = provider_summary(&s, Utc::now());
        assert_eq!(
            single,
            "Codex (Pro)\n  7d Weekly: 41% used (192/250 credits)"
        );
        let text = summary(
            &report(vec![s, snap(ProviderId::Kiro, ProviderStatus::Error, &[])]),
            &HashSet::new(),
            &HashSet::new(),
            Utc::now(),
        );
        assert!(
            text.contains("Codex (Pro)\n  7d Weekly: 41% used (192/250 credits)"),
            "{text}"
        );
        assert!(!text.contains("Kiro"));
    }

    #[test]
    fn tightest_ignores_nan_and_tooltip_handles_empty_rate_limit_and_utf16_cap() {
        let s = snap(
            ProviderId::Claude,
            ProviderStatus::Connected,
            &[("5h", 45.0), ("7d", f64::NAN)],
        );
        assert_eq!(tightest(&s).unwrap().label, "5h");

        let mut limited = snap(ProviderId::Claude, ProviderStatus::RateLimited, &[]);
        limited.plan = None;
        let tip = tooltip(
            &report(vec![limited]),
            &HashSet::new(),
            &HashSet::new(),
            PercentDisplay::Used,
            false,
        );
        assert_eq!(tip, "Hoversage\nClaude limit hit");

        let mut wide = snap(ProviderId::Codex, ProviderStatus::Connected, &[("5h", 12.0)]);
        wide.account_label = Some("🚀".repeat(70));
        let tip_wide = tooltip(
            &report(vec![wide]),
            &HashSet::new(),
            &HashSet::new(),
            PercentDisplay::Used,
            false,
        );
        assert!(tip_wide.encode_utf16().count() <= 127, "{tip_wide}");
    }

    #[test]
    fn summary_omits_blank_optional_fields_and_crossings_handles_nan() {
        let mut s = snap(ProviderId::Kiro, ProviderStatus::Connected, &[("5h", f64::NAN)]);
        s.plan = Some("   ".into());
        s.badge = Some("".into());
        s.note = Some("  ".into());
        assert_eq!(provider_summary(&s, Utc::now()), "Kiro\n  5h: 0% used");

        let old = report(vec![snap(
            ProviderId::Claude,
            ProviderStatus::Connected,
            &[("5h", 50.0)],
        )]);
        let new = report(vec![snap(
            ProviderId::Claude,
            ProviderStatus::Connected,
            &[("5h", f64::NAN)],
        )]);
        assert!(crossings(
            crate::config::AlertPreset::Standard.thresholds(),
            &old,
            &new,
            &HashSet::new(),
            &HashSet::new()
        )
        .is_empty());
    }

    #[test]
    fn filter_report_by_provider_matches_id_name_and_account_label() {
        let mut ag_work = snap(
            ProviderId::Antigravity,
            ProviderStatus::Connected,
            &[("Pool", 30.0)],
        );
        ag_work.account_id = Some("ag_work".into());
        ag_work.account_label = Some("Work Profile".into());

        let claude = snap(ProviderId::Claude, ProviderStatus::Connected, &[("5h", 20.0)]);
        let gemini = snap(
            ProviderId::GeminiCli,
            ProviderStatus::Connected,
            &[("Daily", 10.0)],
        );

        let full = report(vec![claude, gemini, ag_work]);

        let by_id = filter_report_by_provider(&full, "GEMINI_CLI");
        assert_eq!(by_id.providers.len(), 1);
        assert_eq!(by_id.providers[0].id, ProviderId::GeminiCli);
        assert_eq!(by_id.updated_at, full.updated_at);

        let by_display = filter_report_by_provider(&full, "claude code");
        assert_eq!(by_display.providers.len(), 1);
        assert_eq!(by_display.providers[0].id, ProviderId::Claude);

        let by_label = filter_report_by_provider(&full, "work");
        assert_eq!(by_label.providers.len(), 1);
        assert_eq!(by_label.providers[0].id, ProviderId::Antigravity);

        let blank = filter_report_by_provider(&full, "   ");
        assert_eq!(blank.providers.len(), 3);

        let none = filter_report_by_provider(&full, "nonexistent");
        assert!(none.providers.is_empty());
    }

    #[test]
    fn nicknames_reach_reports_and_alerts_without_changing_identity() {
        let now = Utc::now();
        let mut row = snap(
            ProviderId::Claude,
            ProviderStatus::Connected,
            &[("5h", 90.)],
        );
        row.account_id = Some("profile1".into());
        row.name = "Original account".into();
        row.account_label = Some("Personal".into());
        row.local_tokens = Some(TokenSummary {
            today_tokens: 42,
            ..Default::default()
        });
        row.bars[0].resets_at = Some(now + chrono::Duration::hours(2));
        let mut data = report(vec![row]);
        let mut old = data.clone();
        old.providers[0].bars[0].used_percent = 10.;
        let mut cfg = crate::config::AppConfig::default();
        cfg.set_account_nickname("claude:profile1", "Studio, Élan");
        data.apply_nicknames(&cfg.account_nicknames);
        for query in ["éLAN", "original", "PERSONAL", "claude code", "profile1"] {
            let filtered = filter_report_by_provider(&data, query);
            assert_eq!(filtered.providers.len(), 1);
            assert_eq!(filtered.providers[0].key(), "claude:profile1");
        }
        let alerts = crossings(&[80.], &old, &data, &HashSet::new(), &HashSet::new());
        assert_eq!(alerts, ["Studio, Élan 5h: 90% used"]);
        for text in [
            format_cli_summary(&data, now, false),
            format_cli_tokens(&data),
            format_cli_resets(&data, now),
            provider_summary(&data.providers[0], now),
            tooltip(
                &data,
                &HashSet::new(),
                &HashSet::new(),
                PercentDisplay::Used,
                false,
            ),
        ] {
            assert!(text.contains("Studio, Élan"), "{text}");
        }
        assert!(format_csv_report(&data).contains("claude,Claude Code,\"Studio, Élan\",ok,"));
        assert!(!serde_json::to_string(&data).unwrap().contains("Studio"));
        data.apply_nicknames(&Default::default());
        assert_eq!(data.providers[0].display_name(), "Original account");
        assert_eq!(data.providers[0].alert_label(), "Personal");
    }

    #[test]
    fn resets_sort_all_future_windows_and_show_local_time_and_pace() {
        use chrono::{Duration, TimeZone};
        let now = Local
            .with_ymd_and_hms(2026, 12, 21, 14, 0, 0)
            .unwrap()
            .to_utc();
        let mut a = snap(
            ProviderId::Claude,
            ProviderStatus::Connected,
            &[
                ("Weekly", 10.),
                ("5h", 80.),
                ("Past", 30.),
                ("Now", 10.),
                ("Unknown", 2.),
            ],
        );
        a.bars[0].resets_at = Some(now + Duration::days(3));
        a.bars[1].resets_at = Some(now + Duration::minutes(100));
        a.bars[2].resets_at = Some(now - Duration::seconds(1));
        a.bars[3].resets_at = Some(now);
        let mut b = snap(
            ProviderId::Codex,
            ProviderStatus::RateLimited,
            &[("Session", 100.)],
        );
        b.bars[0].resets_at = Some(now + Duration::seconds(15));
        let mut offline = b.clone();
        offline.status = ProviderStatus::NotDetected;
        assert_eq!(
            format_cli_resets(&report(vec![offline.clone()]), now),
            "No upcoming quota resets."
        );
        let text = format_cli_resets(&report(vec![a, offline, b]), now);
        let rows: Vec<_> = text.lines().skip(1).collect();
        assert_eq!(rows.len(), 3, "{text}");
        assert!(rows[0].contains("in <1m") && rows[0].contains("Codex · Session · 100% used"));
        assert!(rows[1].contains("in 1h 40m") && rows[1].contains("3:40 PM"));
        assert!(rows[1].ends_with("Claude Code · 5h · 80% used (~50m at pace)"));
        assert!(rows[2].contains("Dec 24 2:00 PM") && rows[2].contains("Weekly"));
        assert_eq!(text.matches("at pace").count(), 1);
    }

    #[test]
    fn cli_summary_only_adds_pace_for_projected_exhaustion() {
        let now = Utc::now();
        let mut p = snap(
            ProviderId::Claude,
            ProviderStatus::Connected,
            &[("5h", 80.)],
        );
        p.bars[0].resets_at = Some(now + chrono::Duration::minutes(60));
        assert!(!format_cli_summary(&report(vec![p.clone()]), now, false).contains("at pace"));
        p.bars[0].resets_at = Some(now + chrono::Duration::minutes(100));
        let text = format_cli_summary(&report(vec![p.clone()]), now, false);
        assert!(
            text.contains("resets in 1h 40m (~50m at pace)"),
            "{text}"
        );
        p.bars[0].used_percent = 69.;
        assert!(p.bars[0].projected_exhaustion_secs(p.id, now).is_some());
        assert!(!format_cli_summary(&report(vec![p]), now, false).contains("at pace"));
    }

    #[test]
    fn cli_summary_formats_bars_resets_balances_and_combined_tokens() {
        let now = Utc::now();
        let mut claude = snap(
            ProviderId::Claude,
            ProviderStatus::Connected,
            &[("7d Weekly", 20.0), ("5h Session", 50.0)],
        );
        claude.bars[1].resets_at = Some(now + chrono::Duration::minutes(84));
        claude.local_tokens = Some(TokenSummary {
            today_tokens: 1_000,
            week_tokens: 5_000,
            month_tokens: 20_000,
            today_sessions: 2,
        });

        let mut openrouter = snap(
            ProviderId::OpenRouter,
            ProviderStatus::Stale,
            &[("Credits", 80.0)],
        );
        openrouter.plan = None;
        openrouter.badge = Some("$79.40 credits".into());
        openrouter.bars[0].detail = Some("$79.40 left".into());
        openrouter.local_tokens = Some(TokenSummary {
            today_tokens: 2_000,
            week_tokens: 10_000,
            month_tokens: 30_000,
            today_sessions: 1,
        });

        let mut codex = snap(
            ProviderId::Codex,
            ProviderStatus::RateLimited,
            &[("5h Session", 100.0)],
        );
        codex.local_tokens = Some(TokenSummary::default());

        let offline = snap(ProviderId::Kiro, ProviderStatus::NotDetected, &[]);
        let errored = snap(ProviderId::Cursor, ProviderStatus::Error, &[]);

        let out = format_cli_summary(
            &report(vec![claude, openrouter, codex, offline, errored]),
            now,
            false,
        );

        assert!(out.contains("(3 active)"), "{out}");
        assert!(out.contains("Claude Code (Pro) [ok]"), "{out}");
        assert!(
            out.contains("5h Session")
                && out.contains("[#####-----]")
                && out.contains("50% used")
                && out.contains("resets in 1h 24m"),
            "{out}"
        );
        // Picks tightest bar (50% 5h Session), not 20% 7d Weekly
        assert!(!out.contains("7d Weekly"), "{out}");
        assert!(
            out.contains("OpenRouter [cached] · $79.40 credits"),
            "{out}"
        );
        assert!(
            out.contains("[########--]") && out.contains("80% used") && out.contains("($79.40 left)"),
            "{out}"
        );
        assert!(
            out.contains("Codex (Pro) [limit hit]") && out.contains("[##########]") && out.contains("100% used"),
            "{out}"
        );
        assert!(!out.contains("Kiro"), "{out}");
        assert!(!out.contains("Cursor"), "{out}");
        assert!(
            out.contains("Total tokens: 3.0K today · 15.0K 7d · 50.0K 30d"),
            "{out}"
        );
    }

    #[test]
    fn cli_summary_handles_empty_and_zero_token_reports() {
        let now = Utc::now();
        let empty_out = format_cli_summary(&report(vec![]), now, false);
        assert!(empty_out.contains("No active providers."), "{empty_out}");

        let mut claude = snap(
            ProviderId::Claude,
            ProviderStatus::Connected,
            &[("5h", f64::NAN)],
        );
        claude.local_tokens = Some(TokenSummary::default());
        let out = format_cli_summary(&report(vec![claude]), now, false);
        assert!(out.contains("[----------]") && out.contains("0% used"), "{out}");
        assert!(!out.contains("Tokens:"), "{out}");
        assert!(!out.contains("Total tokens:"), "{out}");
    }

    #[test]
    fn cli_tokens_sorts_and_computes_percentage_shares_and_totals() {
        let mut claude = snap(ProviderId::Claude, ProviderStatus::Connected, &[]);
        claude.local_tokens = Some(TokenSummary {
            today_tokens: 100_000,
            week_tokens: 500_000,
            month_tokens: 3_000_000,
            today_sessions: 3,
        });

        let mut codex = snap(ProviderId::Codex, ProviderStatus::Connected, &[]);
        codex.local_tokens = Some(TokenSummary {
            today_tokens: 50_000,
            week_tokens: 250_000,
            month_tokens: 1_000_000,
            today_sessions: 2,
        });

        let mut tiny = snap(ProviderId::RooCode, ProviderStatus::Connected, &[]);
        tiny.local_tokens = Some(TokenSummary {
            today_tokens: 500,
            week_tokens: 500,
            month_tokens: 500,
            today_sessions: 1,
        });

        let mut zero = snap(ProviderId::Kiro, ProviderStatus::Connected, &[]);
        zero.local_tokens = Some(TokenSummary::default());

        // Pass codex before claude to verify descending 30d sort
        let table = format_cli_tokens(&report(vec![codex, tiny, zero, claude]));
        let claude_pos = table.find("Claude Code").unwrap();
        let codex_pos = table.find("Codex").unwrap();
        let roo_pos = table.find("Roo Code").unwrap();
        assert!(claude_pos < codex_pos && codex_pos < roo_pos, "{table}");
        assert!(!table.contains("Kiro"), "{table}");

        // Shares: 3M / 4.0005M = 75.0%, 1M / 4.0005M = 25.0%, 500 / 4.0005M < 0.05% -> <0.1%
        assert!(table.contains("75.0%"), "{table}");
        assert!(table.contains("25.0%"), "{table}");
        assert!(table.contains("<0.1%"), "{table}");
        assert!(
            table.contains("Total")
                && table.contains("150.5K")
                && table.contains("750.5K")
                && table.contains("4.0M")
                && table.contains("100.0%"),
            "{table}"
        );
    }

    #[test]
    fn cli_tokens_handles_zero_and_today_only_edge_cases() {
        let mut zero = snap(ProviderId::Claude, ProviderStatus::Connected, &[]);
        zero.local_tokens = Some(TokenSummary::default());
        let none = snap(ProviderId::Codex, ProviderStatus::Connected, &[]);
        assert_eq!(
            format_cli_tokens(&report(vec![zero, none])),
            "No token usage recorded."
        );

        // Today-only tokens (month_tokens = 0, week_tokens = 0) should not divide by zero
        let mut a = snap(ProviderId::Claude, ProviderStatus::Connected, &[]);
        a.local_tokens = Some(TokenSummary {
            today_tokens: 300,
            week_tokens: 0,
            month_tokens: 0,
            today_sessions: 1,
        });
        let mut b = snap(ProviderId::Codex, ProviderStatus::Connected, &[]);
        b.local_tokens = Some(TokenSummary {
            today_tokens: 700,
            week_tokens: 0,
            month_tokens: 0,
            today_sessions: 1,
        });
        let table = format_cli_tokens(&report(vec![a, b]));
        let codex_pos = table.find("Codex").unwrap();
        let claude_pos = table.find("Claude Code").unwrap();
        assert!(codex_pos < claude_pos, "{table}");
        assert!(table.contains("70.0%") && table.contains("30.0%"), "{table}");
        assert!(table.contains("1.0K") && table.contains("100.0%"), "{table}");
    }

    #[test]
    fn clipboard_summary_appends_combined_tokens_only_for_multiple_token_providers() {
        let now = Utc::now();
        let mut a = snap(ProviderId::Claude, ProviderStatus::Connected, &[("5h", 10.0)]);
        a.local_tokens = Some(TokenSummary {
            today_tokens: 1_000,
            week_tokens: 2_000,
            month_tokens: 3_000,
            today_sessions: 1,
        });
        let single_out = summary(&report(vec![a.clone()]), &HashSet::new(), &HashSet::new(), now);
        assert!(!single_out.contains("Total tokens:"), "{single_out}");

        let mut b = snap(ProviderId::Codex, ProviderStatus::Connected, &[("5h", 20.0)]);
        b.local_tokens = Some(TokenSummary {
            today_tokens: 500,
            week_tokens: 1_000,
            month_tokens: 2_000,
            today_sessions: 1,
        });
        let multi_out = summary(&report(vec![a, b]), &HashSet::new(), &HashSet::new(), now);
        assert!(
            multi_out.contains("Total tokens: 1.5K today, 3.0K in 7d, 5.0K in 30d"),
            "{multi_out}"
        );
    }

    #[test]
    fn csv_report_neutralizes_formula_injection_in_text_columns() {
        let mut p = snap(ProviderId::DeepSeek, ProviderStatus::Connected, &[("Quota", 12.5)]);
        p.name = "=HYPERLINK(\"http://evil\")".into();
        p.account_label = Some("  +cmd|' /C calc'!A0".into());
        p.badge = Some("@SUM(A1:A2)".into());
        let csv = format_csv_report(&report(vec![p]));
        let row = csv.lines().nth(1).unwrap();
        assert!(row.contains("\"'=HYPERLINK(\"\"http://evil\"\")\""), "{row}");
        assert!(row.contains("'  +cmd|' /C calc'!A0"), "{row}");
        assert!(row.contains("'@SUM(A1:A2)"), "{row}");
        assert!(row.contains(",12.5,"), "{row}");
    }

    #[test]
    fn matches_provider_supports_composite_canonical_account_key() {
        let mut claude_work = snap(ProviderId::Claude, ProviderStatus::Connected, &[]);
        claude_work.account_id = Some("work".into());
        let mut codex_work = snap(ProviderId::Codex, ProviderStatus::Connected, &[]);
        codex_work.account_id = Some("work".into());

        let filtered = filter_report_by_provider(
            &report(vec![claude_work, codex_work]),
            "claude:work",
        );
        assert_eq!(filtered.providers.len(), 1);
        assert_eq!(filtered.providers[0].id, ProviderId::Claude);
        assert_eq!(filtered.providers[0].account_id.as_deref(), Some("work"));
    }
}
