use crate::types::ProviderId;
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AlertPreset {
    #[default]
    Standard,
    Early,
    Critical,
    Exhausted,
}

impl AlertPreset {
    pub fn cycle(self) -> Self {
        match self {
            Self::Standard => Self::Early,
            Self::Early => Self::Critical,
            Self::Critical => Self::Exhausted,
            Self::Exhausted => Self::Standard,
        }
    }

    pub fn thresholds(self) -> &'static [f64] {
        match self {
            Self::Standard => &[80.0, 95.0, 100.0],
            Self::Early => &[70.0, 90.0, 100.0],
            Self::Critical => &[90.0, 95.0, 100.0],
            Self::Exhausted => &[100.0],
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Standard => "80 / 95 / 100%",
            Self::Early => "70 / 90 / 100%",
            Self::Critical => "90 / 95 / 100%",
            Self::Exhausted => "100% only",
        }
    }
}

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccentColor {
    #[default]
    Sage,
    Cyan,
    Cobalt,
    Amber,
    Coral,
    Mono,
}

impl AccentColor {
    pub fn cycle(self) -> Self {
        match self {
            Self::Sage => Self::Cyan,
            Self::Cyan => Self::Cobalt,
            Self::Cobalt => Self::Amber,
            Self::Amber => Self::Coral,
            Self::Coral => Self::Mono,
            Self::Mono => Self::Sage,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Sage => "Sage",
            Self::Cyan => "Cyan",
            Self::Cobalt => "Cobalt",
            Self::Amber => "Amber",
            Self::Coral => "Coral",
            Self::Mono => "Mono",
        }
    }

