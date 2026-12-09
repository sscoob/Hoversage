use crate::types::ProviderId;
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeMode {
    Dark,
    Light,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PercentDisplay {
    Used,
    Remaining,
}

fn deserialize_hidden_providers<'de, D>(deserializer: D) -> Result<HashSet<ProviderId>, D::Error>
where
    D: Deserializer<'de>,
{
    let raw = Vec::<serde_json::Value>::deserialize(deserializer).unwrap_or_default();
    Ok(raw
        .into_iter()
        .filter_map(|v| serde_json::from_value::<ProviderId>(v).ok())
        .collect())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub theme: ThemeMode,
    pub percent_display: PercentDisplay,
    pub refresh_interval_secs: u64,
    pub show_disconnected: bool,
    #[serde(deserialize_with = "deserialize_hidden_providers")]
    pub hidden_providers: HashSet<ProviderId>,
    /// Popup position chosen by dragging the header: (left, bottom) in physical pixels.
    pub popup_pos: Option<(i32, i32)>,
    /// Follow the Windows app theme (`theme` then holds the resolved light/dark mode).
    /// Missing in older configs, where the saved theme was an explicit choice.
    #[serde(default)]
    pub theme_follows_system: bool,
    /// Windows notification when a limit passes 80%, 95%, or runs out.
    #[serde(default = "yes")]
    pub limit_alerts: bool,
}

fn yes() -> bool {
    true
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            theme: ThemeMode::Dark,
            percent_display: PercentDisplay::Used,
            refresh_interval_secs: 120,
            show_disconnected: false,
            hidden_providers: HashSet::new(),
            popup_pos: None,
            theme_follows_system: true,
            limit_alerts: true,
        }
    }
}

/// Write `bytes` to a sibling temp file then rename over `path`, so crashes or
/// concurrent readers/writers never observe a truncated JSON file.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("hoversage");
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = path.with_file_name(format!(".{name}.{}.{seq}.tmp", std::process::id()));
    if let Err(err) = fs::write(&tmp, bytes) {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    if let Err(err) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    Ok(())
}

impl AppConfig {
    pub fn config_path() -> Option<PathBuf> {
        dirs::config_dir().map(|d| d.join("Hoversage").join("config.json"))
    }

    pub fn load() -> Self {
        let Some(path) = Self::config_path() else {
            return Self::default();
        };
        let Ok(raw) = fs::read_to_string(&path) else {
            return Self::default();
        };
        serde_json::from_str(&raw).unwrap_or_default()
    }

    pub fn save(&self) {
        let Some(path) = Self::config_path() else {
            return;
        };
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = write_atomic(&path, json.as_bytes());
        }
    }

    /// Settings cycle: System, Dark, Light.
    pub fn cycle_theme(&mut self, system: ThemeMode) {
        if self.theme_follows_system {
            self.theme_follows_system = false;
            self.theme = ThemeMode::Dark;
        } else if self.theme == ThemeMode::Dark {
            self.theme = ThemeMode::Light;
        } else {
            self.theme_follows_system = true;
            self.theme = system;
        }
    }

    pub fn theme_label(&self) -> &'static str {
        match (self.theme_follows_system, self.theme) {
            (true, _) => "System",
            (false, ThemeMode::Dark) => "Dark",
            (false, ThemeMode::Light) => "Light",
        }
    }

    pub fn cycle_refresh_interval(&mut self) {
        self.refresh_interval_secs = match self.refresh_interval_secs {
            0..=60 => 120,
            61..=120 => 300,
            121..=300 => 600,
            _ => 60,
        };
    }

    pub fn refresh_label(&self) -> &'static str {
        match self.refresh_interval_secs {
            0..=60 => "1m",
            61..=120 => "2m",
            121..=300 => "5m",
            _ => "10m",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_and_future_provider_config_preserves_user_settings() {
        let raw = r#"{
            "theme": "light",
            "hidden_providers": ["claude", "future_provider_v9", "kiro"]
        }"#;
        let cfg: AppConfig = serde_json::from_str(raw).unwrap();
        assert_eq!(cfg.theme, ThemeMode::Light);
        assert_eq!(cfg.refresh_interval_secs, 120);
        assert!(cfg.hidden_providers.contains(&ProviderId::Claude));
        assert!(cfg.hidden_providers.contains(&ProviderId::Kiro));
        assert_eq!(cfg.hidden_providers.len(), 2);
        // An older config's theme was chosen by hand; alerts default on.
        assert!(!cfg.theme_follows_system && cfg.limit_alerts);
        let fresh = AppConfig::default();
        assert!(fresh.theme_follows_system && fresh.limit_alerts);
    }

    #[test]
    fn theme_cycles_system_dark_light() {
        let mut cfg = AppConfig::default();
        assert_eq!(cfg.theme_label(), "System");
        cfg.cycle_theme(ThemeMode::Light);
        assert_eq!((cfg.theme_label(), cfg.theme), ("Dark", ThemeMode::Dark));
        cfg.cycle_theme(ThemeMode::Light);
        assert_eq!(cfg.theme_label(), "Light");
        cfg.cycle_theme(ThemeMode::Light);
        assert_eq!((cfg.theme_label(), cfg.theme), ("System", ThemeMode::Light));
    }

    #[test]
    fn write_atomic_replaces_existing_file() {
        let dir = std::env::temp_dir().join(format!("hs-atomic-{}", std::process::id()));
        let file = dir.join("config.json");
        write_atomic(&file, br#"{"a":1}"#).unwrap();
        write_atomic(&file, br#"{"a":2}"#).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), r#"{"a":2}"#);
        let _ = fs::remove_dir_all(&dir);
    }
}
