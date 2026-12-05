use crate::types::ProviderId;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;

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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub theme: ThemeMode,
    pub percent_display: PercentDisplay,
    pub refresh_interval_secs: u64,
    pub show_disconnected: bool,
    pub hidden_providers: HashSet<ProviderId>,
    /// Popup position chosen by dragging the header: (left, bottom) in physical pixels.
    #[serde(default)]
    pub popup_pos: Option<(i32, i32)>,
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
        }
    }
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
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = fs::write(&path, json);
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