    /// Accent RGB in 0..=255 for dark surfaces and tray/window icons.
    pub const fn icon_rgb(self) -> (f32, f32, f32) {
        match self {
            Self::Sage => (16.0, 232.0, 138.0),
            Self::Cyan => (34.0, 211.0, 238.0),
            Self::Cobalt => (96.0, 165.0, 250.0),
            Self::Amber => (245.0, 158.0, 11.0),
            Self::Coral => (251.0, 113.0, 133.0),
            Self::Mono => (228.0, 228.0, 234.0),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HotkeyPreset {
    #[default]
    CtrlAltH,
    CtrlShiftH,
    AltShiftH,
    CtrlAltU,
    Off,
}

impl HotkeyPreset {
    pub fn cycle(self) -> Self {
        match self {
            Self::CtrlAltH => Self::CtrlShiftH,
            Self::CtrlShiftH => Self::AltShiftH,
            Self::AltShiftH => Self::CtrlAltU,
            Self::CtrlAltU => Self::Off,
            Self::Off => Self::CtrlAltH,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::CtrlAltH => "Ctrl+Alt+H",
            Self::CtrlShiftH => "Ctrl+Shift+H",
            Self::AltShiftH => "Alt+Shift+H",
            Self::CtrlAltU => "Ctrl+Alt+U",
            Self::Off => "Off",
        }
    }

    /// Win32 `(modifiers, vk)` pair for `RegisterHotKey`, or `None` when `Off`.
    pub fn win32_combo(self) -> Option<(u32, u32)> {
        use windows::Win32::UI::Input::KeyboardAndMouse::{MOD_ALT, MOD_CONTROL, MOD_SHIFT};
        match self {
            Self::CtrlAltH => Some((MOD_CONTROL.0 | MOD_ALT.0, u32::from(b'H'))),
            Self::CtrlShiftH => Some((MOD_CONTROL.0 | MOD_SHIFT.0, u32::from(b'H'))),
            Self::AltShiftH => Some((MOD_ALT.0 | MOD_SHIFT.0, u32::from(b'H'))),
            Self::CtrlAltU => Some((MOD_CONTROL.0 | MOD_ALT.0, u32::from(b'U'))),
            Self::Off => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SortOrder {
    #[default]
    Default,
    Tightest,
    SoonestReset,
    MostTokens,
}

impl SortOrder {
    pub fn cycle(self) -> Self {
        match self {
            Self::Default => Self::Tightest,
            Self::Tightest => Self::SoonestReset,
            Self::SoonestReset => Self::MostTokens,
            Self::MostTokens => Self::Default,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Default => "Default",
            Self::Tightest => "Tightest",
            Self::SoonestReset => "Soonest",
            Self::MostTokens => "Tokens",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TokenPeriod {
    #[default]
    Today,
    Week,
    Month,
}

impl TokenPeriod {
    pub fn cycle(self) -> Self {
        match self {
            Self::Today => Self::Week,
            Self::Week => Self::Month,
            Self::Month => Self::Today,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Today => "Today",
            Self::Week => "7d",
            Self::Month => "30d",
        }
    }
}

fn deserialize_provider_set<'de, D>(deserializer: D) -> Result<HashSet<ProviderId>, D::Error>
where
    D: Deserializer<'de>,
{
    // Fast zero-DOM visitor: decodes known string IDs, skips unknown entries, and cleanly consumes
    // non-array JSON values (null/string/object/number/bool) without leaving tokens in the stream.
    struct FastProviderVisitor;
    impl<'de> serde::de::Visitor<'de> for FastProviderVisitor {
        type Value = HashSet<ProviderId>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("a list of provider identifiers")
        }
        fn visit_seq<A: serde::de::SeqAccess<'de>>(
            self,
            mut seq: A,
        ) -> Result<Self::Value, A::Error> {
            #[derive(Deserialize)]
            #[serde(untagged)]
            enum Entry {
                Known(ProviderId),
                Other(serde::de::IgnoredAny),
            }
            let mut out = HashSet::new();
            while let Some(item) = seq.next_element::<Entry>()? {
                if let Entry::Known(id) = item {
                    out.insert(id);
                }
            }
            Ok(out)
        }
        fn visit_unit<E: serde::de::Error>(self) -> Result<Self::Value, E> {
            Ok(HashSet::new())
        }
        fn visit_none<E: serde::de::Error>(self) -> Result<Self::Value, E> {
            Ok(HashSet::new())
        }
        fn visit_bool<E: serde::de::Error>(self, _: bool) -> Result<Self::Value, E> {
            Ok(HashSet::new())
        }
        fn visit_i64<E: serde::de::Error>(self, _: i64) -> Result<Self::Value, E> {
            Ok(HashSet::new())
        }
        fn visit_u64<E: serde::de::Error>(self, _: u64) -> Result<Self::Value, E> {
            Ok(HashSet::new())
        }
        fn visit_f64<E: serde::de::Error>(self, _: f64) -> Result<Self::Value, E> {
            Ok(HashSet::new())
        }
        fn visit_str<E: serde::de::Error>(self, _: &str) -> Result<Self::Value, E> {
            Ok(HashSet::new())
        }
        fn visit_map<A: serde::de::MapAccess<'de>>(
            self,
            mut map: A,
        ) -> Result<Self::Value, A::Error> {
            while map
                .next_entry::<serde::de::IgnoredAny, serde::de::IgnoredAny>()?
                .is_some()
            {}
            Ok(HashSet::new())
        }
    }
    deserializer.deserialize_any(FastProviderVisitor)
}

pub const NICKNAME_LIMIT: usize = 40;

fn clean_nickname(name: &str) -> String {
    let mut name: String = name
        .chars()
        .filter(|c| !c.is_control())
        .skip_while(|c| c.is_whitespace())
        .take(NICKNAME_LIMIT)
        .collect();
    name.truncate(name.trim_end().len());
    name
}

fn default_opacity() -> u8 {
    100
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub theme: ThemeMode,
    pub percent_display: PercentDisplay,
    pub refresh_interval_secs: u64,
    pub show_disconnected: bool,
    #[serde(deserialize_with = "deserialize_provider_set")]
    pub hidden_providers: HashSet<ProviderId>,
    /// Window anchor (left, bottom) in physical pixels.
    pub popup_pos: Option<(i32, i32)>,
    /// Keep a top dock fixed while auto-fit changes the height.
    pub popup_docked_top: bool,
    /// Follow the Windows app theme (`theme` then holds the resolved light/dark mode).
    /// Missing in older configs, where the saved theme was an explicit choice.
    #[serde(default)]
    pub theme_follows_system: bool,
    /// Windows notification when a limit crosses a selected threshold.
    #[serde(default = "default_true")]
    pub limit_alerts: bool,
    #[serde(default)]
    pub alert_sound: bool,
    #[serde(default)]
    pub alert_preset: AlertPreset,
    /// Keep the Hoversage window floating above other windows.
    #[serde(default)]
    pub always_on_top: bool,
    /// When false (default), Hoversage behaves like a real desktop app and stays open when
    /// clicking elsewhere. When true, it auto-hides to tray on focus loss like a classic flyout.
    #[serde(default)]
    pub auto_hide_on_blur: bool,
    /// Dense card layout so more providers fit without scrolling.
    #[serde(default)]
    pub compact_mode: bool,
    #[serde(default = "default_true")]
    pub show_provider_icons: bool,
    #[serde(default)]
    pub pinned_accounts: HashSet<String>,
    #[serde(default)]
    pub account_nicknames: HashMap<String, String>,
    /// Card ordering on the dashboard.
    #[serde(default)]
    pub sort_order: SortOrder,
    /// Single accent color on top of the monochrome palette.
    #[serde(default)]
    pub accent: AccentColor,
    /// Window opacity percentage (75, 85, 92, or 100). Snaps to 100% while hovered.
    #[serde(default = "default_opacity")]
    pub window_opacity: u8,
    /// Register global toggle hotkey (kept in sync with `hotkey_preset` for legacy configs).
    #[serde(default = "default_true")]
    pub global_hotkey: bool,
    /// Global hotkey preset to toggle Hoversage from anywhere.
    #[serde(default)]
    pub hotkey_preset: HotkeyPreset,
    /// Per-account hide list (keyed by `ProviderSnapshot::key()`) for multi-account providers.
    #[serde(default)]
    pub hidden_accounts: HashSet<String>,
    /// Alias keys recorded when an account is hidden, independent of usage cache expiry.
    pub hidden_profile_aliases: HashMap<String, Vec<String>>,
    /// Cards collapsed to a single summary row on the dashboard (keyed by `ProviderSnapshot::key()`).
    #[serde(default)]
    pub collapsed_providers: HashSet<String>,
    /// Optional user-resized window height in DIPs (double-click header to reset).
    #[serde(default)]
    pub custom_height_dip: Option<f32>,
    /// Show aggregated Total Tokens summary card at top of dashboard.
    #[serde(default = "default_true")]
    pub show_total_tokens: bool,
    /// Active token time window (Today / 7d / 30d) for total & per-provider readouts.
    #[serde(default)]
    pub token_period: TokenPeriod,
    /// Subtle living animations (breathing dots, gauge aura, periodic bar sheen) while open.
    #[serde(default = "default_true")]
    pub ambient_motion: bool,
}

fn default_true() -> bool {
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
            popup_docked_top: false,
            theme_follows_system: true,
            limit_alerts: true,
            alert_sound: false,
            alert_preset: AlertPreset::default(),
            always_on_top: false,
            auto_hide_on_blur: false,
            compact_mode: false,
            show_provider_icons: true,
            pinned_accounts: HashSet::new(),
            account_nicknames: HashMap::new(),
            sort_order: SortOrder::Default,
            accent: AccentColor::Sage,
            window_opacity: 100,
            global_hotkey: true,
            hotkey_preset: HotkeyPreset::CtrlAltH,
            hidden_accounts: HashSet::new(),
            hidden_profile_aliases: HashMap::new(),
            collapsed_providers: HashSet::new(),
            custom_height_dip: None,
            show_total_tokens: true,
            token_period: TokenPeriod::Today,
            ambient_motion: true,
        }
    }
}

/// Write `bytes` to a sibling temp file then rename over `path`, retrying briefly on transient
/// Windows Defender / indexer locks so concurrent readers never observe a truncated JSON file.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    static SEQ: AtomicU64 = AtomicU64::new(0);
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)?;
    }
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("hoversage");
    let pid = std::process::id();
    let (tmp, mut file) = {
        let mut created = None;
        for _ in 0..8 {
            let seq = SEQ.fetch_add(1, Ordering::Relaxed);
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.subsec_nanos());
            let candidate = path.with_file_name(format!(".{name}.{pid}.{seq}.{nanos:08x}.tmp"));
            match fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&candidate)
            {
                Ok(f) => {
                    created = Some((candidate, f));
                    break;
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
        created.ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                "Could not create unique temporary file",
            )
        })?
    };
    let write_res = (|| -> std::io::Result<()> {
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        Ok(())
    })();
    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    let mut last_err = None;
    for attempt in 0..4 {
        match fs::rename(&tmp, path) {
            Ok(()) => return Ok(()),
            Err(err) => {
                last_err = Some(err);
                if attempt < 3 {
                    std::thread::sleep(std::time::Duration::from_millis(15 * (attempt + 1)));
                }
            }
        }
    }
    let _ = fs::remove_file(&tmp);
    Err(last_err.unwrap())
}

