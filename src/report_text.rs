//! Plain-text views of a usage report: tray tooltip, limit alerts, clipboard summaries.
use crate::config::PercentDisplay;
use crate::types::{
    format_percent, format_reset_countdown, format_tokens, ProviderId, ProviderSnapshot,
    ProviderStatus, UsageBar, UsageReport,
};
use chrono::{DateTime, Local, Utc};
use std::collections::HashSet;

fn is_visible_account(
    p: &ProviderSnapshot,
    hidden: &HashSet<ProviderId>,
    hidden_accounts: &HashSet<String>,
) -> bool {
    !hidden.contains(&p.id) && !hidden_accounts.contains(&p.key())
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
    let items: Vec<String> = report
        .providers
        .iter()
        .filter(|p| shown(p, hidden, hidden_accounts))
        .filter_map(|p| {
            let value = if p.status == ProviderStatus::RateLimited {
                "limit hit".to_string()
            } else if let Some(b) = tightest(p) {
                match display {
                    PercentDisplay::Used => format!("{}%", format_percent(b.used_percent)),
                    PercentDisplay::Remaining => {
                        format!("{}% left", format_percent(b.remaining_percent()))
                    }
                }
            } else {
                non_empty(p.badge.as_deref())
                    .or_else(|| non_empty(p.plan.as_deref()))?
                    .to_string()
            };
            let cached = if p.status == ProviderStatus::Stale {
                "*"
            } else {
                ""
            };
            Some(format!("{} {value}{cached}", p.tooltip_label()))
        })
        .collect();
    if items.is_empty() {
        return if refreshing {
            "Hoversage - Syncing AI usage...".into()
        } else {
            "Hoversage - Click to view AI usage".into()
        };
    }
    // Show as many as fit; the rest become "+N".
    for keep in (1..=items.len()).rev() {
        let mut lines = vec!["Hoversage".to_string()];
        let mut line = String::new();
        for item in &items[..keep] {
            if !line.is_empty() && line.chars().count() + 3 + item.chars().count() > 34 {
                lines.push(std::mem::take(&mut line));
            }
            if !line.is_empty() {
                line.push_str(" · ");
            }
            line.push_str(item);
        }
        if keep < items.len() {
            line.push_str(&format!(" +{}", items.len() - keep));
        }
        lines.push(line);
        let tip = lines.join("\n");
        if tip.encode_utf16().count() <= 127 {
            return tip;
        }
    }
    format!("Hoversage\n+{} tools", items.len())
}

fn level(used: f64) -> u8 {
    match used {
        u if u >= 100.0 => 3,
        u if u >= 95.0 => 2,
        u if u >= 80.0 => 1,
        _ => 0,
    }
}

/// Limits that crossed 80%, 95%, or 100% since the previous report (never on first sight).
pub fn crossings(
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
        let pkey = p.key();
        let Some(before) = old.providers.iter().find(|o| o.key() == pkey) else {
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
            if !same_window && b.used_percent < 80.0 {
                continue;
            }
            let base = if same_window {
                level(prev.used_percent)
            } else {
                0
            };
            if level(b.used_percent) > base {
                let what = if b.used_percent >= 100.0 {
                    "used up".to_string()
                } else {
                    format!("{}% used", format_percent(b.used_percent))
                };
                out.push(format!("{} {}: {what}", p.alert_label(), b.label));
            }
        }
    }
    out
}

/// Readable copy of a single provider card.
pub fn provider_summary(p: &ProviderSnapshot, now: DateTime<Utc>) -> String {
    let mut out = String::new();
    let mut head = p.name.clone();
    if let Some(plan) = non_empty(p.plan.as_deref()) {
        head.push_str(&format!(" ({plan})"));
    }
    if p.status == ProviderStatus::Stale {
        head.push_str(" [cached]");
    }
    if p.status == ProviderStatus::RateLimited {
        head.push_str(" [limit hit]");
    }
    out.push_str(&head);
    out.push('\n');
    if let Some(badge) = non_empty(p.badge.as_deref()) {
        out.push_str(&format!("  {badge}\n"));
    }
    for b in &p.bars {
        let mut line = format!("  {}: {}% used", b.label, format_percent(b.used_percent));
        if let Some(d) = non_empty(b.detail.as_deref()) {
            line.push_str(&format!(" ({d})"));
        }
        if let Some(r) = b.resets_at {
            line.push_str(&format!(", resets in {}", format_reset_countdown(r, now)));
        }
        out.push_str(&line);
        out.push('\n');
    }
    if let Some(note) = non_empty(p.note.as_deref()) {
        out.push_str(&format!("  {note}\n"));
    }
    if let Some(t) = &p.local_tokens {
        if t.has_any() {
            out.push_str(&format!(
                "  Tokens: {} today, {} in 7d, {} in 30d\n",
                format_tokens(t.today_tokens),
                format_tokens(t.week_tokens),
                format_tokens(t.month_tokens),
            ));
        }
    }
    out.trim_end().to_string()
}

/// Readable copy of everything on screen, for pasting into a chat or note.
pub fn summary(
    report: &UsageReport,
    hidden: &HashSet<ProviderId>,
    hidden_accounts: &HashSet<String>,
    now: DateTime<Utc>,
) -> String {
    let mut out = format!(
        "AI usage, {}\n",
        now.with_timezone(&Local).format("%b %-d, %Y %-I:%M %p")
    );
    for p in report
        .providers
        .iter()
        .filter(|p| shown(p, hidden, hidden_accounts))
    {
        out.push('\n');
        out.push_str(&provider_summary(p, now));
        out.push('\n');
    }
    out.trim_end().to_string()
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
            profile_aliases: None,
            name: id.display_name().into(),
            status,
            plan: Some("Pro".into()),
            badge: None,
            bars: bars
                .iter()
                .map(|(l, u)| UsageBar {
                    label: (*l).into(),
                    used_percent: *u,
                    resets_at: None,
                    detail: None,
                })
                .collect(),
            local_tokens: None,
            note: None,
            fetched_at: Utc::now(),
        }
    }
    fn report(p: Vec<ProviderSnapshot>) -> UsageReport {
        UsageReport {
            providers: p,
            updated_at: Utc::now(),
        }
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
    fn alerts_fire_once_per_threshold() {
        let id = ProviderId::Claude;
        let at = |u| report(vec![snap(id, ProviderStatus::Connected, &[("5h", u)])]);
        let none = HashSet::new();
        let no_accts = HashSet::new();
        assert!(crossings(&at(70.0), &at(79.0), &none, &no_accts).is_empty());
        assert_eq!(
            crossings(&at(79.0), &at(81.0), &none, &no_accts),
            ["Claude 5h: 81% used"]
        );
        assert!(crossings(&at(81.0), &at(90.0), &none, &no_accts).is_empty());
        assert_eq!(
            crossings(&at(90.0), &at(100.0), &none, &no_accts),
            ["Claude 5h: used up"]
        );
        // First sight of a provider is never an alert, nor a hidden one
        assert!(crossings(&report(vec![]), &at(99.0), &none, &no_accts).is_empty());
        assert!(crossings(&at(10.0), &at(99.0), &[id].into(), &no_accts).is_empty());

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

        let old = report(vec![snap(ProviderId::Claude, ProviderStatus::Connected, &[("5h", 50.0)])]);
        let new = report(vec![snap(ProviderId::Claude, ProviderStatus::Connected, &[("5h", f64::NAN)])]);
        assert!(crossings(&old, &new, &HashSet::new(), &HashSet::new()).is_empty());
    }
}
