use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderId {
    Claude,
    Codex,
    Antigravity,
    Copilot,
    GeminiCli,
    Kiro,
    Cline,
    MistralVibe,
    #[serde(rename = "opencode")]
    OpenCode,
    Kilo,
}

impl ProviderId {
    pub fn display_name(self) -> &'static str {
        match self {
            ProviderId::Claude => "Claude Code",
            ProviderId::Codex => "Codex",
            ProviderId::Antigravity => "Google Antigravity",
            ProviderId::Copilot => "GitHub Copilot",
            ProviderId::GeminiCli => "Gemini CLI",
            ProviderId::Kiro => "Kiro",
            ProviderId::Cline => "Cline",
            ProviderId::MistralVibe => "Mistral Vibe",
            ProviderId::OpenCode => "OpenCode",
            ProviderId::Kilo => "Kilo",
        }
    }

    pub fn short_name(self) -> &'static str {
        match self {
            ProviderId::Claude => "Claude",
            ProviderId::Codex => "Codex",
            ProviderId::Antigravity => "Antigravity",
            ProviderId::Copilot => "Copilot",
            ProviderId::GeminiCli => "Gemini",
            ProviderId::Kiro => "Kiro",
            ProviderId::Cline => "Cline",
            ProviderId::MistralVibe => "Vibe",
            ProviderId::OpenCode => "OpenCode",
            ProviderId::Kilo => "Kilo",
        }
    }

    pub fn all() -> &'static [ProviderId] {
        &[
            ProviderId::Claude,
            ProviderId::Codex,
            ProviderId::Antigravity,
            ProviderId::Copilot,
            ProviderId::GeminiCli,
            ProviderId::Kiro,
            ProviderId::Cline,
            ProviderId::MistralVibe,
            ProviderId::OpenCode,
            ProviderId::Kilo,
        ]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderStatus {
    Connected,
    RateLimited,
    Stale,
    NotDetected,
    Error,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UsageBar {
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
    pub fn remaining_percent(&self) -> f64 {
        (100.0 - self.used_percent).clamp(0.0, 100.0)
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TokenSummary {
    pub today_tokens: u64,
    pub week_tokens: u64,
    pub today_sessions: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderSnapshot {
    pub id: ProviderId,
    pub name: String,
    pub status: ProviderStatus,
    /// Plan badge text, e.g. "Pro", "Edu", "AI Pro", "Free".
    pub plan: Option<String>,
    /// Optional highlight pill on card header, e.g. "$79.40 credits".
    pub badge: Option<String>,
    /// Ordered quota/usage bars for this provider.
    pub bars: Vec<UsageBar>,
    /// Optional local token telemetry summary.
    pub local_tokens: Option<TokenSummary>,
    /// Short status note or error summary (never contains secrets/tokens).
    pub note: Option<String>,
    pub fetched_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UsageReport {
    pub providers: Vec<ProviderSnapshot>,
    pub updated_at: DateTime<Utc>,
}

impl UsageReport {
    pub fn empty() -> Self {
        Self {
            providers: Vec::new(),
            updated_at: Utc::now(),
        }
    }

    pub fn live_count(&self, hidden: &std::collections::HashSet<ProviderId>) -> usize {
        self.providers
            .iter()
            .filter(|p| {
                !hidden.contains(&p.id)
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
    if count >= 1_000_000_000 {
        format!("{:.1}B", count as f64 / 1_000_000_000.0)
    } else if count >= 1_000_000 {
        format!("{:.1}M", count as f64 / 1_000_000.0)
    } else if count >= 1_000 {
        format!("{:.1}K", count as f64 / 1_000.0)
    } else {
        count.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