impl AppConfig {
    pub fn set_account_nickname(&mut self, key: &str, name: &str) -> Option<String> {
        let name = clean_nickname(name);
        if key.trim().is_empty() || name.is_empty() {
            self.account_nicknames.remove(key);
            return None;
        }
        self.account_nicknames.insert(key.to_owned(), name.clone());
        Some(name)
    }

    pub fn toggle_pinned_account(&mut self, key: &str) -> bool {
        if self.pinned_accounts.remove(key) {
            false
        } else {
            self.pinned_accounts.insert(key.to_owned())
        }
    }

    pub fn hide_account(&mut self, row: &crate::types::ProviderSnapshot) {
        let key = row.key();
        self.hidden_accounts.insert(key.clone());
        if let Some(aliases) = &row.profile_aliases {
            self.hidden_profile_aliases.insert(key, aliases.clone());
        }
    }

    pub fn show_account(&mut self, key: &str) -> bool {
        self.hidden_profile_aliases.remove(key);
        self.hidden_accounts.remove(key)
    }

    pub fn config_path() -> Option<PathBuf> {
        static PATH: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
        PATH.get_or_init(|| {
            crate::win_util::config_dir().map(|d| d.join("Hoversage").join("config.json"))
        })
        .clone()
    }

    pub fn load() -> Self {
        const MAX_CONFIG_BYTES: u64 = 1024 * 1024;
        let Some(path) = Self::config_path() else {
            return Self::default();
        };
        if fs::metadata(&path).map_or(true, |m| m.len() > MAX_CONFIG_BYTES) {
            return Self::default();
        }
        let Ok(raw) = fs::read_to_string(&path) else {
            return Self::default();
        };
        Self::from_json_str(&raw)
    }

