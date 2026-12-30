use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// Each entry defines its stable config/cache key, display labels, and optional billing page.
macro_rules! providers {
    ($( $id:ident ($key:literal, $name:literal, $short:literal, $url:expr) ),+ $(,)?) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
        pub enum ProviderId {
            $(#[serde(rename = $key)] $id),+
        }

        impl ProviderId {
            pub const fn all() -> &'static [Self] { &[$(Self::$id),+] }
            pub fn as_str(self) -> &'static str { match self { $(Self::$id => $key),+ } }
            pub fn display_name(self) -> &'static str { match self { $(Self::$id => $name),+ } }
            pub fn short_name(self) -> &'static str { match self { $(Self::$id => $short),+ } }
            pub fn usage_url(self) -> Option<&'static str> { match self { $(Self::$id => $url),+ } }
        }
    };
}

providers! {
    Claude("claude", "Claude Code", "Claude", Some("https://claude.ai/settings/usage")),
    Codex("codex", "Codex", "Codex", Some("https://chatgpt.com/codex/settings/usage")),
    Antigravity("antigravity", "Google Antigravity", "Antigravity", None),
    Copilot("copilot", "GitHub Copilot", "Copilot", Some("https://github.com/settings/copilot")),
    GeminiCli("gemini_cli", "Gemini CLI", "Gemini", None),
    Kiro("kiro", "Kiro", "Kiro", None),
    Cline("cline", "Cline", "Cline", Some("https://app.cline.bot")),
    MistralVibe("mistral_vibe", "Mistral Vibe", "Vibe", Some("https://console.mistral.ai")),
    OpenCode("opencode", "OpenCode", "OpenCode", None),
    Kilo("kilo", "Kilo", "Kilo", None),
    Cursor("cursor", "Cursor", "Cursor", Some("https://cursor.com/dashboard?tab=usage")),
    OpenRouter("openrouter", "OpenRouter", "OpenRouter", Some("https://openrouter.ai/activity")),
    DeepSeek("deepseek", "DeepSeek", "DeepSeek", Some("https://platform.deepseek.com/usage")),
    RooCode("roo_code", "Roo Code", "Roo", None),
    Moonshot("moonshot", "Moonshot (Kimi)", "Kimi", Some("https://platform.kimi.ai/console/account")),
    SiliconFlow("siliconflow", "SiliconFlow", "SiliconFlow", Some("https://cloud.siliconflow.com")),
    Zai("zai", "Z.ai (GLM)", "Z.ai", Some("https://z.ai/manage-apikey/subscription")),
    Synthetic("synthetic", "Synthetic", "Synthetic", Some("https://synthetic.new/billing")),
    Novita("novita", "Novita AI", "Novita", Some("https://novita.ai/billing")),
    Venice("venice", "Venice AI", "Venice", Some("https://venice.ai/settings/api")),
    NanoGpt("nanogpt", "NanoGPT", "NanoGPT", Some("https://nano-gpt.com/balance")),
    Chutes("chutes", "Chutes AI", "Chutes", Some("https://chutes.ai/app")),
    MiniMax("minimax", "MiniMax", "MiniMax", Some("https://platform.minimax.io")),
    Requesty("requesty", "Requesty", "Requesty", Some("https://app.requesty.ai/billing")),
    Hyperbolic("hyperbolic", "Hyperbolic", "Hyperbolic", Some("https://app.hyperbolic.xyz/billing")),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderStatus {
    Connected,
    RateLimited,
    Expired,
    Stale,
    NotDetected,
    Error,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UsageBar {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_seconds: Option<i64>,
    /// Human-readable metric name, e.g. "5h Session", "7d Weekly", "Claude Pool".
    pub label: String,
    /// Percentage used in [0.0, 100.0].
    pub used_percent: f64,
    /// Optional quota reset timestamp (UTC).
    pub resets_at: Option<DateTime<Utc>>,
    /// Optional right-aligned detail, e.g. "12 / 200" or "$79.40 left".
    pub detail: Option<String>,
}

impl UsageBar {
    fn window_timing(
        &self,
        provider: ProviderId,
        now: DateTime<Utc>,
    ) -> Option<(chrono::Duration, chrono::Duration)> {
        let remaining = self.resets_at?.signed_duration_since(now);
        if remaining <= chrono::Duration::zero() || !self.used_percent.is_finite() {
            return None;
        }
        let duration = if let Some(seconds) = self.window_seconds {
            chrono::Duration::try_seconds(seconds)?
        } else {
            // Older snapshots lack explicit window metadata. Only trust known quota labels.
            let label = self.label.split(" #").next()?.trim();
            let label = label.rsplit(" · ").next()?;
            let eq = |s: &str| label.eq_ignore_ascii_case(s);
            let hours = match provider {
                ProviderId::Claude
                | ProviderId::Codex
                | ProviderId::Antigravity
                | ProviderId::Zai
                    if eq("5h")
                        || eq("5h tokens")
                        || eq("5h session")
                        || eq("5-hour")
                        || eq("session") =>
                {
                    5
                }
                ProviderId::Claude
                | ProviderId::Codex
                | ProviderId::Antigravity
                | ProviderId::Zai
                    if eq("7d")
                        || eq("7-day")
                        || eq("weekly")
                        || eq("weekly tokens")
                        || eq("7d weekly")
                        || eq("7d opus")
                        || eq("7d sonnet") =>
                {
                    168
                }
                ProviderId::Claude if eq("opus") || eq("sonnet") => 168,
                ProviderId::Codex if eq("30d") || eq("30d window") => 720,
                ProviderId::Synthetic if eq("subscription") => 5,
                ProviderId::Copilot
                    if eq("premium") || eq("chat") || eq("completions") =>
                {
                    let end = self.resets_at?;
                    (end - end.checked_sub_months(chrono::Months::new(1))?).num_hours()
                }
                _ => return None,
            };
            chrono::Duration::hours(hours)
        };
        (remaining <= duration).then_some((duration, remaining))
    }

    pub fn projected_exhaustion_secs(
        &self,
        provider: ProviderId,
        now: DateTime<Utc>,
    ) -> Option<i64> {
        let (duration, remaining) = self.window_timing(provider, now)?;
        let elapsed = duration - remaining;
        let used = self.used_percent;
        if used <= 0.0 || used >= 100.0 || elapsed.num_seconds() < 300 {
            return None;
        }
        let rate = used / elapsed.as_seconds_f64();
        let eta = ((100.0 - used) / rate).round() as i64;
        (eta > 0 && eta < remaining.num_seconds()).then_some(eta)
    }

    pub fn pace_label(&self, provider: ProviderId, now: DateTime<Utc>) -> Option<String> {
        let secs = self.projected_exhaustion_secs(provider, now)?;
        let minutes = (secs.saturating_add(30) / 60).max(1);
        let hours = minutes / 60;
        let days = hours / 24;
        Some(if days > 0 {
            let rem_h = hours % 24;
            if rem_h > 0 {
                format!("~{days}d {rem_h}h at pace")
            } else {
                format!("~{days}d at pace")
            }
        } else if hours > 0 {
            let rem_m = minutes % 60;
            if rem_m > 0 {
                format!("~{hours}h {rem_m}m at pace")
            } else {
                format!("~{hours}h at pace")
            }
        } else {
            format!("~{minutes}m at pace")
        })
    }

    pub fn pace_position(
        &self,
        provider: ProviderId,
        now: DateTime<Utc>,
        mode: crate::config::PercentDisplay,
    ) -> Option<f32> {
        let (duration, remaining) = self.window_timing(provider, now)?;
        let fraction_left =
            remaining.num_milliseconds() as f64 / duration.num_milliseconds() as f64;
        let position = match mode {
            crate::config::PercentDisplay::Used => 1.0 - fraction_left,
            crate::config::PercentDisplay::Remaining => fraction_left,
        };
        Some(position.clamp(0.02, 0.98) as f32)
    }

    pub fn remaining_percent(&self) -> f64 {
        if self.used_percent.is_nan() {
            100.0
        } else {
            (100.0 - self.used_percent).clamp(0.0, 100.0)
        }
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct TokenSummary {
    pub today_tokens: u64,
    pub week_tokens: u64,
    #[serde(default)]
    pub month_tokens: u64,
    pub today_sessions: u32,
}

impl TokenSummary {
    pub fn has_any(&self) -> bool {
        self.today_tokens > 0 || self.week_tokens > 0 || self.month_tokens > 0
    }
}

/// Compact stable hash of `ProviderSnapshot::key()` for `Copy` UI actions & animation keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AccountKey(pub u64);

impl AccountKey {
    pub fn from_key(key: &str) -> Self {
        Self(0xcbf29ce484222325).append(key)
    }

    fn append(self, key: &str) -> Self {
        let mut h = self.0;
        for b in key.as_bytes() {
            h ^= u64::from(*b);
            h = h.wrapping_mul(0x100000001b3);
        }
        Self(h)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderSnapshot {
    pub id: ProviderId,
    /// Stable per-account identifier when multiple accounts exist for the same provider.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_id: Option<String>,
    /// Optional short label for tooltips/alerts when multiple accounts exist.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_label: Option<String>,
    /// Display override only. Keep provider identities and persisted probe data intact.
    #[serde(skip)]
    pub nickname: Option<String>,
    /// T3 profile keys merged into this row. Only identifiers are stored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_aliases: Option<Vec<String>>,
    pub name: String,
    pub status: ProviderStatus,
    /// Plan badge text, e.g. "Pro", "Edu", "AI Pro", "Free".
    pub plan: Option<String>,
    /// Optional highlight pill on card header, e.g. "$79.40 credits".
    pub badge: Option<String>,
    /// Ordered quota/usage bars for this provider.
    pub bars: Vec<UsageBar>,
    /// Last 30 local days, oldest first. Kept out of JSON reports and last_good.
    #[serde(skip)]
    pub daily_tokens: Vec<(chrono::NaiveDate, u64)>,
    /// Optional local token telemetry summary.
    pub local_tokens: Option<TokenSummary>,
    /// Short status note or error summary (never contains secrets/tokens).
    pub note: Option<String>,
    pub fetched_at: DateTime<Utc>,
}

impl ProviderSnapshot {
    /// Unique stable key across single- and multi-account providers (e.g. `"claude"` or
    /// `"antigravity:antigravity_work"`).
    pub fn key(&self) -> String {
        match &self.account_id {
            Some(aid) if !aid.is_empty() => format!("{}:{aid}", self.id.as_str()),
            _ => self.id.as_str().to_string(),
        }
    }

    pub fn account_key(&self) -> AccountKey {
        let base = AccountKey::from_key(self.id.as_str());
        match self.account_id.as_deref() {
            Some(id) if !id.is_empty() => base.append(":").append(id),
            _ => base,
        }
    }

    /// Zero-allocation access to the stable key string (uses a stack buffer for `"id:aid"`).
    pub fn with_key<R>(&self, f: impl FnOnce(&str) -> R) -> R {
        let base = self.id.as_str();
        match self.account_id.as_deref() {
            Some(aid) if !aid.is_empty() => {
                let total = base.len() + 1 + aid.len();
                if total <= 128 {
                    let mut buf = [0u8; 128];
                    buf[..base.len()].copy_from_slice(base.as_bytes());
                    buf[base.len()] = b':';
                    buf[base.len() + 1..total].copy_from_slice(aid.as_bytes());
                    // Both `base` and `aid` are valid UTF-8 and `:` is ASCII.
                    let key = unsafe { std::str::from_utf8_unchecked(&buf[..total]) };
                    f(key)
                } else {
                    f(&format!("{base}:{aid}"))
                }
            }
            _ => f(base),
        }
    }

    pub fn in_keys(&self, keys: &std::collections::HashSet<String>) -> bool {
        if keys.is_empty() {
            return false;
        }
        self.with_key(|k| keys.contains(k))
    }

    pub fn display_name(&self) -> &str {
        self.nickname.as_deref().unwrap_or(&self.name)
    }

    /// Label used in alerts and summaries (keeps account distinction clear).
    pub fn alert_label(&self) -> std::borrow::Cow<'_, str> {
        self.nickname
            .as_deref()
            .or(self.account_label.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(std::borrow::Cow::Borrowed)
            .unwrap_or_else(|| std::borrow::Cow::Borrowed(self.id.short_name()))
    }

    /// Compact label for the 127-character Windows tray tooltip.
    pub fn tooltip_label(&self) -> std::borrow::Cow<'_, str> {
        if let Some(name) = &self.nickname {
            return std::borrow::Cow::Borrowed(name.as_str());
        }
        match self
            .account_label
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(lbl) => {
                if let Some(rest) = lbl
                    .strip_prefix("Antigravity ")
                    .or_else(|| lbl.strip_prefix("antigravity "))
                {
                    let trimmed = rest.trim();
                    if trimmed.is_empty() {
                        std::borrow::Cow::Borrowed("AG")
                    } else {
                        std::borrow::Cow::Owned(format!("AG {trimmed}"))
                    }
                } else {
                    std::borrow::Cow::Borrowed(lbl)
                }
            }
            None => std::borrow::Cow::Borrowed(self.id.short_name()),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UsageReport {
    #[serde(skip)]
    pub daily_tokens: Vec<(chrono::NaiveDate, u64)>,
    pub providers: Vec<ProviderSnapshot>,
    pub updated_at: DateTime<Utc>,
}

impl UsageReport {
    pub fn apply_nicknames(&mut self, names: &std::collections::HashMap<String, String>) {
        if names.is_empty() {
            for p in &mut self.providers {
                p.nickname = None;
            }
            return;
        }
        for p in &mut self.providers {
            p.nickname = p.with_key(|k| names.get(k).cloned());
        }
    }

    pub fn empty() -> Self {
        Self {
            daily_tokens: Vec::new(),
            providers: Vec::new(),
            updated_at: Utc::now(),
        }
    }

    #[cfg(test)]
    pub fn live_count(
        &self,
        hidden: &std::collections::HashSet<ProviderId>,
        hidden_accounts: &std::collections::HashSet<String>,
    ) -> usize {
        self.providers
            .iter()
            .filter(|p| {
                !hidden.contains(&p.id)
                    && !p.in_keys(hidden_accounts)
                    && matches!(
                        p.status,
                        ProviderStatus::Connected | ProviderStatus::RateLimited
                    )
            })
            .count()
    }
}

/// Format a reset countdown relative to `now`, e.g. "1h 24m", "6d 8h", "soon", "now".
pub fn format_reset_countdown(resets_at: DateTime<Utc>, now: DateTime<Utc>) -> String {
    let secs = (resets_at - now).num_seconds();
    if secs <= 0 {
        return "now".to_string();
    }
    if secs < 60 {
        return "soon".to_string();
    }
    let mins = secs / 60;
    let hours = mins / 60;
    let days = hours / 24;
    if days > 0 {
        let rem_h = hours % 24;
        if rem_h > 0 {
            format!("{}d {}h", days, rem_h)
        } else {
            format!("{}d", days)
        }
    } else if hours > 0 {
        let rem_m = mins % 60;
        if rem_m > 0 {
            format!("{}h {}m", hours, rem_m)
        } else {
            format!("{}h", hours)
        }
    } else {
        format!("{}m", mins)
    }
}

const PCT_STR: [&str; 101] = [
    "0", "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16",
    "17", "18", "19", "20", "21", "22", "23", "24", "25", "26", "27", "28", "29", "30", "31", "32",
    "33", "34", "35", "36", "37", "38", "39", "40", "41", "42", "43", "44", "45", "46", "47", "48",
    "49", "50", "51", "52", "53", "54", "55", "56", "57", "58", "59", "60", "61", "62", "63", "64",
    "65", "66", "67", "68", "69", "70", "71", "72", "73", "74", "75", "76", "77", "78", "79", "80",
    "81", "82", "83", "84", "85", "86", "87", "88", "89", "90", "91", "92", "93", "94", "95", "96",
    "97", "98", "99", "100",
];

/// Whole percent that never claims "100" or "0" while some quota is still used or left,
/// e.g. 99.6 -> "99", 0.3 -> "<1". Zero heap allocations.
pub fn format_percent(v: f64) -> &'static str {
    if v.is_nan() || v <= 0.0 {
        "0"
    } else if v < 0.5 {
        "<1"
    } else if v >= 100.0 {
        "100"
    } else if v >= 99.5 {
        "99"
    } else {
        PCT_STR[(v.round() as usize).min(99)]
    }
}

/// Local wall-clock time of a reset, e.g. "3:05 PM", "Tue 3:05 PM", "Dec 15".
pub fn format_reset_at(resets_at: DateTime<Utc>, now: DateTime<Utc>) -> String {
    use chrono::Local;
    let at = resets_at.with_timezone(&Local);
    let today = now.with_timezone(&Local).date_naive();
    let days = (at.date_naive() - today).num_days();
    let time = at.format("%-I:%M %p");
    match days {
        0 => format!("today {time}"),
        1 => format!("tomorrow {time}"),
        2..=6 => format!("{} {time}", at.format("%a")),
        _ => at.format("%b %-d").to_string(),
    }
}

/// Format elapsed time since `then`, e.g. "<1m", "12m", "2h 15m", "3d 4h".
pub fn format_elapsed(now: DateTime<Utc>, then: DateTime<Utc>) -> String {
    let secs = (now - then).num_seconds();
    if secs < 60 {
        return "<1m".to_string();
    }
    format_reset_countdown(now, then)
}

/// Format token counts compactly, e.g. "1.4M", "320K", "850".
pub fn format_tokens(count: u64) -> String {
    if count >= 999_950_000 {
        format!("{:.1}B", count as f64 / 1_000_000_000.0)
    } else if count >= 999_950 {
        format!("{:.1}M", count as f64 / 1_000_000.0)
    } else if count >= 1_000 {
        format!("{:.1}K", count as f64 / 1_000.0)
    } else {
        count.to_string()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn format_tokens_rounds_cleanly_at_unit_boundaries() {
        assert_eq!(super::format_tokens(999), "999");
        assert_eq!(super::format_tokens(999_949), "999.9K");
        assert_eq!(super::format_tokens(999_950), "1.0M");
        assert_eq!(super::format_tokens(999_949_999), "999.9M");
        assert_eq!(super::format_tokens(999_950_000), "1.0B");
    }

    #[test]
    fn exhaustion_requires_a_real_window_and_strictly_beats_reset() {
        use chrono::Duration;
        use ProviderId::*;
        let now = Utc::now();
        let mut bar = UsageBar {
            window_seconds: None,
            label: "5h".into(),
            used_percent: 50.0,
            resets_at: Some(now + Duration::hours(4)),
            detail: None,
        };
        assert_eq!(bar.projected_exhaustion_secs(Codex, now), Some(3600));
        for pct in [0., -1., 10., 20., 100., 101., f64::NAN, f64::INFINITY] {
            bar.used_percent = pct;
            assert_eq!(bar.projected_exhaustion_secs(Codex, now), None);
        }
        bar.used_percent = 50.;
        for left in [None, Some(-1), Some(0), Some(17_701), Some(18_001)] {
            bar.resets_at = left.map(|s| now + Duration::seconds(s));
            assert_eq!(bar.projected_exhaustion_secs(Codex, now), None);
        }
        bar.resets_at = Some(now + Duration::seconds(17_700));
        assert_eq!(bar.projected_exhaustion_secs(Codex, now), Some(300));
        bar.label = "Credits".into();
        assert_eq!(bar.projected_exhaustion_secs(OpenRouter, now), None);
        bar.label = "Custom".into();
        bar.window_seconds = Some(18_300);
        assert_eq!(bar.projected_exhaustion_secs(MiniMax, now), Some(600));
        bar.window_seconds = None;
        bar.label = "Weekly".into();
        bar.resets_at = Some(now + Duration::days(6));
        assert_eq!(bar.projected_exhaustion_secs(Claude, now), Some(86_400));
        bar.label = "Premium".into();
        let end = "2028-03-01T00:00:00Z".parse().unwrap();
        bar.resets_at = Some(end);
        assert_eq!(
            bar.projected_exhaustion_secs(Copilot, end - Duration::days(28)),
            Some(86_400)
        );
    }

    #[test]
    fn pace_tracks_window_direction_bounds_and_invalid_inputs() {
        use crate::config::PercentDisplay::{Remaining, Used};
        let now = Utc::now();
        let mut bar = UsageBar {
            window_seconds: None,
            label: String::new(),
            used_percent: 55.0,
            resets_at: None,
            detail: None,
        };
        use ProviderId::*;
        for (provider, label, hours) in [
            (Zai, "5h Tokens", 5),
            (Claude, "5-Hour", 5),
            (Codex, "Session", 5),
            (Claude, "7d Opus", 168),
            (Antigravity, "Gemini · Weekly", 168),
            (Codex, "30d", 720),
            (Claude, "7-Day", 168),
            (Claude, "Sonnet", 168),
            (Synthetic, "Subscription", 5),
        ] {
            bar.label = label.into();
            bar.resets_at = Some(now + chrono::Duration::minutes(hours * 45));
            assert_eq!(bar.pace_position(provider, now, Used), Some(0.25));
            assert_eq!(bar.pace_position(provider, now, Remaining), Some(0.75));
        }
        bar.label = "5h".into();
        bar.resets_at = Some(now + chrono::Duration::seconds(1));
        assert_eq!(bar.pace_position(Codex, now, Used), Some(0.98));
        assert_eq!(bar.pace_position(Codex, now, Remaining), Some(0.02));
        for label in ["Daily", "25h", "biweekly", "Weekly Credits", "Extra Usage", "Monthly", "Credits"] {
            bar.label = label.into();
            assert_eq!(bar.pace_position(Codex, now, Used), None);
        }
        bar.label = "5h".into();
        for reset in [
            None,
            Some(now),
            Some(now - chrono::Duration::seconds(1)),
            Some(DateTime::<Utc>::MAX_UTC),
        ] {
            bar.resets_at = reset;
            assert_eq!(bar.pace_position(Codex, now, Used), None);
        }
        bar.resets_at = Some(now + chrono::Duration::hours(5));
        assert_eq!(bar.pace_position(Codex, now, Used), Some(0.02));
        for pct in [f64::NAN, f64::INFINITY] {
            bar.used_percent = pct;
            assert_eq!(bar.pace_position(Codex, now, Used), None);
        }
    }

    use super::*;

    #[test]
    fn pace_uses_reported_intervals_and_calendar_months_and_ignores_credit_expiries() {
        use crate::config::PercentDisplay::Used;
        let end = "2028-03-01T00:00:00Z".parse::<DateTime<Utc>>().unwrap();
        let mut bar = UsageBar {
            label: "Premium".into(), used_percent: 12.0,
            resets_at: Some(end), detail: None, window_seconds: None,
        };
        let middle = end - chrono::Duration::hours(29 * 12);
        assert_eq!(bar.pace_position(ProviderId::Copilot, middle, Used), Some(0.5));
        bar.label = "Weekly".into();
        assert_eq!(bar.pace_position(ProviderId::Kiro, end - chrono::Duration::hours(2), Used), None);
        bar.window_seconds = Some(90);
        assert_eq!(bar.pace_position(ProviderId::MiniMax, end - chrono::Duration::seconds(45), Used), Some(0.5));
    }

    #[test]
    fn percent_never_rounds_to_full_or_empty() {
        let f: Vec<_> = [0.0, 0.3, 0.6, 42.4, 99.4, 99.6, 100.0, 120.0]
            .into_iter()
            .map(format_percent)
            .collect();
        assert_eq!(f, ["0", "<1", "1", "42", "99", "99", "100", "100"]);
    }

    #[test]
    fn reset_times_read_as_local_wall_clock() {
        use chrono::{Local, TimeZone};
        let now = Local.with_ymd_and_hms(2026, 12, 9, 10, 0, 0).unwrap();
        let at = |d, h, m| {
            Local
                .with_ymd_and_hms(2026, 12, d, h, m, 0)
                .unwrap()
                .with_timezone(&Utc)
        };
        let now = now.with_timezone(&Utc);
        assert_eq!(format_reset_at(at(9, 15, 5), now), "today 3:05 PM");
        assert_eq!(format_reset_at(at(10, 9, 0), now), "tomorrow 9:00 AM");
        assert_eq!(format_reset_at(at(12, 0, 30), now), "Sat 12:30 AM");
        assert_eq!(format_reset_at(at(25, 8, 0), now), "Dec 25");
    }

    #[test]
    fn countdown_and_elapsed_handle_boundaries() {
        let now = Utc::now();
        assert_eq!(
            format_reset_countdown(now - chrono::Duration::seconds(5), now),
            "now"
        );
        assert_eq!(format_reset_countdown(now, now), "now");
        assert_eq!(
            format_reset_countdown(now + chrono::Duration::seconds(30), now),
            "soon"
        );
        assert_eq!(
            format_reset_countdown(now + chrono::Duration::minutes(95), now),
            "1h 35m"
        );
        assert_eq!(
            format_elapsed(now, now - chrono::Duration::seconds(20)),
            "<1m"
        );
        assert_eq!(
            format_elapsed(now, now - chrono::Duration::minutes(1)),
            "1m"
        );
        assert_eq!(
            format_elapsed(now, now + chrono::Duration::seconds(20)),
            "<1m"
        );
        assert_eq!(
            format_elapsed(now, now - chrono::Duration::minutes(125)),
            "2h 5m"
        );
    }

    #[test]
    fn percent_and_remaining_handle_nan_inf_and_half() {
        assert_eq!(format_percent(0.5), "1");
        assert_eq!(format_percent(-0.0), "0");
        assert_eq!(format_percent(-5.0), "0");
        assert_eq!(format_percent(f64::NAN), "0");
        assert_eq!(format_percent(f64::NEG_INFINITY), "0");
        assert_eq!(format_percent(f64::INFINITY), "100");

        let bar = |used_percent| UsageBar {
            window_seconds: None,
            label: "x".into(),
            used_percent,
            resets_at: None,
            detail: None,
        };
        assert_eq!(bar(f64::NAN).remaining_percent(), 100.0);
        assert_eq!(bar(-10.0).remaining_percent(), 100.0);
        assert_eq!(bar(150.0).remaining_percent(), 0.0);
        assert!((bar(99.5).remaining_percent() - 0.5).abs() < 1e-9);
        assert_eq!(format_percent(bar(99.5).remaining_percent()), "1");
    }

    #[test]
    fn snapshot_labels_fall_back_when_blank() {
        let mut s = ProviderSnapshot {
            id: ProviderId::Antigravity,
            account_id: Some("a".into()),
            account_label: Some("   ".into()),
            nickname: None,
            profile_aliases: None,
            name: "Antigravity".into(),
            status: ProviderStatus::Connected,
            plan: None,
            badge: None,
            bars: vec![],
            daily_tokens: Vec::new(),
            local_tokens: None,
            note: None,
            fetched_at: Utc::now(),
        };
        assert_eq!(s.alert_label(), "Antigravity");
        assert_eq!(s.tooltip_label(), "Antigravity");

        s.account_label = Some("Antigravity Work".into());
        assert_eq!(s.tooltip_label(), "AG Work");
        s.account_label = Some("Antigravity ".into());
        assert_eq!(s.tooltip_label(), "Antigravity");
    }
}