    pub(crate) fn from_json_str(raw: &str) -> Self {
        let raw = raw.strip_prefix('\u{feff}').unwrap_or(raw);
        let mut cfg = if let Ok(mut parsed) = serde_json::from_str::<Self>(raw) {
            // Fast path succeeded with zero Value DOM allocation. Only inspect legacy hotkey keys
            // if `global_hotkey` and `hotkey_preset` disagree (legacy config migration).
            if parsed.global_hotkey != (parsed.hotkey_preset != HotkeyPreset::Off) {
                if let Ok(serde_json::Value::Object(map)) = serde_json::from_str::<serde_json::Value>(raw) {
                    let has_preset = map.contains_key("hotkey_preset");
                    let has_legacy = map.contains_key("global_hotkey");
                    if !has_preset && !parsed.global_hotkey {
                        parsed.hotkey_preset = HotkeyPreset::Off;
                    } else if has_preset && !has_legacy {
                        parsed.global_hotkey = parsed.hotkey_preset != HotkeyPreset::Off;
                    }
                }
            }
            parsed
        } else if let Ok(serde_json::Value::Object(map)) =
            serde_json::from_str::<serde_json::Value>(raw)
        {
            let mut has_preset = map.contains_key("hotkey_preset");
            let mut has_legacy = map.contains_key("global_hotkey");
            let mut parsed = Self::recover_partial_map(map, &mut has_preset, &mut has_legacy)
                .unwrap_or_default();
            if !has_preset && !parsed.global_hotkey {
                parsed.hotkey_preset = HotkeyPreset::Off;
            } else if has_preset && !has_legacy {
                parsed.global_hotkey = parsed.hotkey_preset != HotkeyPreset::Off;
            }
            parsed
        } else {
            Self::default()
        };
        cfg.sanitize();
        cfg
    }

    /// When one field in a saved JSON object is invalid (e.g. an unknown future enum variant),
    /// keep every valid field instead of resetting the entire config to defaults.
    fn recover_partial_map(
        mut map: serde_json::Map<String, serde_json::Value>,
        has_preset: &mut bool,
        has_legacy: &mut bool,
    ) -> Option<Self> {
        map.retain(|k, v| {
            let mut single = serde_json::Map::new();
            single.insert(k.clone(), v.clone());
            serde_json::from_value::<Self>(serde_json::Value::Object(single)).is_ok()
        });
        *has_preset = map.contains_key("hotkey_preset");
        *has_legacy = map.contains_key("global_hotkey");
        serde_json::from_value(serde_json::Value::Object(map)).ok()
    }

    fn sanitize(&mut self) {
        self.refresh_interval_secs = if self.refresh_interval_secs == 0 {
            120
        } else {
            self.refresh_interval_secs.clamp(30, 3600)
        };
        self.window_opacity = normalize_opacity(self.window_opacity);
        self.custom_height_dip = self
            .custom_height_dip
            .filter(|h| h.is_finite())
            .map(|h| h.clamp(240.0, 720.0));
        self.hidden_accounts.retain(|k| !k.trim().is_empty());
        self.pinned_accounts.retain(|k| !k.trim().is_empty());
        self.account_nicknames.retain(|key, value| {
            *value = clean_nickname(value);
            !key.trim().is_empty() && !value.is_empty()
        });
        self.collapsed_providers.retain(|k| !k.trim().is_empty());
        self.hidden_profile_aliases.retain(|k, aliases| {
            aliases.retain(|a| !a.trim().is_empty());
            !k.trim().is_empty()
        });
    }

    pub fn save(&self) -> bool {
        let Some(path) = Self::config_path() else {
            return false;
        };
        let Ok(bytes) = serde_json::to_vec_pretty(self) else {
            return false;
        };
        if let Some(mailbox) = ASYNC_SAVE_MAILBOX.get().and_then(Option::as_ref) {
            let mut guard = mailbox.0.lock().unwrap_or_else(|e| e.into_inner());
            let prev_pending = guard.pending.take();
            while guard.writing {
                guard = mailbox.1.wait(guard).unwrap_or_else(|e| e.into_inner());
            }
            guard.writing = true;
            drop(guard);
            let ok = write_atomic(&path, &bytes).is_ok();
            let mut guard = mailbox.0.lock().unwrap_or_else(|e| e.into_inner());
            guard.writing = false;
            if !ok && guard.pending.is_none() {
                guard.pending = prev_pending;
            }
            mailbox.1.notify_all();
            return ok;
        }
        write_atomic(&path, &bytes).is_ok()
    }

    /// Offload non-blocking config persistence to a single coalescing background writer thread
    /// so interactive toggles, opacity steps, and window drags never stall the Win32 UI thread.
    pub fn save_async(&self) {
        let Some(path) = Self::config_path() else {
            return;
        };
        let Ok(bytes) = serde_json::to_vec_pretty(self) else {
            return;
        };
        let Some(mailbox) = async_save_mailbox() else {
            let _ = write_atomic(&path, &bytes);
            return;
        };
        let mut guard = mailbox.0.lock().unwrap_or_else(|e| e.into_inner());
        guard.pending = Some((path, bytes));
        mailbox.1.notify_all();
    }

    /// Synchronously drain any pending async config write (called on WM_DESTROY / WM_ENDSESSION).
    pub fn flush_pending_saves() {
        let Some(mailbox) = ASYNC_SAVE_MAILBOX.get().and_then(Option::as_ref) else {
            return;
        };
        let mut guard = mailbox.0.lock().unwrap_or_else(|e| e.into_inner());
        while guard.pending.is_some() || guard.writing {
            guard = mailbox.1.wait(guard).unwrap_or_else(|e| e.into_inner());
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

    pub fn cycle_opacity(&mut self) {
        self.window_opacity = match normalize_opacity(self.window_opacity) {
            100 => 92,
            92 => 85,
            85 => 75,
            _ => 100,
        };
    }

    pub fn step_opacity(&mut self, brighter: bool) {
        const LEVELS: [u8; 4] = [75, 85, 92, 100];
        let cur = normalize_opacity(self.window_opacity);
        let idx = LEVELS.iter().position(|&v| v == cur).unwrap_or(3);
        let next = if brighter {
            (idx + 1).min(LEVELS.len() - 1)
        } else {
            idx.saturating_sub(1)
        };
        self.window_opacity = LEVELS[next];
    }

    pub fn opacity_label(&self) -> &'static str {
        match normalize_opacity(self.window_opacity) {
            75 => "75%",
            85 => "85%",
            92 => "92%",
            _ => "100%",
        }
    }

    pub fn effective_hotkey_preset(&self) -> HotkeyPreset {
        if self.global_hotkey {
            self.hotkey_preset
        } else {
            HotkeyPreset::Off
        }
    }

    pub fn set_hotkey_preset(&mut self, preset: HotkeyPreset) {
        self.hotkey_preset = preset;
        self.global_hotkey = preset != HotkeyPreset::Off;
    }

    pub fn cycle_hotkey_preset(&mut self) -> HotkeyPreset {
        let next = self.effective_hotkey_preset().cycle();
        self.set_hotkey_preset(next);
        next
    }
    pub fn is_snapshot_hidden(&self, p: &crate::types::ProviderSnapshot) -> bool {
        self.hidden_providers.contains(&p.id) || p.in_keys(&self.hidden_accounts)
    }

    pub fn is_snapshot_collapsed(&self, p: &crate::types::ProviderSnapshot) -> bool {
        p.in_keys(&self.collapsed_providers)
    }
}

pub fn normalize_opacity(v: u8) -> u8 {
    match v {
        0..=79 => 75,
        80..=88 => 85,
        89..=96 => 92,
        _ => 100,
    }
}

struct AsyncSaveState {
    pending: Option<(PathBuf, Vec<u8>)>,
    writing: bool,
}

type SaveMailbox = std::sync::Arc<(std::sync::Mutex<AsyncSaveState>, std::sync::Condvar)>;

static ASYNC_SAVE_MAILBOX: std::sync::OnceLock<Option<SaveMailbox>> = std::sync::OnceLock::new();

fn async_save_mailbox() -> Option<&'static SaveMailbox> {
    ASYNC_SAVE_MAILBOX
        .get_or_init(|| {
            let pair: SaveMailbox = std::sync::Arc::new((
                std::sync::Mutex::new(AsyncSaveState {
                    pending: None,
                    writing: false,
                }),
                std::sync::Condvar::new(),
            ));
            let worker_pair = std::sync::Arc::clone(&pair);
            std::thread::Builder::new()
                .name("hs-cfg-save".into())
                .spawn(move || loop {
                    let job = {
                        let mut guard = worker_pair.0.lock().unwrap_or_else(|e| e.into_inner());
                        while guard.pending.is_none() || guard.writing {
                            guard = worker_pair.1.wait(guard).unwrap_or_else(|e| e.into_inner());
                        }
                        guard.writing = true;
                        guard.pending.take()
                    };
                    if let Some((path, bytes)) = job {
                        let _ = write_atomic(&path, &bytes);
                    }
                    let mut guard = worker_pair.0.lock().unwrap_or_else(|e| e.into_inner());
                    guard.writing = false;
                    worker_pair.1.notify_all();
                })
                .ok()
                .map(|_| pair)
        })
        .as_ref()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nicknames_and_alert_sound_load_cleanly_and_round_trip() {
        // UTF-8 BOM and non-sequence hidden_providers must parse cleanly on the fast path.
        let bom_cfg =
            AppConfig::from_json_str("\u{feff}{\"hidden_providers\":null,\"theme\":\"light\"}");
        assert_eq!(bom_cfg.theme, ThemeMode::Light);
        assert!(bom_cfg.hidden_providers.is_empty());

        let mut cfg = AppConfig::from_json_str(
            r#"{"account_nicknames":{"a":"\n My\tDesk  ","b":"\u0000 "," ":"bad"}}"#,
        );
        assert!(!cfg.alert_sound);
        assert_eq!(cfg.account_nicknames.len(), 1);
        assert_eq!(cfg.account_nicknames["a"], "MyDesk");
        assert_eq!(cfg.set_account_nickname(" ", "test"), None);
        let long = "🌙".repeat(44);
        let capped = "🌙".repeat(40);
        assert_eq!(cfg.set_account_nickname("a", &long), Some(capped.clone()));
        cfg.alert_sound = true;
        cfg.account_nicknames.insert("b".into(), long);
        let mut restored = AppConfig::from_json_str(&serde_json::to_string(&cfg).unwrap());
        assert!(restored.alert_sound);
        assert_eq!(restored.account_nicknames["b"], capped);
        assert_eq!(restored.account_nicknames["a"], capped);
        assert_eq!(restored.set_account_nickname("a", " \n\t "), None);
        assert!(!restored.account_nicknames.contains_key("a"));
        assert_eq!(
            restored.set_account_nickname("b", "  Hi\r! "),
            Some("Hi!".into())
        );
        assert_eq!(restored.set_account_nickname("b", ""), None);
        assert!(restored.account_nicknames.is_empty());
    }

    #[test]
    fn provider_header_preferences_round_trip() {
        for mut cfg in [AppConfig::default(), AppConfig::from_json_str("{}")] {
            assert!(cfg.show_provider_icons);
            assert!(cfg.pinned_accounts.is_empty());
            cfg.show_provider_icons = false;
            assert!(cfg.toggle_pinned_account("codex:work"));
            let mut restored = AppConfig::from_json_str(&serde_json::to_string(&cfg).unwrap());
            assert!(!restored.show_provider_icons);
            assert!(!restored.toggle_pinned_account("codex:work"));
            assert!(restored.pinned_accounts.is_empty());
        }
    }

    #[test]
    fn docked_top_and_negative_monitor_anchor_round_trip() {
        let mut cfg: AppConfig = serde_json::from_str(r#"{"popup_pos":[-1830,521]}"#).unwrap();
        assert!(!cfg.popup_docked_top);
        cfg.popup_docked_top = true;
        let saved: AppConfig = serde_json::from_slice(&serde_json::to_vec(&cfg).unwrap()).unwrap();
        assert_eq!(saved.popup_pos, Some((-1830, 521)));
        assert!(saved.popup_docked_top);
    }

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
        // An older config's theme was chosen by hand; alerts & desktop-app defaults apply.
        assert!(!cfg.theme_follows_system && cfg.limit_alerts);
        assert!(!cfg.auto_hide_on_blur && !cfg.always_on_top && !cfg.compact_mode);
        assert_eq!(cfg.accent, AccentColor::Sage);
        assert_eq!(cfg.window_opacity, 100);
        let fresh = AppConfig::default();
        assert!(fresh.theme_follows_system && fresh.limit_alerts && fresh.global_hotkey);
    }

    #[test]
    fn alert_presets_round_trip_and_cycle() {
        let mut preset = AppConfig::default().alert_preset;
        for (name, levels, label) in [
            ("standard", &[80., 95., 100.][..], "80 / 95 / 100%"),
            ("early", &[70., 90., 100.], "70 / 90 / 100%"),
            ("critical", &[90., 95., 100.], "90 / 95 / 100%"),
            ("exhausted", &[100.], "100% only"),
        ] {
            let value = serde_json::to_value(preset).unwrap();
            assert_eq!(value, name);
            assert_eq!(
                serde_json::from_value::<AlertPreset>(value).unwrap(),
                preset
            );
            assert_eq!(preset.thresholds(), levels);
            assert_eq!(preset.label(), label);
            preset = preset.cycle();
        }
        assert_eq!(preset, AlertPreset::Standard);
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
    fn accent_sort_and_opacity_cycle_cleanly() {
        let mut cfg = AppConfig::default();
        assert_eq!(cfg.accent.label(), "Sage");
        cfg.accent = cfg.accent.cycle();
        assert_eq!(cfg.accent, AccentColor::Cyan);
        cfg.sort_order = cfg.sort_order.cycle();
        assert_eq!(cfg.sort_order, SortOrder::Tightest);
        cfg.sort_order = cfg.sort_order.cycle();
        assert_eq!(cfg.sort_order, SortOrder::SoonestReset);
        cfg.sort_order = cfg.sort_order.cycle();
        assert_eq!(cfg.sort_order, SortOrder::MostTokens);
        assert_eq!(cfg.sort_order.label(), "Tokens");
        cfg.sort_order = cfg.sort_order.cycle();
        assert_eq!(cfg.sort_order, SortOrder::Default);

        assert_eq!(cfg.window_opacity, 100);
        cfg.cycle_opacity();
        assert_eq!(cfg.window_opacity, 92);
        cfg.step_opacity(false);
        assert_eq!(cfg.window_opacity, 85);
        cfg.step_opacity(true);
        assert_eq!(cfg.window_opacity, 92);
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

    #[test]
    fn corrupted_or_out_of_range_fields_recover_and_clamp() {
        let raw = r#"{
            "theme": "light",
            "sort_order": "future_sort_v9",
            "refresh_interval_secs": 99999,
            "window_opacity": 12,
            "custom_height_dip": 9999.0,
            "hidden_accounts": ["", "  ", "claude:work"],
            "pinned_accounts": ["", "  ", "claude:work"],
            "hidden_profile_aliases": {"claude": ["", "claude:copy"], "": ["bad"], "codex": []}
        }"#;
        let cfg = AppConfig::from_json_str(raw);
        assert_eq!(cfg.theme, ThemeMode::Light);
        assert_eq!(cfg.sort_order, SortOrder::Default);
        assert_eq!(cfg.refresh_interval_secs, 3600);
        assert_eq!(cfg.window_opacity, 75);
        assert_eq!(cfg.custom_height_dip, Some(720.0));
        assert_eq!(cfg.hidden_accounts, HashSet::from(["claude:work".into()]));
        assert_eq!(cfg.pinned_accounts, cfg.hidden_accounts);
        assert_eq!(cfg.hidden_profile_aliases["claude"], ["claude:copy"]);
        // Empty alias list is preserved because t3::account_targets uses contains_key.
        assert!(cfg.hidden_profile_aliases.contains_key("codex"));
        assert!(!cfg.hidden_profile_aliases.contains_key(""));

        let garbage = AppConfig::from_json_str("{not valid json");
        assert!(garbage.theme_follows_system);
        assert_eq!(garbage.refresh_interval_secs, 120);
    }

    #[test]
    fn hotkey_preset_cycle_labels_serde_and_win32_combo() {
        use windows::Win32::UI::Input::KeyboardAndMouse::{MOD_ALT, MOD_CONTROL, MOD_SHIFT};

        let expected = [
            (
                HotkeyPreset::CtrlAltH,
                "Ctrl+Alt+H",
                "\"ctrl_alt_h\"",
                Some((MOD_CONTROL.0 | MOD_ALT.0, u32::from(b'H'))),
            ),
            (
                HotkeyPreset::CtrlShiftH,
                "Ctrl+Shift+H",
                "\"ctrl_shift_h\"",
                Some((MOD_CONTROL.0 | MOD_SHIFT.0, u32::from(b'H'))),
            ),
            (
                HotkeyPreset::AltShiftH,
                "Alt+Shift+H",
                "\"alt_shift_h\"",
                Some((MOD_ALT.0 | MOD_SHIFT.0, u32::from(b'H'))),
            ),
            (
                HotkeyPreset::CtrlAltU,
                "Ctrl+Alt+U",
                "\"ctrl_alt_u\"",
                Some((MOD_CONTROL.0 | MOD_ALT.0, u32::from(b'U'))),
            ),
            (HotkeyPreset::Off, "Off", "\"off\"", None),
        ];

        let mut cur = HotkeyPreset::default();
        assert_eq!(cur, HotkeyPreset::CtrlAltH);
        for (preset, label, json, combo) in expected {
            assert_eq!(cur, preset);
            assert_eq!(preset.label(), label);
            assert_eq!(serde_json::to_string(&preset).unwrap(), json);
            assert_eq!(serde_json::from_str::<HotkeyPreset>(json).unwrap(), preset);
            assert_eq!(preset.win32_combo(), combo);
            cur = cur.cycle();
        }
        assert_eq!(cur, HotkeyPreset::CtrlAltH);
    }

    #[test]
    fn hotkey_preset_backward_compat_with_legacy_config() {
        let legacy_off = AppConfig::from_json_str(r#"{"global_hotkey": false}"#);
        assert!(!legacy_off.global_hotkey);
        assert_eq!(legacy_off.hotkey_preset, HotkeyPreset::Off);
        assert_eq!(legacy_off.effective_hotkey_preset(), HotkeyPreset::Off);

        let preset_only = AppConfig::from_json_str(r#"{"hotkey_preset": "off"}"#);
        assert!(!preset_only.global_hotkey);
        assert_eq!(preset_only.effective_hotkey_preset(), HotkeyPreset::Off);

        let preset_shift = AppConfig::from_json_str(r#"{"hotkey_preset": "ctrl_shift_h"}"#);
        assert!(preset_shift.global_hotkey);
        assert_eq!(preset_shift.hotkey_preset, HotkeyPreset::CtrlShiftH);
        assert_eq!(preset_shift.effective_hotkey_preset(), HotkeyPreset::CtrlShiftH);

        let future = AppConfig::from_json_str(r#"{"theme":"light","hotkey_preset":"future_v9"}"#);
        assert_eq!(future.theme, ThemeMode::Light);
        assert_eq!(future.effective_hotkey_preset(), HotkeyPreset::CtrlAltH);

        let future_legacy_off =
            AppConfig::from_json_str(r#"{"global_hotkey":false,"hotkey_preset":"future_v9"}"#);
        assert!(!future_legacy_off.global_hotkey);
        assert_eq!(future_legacy_off.effective_hotkey_preset(), HotkeyPreset::Off);

        let mut cfg = AppConfig::default();
        assert_eq!(cfg.cycle_hotkey_preset(), HotkeyPreset::CtrlShiftH);
        assert!(cfg.global_hotkey);
        assert_eq!(cfg.cycle_hotkey_preset(), HotkeyPreset::AltShiftH);
        assert_eq!(cfg.cycle_hotkey_preset(), HotkeyPreset::CtrlAltU);
        assert_eq!(cfg.cycle_hotkey_preset(), HotkeyPreset::Off);
        assert!(!cfg.global_hotkey);
        assert_eq!(cfg.cycle_hotkey_preset(), HotkeyPreset::CtrlAltH);
        assert!(cfg.global_hotkey);
    }

    #[test]
    fn sort_order_most_tokens_serde_and_label() {
        let json = serde_json::to_string(&SortOrder::MostTokens).unwrap();
        assert_eq!(json, "\"most_tokens\"");
        assert_eq!(serde_json::from_str::<SortOrder>(&json).unwrap(), SortOrder::MostTokens);
        assert_eq!(SortOrder::MostTokens.label(), "Tokens");
    }
}
