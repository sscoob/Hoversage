use crate::config::{AccentColor, AppConfig, PercentDisplay, SortOrder, ThemeMode, TokenPeriod};
use crate::report_text;
use crate::types::{
    format_percent, format_reset_at, format_reset_countdown, format_tokens, AccountKey, ProviderId,
    ProviderSnapshot, ProviderStatus, TokenSummary, UsageReport,
};
use crate::ui::anim::{
    ease_out_cubic, flash_envelope, mix, reveal, settle, with_alpha, AnimState, HoverKey,
    ScalarKey,
};
use crate::ui::icons::{
    draw_chevron_icon, draw_close_icon, draw_copy_icon, draw_minimize_icon,
    draw_pin_icon, draw_search_icon, draw_sliders_icon, IconGeometries,
};
use crate::ui::theme::Palette;
use chrono::Utc;
use std::cell::RefCell;
use std::collections::HashMap;
use std::time::Instant;
use windows::core::{w, Interface};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_IGNORE, D2D1_COLOR_F, D2D1_PIXEL_FORMAT, D2D_POINT_2F, D2D_RECT_F, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1DCRenderTarget, ID2D1Factory, ID2D1HwndRenderTarget,
    ID2D1RenderTarget, ID2D1SolidColorBrush, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
    D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_HWND_RENDER_TARGET_PROPERTIES, D2D1_PRESENT_OPTIONS_IMMEDIATELY,
    D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_DEFAULT, D2D1_ROUNDED_RECT,
    D2D1_TEXT_ANTIALIAS_MODE_CLEARTYPE,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_MEDIUM,
    DWRITE_FONT_WEIGHT_REGULAR, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_MEASURING_MODE_NATURAL,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
    DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING,
    DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP,
    DWRITE_WORD_WRAPPING_WRAP,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ, SRCCOPY,
};

pub const POPUP_WIDTH_DIP: f32 = 416.0;
pub const MIN_POPUP_HEIGHT_DIP: f32 = 240.0;
pub const MAX_POPUP_HEIGHT_DIP: f32 = 720.0;

pub const HEADER_H: f32 = 52.0;
pub const FOOTER_H: f32 = 38.0;
pub const RESIZE_BORDER_DIP: f32 = 6.0;
const PAD_X: f32 = 16.0;
const CARD_GAP: f32 = 10.0;
const COMPACT_CARD_GAP: f32 = 7.0;
const FILTER_BAR_H: f32 = 36.0;
const TREND_ROW_H: f32 = 24.0;
const HISTORY_CHART_H: f32 = 228.0;
const CONTRIBUTOR_H: f32 = 42.0;
const TOTAL_TOKENS_CARD_H: f32 = 54.0;
const TOTAL_TOKENS_INSIGHT_CARD_H: f32 = 82.0;
const SHARE_BAR_GAP_DIP: f32 = 1.5;
const SETTINGS_ROW_H: f32 = 34.0;
const WINDOW_PREFS_COUNT: usize = 7;
const DISPLAY_PREFS_COUNT: usize = 10;
const ALERT_PREFS_COUNT: usize = 3;
const FLASH_DURATION_SECS: f32 = 2.2;

fn sanitize_dpi(dpi: f32) -> f32 {
    if dpi.is_finite() && dpi > 0.0 {
        dpi
    } else {
        96.0
    }
}

fn sanitize_non_neg(v: f32, fallback: f32) -> f32 {
    if v.is_finite() {
        v.max(0.0)
    } else {
        fallback
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewMode {
    Dashboard,
    History,
    Settings,
    Shortcuts,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UiAction {
    Refresh,
    ToggleAlwaysOnTop,
    SettingsAlwaysOnTop,
    ToggleTheme,
    CycleTheme,
    CycleAccent,
    ToggleSettings,
    CloseSubView,
    ToggleShortcuts,
    OpenHistory,
    ExportHistory,
    MinimizeWindow,
    ClosePopup,
    TogglePercentDisplay,
    SetTokenPeriod(TokenPeriod),
    CycleTokenPeriod,
    ToggleShowTotalTokens,
    ToggleProviderIcons,
    ToggleFavorite(AccountKey),
    ToggleAmbientMotion,
    CycleSortOrder,
    CycleRefreshInterval,
    ToggleAutostart,
    ToggleShortcut,
    ToggleShowDisconnected,
    ToggleLimitAlerts,
    ToggleAlertSound,
    CycleAlertPreset,
    ToggleHotOnly,
    ToggleAutoHide,
    ToggleCompactMode,
    CycleOpacity,
    ToggleGlobalHotkey,
    ToggleProviderVisibility(ProviderId),
    ToggleAccountVisibility(AccountKey),
    OpenUsagePage(AccountKey),
    OpenConsoleLink(AccountKey),
    ToggleCollapseCard(AccountKey),
    CopyProvider(AccountKey),
    RenameAccount(AccountKey),
    FocusRename,
    SaveRename,
    CancelRename,
    FocusFilter,
    ClearFilter,
}

impl UiAction {
    pub fn card_account(self) -> Option<AccountKey> {
        match self {
            Self::OpenUsagePage(key)
            | Self::OpenConsoleLink(key)
            | Self::ToggleCollapseCard(key)
            | Self::CopyProvider(key)
            | Self::RenameAccount(key)
            | Self::ToggleFavorite(key) => Some(key),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct HitZone {
    pub rect: D2D_RECT_F,
    pub action: UiAction,
}

#[derive(Clone, Copy)]
pub struct UiState<'a> {
    pub report: &'a UsageReport,
    pub config: &'a AppConfig,
    pub view: ViewMode,
    pub is_refreshing: bool,
    pub autostart_enabled: bool,
    pub shortcut_enabled: bool,
    pub scroll_y: f32,
    pub hover_point: Option<(f32, f32)>,
    pub pressed_action: Option<UiAction>,
    pub focused_action: Option<UiAction>,
    pub hot_only: bool,
    pub filter_active: bool,
    pub filter_query: &'a str,
    /// Draft and whether the prefilled name is selected for replacement.
    pub rename: Option<(&'a str, bool)>,
    /// Seconds since the window was shown.
    pub open_t: f32,
    /// Seconds since the window was shown or the view switched (drives staggered reveal).
    pub intro_t: f32,
    /// Seconds since app start (spinners, pulses, shimmer).
    pub time: f32,
    /// Seconds since the last refresh completed (drives a one-shot completion wave).
    pub sync_pulse_t: Option<f32>,
    /// True when Windows animations are disabled or `--reduced-motion` is set.
    pub reduced_motion: bool,
    /// Short confirmation shown in the footer (`(text, elapsed_secs)`).
    pub flash: Option<(&'a str, f32)>,
}

pub struct RenderOutcome {
    pub hit_zones: Vec<HitZone>,
    pub card_bounds: Vec<(D2D_RECT_F, AccountKey)>,
    pub content_height: f32,
    pub viewport_height: f32,
    /// A transition is running: repaint at full frame rate.
    pub animating: bool,
    /// Active spinner/shimmer or brief open pulse: repaint at 25 fps.
    pub ambient: bool,
    /// Inline input caret blink: repaint at 2 fps.
    pub caret_blink: bool,
}

/// Reusable Direct2D brush cache bound to the current render target + (theme, accent).
/// Eliminates dozens of per-frame COM CreateSolidColorBrush allocations.
struct BrushSet {
    key: (ThemeMode, AccentColor),
    card: ID2D1SolidColorBrush,
    border: ID2D1SolidColorBrush,
    track: ID2D1SolidColorBrush,
    pill_bg: ID2D1SolidColorBrush,
    text_pri: ID2D1SolidColorBrush,
    text_sec: ID2D1SolidColorBrush,
    text_muted: ID2D1SolidColorBrush,
    accent: ID2D1SolidColorBrush,
    accent_text: ID2D1SolidColorBrush,
    accent_bg: ID2D1SolidColorBrush,
    warn: ID2D1SolidColorBrush,
    warn_text: ID2D1SolidColorBrush,
    warn_bg: ID2D1SolidColorBrush,
    danger: ID2D1SolidColorBrush,
    danger_text: ID2D1SolidColorBrush,
    danger_bg: ID2D1SolidColorBrush,
    scrollbar: ID2D1SolidColorBrush,
    /// Mutated via `SetColor` for dynamic blended / translucent strokes & fills.
    scratch: ID2D1SolidColorBrush,
}

impl BrushSet {
    unsafe fn new(
        rt: &ID2D1RenderTarget,
        mode: ThemeMode,
        accent: AccentColor,
        pal: &Palette,
    ) -> windows::core::Result<Self> {
        Ok(Self {
            key: (mode, accent),
            card: rt.CreateSolidColorBrush(&pal.card, None)?,
            border: rt.CreateSolidColorBrush(&pal.border, None)?,
            track: rt.CreateSolidColorBrush(&pal.track, None)?,
            pill_bg: rt.CreateSolidColorBrush(&pal.pill_bg, None)?,
            text_pri: rt.CreateSolidColorBrush(&pal.text_primary, None)?,
            text_sec: rt.CreateSolidColorBrush(&pal.text_secondary, None)?,
            text_muted: rt.CreateSolidColorBrush(&pal.text_muted, None)?,
            accent: rt.CreateSolidColorBrush(&pal.accent, None)?,
            accent_text: rt.CreateSolidColorBrush(&pal.accent_text, None)?,
            accent_bg: rt.CreateSolidColorBrush(&pal.accent_bg, None)?,
            warn: rt.CreateSolidColorBrush(&pal.warn, None)?,
            warn_text: rt.CreateSolidColorBrush(&pal.warn_text, None)?,
            warn_bg: rt.CreateSolidColorBrush(&pal.warn_bg, None)?,
            danger: rt.CreateSolidColorBrush(&pal.danger, None)?,
            danger_text: rt.CreateSolidColorBrush(&pal.danger_text, None)?,
            danger_bg: rt.CreateSolidColorBrush(&pal.danger_bg, None)?,
            scrollbar: rt.CreateSolidColorBrush(&pal.scrollbar, None)?,
            scratch: rt.CreateSolidColorBrush(&pal.text_primary, None)?,
        })
    }

    unsafe fn set_scratch(&self, color: D2D1_COLOR_F) -> &ID2D1SolidColorBrush {
        self.scratch.SetColor(&color);
        &self.scratch
    }
}

pub struct D2dRenderer {
    d2d_factory: ID2D1Factory,
    dwrite_factory: IDWriteFactory,
    icons: IconGeometries,
    hwnd_target: Option<(HWND, ID2D1HwndRenderTarget)>,
    target: Option<ID2D1DCRenderTarget>,
    brushes: Option<BrushSet>,
    surface: Option<OffscreenSurface>,
    anim: RefCell<AnimState>,
    width_cache: RefCell<HashMap<usize, HashMap<String, f32>>>,
    utf16_buf: RefCell<Vec<u16>>,
    // Text formats
    fmt_brand: IDWriteTextFormat,
    fmt_card_title: IDWriteTextFormat,
    fmt_label: IDWriteTextFormat,
    fmt_mono_right: IDWriteTextFormat,
    fmt_mono_left: IDWriteTextFormat,
    fmt_pill: IDWriteTextFormat,
    fmt_small: IDWriteTextFormat,
    fmt_section: IDWriteTextFormat,
    fmt_center_title: IDWriteTextFormat,
    fmt_center_muted: IDWriteTextFormat,
}

struct OffscreenSurface {
    mem_dc: HDC,
    dib: HBITMAP,
    old_obj: HGDIOBJ,
    size: (u32, u32),
    #[cfg(test)]
    bits: *const u8,
}

impl OffscreenSurface {
    unsafe fn new(target_hdc: HDC, phys_w: u32, phys_h: u32) -> windows::core::Result<Self> {
        let mem_dc = CreateCompatibleDC(target_hdc);
        if mem_dc.is_invalid() {
            return Err(windows::core::Error::from_win32());
        }
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: phys_w as i32,
                biHeight: -(phys_h as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        let dib = match CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0) {
            Ok(d) if !d.is_invalid() && !bits.is_null() => d,
            Ok(d) => {
                if !d.is_invalid() {
                    let _ = DeleteObject(d);
                }
                let _ = DeleteDC(mem_dc);
                return Err(windows::core::Error::from_win32());
            }
            Err(err) => {
                let _ = DeleteDC(mem_dc);
                return Err(err);
            }
        };
        let old_obj = SelectObject(mem_dc, dib);
        if old_obj.is_invalid() {
            let _ = DeleteObject(dib);
            let _ = DeleteDC(mem_dc);
            return Err(windows::core::Error::from_win32());
        }
        Ok(Self {
            mem_dc,
            dib,
            old_obj,
            size: (phys_w, phys_h),
            #[cfg(test)]
            bits: bits.cast(),
        })
    }
}

impl Drop for OffscreenSurface {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.mem_dc, self.old_obj);
            let _ = DeleteObject(self.dib);
            let _ = DeleteDC(self.mem_dc);
        }
    }
}

struct ProviderSettingRow {
    label: String,
    shown: bool,
    live: bool,
    action: UiAction,
}

/// Build Settings -> PROVIDERS rows: one row per account when a provider has multiple accounts
/// (e.g. Antigravity Personal, Antigravity Work), else one row for the provider itself.
fn provider_setting_rows(report: &UsageReport, config: &AppConfig) -> Vec<ProviderSettingRow> {
    let mut rows = Vec::with_capacity(ProviderId::all().len() + 4);
    for &pid in ProviderId::all() {
        let matches: Vec<&ProviderSnapshot> =
            report.providers.iter().filter(|p| p.id == pid).collect();
        if matches.len() > 1
            || matches
                .first()
                .is_some_and(|s| config.hidden_accounts.contains(&s.key()))
        {
            let provider_hidden = config.hidden_providers.contains(&pid);
            for snap in matches {
                let key = snap.key();
                let shown = !provider_hidden && !config.hidden_accounts.contains(&key);
                let live = matches!(
                    snap.status,
                    ProviderStatus::Connected | ProviderStatus::RateLimited
                );
                rows.push(ProviderSettingRow {
                    label: snap.display_name().to_owned(),
                    shown,
                    live,
                    action: UiAction::ToggleAccountVisibility(snap.account_key()),
                });
            }
        } else {
            let shown = !config.hidden_providers.contains(&pid);
            let live = matches.first().is_some_and(|p| {
                matches!(
                    p.status,
                    ProviderStatus::Connected | ProviderStatus::RateLimited
                )
            });
            rows.push(ProviderSettingRow {
                label: matches
                    .first()
                    .and_then(|p| p.nickname.clone())
                    .or_else(|| config.account_nicknames.get(pid.as_str()).cloned())
                    .unwrap_or_else(|| pid.display_name().to_string()),
                shown,
                live,
                action: UiAction::ToggleProviderVisibility(pid),
            });
        }
    }
    rows
}

fn settings_body_height_dip(report: &UsageReport) -> f32 {
    let providers_count: usize = ProviderId::all().iter()
        .map(|id| report.providers.iter().filter(|s| s.id == *id).count().max(1))
        .sum();
    12.0 + (22.0 + WINDOW_PREFS_COUNT as f32 * SETTINGS_ROW_H + 14.0)
        + (22.0 + DISPLAY_PREFS_COUNT as f32 * SETTINGS_ROW_H + 14.0)
        + (22.0 + ALERT_PREFS_COUNT as f32 * SETTINGS_ROW_H + 14.0)
        + (22.0 + providers_count as f32 * SETTINGS_ROW_H + 16.0)
}

const SHORTCUT_ROWS: &[(&str, &str)] = &[
    ("Ctrl + Alt + H", "Show or hide Hoversage globally"),
    ("R  /  F5", "Refresh usage now"),
    ("A", "Pin / unpin Always on Top"),
    ("M", "Toggle Compact mode"),
    ("F", "Favorite or unfavorite the focused account"),
    ("F2", "Rename the focused account"),
    ("O", "Cycle card sort order"),
    ("T", "Open token history (30 days)"),
    ("Shift + T", "Switch Dark / Light theme"),
    ("P", "Switch % Used / % Remaining"),
    ("K", "Switch token window (Today / 7d / 30d)"),
    ("[  /  ]", "Adjust window opacity"),
    ("H", "Show hot providers only"),
    ("/  or  Ctrl + F", "Filter providers"),
    ("Ctrl + S", "Export CSV snapshot"),
    ("Ctrl + C", "Copy full usage summary"),
    ("Ctrl + 1 / 2", "Dock bottom-right / top-right"),
    ("Ctrl + 3 / 4", "Dock top-left / bottom-left"),
    ("Ctrl + 0", "Reset position and fit height"),
    ("S", "Open or close Settings"),
    ("?", "Show or hide shortcuts"),
    ("Esc", "Clear filter, leave view, or hide to tray"),
    ("Ctrl + Q", "Quit Hoversage completely"),
];

fn shortcuts_body_height_dip() -> f32 {
    12.0 + 22.0 + SHORTCUT_ROWS.len() as f32 * 28.0 + 16.0
}

unsafe fn set_ellipsis_trimming(dw: &IDWriteFactory, fmt: &IDWriteTextFormat) {
    if let Ok(sign) = dw.CreateEllipsisTrimmingSign(fmt) {
        let trimming = DWRITE_TRIMMING {
            granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
            delimiter: 0,
            delimiterCount: 0,
        };
        let _ = fmt.SetTrimming(&trimming, Some(&sign));
    }
}

fn make_format(
    dw: &IDWriteFactory,
    family: windows::core::PCWSTR,
    weight: windows::Win32::Graphics::DirectWrite::DWRITE_FONT_WEIGHT,
    size: f32,
    align: windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT,
    valign: windows::Win32::Graphics::DirectWrite::DWRITE_PARAGRAPH_ALIGNMENT,
) -> windows::core::Result<IDWriteTextFormat> {
    unsafe {
        let fmt = dw.CreateTextFormat(
            family,
            None,
            weight,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size,
            w!("en-us"),
        )?;
        fmt.SetTextAlignment(align)?;
        fmt.SetParagraphAlignment(valign)?;
        fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        Ok(fmt)
    }
}

impl D2dRenderer {
    pub fn new() -> windows::core::Result<Self> {
        unsafe {
            let d2d_factory: ID2D1Factory =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let dwrite_factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let icons = IconGeometries::new(&d2d_factory)?;

            let ui_font = w!("Segoe UI");
            let mono_font = w!("Consolas");

            let fmt_brand = make_format(
                &dwrite_factory,
                ui_font,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                14.5,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
            )?;
            let fmt_card_title = make_format(
                &dwrite_factory,
                ui_font,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                13.5,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
            )?;
            let fmt_label = make_format(
                &dwrite_factory,
                ui_font,
                DWRITE_FONT_WEIGHT_REGULAR,
                12.0,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
            )?;
            let fmt_mono_right = make_format(
                &dwrite_factory,
                mono_font,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                11.8,
                DWRITE_TEXT_ALIGNMENT_TRAILING,
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
            )?;
            let fmt_mono_left = make_format(
                &dwrite_factory,
                mono_font,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                11.0,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
            )?;
            let fmt_pill = make_format(
                &dwrite_factory,
                ui_font,
                DWRITE_FONT_WEIGHT_MEDIUM,
                10.5,
                DWRITE_TEXT_ALIGNMENT_CENTER,
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
            )?;
            let fmt_small = make_format(
                &dwrite_factory,
                ui_font,
                DWRITE_FONT_WEIGHT_REGULAR,
                11.0,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
            )?;
            let fmt_section = make_format(
                &dwrite_factory,
                ui_font,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                10.5,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
            )?;
            let fmt_center_title = make_format(
                &dwrite_factory,
                ui_font,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                14.5,
                DWRITE_TEXT_ALIGNMENT_CENTER,
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
            )?;
            let fmt_center_muted = make_format(
                &dwrite_factory,
                ui_font,
                DWRITE_FONT_WEIGHT_REGULAR,
                12.5,
                DWRITE_TEXT_ALIGNMENT_CENTER,
                DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
            )?;
            let _ = fmt_center_muted.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP);

            set_ellipsis_trimming(&dwrite_factory, &fmt_card_title);
            set_ellipsis_trimming(&dwrite_factory, &fmt_label);
            set_ellipsis_trimming(&dwrite_factory, &fmt_mono_right);
            set_ellipsis_trimming(&dwrite_factory, &fmt_small);

            Ok(Self {
                d2d_factory,
                dwrite_factory,
                icons,
                hwnd_target: None,
                target: None,
                brushes: None,
                surface: None,
                anim: RefCell::new(AnimState::default()),
                width_cache: RefCell::new(HashMap::with_capacity(12)),
                utf16_buf: RefCell::new(Vec::with_capacity(128)),
                fmt_brand,
                fmt_card_title,
                fmt_label,
                fmt_mono_right,
                fmt_mono_left,
                fmt_pill,
                fmt_small,
                fmt_section,
                fmt_center_title,
                fmt_center_muted,
            })
        }
    }

    pub fn discard_target(&mut self) {
        self.brushes = None;
        self.hwnd_target = None;
        self.target = None;
        self.surface = None;
    }

    /// Replay entrance animations (bars grow from zero) next time the window shows.
    pub fn restart_intro(&mut self) {
        *self.anim.get_mut() = AnimState::default();
    }

    /// Snap kinetic scroll immediately (used on view switches so scroll never glides across views).
    pub fn snap_scroll(&mut self, y: f32) {
        self.anim.get_mut().snap_scroll(y);
    }

    fn ensure_hwnd_target(
        &mut self,
        hwnd: HWND,
        phys_w: u32,
        phys_h: u32,
        dpi: f32,
    ) -> windows::core::Result<(ID2D1HwndRenderTarget, bool)> {
        let phys_w = phys_w.max(1);
        let phys_h = phys_h.max(1);
        let dpi = sanitize_dpi(dpi);
        let needs_create = self
            .hwnd_target
            .as_ref()
            .is_none_or(|(h, _)| *h != hwnd);
        if needs_create {
            self.brushes = None;
            self.target = None;
            self.surface = None;
            unsafe {
                let rt_props = D2D1_RENDER_TARGET_PROPERTIES {
                    r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_IGNORE,
                    },
                    dpiX: dpi,
                    dpiY: dpi,
                    ..Default::default()
                };
                let hwnd_props = D2D1_HWND_RENDER_TARGET_PROPERTIES {
                    hwnd,
                    pixelSize: D2D_SIZE_U {
                        width: phys_w,
                        height: phys_h,
                    },
                    presentOptions: D2D1_PRESENT_OPTIONS_IMMEDIATELY,
                };
                let rt = self
                    .d2d_factory
                    .CreateHwndRenderTarget(&rt_props, &hwnd_props)?;
                rt.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_CLEARTYPE);
                self.hwnd_target = Some((hwnd, rt));
            }
        }
        let rt = self.hwnd_target.as_ref().unwrap().1.clone();
        unsafe {
            let cur = rt.GetPixelSize();
            if cur.width != phys_w || cur.height != phys_h {
                rt.Resize(&D2D_SIZE_U {
                    width: phys_w,
                    height: phys_h,
                })?;
            }
            rt.SetDpi(dpi, dpi);
        }
        Ok((rt, needs_create))
    }

    fn ensure_target(&mut self, dpi: f32) -> windows::core::Result<(ID2D1DCRenderTarget, bool)> {
        let dpi = sanitize_dpi(dpi);
        let needs_create = self.target.is_none();
        if needs_create {
            self.brushes = None;
            self.hwnd_target = None;
            unsafe {
                let rt_props = D2D1_RENDER_TARGET_PROPERTIES {
                    r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_IGNORE,
                    },
                    dpiX: dpi,
                    dpiY: dpi,
                    ..Default::default()
                };
                let rt = self.d2d_factory.CreateDCRenderTarget(&rt_props)?;
                rt.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_CLEARTYPE);
                self.target = Some(rt);
            }
        }
        let rt = self.target.as_ref().unwrap().clone();
        unsafe {
            rt.SetDpi(dpi, dpi);
        }
        Ok((rt, needs_create))
    }

    fn ensure_brushes(
        &mut self,
        rt: &ID2D1RenderTarget,
        mode: ThemeMode,
        accent: AccentColor,
        pal: &Palette,
    ) -> windows::core::Result<()> {
        if self
            .brushes
            .as_ref()
            .is_none_or(|b| b.key != (mode, accent))
        {
            self.brushes = Some(unsafe { BrushSet::new(rt, mode, accent, pal)? });
        }
        Ok(())
    }

    pub fn visible_providers<'a>(
        report: &'a UsageReport,
        config: &AppConfig,
        filter_query: &str,
        hot_only: bool,
    ) -> Vec<&'a ProviderSnapshot> {
        let trimmed = filter_query.trim();
        let q = (!trimmed.is_empty()).then(|| trimmed.to_lowercase());
        let mut list: Vec<&'a ProviderSnapshot> = report
            .providers
            .iter()
            .filter(|p| !config.is_snapshot_hidden(p))
            .filter(|p| !hot_only || crate::report_text::is_attention_needed(p))
            .filter(|p| config.show_disconnected || p.status != ProviderStatus::NotDetected)
            .filter(|p| {
                q.as_deref()
                    .is_none_or(|q| crate::report_text::matches_provider(p, q))
            })
            .collect();

        crate::tray::sort_providers(&mut list, config);
        list
    }

    fn dashboard_height_dip(
        daily_tokens: &[(String, u64)],
        visible: &[&ProviderSnapshot],
        config: &AppConfig,
        show_filter: bool,
    ) -> f32 {
        let filter_h = if show_filter { FILTER_BAR_H } else { 0.0 };
        if visible.is_empty() {
            return 160.0 + filter_h;
        }
        let gap = if config.compact_mode {
            COMPACT_CARD_GAP
        } else {
            CARD_GAP
        };
        let mut h = 10.0 + filter_h;
        if config.show_total_tokens {
            if let Some(card_h) = total_tokens_card_height(
                visible,
                config.token_period,
                sparkline(daily_tokens).is_some(),
            ) {
                h += card_h + gap;
            }
        }
        for (idx, p) in visible.iter().enumerate() {
            if idx > 0 {
                h += gap;
            }
            h += card_height(p, config);
        }
        h + 12.0
    }

    pub fn account_offset(
        report: &UsageReport,
        config: &AppConfig,
        query: &str,
        hot_only: bool,
        key: AccountKey,
    ) -> f32 {
        let gap = if config.compact_mode {
            COMPACT_CARD_GAP
        } else {
            CARD_GAP
        };
        Self::visible_providers(report, config, query, hot_only)
            .into_iter()
            .take_while(|p| p.account_key() != key)
            .map(|p| card_height(p, config) + gap)
            .sum()
    }

    pub fn desired_height_dip(
        report: &UsageReport,
        config: &AppConfig,
        view: ViewMode,
        input_active: bool,
        filter_query: &str,
        hot_only: bool,
    ) -> f32 {
        if let Some(custom) = config.custom_height_dip.filter(|h| h.is_finite()) {
            return custom.clamp(MIN_POPUP_HEIGHT_DIP, MAX_POPUP_HEIGHT_DIP);
        }
        let body_h = match view {
            ViewMode::History => history_body_height(report, config),
            ViewMode::Settings => settings_body_height_dip(report),
            ViewMode::Shortcuts => shortcuts_body_height_dip(),
            ViewMode::Dashboard => {
                let visible = Self::visible_providers(report, config, filter_query, hot_only);
                Self::dashboard_height_dip(
                    &report.daily_tokens,
                    &visible,
                    config,
                    hot_only || input_active || !filter_query.is_empty(),
                )
            }
        };
        (HEADER_H + body_h + FOOTER_H).clamp(MIN_POPUP_HEIGHT_DIP, MAX_POPUP_HEIGHT_DIP)
    }

    /// Hardware-accelerated Direct2D presentation directly to `hwnd` (zero GDI BitBlt,
    /// zero brush/target teardown during window resizes).
    pub fn render_hwnd(
        &mut self,
        hwnd: HWND,
        phys_w: u32,
        phys_h: u32,
        dpi: f32,
        state: &UiState<'_>,
    ) -> windows::core::Result<RenderOutcome> {
        let phys_w = phys_w.max(1);
        let phys_h = phys_h.max(1);
        let dpi = sanitize_dpi(dpi);
        let (rt, fresh) = match self.ensure_hwnd_target(hwnd, phys_w, phys_h, dpi) {
            Ok(pair) => pair,
            Err(_) => {
                self.brushes = None;
                self.hwnd_target = None;
                self.ensure_hwnd_target(hwnd, phys_w, phys_h, dpi)?
            }
        };
        match self.draw_frame(&rt, phys_w, phys_h, dpi, state) {
            Ok(out) => Ok(out),
            Err(err) => {
                self.brushes = None;
                self.hwnd_target = None;
                if !fresh {
                    let (rt, _) = self.ensure_hwnd_target(hwnd, phys_w, phys_h, dpi)?;
                    let retry = self.draw_frame(&rt, phys_w, phys_h, dpi, state);
                    if retry.is_err() {
                        self.brushes = None;
                        self.hwnd_target = None;
                    }
                    retry
                } else {
                    Err(err)
                }
            }
        }
    }

    /// Offscreen DC render path (used by native Direct2D unit tests & fallback).
    pub fn render(
        &mut self,
        target_hdc: HDC,
        phys_w: u32,
        phys_h: u32,
        dpi: f32,
        state: &UiState<'_>,
    ) -> windows::core::Result<RenderOutcome> {
        let phys_w = phys_w.max(1);
        let phys_h = phys_h.max(1);
        let dpi = sanitize_dpi(dpi);
        unsafe {
            if self
                .surface
                .as_ref()
                .is_none_or(|s| s.size != (phys_w, phys_h))
            {
                self.surface = Some(OffscreenSurface::new(target_hdc, phys_w, phys_h)?);
            }
            let bind_rect = RECT {
                left: 0,
                top: 0,
                right: phys_w as i32,
                bottom: phys_h as i32,
            };
            let (rt, fresh) = self.ensure_target(dpi)?;
            let mem_dc = self.surface.as_ref().unwrap().mem_dc;
            let attempt = rt
                .BindDC(mem_dc, &bind_rect)
                .and_then(|()| self.draw_frame(&rt, phys_w, phys_h, dpi, state));
            let outcome = match attempt {
                Ok(out) => Ok(out),
                Err(err) => {
                    self.brushes = None;
                    self.target = None;
                    if !fresh {
                        let (rt, _) = self.ensure_target(dpi)?;
                        let retry = rt
                            .BindDC(mem_dc, &bind_rect)
                            .and_then(|()| self.draw_frame(&rt, phys_w, phys_h, dpi, state));
                        if retry.is_err() {
                            self.brushes = None;
                            self.target = None;
                        }
                        retry
                    } else {
                        Err(err)
                    }
                }
            }?;
            BitBlt(
                target_hdc,
                0,
                0,
                phys_w as i32,
                phys_h as i32,
                mem_dc,
                0,
                0,
                SRCCOPY,
            )?;
            Ok(outcome)
        }
    }

    fn draw_frame(
        &mut self,
        rt: &ID2D1RenderTarget,
        phys_w: u32,
        phys_h: u32,
        dpi: f32,
        state: &UiState<'_>,
    ) -> windows::core::Result<RenderOutcome> {
        let pal = Palette::for_mode(state.config.theme, state.config.accent);
        self.anim.borrow_mut().begin(Instant::now());

        let dpi = sanitize_dpi(dpi);
        let w = (phys_w.max(1) as f32) * 96.0 / dpi;
        let h = (phys_h.max(1) as f32) * 96.0 / dpi;

        let visible = if state.view == ViewMode::Dashboard {
            Self::visible_providers(
                state.report,
                state.config,
                state.filter_query,
                state.hot_only,
            )
        } else {
            Vec::new()
        };
        let input_active = state.filter_active || state.rename.is_some();
        let show_filter = state.hot_only || input_active || !state.filter_query.is_empty();
        let expected_height = match state.view {
            ViewMode::History => history_body_height(state.report, state.config),
            ViewMode::Settings => settings_body_height_dip(state.report),
            ViewMode::Shortcuts => shortcuts_body_height_dip(),
            ViewMode::Dashboard => Self::dashboard_height_dip(
                &state.report.daily_tokens,
                &visible,
                state.config,
                show_filter,
            ),
        };
        let viewport_height = (h - HEADER_H - FOOTER_H).max(0.0);
        let scroll_target = if state.scroll_y.is_finite() {
            state.scroll_y
        } else {
            0.0
        };
        let clamped_scroll = scroll_target.clamp(0.0, (expected_height - viewport_height).max(0.0));
        let visual_scroll = self
            .anim
            .borrow_mut()
            .scroll(clamped_scroll, state.reduced_motion);
        let scroll_moving = (visual_scroll - clamped_scroll).abs() > 0.25;
        let state = &UiState {
            scroll_y: visual_scroll,
            open_t: sanitize_non_neg(state.open_t, 1.0),
            intro_t: sanitize_non_neg(state.intro_t, 1.0),
            time: sanitize_non_neg(state.time, 0.0),
            sync_pulse_t: state
                .sync_pulse_t
                .filter(|t| t.is_finite())
                .map(|t| t.max(0.0)),
            flash: state
                .flash
                .filter(|(_, e)| e.is_finite())
                .map(|(txt, e)| (txt, e.max(0.0))),
            ..*state
        };

        let mut hit_zones: Vec<HitZone> = Vec::with_capacity(32);
        let mut card_bounds = Vec::new();
        let content_height: f32;
        let reveal_busy: bool;

        unsafe {
            self.ensure_brushes(rt, state.config.theme, state.config.accent, &pal)?;
            let brushes = self.brushes.as_ref().unwrap();

            rt.BeginDraw();
            rt.Clear(Some(&pal.bg));

                // Subtle outer 1px border frame
                let frame_rect = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: 0.5,
                        top: 0.5,
                        right: (w - 0.5).max(0.5),
                        bottom: (h - 0.5).max(0.5),
                    },
                    radiusX: 10.0,
                    radiusY: 10.0,
                };
                rt.DrawRoundedRectangle(&frame_rect, &brushes.border, 1.0, None);

                // Header
                self.draw_header(rt, brushes, &pal, w, state, &mut hit_zones);

                // Header divider
                rt.DrawLine(
                    D2D_POINT_2F {
                        x: 0.0,
                        y: HEADER_H,
                    },
                    D2D_POINT_2F { x: w, y: HEADER_H },
                    &brushes.border,
                    1.0,
                    None,
                );

                // Scrollable body with clip (hover is also clipped so rows under header/footer never highlight)
                let body_clip = D2D_RECT_F {
                    left: 1.0,
                    top: HEADER_H + 1.0,
                    right: (w - 1.0).max(1.0),
                    bottom: (h - FOOTER_H - 1.0).max(HEADER_H + 1.0),
                };
                let body_zones_from = hit_zones.len();
                if body_clip.bottom > body_clip.top && body_clip.right > body_clip.left {
                    let body_hover = state.hover_point.filter(|p| is_hovered(Some(*p), body_clip));
                    rt.PushAxisAlignedClip(&body_clip, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);

                    let (ch, busy) = match state.view {
                        ViewMode::History => self.draw_history(rt, brushes, &pal, w, state, body_hover),
                        ViewMode::Dashboard => self.draw_dashboard(
                            rt,
                            brushes,
                            &pal,
                            w,
                            h,
                            state,
                            &visible,
                            show_filter,
                            body_hover,
                            &mut hit_zones,
                            &mut card_bounds,
                        ),
                        ViewMode::Settings => {
                            self.draw_settings(rt, brushes, &pal, w, state, body_hover, &mut hit_zones)
                        }
                        ViewMode::Shortcuts => self.draw_shortcuts(rt, brushes, &pal, w, state),
                    };
                    content_height = ch;
                    reveal_busy = busy;

                    // Minimal scrollbar indicator that wakes up while scrolling or hovering the edge
                    if content_height > viewport_height + 2.0 {
                        let near_edge = state.hover_point.is_some_and(|(px, _)| px >= w - 18.0);
                        let sb_target = if scroll_moving || near_edge {
                            1.0
                        } else {
                            0.38
                        };
                        let sb_vis = self.anim.borrow_mut().scalar(
                            ScalarKey::ScrollbarVis,
                            sb_target,
                            14.0,
                            state.reduced_motion,
                        );
                        let ratio = (viewport_height / content_height).clamp(0.15, 1.0);
                        let track_h = (viewport_height - 12.0).max(0.0);
                        if track_h > 2.0 {
                            let thumb_h = track_h * ratio;
                            let max_scroll = (content_height - viewport_height).max(1.0);
                            let frac = (state.scroll_y / max_scroll).clamp(0.0, 1.0);
                            let thumb_y = HEADER_H + 6.0 + frac * (track_h - thumb_h);
                            let thumb_w = 2.6 + 1.1 * ((sb_vis - 0.38).max(0.0) / 0.62);
                            let sb_rect = D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F {
                                    left: w - 2.4 - thumb_w,
                                    top: thumb_y,
                                    right: w - 2.4,
                                    bottom: thumb_y + thumb_h,
                                },
                                radiusX: thumb_w * 0.5,
                                radiusY: thumb_w * 0.5,
                            };
                            let sb_brush = brushes.set_scratch(with_alpha(pal.scrollbar, sb_vis));
                            rt.FillRoundedRectangle(&sb_rect, sb_brush);
                        }
                    }

                    rt.PopAxisAlignedClip();
                } else {
                    content_height = expected_height;
                    reveal_busy = false;
                }

                // Rows scrolled under the header/footer must not be clickable there
                let mut i = body_zones_from;
                while i < hit_zones.len() {
                    let r = &mut hit_zones[i].rect;
                    r.left = r.left.max(body_clip.left);
                    r.right = r.right.min(body_clip.right);
                    r.top = r.top.max(body_clip.top);
                    r.bottom = r.bottom.min(body_clip.bottom);
                    if r.bottom <= r.top || r.right <= r.left {
                        hit_zones.remove(i);
                    } else {
                        i += 1;
                    }
                }

                // Footer divider
                let footer_y = h - FOOTER_H;
                rt.DrawLine(
                    D2D_POINT_2F {
                        x: 0.0,
                        y: footer_y,
                    },
                    D2D_POINT_2F { x: w, y: footer_y },
                    &brushes.border,
                    1.0,
                    None,
                );

                // Footer
                self.draw_footer(rt, brushes, &pal, w, h, state, &mut hit_zones);

                // Subtle bottom resize grip pill when cursor nears the bottom edge
                if state
                    .hover_point
                    .is_some_and(|(_, py)| py >= h - RESIZE_BORDER_DIP - 2.0)
                {
                    let grip = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: w * 0.5 - 18.0,
                            top: h - 4.0,
                            right: w * 0.5 + 18.0,
                            bottom: h - 1.5,
                        },
                        radiusX: 1.25,
                        radiusY: 1.25,
                    };
                    rt.FillRoundedRectangle(&grip, &brushes.scrollbar);
                }

                // Entrance fade for header & footer chrome
                let chrome_fade = if state.reduced_motion {
                    0.0
                } else {
                    1.0 - ease_out_cubic(state.open_t / 0.22)
                };
                if chrome_fade > 0.0 {
                    let veil = brushes.set_scratch(with_alpha(pal.bg, chrome_fade));
                    for (top, bottom) in [(1.0, HEADER_H - 0.5), (footer_y + 0.5, h - 1.0)] {
                        if bottom > top && w > 2.0 {
                            rt.FillRectangle(
                                &D2D_RECT_F {
                                    left: 1.0,
                                    top,
                                    right: w - 1.0,
                                    bottom,
                                },
                                veil,
                            );
                        }
                    }
                }

                // Keyboard focus ring
                if let Some(zone) = hit_zones
                    .iter()
                    .find(|z| Some(z.action) == state.focused_action)
                {
                    let rect = D2D_RECT_F {
                        left: zone.rect.left + 1.0,
                        top: zone.rect.top + 1.0,
                        right: zone.rect.right - 1.0,
                        bottom: zone.rect.bottom - 1.0,
                    };
                    if rect.bottom > rect.top && rect.right > rect.left {
                        rt.DrawRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect,
                                radiusX: 5.0,
                                radiusY: 5.0,
                            },
                            &brushes.text_sec,
                            1.0,
                            None,
                        );
                    }
                }

            rt.EndDraw(None, None)?;
        }

        let sync_pulse_active = state.sync_pulse_t.is_some_and(|t| t < 0.72);
        let flash_active = state
            .flash
            .is_some_and(|(_, elapsed)| elapsed < FLASH_DURATION_SECS);
        let animating = !state.reduced_motion
            && (self.anim.borrow().busy
                || reveal_busy
                || state.open_t < 0.22
                || sync_pulse_active
                || flash_active);
        let ambient = !state.reduced_motion
            && (state.is_refreshing
                || (state.view == ViewMode::Dashboard
                    && !visible.is_empty()
                    && (state.config.ambient_motion
                        || (state.open_t < 2.4
                            && visible.iter().any(|p| {
                                matches!(
                                    p.status,
                                    ProviderStatus::Connected | ProviderStatus::RateLimited
                                )
                            })))));
        let caret_blink = !state.reduced_motion
            && (state.filter_active || matches!(state.rename, Some((_, false))));
        Ok(RenderOutcome {
            hit_zones,
            card_bounds,
            content_height,
            viewport_height,
            animating,
            ambient,
            caret_blink,
        })
    }

    unsafe fn draw_brand(
        &self,
        rt: &ID2D1RenderTarget,
        b: &BrushSet,
        pal: &Palette,
        state: &UiState<'_>,
    ) {
        let cy = HEADER_H * 0.5;
        let logo_cx = PAD_X + 9.0;
        let peak_used = state
            .report
            .providers
            .iter()
            .filter(|p| {
                !state.config.is_snapshot_hidden(p)
                    && matches!(
                        p.status,
                        ProviderStatus::Connected
                            | ProviderStatus::RateLimited
                            | ProviderStatus::Stale
                    )
            })
            .flat_map(|p| p.bars.iter().map(|b| b.used_percent))
            .filter(|v| v.is_finite())
            .fold(None::<f64>, |acc, v| Some(acc.map_or(v, |c| c.max(v))));
        let gauge_target = peak_used
            .map(|p| (p / 100.0).clamp(0.16, 1.0) as f32)
            .unwrap_or(0.72);
        let gauge_fill = self.anim.borrow_mut().scalar(
            ScalarKey::HeaderGauge,
            gauge_target,
            10.0,
            state.reduced_motion,
        );
        let gauge_spin = if state.is_refreshing && !state.reduced_motion {
            (state.time * 320.0) % 360.0
        } else {
            0.0
        };
        let gauge_arc_color = peak_used
            .map(|p| pal.bar_color(p))
            .unwrap_or(pal.accent);
        if !state.reduced_motion && (state.config.ambient_motion || state.is_refreshing) {
            let breath = 0.5 + 0.5 * (state.time * 2.1).sin();
            let aura_r = 10.5 + 2.2 * breath;
            let aura_b = b.set_scratch(with_alpha(gauge_arc_color, 0.10 + 0.14 * breath));
            rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: logo_cx, y: cy },
                    radiusX: aura_r,
                    radiusY: aura_r,
                },
                aura_b,
            );
        }
        let gauge_arc_brush = b.set_scratch(gauge_arc_color);
        self.icons.draw_gauge_logo(
            &self.d2d_factory,
            rt,
            logo_cx,
            cy,
            gauge_fill,
            gauge_spin,
            &b.track,
            gauge_arc_brush,
            &b.text_pri,
        );

        let brand_w = self
            .measure_text_width("Hoversage", &self.fmt_brand)
            .clamp(56.0, 100.0);
        let title_rect = D2D_RECT_F {
            left: PAD_X + 24.0,
            top: 0.0,
            right: PAD_X + 24.0 + brand_w + 4.0,
            bottom: HEADER_H,
        };
        self.draw_text(rt, "Hoversage", &self.fmt_brand, title_rect, &b.text_pri);

        // Live status pill (breathing dot while syncing, one-shot confirmation ring on sync finish)
        let connected = state
            .report
            .live_count(&state.config.hidden_providers, &state.config.hidden_accounts);
        let pill_text = if state.is_refreshing {
            "Syncing".to_string()
        } else if connected > 0 {
            format!("{connected} live")
        } else {
            "0 live".to_string()
        };
        let dot_pad = if state.is_refreshing { 9.0 } else { 0.0 };
        let pill_w = (self.measure_text_width(&pill_text, &self.fmt_pill) + 16.0 + dot_pad)
            .clamp(46.0, 82.0);
        let pill_left = PAD_X + 24.0 + brand_w + 8.0;
        let pill_rect = D2D_RECT_F {
            left: pill_left,
            top: cy - 10.0,
            right: pill_left + pill_w,
            bottom: cy + 10.0,
        };
        let pill_rr = D2D1_ROUNDED_RECT {
            rect: pill_rect,
            radiusX: 10.0,
            radiusY: 10.0,
        };
        rt.FillRoundedRectangle(
            &pill_rr,
            if connected > 0 && !state.is_refreshing {
                &b.accent_bg
            } else {
                &b.pill_bg
            },
        );
        if let Some(st) = state.sync_pulse_t.filter(|t| *t < 0.65 && !state.reduced_motion) {
            let ring_alpha = (1.0 - ease_out_cubic(st / 0.65)) * 0.7;
            let ring_b = b.set_scratch(with_alpha(pal.accent, ring_alpha));
            rt.DrawRoundedRectangle(&pill_rr, ring_b, 1.1, None);
        }
        if state.is_refreshing {
            let breathe = if state.reduced_motion {
                0.85
            } else {
                0.35 + 0.65 * (0.5 + 0.5 * (state.time * 6.5).sin())
            };
            let dot_b = b.set_scratch(with_alpha(pal.accent, breathe));
            rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F {
                        x: pill_left + 10.0,
                        y: cy,
                    },
                    radiusX: 2.3,
                    radiusY: 2.3,
                },
                dot_b,
            );
        }
        self.draw_text(
            rt,
            &pill_text,
            &self.fmt_pill,
            D2D_RECT_F {
                left: pill_rect.left + dot_pad,
                ..pill_rect
            },
            if connected > 0 && !state.is_refreshing {
                &b.accent_text
            } else {
                &b.text_sec
            },
        );
    }

    unsafe fn draw_header(
        &self,
        rt: &ID2D1RenderTarget,
        b: &BrushSet,
        pal: &Palette,
        w: f32,
        state: &UiState<'_>,
        hit_zones: &mut Vec<HitZone>,
    ) {
        let cy = HEADER_H * 0.5;
        if state.view == ViewMode::History {
            let rect = D2D_RECT_F {
                left: PAD_X,
                right: PAD_X + 54.0,
                top: cy - 12.0,
                bottom: cy + 12.0,
            };
            let action = UiAction::CloseSubView;
            let (hover, press) = self.animate_press_hover(action, rect, state.hover_point, state);
            rt.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect,
                    radiusX: 6.0,
                    radiusY: 6.0,
                },
                b.set_scratch(mix(pal.pill_bg, pal.btn_hover, hover.max(press))),
            );
            self.draw_text(rt, "‹  Back", &self.fmt_pill, rect, &b.text_pri);
            hit_zones.push(HitZone { rect, action });
            self.draw_text(
                rt,
                "Token History",
                &self.fmt_brand,
                D2D_RECT_F {
                    left: rect.right + 12.0,
                    right: w - 168.0,
                    top: 0.0,
                    bottom: HEADER_H,
                },
                &b.text_pri,
            );
        } else {
            self.draw_brand(rt, b, pal, state);
        }

        // Desktop app header controls: Pin (Always on Top), Refresh, Settings, Minimize, Close to Tray
        let btn_size = 26.0;
        let btn_gap = 4.0;
        let buttons = [
            UiAction::ToggleAlwaysOnTop,
            UiAction::Refresh,
            UiAction::ToggleSettings,
            UiAction::MinimizeWindow,
            UiAction::ClosePopup,
        ];
        let total_w = (buttons.len() as f32) * btn_size + ((buttons.len() - 1) as f32) * btn_gap;
        let mut bx = w - PAD_X - total_w;
        let by = cy - btn_size * 0.5;

        for action in buttons {
            let hit_r = D2D_RECT_F {
                left: bx,
                top: by,
                right: bx + btn_size,
                bottom: by + btn_size,
            };
            let (hv, pv) = self.animate_press_hover(action, hit_r, state.hover_point, state);
            let inset = pv * 0.7;
            let nudge_y = pv * 0.9;
            let r = D2D_RECT_F {
                left: hit_r.left + inset,
                top: hit_r.top + inset + nudge_y,
                right: hit_r.right - inset,
                bottom: hit_r.bottom - inset + nudge_y,
            };
            let active = (action == UiAction::ToggleSettings && state.view == ViewMode::Settings)
                || (action == UiAction::ToggleAlwaysOnTop && state.config.always_on_top);
            let rr = D2D1_ROUNDED_RECT {
                rect: r,
                radiusX: 7.0,
                radiusY: 7.0,
            };
            if active {
                rt.FillRoundedRectangle(&rr, &b.accent_bg);
            } else if hv > 0.0 {
                let hover_bg = b.set_scratch(with_alpha(pal.btn_hover, hv * (1.0 - 0.15 * pv)));
                rt.FillRoundedRectangle(&rr, hover_bg);
            }

            let icon_brush = if active {
                &b.accent
            } else {
                b.set_scratch(mix(pal.text_secondary, pal.text_primary, hv))
            };

            let icx = (r.left + r.right) * 0.5;
            let icy = (r.top + r.bottom) * 0.5;
            match action {
                UiAction::ToggleAlwaysOnTop => {
                    let pin_t = self.anim.borrow_mut().scalar(
                        ScalarKey::Toggle(UiAction::ToggleAlwaysOnTop),
                        if state.config.always_on_top { 1.0 } else { 0.0 },
                        22.0,
                        state.reduced_motion,
                    );
                    draw_pin_icon(rt, icx, icy, pin_t, icon_brush);
                }
                UiAction::Refresh => {
                    let angle = if state.reduced_motion {
                        0.0
                    } else if state.is_refreshing {
                        state.time * 400.0
                    } else {
                        hv * 90.0
                    };
                    self.icons.draw_refresh(rt, icx, icy, angle, icon_brush);
                }
                UiAction::ToggleSettings => draw_sliders_icon(rt, icx, icy, icon_brush),
                UiAction::MinimizeWindow => draw_minimize_icon(rt, icx, icy, icon_brush),
                UiAction::ClosePopup => draw_close_icon(rt, icx, icy, icon_brush),
                _ => {}
            }

            hit_zones.push(HitZone {
                rect: hit_r,
                action,
            });
            bx += btn_size + btn_gap;
        }
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn draw_dashboard(
        &self,
        rt: &ID2D1RenderTarget,
        b: &BrushSet,
        pal: &Palette,
        w: f32,
        h: f32,
        state: &UiState<'_>,
        visible: &[&ProviderSnapshot],
        show_filter: bool,
        body_hover: Option<(f32, f32)>,
        hit_zones: &mut Vec<HitZone>,
        card_bounds: &mut Vec<(D2D_RECT_F, AccountKey)>,
    ) -> (f32, bool) {
        let start_y = HEADER_H - state.scroll_y;
        let mut y = start_y + 10.0;

        if show_filter {
            let renaming = state.rename.is_some();
            let active = renaming || state.filter_active;
            let fr = D2D_RECT_F {
                left: PAD_X,
                top: y,
                right: w - PAD_X,
                bottom: y + 28.0,
            };
            let frr = D2D1_ROUNDED_RECT {
                rect: fr,
                radiusX: 8.0,
                radiusY: 8.0,
            };
            rt.FillRoundedRectangle(&frr, &b.card);
            rt.DrawRoundedRectangle(&frr, if active { &b.accent } else { &b.border }, 1.0, None);
            let caret = if active
                && (state.reduced_motion || ((state.time * 2.0) as u32).is_multiple_of(2))
            {
                "|"
            } else {
                ""
            };
            let mut field = D2D_RECT_F {
                left: fr.left + 28.0,
                top: fr.top,
                right: fr.right - 74.0,
                bottom: fr.bottom,
            };
            let (display, brush) = if let Some((draft, selected)) = state.rename {
                self.draw_text(
                    rt,
                    "Rename",
                    &self.fmt_pill,
                    D2D_RECT_F {
                        right: fr.left + 60.0,
                        ..fr
                    },
                    &b.accent_text,
                );
                field.left = fr.left + 62.0;
                if draft.is_empty() {
                    (format!("{caret}Use default name"), &b.text_muted)
                } else {
                    // Reserve the caret width even while hidden so long names never jump.
                    let limit = field.right - field.left - 6.0;
                    let tail = self.fit_text_tail(draft, &self.fmt_label, limit);
                    if selected {
                        rt.FillRectangle(
                            &D2D_RECT_F {
                                left: field.left - 2.0,
                                right: field.left
                                    + self.measure_text_width_uncached(tail, &self.fmt_label)
                                    + 2.0,
                                top: fr.top + 4.0,
                                bottom: fr.bottom - 4.0,
                            },
                            b.set_scratch(with_alpha(pal.accent, 0.22)),
                        );
                        (tail.to_owned(), &b.text_pri)
                    } else {
                        (format!("{tail}{caret}"), &b.text_pri)
                    }
                }
            } else if state.filter_query.is_empty() {
                (
                    if state.filter_active {
                        format!("Filter providers...{caret}")
                    } else {
                        "Filter providers...".to_string()
                    },
                    &b.text_muted,
                )
            } else {
                let limit = field.right - field.left - 6.0;
                let tail = self.fit_text_tail(state.filter_query, &self.fmt_label, limit);
                (format!("{tail}{caret}"), &b.text_pri)
            };
            if !renaming {
                draw_search_icon(rt, fr.left + 14.0, fr.top + 14.0, &b.text_muted);
            }
            self.draw_text(rt, &display, &self.fmt_label, field, brush);
            let button = D2D_RECT_F {
                left: fr.right - 70.0,
                right: fr.right - 28.0,
                top: fr.top + 4.0,
                bottom: fr.bottom - 4.0,
            };
            let highlighted = renaming || state.hot_only;
            let bg = if renaming && state.pressed_action == Some(UiAction::SaveRename) {
                with_alpha(pal.accent, 0.32)
            } else if renaming && is_hovered(body_hover, button) {
                with_alpha(pal.accent, 0.24)
            } else if highlighted {
                with_alpha(pal.accent, 0.16)
            } else if is_hovered(body_hover, button) {
                pal.btn_hover
            } else {
                pal.pill_bg
            };
            rt.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: button,
                    radiusX: 10.0,
                    radiusY: 10.0,
                },
                b.set_scratch(bg),
            );
            self.draw_text(
                rt,
                if renaming { "Save" } else { "Hot" },
                &self.fmt_pill,
                button,
                if highlighted {
                    &b.accent_text
                } else {
                    &b.text_sec
                },
            );
            hit_zones.push(HitZone {
                rect: button,
                action: if renaming {
                    UiAction::SaveRename
                } else {
                    UiAction::ToggleHotOnly
                },
            });
            let clear_r = D2D_RECT_F {
                left: fr.right - 24.0,
                top: fr.top + 2.0,
                right: fr.right - 2.0,
                bottom: fr.bottom - 2.0,
            };
            hit_zones.push(HitZone {
                rect: D2D_RECT_F {
                    right: button.left - 1.0,
                    ..fr
                },
                action: if renaming {
                    UiAction::FocusRename
                } else {
                    UiAction::FocusFilter
                },
            });
            draw_close_icon(
                rt,
                (clear_r.left + clear_r.right) * 0.5,
                (clear_r.top + clear_r.bottom) * 0.5,
                if is_hovered(body_hover, clear_r) {
                    &b.text_pri
                } else {
                    &b.text_muted
                },
            );
            hit_zones.push(HitZone {
                rect: clear_r,
                action: if renaming {
                    UiAction::CancelRename
                } else {
                    UiAction::ClearFilter
                },
            });
            y += FILTER_BAR_H;
        }

        if visible.is_empty()
            && !state.hot_only
            && state.is_refreshing
            && state.filter_query.is_empty()
        {
            // Pulsing skeleton card while the first sync runs
            let pulse = if state.reduced_motion {
                0.75
            } else {
                0.55 + 0.45 * (state.time * 4.0).sin().abs()
            };
            let top = y;
            let rr = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: PAD_X,
                    top,
                    right: w - PAD_X,
                    bottom: top + 96.0,
                },
                radiusX: 11.0,
                radiusY: 11.0,
            };
            rt.FillRoundedRectangle(&rr, &b.card);
            rt.DrawRoundedRectangle(&rr, &b.border, 1.0, None);
            let ghost = b.set_scratch(with_alpha(pal.track, pulse));
            for (dy, width) in [(14.0, 0.38), (44.0, 1.0), (70.0, 0.7)] {
                let full = w - PAD_X * 2.0 - 26.0;
                rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: PAD_X + 13.0,
                            top: top + dy,
                            right: PAD_X + 13.0 + full * width,
                            bottom: top + dy + if dy < 20.0 { 12.0 } else { 6.0 },
                        },
                        radiusX: 3.0,
                        radiusY: 3.0,
                    },
                    ghost,
                );
            }
            self.draw_text(
                rt,
                "Checking connected AI subscriptions...",
                &self.fmt_center_muted,
                D2D_RECT_F {
                    left: PAD_X,
                    top: top + 110.0,
                    right: w - PAD_X,
                    bottom: top + 130.0,
                },
                &b.text_muted,
            );
            return (
                160.0 + if show_filter { FILTER_BAR_H } else { 0.0 },
                false,
            );
        }

        if visible.is_empty() {
            let (title, msg) = if state.hot_only && state.filter_query.is_empty() {
                let hint = if state.filter_active {
                    "Press Esc to show all providers"
                } else {
                    "Press H to show all providers"
                };
                ("All limits are cool", hint)
            } else if !state.filter_query.is_empty() {
                (
                    "No matching tools",
                    "Press Esc to clear the filter or check Settings.",
                )
            } else {
                (
                    "Nothing connected",
                    "No AI tools detected yet.\nSign into one (Claude Code, Codex, Copilot, Kiro...) or turn on Show Offline in Settings.",
                )
            };
            self.draw_text(
                rt,
                title,
                &self.fmt_center_title,
                D2D_RECT_F {
                    left: PAD_X,
                    top: y + 30.0,
                    right: w - PAD_X,
                    bottom: y + 56.0,
                },
                &b.text_pri,
            );
            self.draw_text(
                rt,
                msg,
                &self.fmt_center_muted,
                D2D_RECT_F {
                    left: PAD_X + 12.0,
                    top: y + 62.0,
                    right: w - PAD_X - 12.0,
                    bottom: y + 134.0,
                },
                &b.text_muted,
            );
            return (
                160.0 + if show_filter { FILTER_BAR_H } else { 0.0 },
                false,
            );
        }

        let now = Utc::now();
        let compact = state.config.compact_mode;
        let gap = if compact { COMPACT_CARD_GAP } else { CARD_GAP };
        let mut reveal_busy = false;

        if state.config.show_total_tokens {
            let active_period = state.config.token_period;
            let bars = sparkline(&state.report.daily_tokens);
            if let Some(breakdown) = total_tokens_breakdown(visible, active_period, bars.is_some())
            {
                let card_h = if breakdown.active_total > 0 {
                    TOTAL_TOKENS_INSIGHT_CARD_H
                } else {
                    TOTAL_TOKENS_CARD_H
                } + if bars.is_some() { TREND_ROW_H } else { 0.0 };
                let card_rect = D2D_RECT_F {
                    left: PAD_X,
                    top: y,
                    right: w - PAD_X,
                    bottom: y + card_h,
                };
                let tok_hovered = is_hovered(body_hover, card_rect);
                let tok_hv = self.anim.borrow_mut().hover(
                    HoverKey::TotalTokensCard,
                    tok_hovered,
                    state.reduced_motion,
                );
                draw_card_shell(rt, b, pal, card_rect, tok_hv, body_hover, 0.0);

                let active_total = breakdown.active_total;
                let displayed_total = self.anim.borrow_mut().scalar(
                    ScalarKey::TotalTokensVal,
                    active_total as f32,
                    14.0,
                    state.reduced_motion,
                );
                let rolling = (displayed_total - active_total as f32).abs()
                    > (active_total as f32 * 0.005).max(1.0);
                let shown_total = if rolling {
                    displayed_total.max(0.0).round() as u64
                } else {
                    active_total
                };

                // Segmented Today / 7d / 30d toggle on the right with spring-sliding active pill
                let seg_h = 24.0;
                let seg_top = card_rect.top + (TOTAL_TOKENS_CARD_H - seg_h) * 0.5;
                let seg_widths: [(TokenPeriod, f32); 3] = [
                    (TokenPeriod::Today, 44.0),
                    (TokenPeriod::Week, 32.0),
                    (TokenPeriod::Month, 36.0),
                ];
                let seg_gap = 2.0;
                let seg_pad = 3.0;
                let group_w =
                    seg_widths.iter().map(|(_, sw)| *sw).sum::<f32>() + seg_gap * 2.0 + seg_pad * 2.0;
                let group_rect = D2D_RECT_F {
                    left: card_rect.right - 12.0 - group_w,
                    top: seg_top - seg_pad,
                    right: card_rect.right - 12.0,
                    bottom: seg_top + seg_h + seg_pad,
                };
                rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: group_rect,
                        radiusX: 8.0,
                        radiusY: 8.0,
                    },
                    &b.track,
                );

                // Compute target sliding pill rect for active segment
                let mut target_x = group_rect.left + seg_pad;
                let mut target_w = seg_widths[0].1;
                {
                    let mut x = group_rect.left + seg_pad;
                    for (period, sw) in seg_widths {
                        if period == active_period {
                            target_x = x;
                            target_w = sw;
                            break;
                        }
                        x += sw + seg_gap;
                    }
                }
                let pill_x = self.anim.borrow_mut().scalar(
                    ScalarKey::TokenSegX,
                    target_x,
                    22.0,
                    state.reduced_motion,
                );
                let pill_w = self.anim.borrow_mut().scalar(
                    ScalarKey::TokenSegW,
                    target_w,
                    22.0,
                    state.reduced_motion,
                );
                let sliding_rr = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: pill_x,
                        top: seg_top,
                        right: pill_x + pill_w,
                        bottom: seg_top + seg_h,
                    },
                    radiusX: 6.0,
                    radiusY: 6.0,
                };
                rt.FillRoundedRectangle(&sliding_rr, &b.accent_bg);
                rt.DrawRoundedRectangle(&sliding_rr, &b.accent, 1.0, None);

                let mut sx = group_rect.left + seg_pad;
                for (period, sw) in seg_widths {
                    let sr = D2D_RECT_F {
                        left: sx,
                        top: seg_top,
                        right: sx + sw,
                        bottom: seg_top + seg_h,
                    };
                    let action = UiAction::SetTokenPeriod(period);
                    let selected = active_period == period;
                    let hovered = is_hovered(body_hover, sr);
                    let focused = state.focused_action == Some(action);
                    if !selected && (hovered || focused) {
                        let srr = D2D1_ROUNDED_RECT {
                            rect: sr,
                            radiusX: 6.0,
                            radiusY: 6.0,
                        };
                        rt.FillRoundedRectangle(&srr, &b.pill_bg);
                        if focused {
                            rt.DrawRoundedRectangle(&srr, &b.accent, 1.0, None);
                        }
                    }
                    self.draw_text(
                        rt,
                        period.label(),
                        &self.fmt_pill,
                        sr,
                        if selected {
                            &b.accent_text
                        } else if hovered {
                            &b.text_pri
                        } else {
                            &b.text_muted
                        },
                    );
                    hit_zones.push(HitZone { rect: sr, action });
                    sx += sw + seg_gap;
                }

                // Left side: label + rolling total count + contributing provider count
                let left_r = group_rect.left - 8.0;
                self.draw_text(
                    rt,
                    "TOTAL TOKENS",
                    &self.fmt_section,
                    D2D_RECT_F {
                        left: card_rect.left + 13.0,
                        top: card_rect.top + 8.0,
                        right: left_r,
                        bottom: card_rect.top + 22.0,
                    },
                    &b.text_muted,
                );
                let total_label = format!("{} tok", format_tokens(shown_total));
                let total_w = self.measure_text_width(&total_label, &self.fmt_card_title);
                let val_brush = if rolling {
                    b.set_scratch(mix(pal.text_primary, pal.accent_text, 0.55))
                } else {
                    &b.text_pri
                };
                self.draw_text(
                    rt,
                    &total_label,
                    &self.fmt_card_title,
                    D2D_RECT_F {
                        left: card_rect.left + 13.0,
                        top: card_rect.top + 24.0,
                        right: (card_rect.left + 13.0 + total_w + 4.0).min(left_r),
                        bottom: card_rect.top + 46.0,
                    },
                    val_brush,
                );
                let sub_left = card_rect.left + 13.0 + total_w + 6.0;
                if sub_left + 36.0 < left_r {
                    let sub = format!(
                        "· {} {}",
                        breakdown.count,
                        if breakdown.count == 1 { "tool" } else { "tools" }
                    );
                    self.draw_text(
                        rt,
                        &sub,
                        &self.fmt_small,
                        D2D_RECT_F {
                            left: sub_left,
                            top: card_rect.top + 27.0,
                            right: left_r,
                            bottom: card_rect.top + 44.0,
                        },
                        &b.text_muted,
                    );
                }

                // 4px proportional stacked share bar + 1-line contributor legend (omitted when 0)
                if active_total > 0 && !breakdown.segments.is_empty() {
                    let bar_l = card_rect.left + 13.0;
                    let bar_r = card_rect.right - 13.0;
                    let bar_w = (bar_r - bar_l).max(0.0);
                    let bar_top = card_rect.top + 50.0;
                    let bar_h = 4.0;
                    let counts: [u64; 4] = [
                        breakdown.segments.first().map_or(0, |s| s.tokens),
                        breakdown.segments.get(1).map_or(0, |s| s.tokens),
                        breakdown.segments.get(2).map_or(0, |s| s.tokens),
                        breakdown.segments.get(3).map_or(0, |s| s.tokens),
                    ];
                    let n_segs = breakdown.segments.len().min(4);
                    let tones = pal.share_bar_tones();
                    let segs = share_bar_segments(bar_l, bar_w, SHARE_BAR_GAP_DIP, &counts[..n_segs]);
                    for (seg_idx, (sl, sr)) in segs.into_iter().enumerate() {
                        let sw = (sr - sl).max(0.0);
                        if sw > 0.2 {
                            let rad = (sw * 0.5).min(bar_h * 0.5);
                            let seg_brush = b.set_scratch(tones[seg_idx.min(3)]);
                            rt.FillRoundedRectangle(
                                &D2D1_ROUNDED_RECT {
                                    rect: D2D_RECT_F {
                                        left: sl,
                                        top: bar_top,
                                        right: sr,
                                        bottom: bar_top + bar_h,
                                    },
                                    radiusX: rad,
                                    radiusY: rad,
                                },
                                seg_brush,
                            );
                        }
                    }

                    let legend = format_share_legend(&breakdown, |text| {
                        self.measure_text_width(text, &self.fmt_small) <= bar_w
                    });
                    self.draw_text(
                        rt,
                        &legend,
                        &self.fmt_small,
                        D2D_RECT_F {
                            left: bar_l,
                            top: bar_top + bar_h + 5.0,
                            right: bar_r,
                            bottom: card_rect.top + TOTAL_TOKENS_INSIGHT_CARD_H - 7.0,
                        },
                        &b.text_sec,
                    );
                }

                if let Some(bars) = bars {
                    hit_zones.push(HitZone {
                        rect: D2D_RECT_F { top: card_rect.bottom - TREND_ROW_H, ..card_rect },
                        action: UiAction::OpenHistory,
                    });
                    let bottom = card_rect.bottom - 7.0;
                    let start = card_rect.left + 13.0;
                    let rects = trend_rects(start, bottom, bars);
                    let hovered = rects.iter().position(|&rect| is_hovered(body_hover, rect));
                    for (idx, rect) in rects.into_iter().enumerate() {
                        let fade = self.anim.borrow_mut().hover(
                            HoverKey::TrendBar(idx),
                            hovered == Some(idx),
                            state.reduced_motion,
                        );
                        let idle = if idx == 6 && hovered.is_none() {
                            pal.accent
                        } else {
                            pal.text_muted
                        };
                        rt.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect,
                                radiusX: 1.0,
                                radiusY: 1.0,
                            },
                            b.set_scratch(mix(idle, pal.accent, fade)),
                        );
                    }
                    let label = hovered.map(|i| trend_label(&week(&state.report.daily_tokens)[i], i == 6));
                    self.draw_text(
                        rt,
                        label.as_deref().unwrap_or("7d trend"),
                        &self.fmt_small,
                        D2D_RECT_F {
                            left: start + 69.0,
                            right: card_rect.right - 13.0,
                            top: bottom - 16.0,
                            bottom,
                        },
                        &b.text_muted,
                    );
                }
                y += card_h + gap;
            }
        }

        for (idx, provider) in visible.iter().enumerate() {
            if idx > 0 {
                y += gap;
            }
            let akey = provider.account_key();
            let collapsed = state.config.is_snapshot_collapsed(provider);
            let collapse_t = self.anim.borrow_mut().scalar(
                ScalarKey::Collapse(akey),
                if collapsed { 1.0 } else { 0.0 },
                20.0,
                state.reduced_motion,
            );
            let expanded_h = expanded_card_height(provider, compact, state.config.token_period);
            let ch = expanded_h + (38.0 - expanded_h) * collapse_t;
            let shown = reveal(state.intro_t, idx, state.reduced_motion);
            if shown < 1.0 {
                reveal_busy = true;
            }
            let top = y + (1.0 - shown) * 14.0;
            let card_rect = D2D_RECT_F {
                left: PAD_X,
                top,
                right: w - PAD_X,
                bottom: top + ch,
            };
            // Viewport culling: skip off-screen cards so scrolling stays O(visible) even with 22+ providers.
            if card_rect.bottom < HEADER_H - 6.0 || card_rect.top > h - FOOTER_H + 6.0 {
                self.anim.borrow_mut().hover(HoverKey::Card(akey), false, true);
                y += ch;
                continue;
            }

            // Keep the whole card out of left-click and keyboard navigation.
            let clipped = D2D_RECT_F {
                top: top.max(HEADER_H + 1.0),
                bottom: card_rect.bottom.min(h - FOOTER_H - 1.0),
                ..card_rect
            };
            if clipped.bottom > clipped.top {
                card_bounds.push((clipped, akey));
            }
            let card_hovered = is_hovered(body_hover, card_rect);
            let hv = self.anim.borrow_mut().hover(
                HoverKey::Card(akey),
                card_hovered,
                state.reduced_motion,
            );
            let sheen_alpha = if state.config.theme == ThemeMode::Dark {
                0.08
            } else {
                0.05
            };
            draw_card_shell(rt, b, pal, card_rect, hv, body_hover, sheen_alpha);

            let inner_l = card_rect.left + 12.0;
            let inner_r = card_rect.right - 12.0;

            let hdr_top = top + if compact { 8.0 } else { 10.0 - 2.0 * collapse_t };
            let hdr_bot = hdr_top + 22.0;
            let hdr_mid = (hdr_top + hdr_bot) * 0.5;

            // Smooth rotating collapse/expand chevron button
            let chev_r = D2D_RECT_F {
                left: inner_l - 4.0,
                top: hdr_top + 1.0,
                right: inner_l + 12.0,
                bottom: hdr_bot - 1.0,
            };
            let chev_hover = is_hovered(body_hover, chev_r);
            draw_chevron_icon(
                rt,
                inner_l + 3.0,
                hdr_mid,
                collapse_t,
                if chev_hover { &b.text_pri } else { &b.text_muted },
            );
            hit_zones.push(HitZone {
                rect: chev_r,
                action: UiAction::ToggleCollapseCard(akey),
            });

            // Small status dot
            let dot_brush = match provider.status {
                ProviderStatus::Connected => &b.accent,
                ProviderStatus::RateLimited | ProviderStatus::Expired | ProviderStatus::Error => {
                    &b.danger
                }
                ProviderStatus::Stale => &b.warn,
                ProviderStatus::NotDetected => &b.text_muted,
            };
            let dot_center = D2D_POINT_2F {
                x: inner_l + 16.5,
                y: hdr_mid,
            };
            if matches!(
                provider.status,
                ProviderStatus::Connected | ProviderStatus::RateLimited
            ) {
                let pulse_active = !state.reduced_motion
                    && (state.config.ambient_motion || state.is_refreshing || state.open_t < 2.4);
                let halo_color = if provider.status == ProviderStatus::RateLimited {
                    pal.danger
                } else {
                    pal.accent
                };
                let (halo_alpha, r) = if pulse_active {
                    let period = if provider.status == ProviderStatus::RateLimited {
                        1.8
                    } else {
                        2.6
                    };
                    let phase = ((state.time + idx as f32 * 0.55) / period).rem_euclid(1.0);
                    (0.55 * (1.0 - phase), 3.2 + 5.6 * ease_out_cubic(phase))
                } else {
                    (0.24, 5.2)
                };
                let halo = b.set_scratch(with_alpha(halo_color, halo_alpha));
                rt.DrawEllipse(
                    &D2D1_ELLIPSE {
                        point: dot_center,
                        radiusX: r,
                        radiusY: r,
                    },
                    halo,
                    1.2,
                    None,
                );
            }
            rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: dot_center,
                    radiusX: 3.2,
                    radiusY: 3.2,
                },
                dot_brush,
            );

            // Right header badge (collapsed shows tightest bar summary!)
            let right_pill: Option<(String, &ID2D1SolidColorBrush, &ID2D1SolidColorBrush)> =
                if collapsed {
                    collapsed_pill(provider, state.config.percent_display, b)
                } else {
                    match provider.status {
                        ProviderStatus::RateLimited => {
                            Some(("Limit hit".to_string(), &b.danger_bg, &b.danger_text))
                        }
                        ProviderStatus::Stale => Some((
                            provider
                                .badge
                                .clone()
                                .unwrap_or_else(|| "Cached".to_string()),
                            &b.warn_bg,
                            &b.warn_text,
                        )),
                        ProviderStatus::Expired => {
                            Some(("Expired".to_string(), &b.danger_bg, &b.danger_text))
                        }
                        ProviderStatus::Error => {
                            Some(("Error".to_string(), &b.danger_bg, &b.danger_text))
                        }
                        ProviderStatus::NotDetected => {
                            Some(("Offline".to_string(), &b.pill_bg, &b.text_muted))
                        }
                        ProviderStatus::Connected => provider
                            .badge
                            .as_ref()
                            .map(|txt| (txt.clone(), &b.accent_bg, &b.accent_text)),
                    }
                };

            let mut name_left = inner_l + 28.0;
            if state.config.show_provider_icons {
                crate::ui::icons::draw_provider_icon(
                    rt,
                    provider.id,
                    name_left + 8.0,
                    hdr_mid,
                    16.0,
                    &b.text_sec,
                );
                name_left += 21.0;
            }

            let star_rect = D2D_RECT_F {
                left: inner_r - 20.0,
                right: inner_r,
                top: hdr_top,
                bottom: hdr_bot,
            };
            let pinned = state.config.pinned_accounts.contains(&provider.key());
            let focused = state.focused_action.and_then(UiAction::card_account) == Some(akey);
            if is_hovered(body_hover, star_rect) {
                rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT { rect: star_rect, radiusX: 5.0, radiusY: 5.0 },
                    b.set_scratch(pal.btn_hover),
                );
            }
            if pinned || focused || hv > 0.01 {
                let brush = if pinned {
                    &b.accent_text
                } else {
                    b.set_scratch(with_alpha(
                        pal.text_secondary,
                        if focused { 0.85 } else { hv * 0.75 },
                    ))
                };
                self.draw_text(
                    rt,
                    if pinned { "★" } else { "☆" },
                    &self.fmt_pill,
                    star_rect,
                    brush,
                );
            }
            hit_zones.push(HitZone {
                rect: star_rect,
                action: UiAction::ToggleFavorite(akey),
            });

            let badge_right = star_rect.left - 4.0;
            // Leave room for the title and the copy button even as hover animates.
            let badge_budget = badge_right - name_left - 70.0;
            let mut left_limit = if let Some((btext, bg_b, fg_b)) = right_pill.filter(|_| badge_budget >= 48.0) {
                let bw = (self.measure_text_width(&btext, &self.fmt_pill) + 16.0)
                    .clamp(48.0, badge_budget.min(152.0));
                let br = D2D_RECT_F {
                    left: badge_right - bw,
                    top: hdr_top + 2.0,
                    right: badge_right,
                    bottom: hdr_bot - 2.0,
                };
                rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: br,
                        radiusX: 5.0,
                        radiusY: 5.0,
                    },
                    bg_b,
                );
                self.draw_text(rt, &btext, &self.fmt_pill, br, fg_b);
                badge_right - bw - 6.0
            } else {
                badge_right
            };

            // Quick single-provider Copy button with smooth fade + slide-in on card hover
            let copyable = matches!(
                provider.status,
                ProviderStatus::Connected | ProviderStatus::RateLimited | ProviderStatus::Stale
            );
            let copy_focused = state.focused_action == Some(UiAction::CopyProvider(akey));
            let copy_alpha = if copy_focused { 1.0 } else { hv };
            if copyable {
                let slide_dx = (1.0 - copy_alpha) * 4.0;
                let copy_r = D2D_RECT_F {
                    left: left_limit - 20.0,
                    top: hdr_top + 1.0,
                    right: left_limit,
                    bottom: hdr_bot - 1.0,
                };
                let copy_hv = is_hovered(body_hover, copy_r);
                if copy_hv {
                    let bg_b = b.set_scratch(with_alpha(pal.btn_hover, copy_alpha));
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: copy_r,
                            radiusX: 5.0,
                            radiusY: 5.0,
                        },
                        bg_b,
                    );
                }
                let icon_col = if copy_hv {
                    pal.accent_text
                } else {
                    pal.text_muted
                };
                let icon_b = b.set_scratch(with_alpha(icon_col, copy_alpha));
                draw_copy_icon(
                    rt,
                    (copy_r.left + copy_r.right) * 0.5 + slide_dx,
                    (copy_r.top + copy_r.bottom) * 0.5,
                    icon_b,
                );
                hit_zones.push(HitZone {
                        rect: copy_r,
                        action: UiAction::CopyProvider(akey),
                });
                left_limit -= 24.0;
            }

            // Provider name
            let max_name_w = (left_limit - name_left).max(40.0);
            let name_w = self
                .measure_text_width(provider.display_name(), &self.fmt_card_title)
                .clamp(20.0, max_name_w);
            let name_rect = D2D_RECT_F {
                left: name_left,
                top: hdr_top,
                right: (name_left + name_w + 4.0).min(left_limit).max(name_left),
                bottom: hdr_bot,
            };
            let linked = provider.id.usage_url().is_some();
            let name_hover = linked && is_hovered(body_hover, name_rect);
            if linked {
                hit_zones.push(HitZone {
                    rect: name_rect,
                    action: UiAction::OpenUsagePage(akey),
                });
            }
            self.draw_text(
                rt,
                provider.display_name(),
                &self.fmt_card_title,
                name_rect,
                if name_hover {
                    &b.accent_text
                } else {
                    &b.text_pri
                },
            );
            if name_hover {
                rt.DrawLine(
                    D2D_POINT_2F {
                        x: name_left,
                        y: hdr_bot - 2.0,
                    },
                    D2D_POINT_2F {
                        x: (name_left + name_w).min(left_limit),
                        y: hdr_bot - 2.0,
                    },
                    &b.accent_text,
                    1.0,
                    None,
                );
            }

            // Plan pill next to name
            if let Some(plan) = &provider.plan {
                let px = name_left + name_w + 8.0;
                let pw = (self.measure_text_width(plan, &self.fmt_pill) + 14.0)
                    .clamp(32.0, 88.0);
                if px + pw <= left_limit {
                    let pr = D2D_RECT_F {
                        left: px,
                        top: hdr_top + 2.0,
                        right: px + pw,
                        bottom: hdr_bot - 2.0,
                    };
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: pr,
                            radiusX: 5.0,
                            radiusY: 5.0,
                        },
                        &b.pill_bg,
                    );
                    self.draw_text(rt, plan, &self.fmt_pill, pr, &b.text_sec);
                }
            }

            if collapse_t < 0.99 {
                let body_clip_r = D2D_RECT_F {
                    left: card_rect.left + 1.0,
                    top: hdr_bot + 1.0,
                    right: (card_rect.right - 1.0).max(card_rect.left + 1.0),
                    bottom: (card_rect.bottom - 1.0).max(hdr_bot + 1.0),
                };
                let folding = collapse_t > 0.01;
                if folding {
                    rt.PushAxisAlignedClip(&body_clip_r, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                }
                let row_step = if compact { 27.0 } else { 35.0 };
                let bar_offset = if compact { 17.5 } else { 21.0 };
                let base_bar_h = if compact { 4.5 } else { 6.0 };
                let mut row_y = hdr_bot + if compact { 5.0 } else { 9.0 };

                for (bar_idx, bar) in provider.bars.iter().enumerate() {
                    let label_text = match &bar.detail {
                        Some(detail) if bar.resets_at.is_some() => {
                            format!("{} · {}", bar.label, detail)
                        }
                        _ => bar.label.clone(),
                    };

                    let raw_target_pct = match state.config.percent_display {
                        PercentDisplay::Used => bar.used_percent,
                        PercentDisplay::Remaining => bar.remaining_percent(),
                    };
                    let target_pct = if raw_target_pct.is_finite() {
                        raw_target_pct.clamp(0.0, 100.0)
                    } else {
                        0.0
                    };
                    let fill_frac = self.anim.borrow_mut().bar(
                        akey,
                        &bar.label,
                        (target_pct / 100.0) as f32,
                        state.reduced_motion,
                    );
                    let pct_val = fill_frac as f64 * 100.0;
                    let pct_str = if state.config.percent_display == PercentDisplay::Used {
                        format!("{}%", format_percent(settle(pct_val, target_pct)))
                    } else {
                        format!("{}% left", format_percent(settle(pct_val, target_pct)))
                    };
                    let row_rect = D2D_RECT_F {
                        left: inner_l,
                        top: row_y,
                        right: inner_r,
                        bottom: row_y + row_step - 4.0,
                    };
                    let row_hover = !folding && is_hovered(body_hover, row_rect);
                    let row_hv = self.anim.borrow_mut().hover(
                        HoverKey::BarRow(akey, bar_idx),
                        row_hover,
                        state.reduced_motion,
                    );
                    if row_hv > 0.01 {
                        let tint = b.set_scratch(with_alpha(pal.btn_hover, 0.42 * row_hv));
                        rt.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F {
                                    left: inner_l - 6.0,
                                    top: row_y - 2.0,
                                    right: inner_r + 6.0,
                                    bottom: row_y + bar_offset + base_bar_h + 4.0,
                                },
                                radiusX: 6.0,
                                radiusY: 6.0,
                            },
                            tint,
                        );
                    }
                    let eta = row_hover.then(|| bar.pace_label(provider.id, now)).flatten();
                    // Use the full metadata line for the projection instead of squeezing it into a chip.
                    let urgent_reset_when = if eta.is_none() && bar.used_percent.is_finite() && bar.used_percent >= 80.0
                    {
                        bar.resets_at.and_then(|resets| {
                            let secs = (resets - now).num_seconds();
                            (0..=30 * 60).contains(&secs).then(|| {
                                if row_hover && resets > now {
                                    format!("resets {}", format_reset_at(resets, now))
                                } else {
                                    format_reset_countdown(resets, now)
                                }
                            })
                        })
                    } else {
                        None
                    };

                    let meta_brush = if bar.used_percent >= 95.0 {
                        &b.danger_text
                    } else if bar.used_percent >= 80.0 {
                        &b.warn_text
                    } else {
                        &b.text_pri
                    };

                    let label_right = if let Some(when) = urgent_reset_when {
                        let chip_w =
                            (self.measure_text_width(&when, &self.fmt_pill) + 12.0).clamp(30.0, 132.0);
                        let chip_left = (inner_r - chip_w).max(inner_l + 120.0);
                        let chip_rect = D2D_RECT_F {
                            left: chip_left,
                            top: row_y,
                            right: inner_r,
                            bottom: row_y + 15.0,
                        };
                        let pct_right = (chip_left - 5.0).max(inner_l + 48.0);
                        let pct_w = self
                            .measure_text_width(&pct_str, &self.fmt_mono_right)
                            .ceil();
                        let val_left = (pct_right - pct_w).max(inner_l + 88.0).min(pct_right);
                        let label_r = (val_left - 8.0).max(inner_l + 48.0);
                        let label_brush = if row_hv > 0.01 {
                            b.set_scratch(mix(pal.text_secondary, pal.text_primary, row_hv * 0.85))
                        } else {
                            &b.text_sec
                        };
                        self.draw_text(
                            rt,
                            &label_text,
                            &self.fmt_label,
                            D2D_RECT_F {
                                left: inner_l,
                                top: row_y,
                                right: label_r,
                                bottom: row_y + 15.0,
                            },
                            label_brush,
                        );
                        self.draw_text(
                            rt,
                            &pct_str,
                            &self.fmt_mono_right,
                            D2D_RECT_F {
                                left: val_left,
                                top: row_y,
                                right: pct_right,
                                bottom: row_y + 15.0,
                            },
                            meta_brush,
                        );

                        let breath = if !state.reduced_motion && state.config.ambient_motion {
                            0.5 + 0.5 * (state.time * 2.4 + bar_idx as f32 * 0.7).sin()
                        } else {
                            0.0
                        };
                        let (chip_bg, chip_border, chip_text) = pal.reset_chip_colors(breath);
                        let chip_rr = D2D1_ROUNDED_RECT {
                            rect: chip_rect,
                            radiusX: 4.5,
                            radiusY: 4.5,
                        };
                        let chip_bg_b = b.set_scratch(chip_bg);
                        rt.FillRoundedRectangle(&chip_rr, chip_bg_b);
                        let chip_border_b = b.set_scratch(chip_border);
                        rt.DrawRoundedRectangle(&chip_rr, chip_border_b, 0.9, None);
                        let chip_text_b = b.set_scratch(chip_text);
                        self.draw_text(rt, &when, &self.fmt_pill, chip_rect, chip_text_b);
                        label_r
                    } else {
                        let meta_str = if let Some(resets) = bar.resets_at {
                            let when = if let Some(eta) = &eta {
                                format!("resets {} · {eta}", format_reset_at(resets, now))
                            } else if row_hover && resets > now {
                                format!("resets {}", format_reset_at(resets, now))
                            } else {
                                format_reset_countdown(resets, now)
                            };
                            format!("{pct_str} · {when}")
                        } else if let Some(detail) = &bar.detail {
                            format!("{pct_str} · {detail}")
                        } else {
                            pct_str
                        };

                        let fmt = if eta.is_some() { &self.fmt_small } else { &self.fmt_mono_right };
                        let meta_w = self.measure_text_width(&meta_str, fmt).ceil();
                        let val_left = (inner_r - meta_w - 4.0).max(inner_l + 56.0);
                        let label_r = (val_left - 8.0).max(inner_l + 48.0);
                        let label_brush = if row_hv > 0.01 {
                            b.set_scratch(mix(pal.text_secondary, pal.text_primary, row_hv * 0.85))
                        } else {
                            &b.text_sec
                        };
                        self.draw_text(
                            rt,
                            &label_text,
                            &self.fmt_label,
                            D2D_RECT_F {
                                left: inner_l,
                                top: row_y,
                                right: label_r,
                                bottom: row_y + 15.0,
                            },
                            label_brush,
                        );
                        self.draw_text(
                            rt,
                            &meta_str,
                            fmt,
                            D2D_RECT_F {
                                left: val_left,
                                top: row_y,
                                right: inner_r,
                                bottom: row_y + 15.0,
                            },
                            meta_brush,
                        );
                        label_r
                    };
                    let _ = label_right;

                    let bar_h = base_bar_h + row_hv * 1.1;
                    let bar_top = row_y + bar_offset - row_hv * 0.55;
                    let bar_bot = bar_top + bar_h;
                    let rad = bar_h * 0.5;
                    let full_w = (inner_r - inner_l).max(0.0);
                    if full_w > 0.0 {
                        rt.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F {
                                    left: inner_l,
                                    top: bar_top,
                                    right: inner_r,
                                    bottom: bar_bot,
                                },
                                radiusX: rad,
                                radiusY: rad,
                            },
                            &b.track,
                        );

                        // The track edge already marks exhaustion.
                        let marks = state
                            .config
                            .alert_preset
                            .thresholds()
                            .iter()
                            .filter(|&&t| t < 100.0)
                            .map(|&t| match state.config.percent_display {
                                PercentDisplay::Used => t as f32 / 100.0,
                                PercentDisplay::Remaining => (100.0 - t) as f32 / 100.0,
                            });
                        let track_tick = b.set_scratch(with_alpha(pal.border, 0.9));
                        for mark in marks.clone() {
                            if fill_frac <= mark {
                                let mx = inner_l + full_w * mark;
                                rt.DrawLine(
                                    D2D_POINT_2F { x: mx, y: bar_top },
                                    D2D_POINT_2F { x: mx, y: bar_bot },
                                    track_tick,
                                    1.0,
                                    None,
                                );
                            }
                        }

                        if fill_frac > 0.005 {
                            let fill_w = (full_w * fill_frac).max(bar_h);
                            let fill_col = pal.bar_color(bar.used_percent);
                            let fill_brush = b.set_scratch(fill_col);
                            let fill_rect = D2D_RECT_F {
                                left: inner_l,
                                top: bar_top,
                                right: (inner_l + fill_w).min(inner_r),
                                bottom: bar_bot,
                            };
                            rt.FillRoundedRectangle(
                                &D2D1_ROUNDED_RECT {
                                    rect: fill_rect,
                                    radiusX: rad,
                                    radiusY: rad,
                                },
                                fill_brush,
                            );
                            // Whisper-subtle reserve notches when the bar extends past the threshold marks
                            let fill_tick = b.set_scratch(with_alpha(pal.bg, 0.34));
                            for mark in marks {
                                if fill_frac > mark + 0.02 {
                                    let mx = inner_l + full_w * mark;
                                    rt.DrawLine(
                                        D2D_POINT_2F {
                                            x: mx,
                                            y: bar_top + 1.0,
                                        },
                                        D2D_POINT_2F {
                                            x: mx,
                                            y: bar_bot - 1.0,
                                        },
                                        fill_tick,
                                        1.0,
                                        None,
                                    );
                                }
                            }
                            // Crisp bright leading tip glint on active partial bars
                            if fill_frac > 0.03 && fill_frac < 0.985 {
                                let tip_col = mix(
                                    fill_col,
                                    D2D1_COLOR_F {
                                        r: 1.0,
                                        g: 1.0,
                                        b: 1.0,
                                        a: 1.0,
                                    },
                                    0.38 + 0.18 * row_hv,
                                );
                                let tip_center = D2D_POINT_2F {
                                    x: fill_rect.right - rad,
                                    y: (bar_top + bar_bot) * 0.5,
                                };
                                if !state.reduced_motion
                                    && (state.config.ambient_motion || row_hv > 0.05)
                                    && (bar.used_percent >= 80.0 || row_hv > 0.05)
                                {
                                    let pulse = 0.5 + 0.5 * (state.time * 3.2 + bar_idx as f32).sin();
                                    let glow_a = (0.18 + 0.22 * pulse).max(0.32 * row_hv);
                                    let glow_r = rad * (1.55 + 0.45 * pulse + 0.35 * row_hv);
                                    let glow_b = b.set_scratch(with_alpha(fill_col, glow_a));
                                    rt.FillEllipse(
                                        &D2D1_ELLIPSE {
                                            point: tip_center,
                                            radiusX: glow_r,
                                            radiusY: glow_r,
                                        },
                                        glow_b,
                                    );
                                }
                                let tip_b = b.set_scratch(tip_col);
                                rt.FillEllipse(
                                    &D2D1_ELLIPSE {
                                        point: tip_center,
                                        radiusX: rad * 0.72,
                                        radiusY: rad * 0.72,
                                    },
                                    tip_b,
                                );
                            }
                            // Live shimmer while refreshing, completion sweep after sync, OR periodic ambient glass sheen
                            let (sweep_pos, sweep_alpha) = if state.is_refreshing
                                && !state.reduced_motion
                            {
                                (
                                    Some(
                                        ((state.time * 0.8 + bar_idx as f32 * 0.15).rem_euclid(1.0)
                                            * 1.4
                                            - 0.2)
                                            * full_w,
                                    ),
                                    0.35,
                                )
                            } else if let Some(st) =
                                state.sync_pulse_t.filter(|_| !state.reduced_motion)
                            {
                                let p = (st - bar_idx as f32 * 0.05) / 0.52;
                                (
                                    (0.0..=1.0).contains(&p).then_some((p * 1.3 - 0.15) * full_w),
                                    0.28,
                                )
                            } else if state.config.ambient_motion && !state.reduced_motion {
                                let cycle = 5.4;
                                let phase = ((state.time + idx as f32 * 0.45 + bar_idx as f32 * 0.22)
                                    .rem_euclid(cycle))
                                    / 0.95;
                                (
                                    (0.0..=1.0)
                                        .contains(&phase)
                                        .then_some((phase * 1.35 - 0.2) * full_w),
                                    0.18 + 0.10 * row_hv,
                                )
                            } else {
                                (None, 0.0)
                            };
                            if let Some(sweep) = sweep_pos {
                                let shine = b.set_scratch(D2D1_COLOR_F {
                                    r: 1.0,
                                    g: 1.0,
                                    b: 1.0,
                                    a: sweep_alpha,
                                });
                                rt.PushAxisAlignedClip(&fill_rect, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                                rt.FillRoundedRectangle(
                                    &D2D1_ROUNDED_RECT {
                                        rect: D2D_RECT_F {
                                            left: inner_l + sweep,
                                            top: bar_top,
                                            right: inner_l + sweep + 36.0,
                                            bottom: bar_bot,
                                        },
                                        radiusX: rad,
                                        radiusY: rad,
                                    },
                                    shine,
                                );
                                rt.PopAxisAlignedClip();
                            }
                        }
                        if let Some(pace) = bar.pace_position(provider.id, now, state.config.percent_display) {
                            let x = (inner_l + full_w * pace).floor() + 0.5;
                            let on_fill = fill_frac > 0.005 && full_w * pace <= (full_w * fill_frac).max(bar_h);
                            let tick = if on_fill { &b.card } else { &b.text_pri };
                            rt.DrawLine(
                                D2D_POINT_2F {
                                    x,
                                    y: bar_top - 1.5,
                                },
                                D2D_POINT_2F {
                                    x,
                                    y: bar_bot + 1.5,
                                },
                                tick,
                                1.0,
                                None,
                            );
                        }
                    }

                    row_y += row_step;
                }

                for (
                    line,
                    FooterLine {
                        text: mut foot_text,
                        trend,
                    },
                ) in card_footer_lines(provider, compact, state.config.token_period)
                    .into_iter()
                    .flatten()
                    .enumerate()
                {
                    let ftop = row_y + 1.0 + line as f32 * 16.0;
                    let mut foot_r = D2D_RECT_F {
                        left: inner_l,
                        top: ftop,
                        right: inner_r,
                        bottom: ftop + 16.0,
                    };
                    if let Some(bars) = trend {
                        let width = self.measure_text_width(&foot_text, &self.fmt_small);
                        if let Some(rects) = inline_trend_rects(foot_r, width, bars) {
                            // Reserve the same slot during hover so the bars never move.
                            foot_r.right = rects[0].left - 8.0;
                            let hovered = rects
                                .iter()
                                .position(|&r| !folding && is_hovered(body_hover, r));
                            for (i, rect) in rects.into_iter().enumerate() {
                                let fade = self.anim.borrow_mut().hover(
                                    HoverKey::AccountTrend(akey, i),
                                    hovered == Some(i),
                                    state.reduced_motion,
                                );
                                rt.FillRoundedRectangle(
                                    &D2D1_ROUNDED_RECT {
                                        rect,
                                        radiusX: 1.0,
                                        radiusY: 1.0,
                                    },
                                    b.set_scratch(mix(pal.text_muted, pal.accent, fade)),
                                );
                            }
                            if let Some(i) = hovered {
                                foot_text = trend_label(&week(&provider.daily_tokens)[i], i == 6);
                            }
                        }
                    }
                    let console_link = provider.id == ProviderId::MistralVibe
                        && provider.status == ProviderStatus::Connected
                        && line == 0;
                    let brush = if console_link {
                        let width = self.measure_text_width(&foot_text, &self.fmt_small);
                        if !folding {
                            hit_zones.push(HitZone {
                                rect: D2D_RECT_F {
                                    right: (foot_r.left + width + 6.0).min(foot_r.right),
                                    ..foot_r
                                },
                                action: UiAction::OpenConsoleLink(akey),
                            });
                        }
                        &b.accent_text
                    } else {
                        &b.text_muted
                    };
                    self.draw_text(rt, &foot_text, &self.fmt_small, foot_r, brush);
                }

                if folding {
                    rt.PopAxisAlignedClip();
                }
            }

            // Staggered card entrance veil
            if shown < 1.0 {
                let veil = b.set_scratch(with_alpha(pal.bg, 1.0 - shown));
                rt.FillRectangle(
                    &D2D_RECT_F {
                        left: card_rect.left - 2.0,
                        top: card_rect.top - 2.0,
                        right: card_rect.right + 2.0,
                        bottom: card_rect.bottom + 2.0,
                    },
                    veil,
                );
            }

            y += ch;
        }

        ((y - start_y) + 12.0, reveal_busy)
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn draw_settings(
        &self,
        rt: &ID2D1RenderTarget,
        b: &BrushSet,
        pal: &Palette,
        w: f32,
        state: &UiState<'_>,
        body_hover: Option<(f32, f32)>,
        hit_zones: &mut Vec<HitZone>,
    ) -> (f32, bool) {
        let start_y = HEADER_H - state.scroll_y;
        let mut y = start_y + 12.0;

        let window_prefs: [(&str, PrefControl, UiAction); WINDOW_PREFS_COUNT] = [
            (
                "Always on Top",
                PrefControl::Toggle(state.config.always_on_top),
                UiAction::SettingsAlwaysOnTop,
            ),
            (
                "Auto-hide on Click Away",
                PrefControl::Toggle(state.config.auto_hide_on_blur),
                UiAction::ToggleAutoHide,
            ),
            (
                "Compact Mode",
                PrefControl::Toggle(state.config.compact_mode),
                UiAction::ToggleCompactMode,
            ),
            (
                "Window Opacity",
                PrefControl::Pill {
                    text: state.config.opacity_label(),
                    accent: state.config.window_opacity < 100,
                    swatch: false,
                },
                UiAction::CycleOpacity,
            ),
            (
                "Global Hotkey",
                PrefControl::Pill {
                    text: state.config.effective_hotkey_preset().label().to_string(),
                    accent: state.config.effective_hotkey_preset()
                        != crate::config::HotkeyPreset::Off,
                    swatch: false,
                },
                UiAction::ToggleGlobalHotkey,
            ),
            (
                "Start with Windows",
                PrefControl::Toggle(state.autostart_enabled),
                UiAction::ToggleAutostart,
            ),
            (
                "Windows Search Shortcut",
                PrefControl::Toggle(state.shortcut_enabled),
                UiAction::ToggleShortcut,
            ),
        ];

        let display_prefs: [(&str, PrefControl, UiAction); DISPLAY_PREFS_COUNT] = [
            (
                "Appearance",
                PrefControl::Pill {
                    text: state.config.theme_label().to_string(),
                    accent: false,
                    swatch: false,
                },
                UiAction::CycleTheme,
            ),
            (
                "Accent Color",
                PrefControl::Pill {
                    text: state.config.accent.label().to_string(),
                    accent: true,
                    swatch: true,
                },
                UiAction::CycleAccent,
            ),
            (
                "Bar Display",
                PrefControl::Pill {
                    text: match state.config.percent_display {
                        PercentDisplay::Used => "% Used".to_string(),
                        PercentDisplay::Remaining => "% Remaining".to_string(),
                    },
                    accent: false,
                    swatch: false,
                },
                UiAction::TogglePercentDisplay,
            ),
            (
                "Provider Icons",
                PrefControl::Toggle(state.config.show_provider_icons),
                UiAction::ToggleProviderIcons,
            ),
            (
                "Total Tokens Summary",
                PrefControl::Toggle(state.config.show_total_tokens),
                UiAction::ToggleShowTotalTokens,
            ),
            (
                "Token Window",
                PrefControl::Pill {
                    text: state.config.token_period.label().to_string(),
                    accent: state.config.token_period != TokenPeriod::Today,
                    swatch: false,
                },
                UiAction::CycleTokenPeriod,
            ),
            (
                "Card Order",
                PrefControl::Pill {
                    text: state.config.sort_order.label().to_string(),
                    accent: state.config.sort_order != SortOrder::Default,
                    swatch: false,
                },
                UiAction::CycleSortOrder,
            ),
            (
                "Auto-Refresh",
                PrefControl::Pill {
                    text: format!("Every {}", state.config.refresh_label()),
                    accent: false,
                    swatch: false,
                },
                UiAction::CycleRefreshInterval,
            ),
            (
                "Show Offline Providers",
                PrefControl::Toggle(state.config.show_disconnected),
                UiAction::ToggleShowDisconnected,
            ),
            (
                "Ambient Motion",
                PrefControl::Toggle(state.config.ambient_motion),
                UiAction::ToggleAmbientMotion,
            ),
        ];

        let alert_prefs: [(&str, PrefControl, UiAction); ALERT_PREFS_COUNT] = [
            (
                "Limit Alerts",
                PrefControl::Toggle(state.config.limit_alerts),
                UiAction::ToggleLimitAlerts,
            ),
            (
                "Alert Sound",
                PrefControl::Toggle(state.config.alert_sound),
                UiAction::ToggleAlertSound,
            ),
            (
                "Alert Levels",
                PrefControl::Pill {
                    text: state.config.alert_preset.label().to_string(),
                    accent: state.config.alert_preset != crate::config::AlertPreset::Standard,
                    swatch: false,
                },
                UiAction::CycleAlertPreset,
            ),
        ];

        let mut busy = false;
        y = self.draw_pref_section(
            rt,
            b,
            pal,
            w,
            y,
            0,
            "WINDOW & APP",
            &window_prefs,
            state,
            body_hover,
            hit_zones,
            &mut busy,
        ) + 14.0;

        y = self.draw_pref_section(
            rt,
            b,
            pal,
            w,
            y,
            1,
            "DISPLAY & SYNC",
            &display_prefs,
            state,
            body_hover,
            hit_zones,
            &mut busy,
        ) + 14.0;

        y = self.draw_pref_section(
            rt,
            b,
            pal,
            w,
            y,
            2,
            "ALERTS",
            &alert_prefs,
            state,
            body_hover,
            hit_zones,
            &mut busy,
        ) + 14.0;

        let provider_rows = provider_setting_rows(state.report, state.config);
        let provider_prefs: Vec<(&str, PrefControl, UiAction)> = provider_rows
            .iter()
            .map(|r| {
                (
                    r.label.as_str(),
                    PrefControl::ProviderToggle {
                        shown: r.shown,
                        live: r.live,
                    },
                    r.action,
                )
            })
            .collect();
        y = self.draw_pref_section(
            rt,
            b,
            pal,
            w,
            y,
            3,
            "PROVIDERS",
            &provider_prefs,
            state,
            body_hover,
            hit_zones,
            &mut busy,
        ) + 16.0;
        (y - start_y, busy)
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn draw_pref_section(
        &self,
        rt: &ID2D1RenderTarget,
        b: &BrushSet,
        pal: &Palette,
        w: f32,
        y: f32,
        section_idx: usize,
        title: &str,
        prefs: &[(&str, PrefControl, UiAction)],
        state: &UiState<'_>,
        body_hover: Option<(f32, f32)>,
        hit_zones: &mut Vec<HitZone>,
        busy: &mut bool,
    ) -> f32 {
        let shown = reveal(state.intro_t, section_idx, state.reduced_motion);
        if shown < 1.0 {
            *busy = true;
        }
        let off = (1.0 - shown) * 12.0;
        let sec_y = y + off;

        self.draw_text(
            rt,
            title,
            &self.fmt_section,
            D2D_RECT_F {
                left: PAD_X + 2.0,
                top: sec_y,
                right: w - PAD_X,
                bottom: sec_y + 16.0,
            },
            &b.text_muted,
        );
        let box_y = sec_y + 22.0;
        let box_h = prefs.len() as f32 * SETTINGS_ROW_H;
        let rr = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: PAD_X,
                top: box_y,
                right: w - PAD_X,
                bottom: box_y + box_h,
            },
            radiusX: 11.0,
            radiusY: 11.0,
        };
        rt.FillRoundedRectangle(&rr, &b.card);
        rt.DrawRoundedRectangle(&rr, &b.border, 1.0, None);

        for (i, (label, control, action)) in prefs.iter().enumerate() {
            let ry = box_y + i as f32 * SETTINGS_ROW_H;
            if i > 0 {
                rt.DrawLine(
                    D2D_POINT_2F {
                        x: PAD_X + 12.0,
                        y: ry,
                    },
                    D2D_POINT_2F {
                        x: w - PAD_X - 12.0,
                        y: ry,
                    },
                    &b.border,
                    1.0,
                    None,
                );
            }
            let row_rect = D2D_RECT_F {
                left: PAD_X + 1.0,
                top: ry + 1.0,
                right: w - PAD_X - 1.0,
                bottom: ry + SETTINGS_ROW_H - 1.0,
            };
            let (hv, pv) = self.animate_press_hover(*action, row_rect, body_hover, state);
            if hv > 0.0 {
                let hbg = b.set_scratch(with_alpha(pal.btn_hover, hv * (1.0 - 0.2 * pv)));
                rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: row_rect,
                        radiusX: 8.0,
                        radiusY: 8.0,
                    },
                    hbg,
                );
            }
            match control {
                PrefControl::Toggle(is_on) => {
                    self.draw_text(
                        rt,
                        label,
                        &self.fmt_label,
                        D2D_RECT_F {
                            left: PAD_X + 13.0,
                            top: ry,
                            right: w - PAD_X - 52.0,
                            bottom: ry + SETTINGS_ROW_H,
                        },
                        &b.text_pri,
                    );
                    let on_t = self.anim.borrow_mut().scalar(
                        ScalarKey::Toggle(*action),
                        if *is_on { 1.0 } else { 0.0 },
                        22.0,
                        state.reduced_motion,
                    );
                    draw_animated_toggle(
                        rt,
                        b,
                        pal,
                        w - PAD_X - 12.0,
                        ry + SETTINGS_ROW_H * 0.5,
                        on_t,
                    );
                }
                PrefControl::ProviderToggle { shown, live } => {
                    let on_t = self.anim.borrow_mut().scalar(
                        ScalarKey::Toggle(*action),
                        if *shown { 1.0 } else { 0.0 },
                        22.0,
                        state.reduced_motion,
                    );
                    rt.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: D2D_POINT_2F {
                                x: PAD_X + 16.0,
                                y: ry + SETTINGS_ROW_H * 0.5,
                            },
                            radiusX: 2.8,
                            radiusY: 2.8,
                        },
                        if !*shown {
                            &b.track
                        } else if *live {
                            &b.accent
                        } else {
                            &b.text_muted
                        },
                    );
                    self.draw_text(
                        rt,
                        label,
                        &self.fmt_label,
                        D2D_RECT_F {
                            left: PAD_X + 27.0,
                            top: ry,
                            right: w - PAD_X - 52.0,
                            bottom: ry + SETTINGS_ROW_H,
                        },
                        if *shown {
                            &b.text_pri
                        } else {
                            &b.text_muted
                        },
                    );
                    draw_animated_toggle(
                        rt,
                        b,
                        pal,
                        w - PAD_X - 12.0,
                        ry + SETTINGS_ROW_H * 0.5,
                        on_t,
                    );
                }
                PrefControl::Pill {
                    text,
                    accent,
                    swatch,
                } => {
                    let swatch_pad = if *swatch { 11.0 } else { 0.0 };
                    let pw = (self.measure_text_width(text, &self.fmt_pill) + 18.0 + swatch_pad)
                        .clamp(48.0, 124.0);
                    self.draw_text(
                        rt,
                        label,
                        &self.fmt_label,
                        D2D_RECT_F {
                            left: PAD_X + 13.0,
                            top: ry,
                            right: w - PAD_X - 20.0 - pw,
                            bottom: ry + SETTINGS_ROW_H,
                        },
                        &b.text_pri,
                    );
                    let pr = D2D_RECT_F {
                        left: w - PAD_X - 12.0 - pw,
                        top: ry + 6.5,
                        right: w - PAD_X - 12.0,
                        bottom: ry + SETTINGS_ROW_H - 6.5,
                    };
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: pr,
                            radiusX: 6.0,
                            radiusY: 6.0,
                        },
                        if *accent { &b.accent_bg } else { &b.pill_bg },
                    );
                    if *swatch {
                        rt.FillEllipse(
                            &D2D1_ELLIPSE {
                                point: D2D_POINT_2F {
                                    x: pr.left + 10.5,
                                    y: ry + SETTINGS_ROW_H * 0.5,
                                },
                                radiusX: 3.2,
                                radiusY: 3.2,
                            },
                            &b.accent,
                        );
                    }
                    self.draw_text(
                        rt,
                        text,
                        &self.fmt_pill,
                        D2D_RECT_F {
                            left: pr.left + swatch_pad,
                            ..pr
                        },
                        if *accent {
                            &b.accent_text
                        } else {
                            &b.text_sec
                        },
                    );
                }
            }
            hit_zones.push(HitZone {
                rect: row_rect,
                action: *action,
            });
        }

        veil_section(rt, b, pal, w, sec_y, box_y + box_h, shown);
        y + 22.0 + box_h
    }

    unsafe fn draw_history(
        &self,
        rt: &ID2D1RenderTarget,
        b: &BrushSet,
        pal: &Palette,
        w: f32,
        state: &UiState<'_>,
        hover: Option<(f32, f32)>,
    ) -> (f32, bool) {
        let days = crate::history::recent(state.report, 30);
        let total = token_sum(&days);
        let peak = days.iter().max_by_key(|day| day.1);
        let max = peak.map_or(0, |day| day.1);
        let start = HEADER_H - state.scroll_y;
        let shown = reveal(state.intro_t, 0, state.reduced_motion);
        let top = start + CARD_GAP;
        let left = PAD_X + 12.0;
        let right = w - left;
        let rect = |left, top, right, bottom| D2D_RECT_F {
            left,
            top,
            right,
            bottom,
        };
        let card = |y, height| {
            draw_card_shell(
                rt,
                b,
                pal,
                rect(PAD_X, y, w - PAD_X, y + height),
                0.0,
                None,
                0.0,
            );
        };
        card(top, HISTORY_CHART_H);
        let baseline = top + 142.0;
        let step = (right - left) / 30.0;
        let mut selected = days.last();
        for (i, day) in days.iter().enumerate() {
            let x = left + i as f32 * step;
            let slot = rect(x, top + 40.0, x + step, baseline);
            let active = hover.is_some_and(|(x, y)| {
                x >= slot.left && x < slot.right && y >= slot.top && y <= slot.bottom
            });
            if active {
                selected = Some(day);
            }
            let fade = self.anim.borrow_mut().hover(
                HoverKey::TrendBar(7 + i),
                active,
                state.reduced_motion,
            );
            let height = (102.0 * day.1 as f32 / max.max(1) as f32)
                .round()
                .max(if day.1 == 0 { 2.0 } else { 4.0 });
            let bar = rect(
                (x + 1.5).round(),
                baseline - height,
                (x + step - 1.5).round(),
                baseline,
            );
            let base = if i == 29 { pal.accent } else { pal.text_muted };
            rt.FillRectangle(&bar, b.set_scratch(mix(base, pal.accent, fade)));
        }
        self.draw_text(
            rt,
            "DAILY TOKENS",
            &self.fmt_section,
            rect(left, top + 8.0, left + 110.0, top + 31.0),
            &b.text_muted,
        );
        if let Some(day) = selected {
            self.draw_text(
                rt,
                &trend_label(day, Some(day) == days.last()),
                &self.fmt_mono_right,
                rect(left + 110.0, top + 8.0, right, top + 31.0),
                &b.accent_text,
            );
        }
        if let Some((oldest, _)) = days.first() {
            self.draw_text(
                rt,
                &day_label(oldest),
                &self.fmt_small,
                rect(left, baseline + 2.0, left + 80.0, baseline + 20.0),
                &b.text_muted,
            );
        }
        self.draw_text(
            rt,
            "Today",
            &self.fmt_small,
            rect(right - 32.0, baseline + 2.0, right, baseline + 20.0),
            &b.text_muted,
        );
        rt.FillRectangle(&rect(left, top + 168.0, right, top + 169.0), &b.border);

        let peak_label = peak
            .filter(|d| d.1 > 0)
            .map(|d| trend_label(d, Some(d) == days.last()))
            .unwrap_or_else(|| "—".into());
        for (x, end, label, value) in [
            (left, left + 100.0, "30d Total", format_tokens(total)),
            (
                left + 104.0,
                left + 204.0,
                "Daily Avg",
                format_tokens(total / 30),
            ),
            (left + 208.0, right, "Peak Day", peak_label),
        ] {
            self.draw_text(
                rt,
                label,
                &self.fmt_small,
                rect(x, top + 175.0, end, top + 192.0),
                &b.text_muted,
            );
            self.draw_text(
                rt,
                &value,
                &self.fmt_card_title,
                rect(x, top + 193.0, end, top + 215.0),
                &b.text_pri,
            );
        }

        let y = top + HISTORY_CHART_H;
        self.draw_text(
            rt,
            "TOP CONTRIBUTORS (30d)",
            &self.fmt_section,
            rect(PAD_X + 2.0, y + 7.0, right, y + 35.0),
            &b.text_muted,
        );
        let y = y + 36.0;
        let rows = contributors(state.report, state.config);
        let height = rows.len().max(1) as f32 * CONTRIBUTOR_H + 8.0;
        card(y, height);
        if rows.is_empty() {
            self.draw_text(
                rt,
                "No account history yet",
                &self.fmt_center_muted,
                rect(left, y + 16.0, right, y + height),
                &b.text_muted,
            );
        }
        for (i, (account, count)) in rows.into_iter().enumerate() {
            let ry = y + 4.0 + i as f32 * CONTRIBUTOR_H;
            let share = (count as f64 / total.max(1) as f64).min(1.0);
            let value = format!(
                "{}  ·  {}",
                grouped_count(count),
                report_text::format_share(count, total)
            );
            let split = right - self.measure_text_width(&value, &self.fmt_mono_right).ceil() - 4.0;
            self.draw_text(
                rt,
                account.display_name(),
                &self.fmt_label,
                rect(left, ry, split - 8.0, ry + 25.0),
                &b.text_pri,
            );
            self.draw_text(
                rt,
                &value,
                &self.fmt_mono_right,
                rect(split, ry, right, ry + 25.0),
                &b.text_sec,
            );
            let track = rect(left, ry + 28.0, right, ry + 32.0);
            rt.FillRectangle(&track, &b.track);
            let width = ((right - left) * share as f32).round().max(1.0);
            rt.FillRectangle(
                &D2D_RECT_F {
                    right: left + width,
                    ..track
                },
                &b.accent,
            );
        }
        veil_section(rt, b, pal, w, top, y + height, shown);
        (y + height + CARD_GAP - start, shown < 1.0)
    }

    unsafe fn draw_shortcuts(
        &self,
        rt: &ID2D1RenderTarget,
        b: &BrushSet,
        pal: &Palette,
        w: f32,
        state: &UiState<'_>,
    ) -> (f32, bool) {
        let start_y = HEADER_H - state.scroll_y;
        let shown = reveal(state.intro_t, 0, state.reduced_motion);
        let y = start_y + 12.0 + (1.0 - shown) * 10.0;

        self.draw_text(
            rt,
            "KEYBOARD SHORTCUTS",
            &self.fmt_section,
            D2D_RECT_F {
                left: PAD_X + 2.0,
                top: y,
                right: w - PAD_X,
                bottom: y + 16.0,
            },
            &b.text_muted,
        );
        let box_y = y + 22.0;
        let box_h = SHORTCUT_ROWS.len() as f32 * 28.0;
        let rr = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: PAD_X,
                top: box_y,
                right: w - PAD_X,
                bottom: box_y + box_h,
            },
            radiusX: 11.0,
            radiusY: 11.0,
        };
        rt.FillRoundedRectangle(&rr, &b.card);
        rt.DrawRoundedRectangle(&rr, &b.border, 1.0, None);

        for (i, (key, desc)) in SHORTCUT_ROWS.iter().enumerate() {
            let ry = box_y + i as f32 * 28.0;
            if i > 0 {
                rt.DrawLine(
                    D2D_POINT_2F {
                        x: PAD_X + 12.0,
                        y: ry,
                    },
                    D2D_POINT_2F {
                        x: w - PAD_X - 12.0,
                        y: ry,
                    },
                    &b.border,
                    1.0,
                    None,
                );
            }
            let key_label = if i == 0 {
                state.config.effective_hotkey_preset().label()
            } else {
                key
            };
            self.draw_text(
                rt,
                key_label,
                &self.fmt_mono_left,
                D2D_RECT_F {
                    left: PAD_X + 12.0,
                    top: ry,
                    right: PAD_X + 132.0,
                    bottom: ry + 28.0,
                },
                &b.accent_text,
            );
            self.draw_text(
                rt,
                desc,
                &self.fmt_small,
                D2D_RECT_F {
                    left: PAD_X + 134.0,
                    top: ry,
                    right: w - PAD_X - 10.0,
                    bottom: ry + 28.0,
                },
                &b.text_sec,
            );
        }

        veil_section(rt, b, pal, w, y, box_y + box_h, shown);
        (shortcuts_body_height_dip(), shown < 1.0)
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn draw_footer(
        &self,
        rt: &ID2D1RenderTarget,
        b: &BrushSet,
        pal: &Palette,
        w: f32,
        h: f32,
        state: &UiState<'_>,
        hit_zones: &mut Vec<HitZone>,
    ) {
        let fy = h - FOOTER_H;

        let base_left_text = match state.view {
            ViewMode::History => "Last 30 local days".to_string(),
            ViewMode::Settings => {
                format!("Hoversage v{} · Local only", env!("CARGO_PKG_VERSION"))
            }
            ViewMode::Shortcuts => "Double-click header to reset spot".to_string(),
            ViewMode::Dashboard => {
                if state.is_refreshing {
                    "Refreshing usage...".to_string()
                } else {
                    let ago = (Utc::now() - state.report.updated_at).num_seconds().max(0);
                    let ago_str = if ago < 15 {
                        "just now".to_string()
                    } else if ago < 60 {
                        format!("{ago}s ago")
                    } else if ago < 3600 {
                        format!("{}m ago", ago / 60)
                    } else {
                        format!("{}h ago", ago / 3600)
                    };
                    let total_today: u64 = state
                        .report
                        .providers
                        .iter()
                        .filter(|p| !state.config.is_snapshot_hidden(p))
                        .filter_map(|p| p.local_tokens.as_ref().map(|t| t.today_tokens))
                        .fold(0, u64::saturating_add);
                    if total_today > 0 {
                        format!("Synced {ago_str} · {} tok", format_tokens(total_today))
                    } else {
                        format!("Synced {ago_str} · Every {}", state.config.refresh_label())
                    }
                }
            }
        };

        // Right-side pill buttons with subtle press detent
        let mut right_x = w - PAD_X;
        let mut push_pill = |label: &str, action: UiAction, active: bool| {
            let pw = (self.measure_text_width(label, &self.fmt_pill) + 14.0).clamp(42.0, 110.0);
            let hit_r = D2D_RECT_F {
                left: right_x - pw,
                top: fy + 8.0,
                right: right_x,
                bottom: h - 8.0,
            };
            let (hv, pv) = self.animate_press_hover(action, hit_r, state.hover_point, state);
            let br = D2D_RECT_F {
                left: hit_r.left + pv * 0.5,
                top: hit_r.top + pv * 0.8,
                right: hit_r.right - pv * 0.5,
                bottom: hit_r.bottom + pv * 0.4,
            };
            let fill = if active {
                &b.accent_bg
            } else {
                b.set_scratch(mix(pal.pill_bg, pal.btn_hover, hv))
            };
            rt.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: br,
                    radiusX: 6.0,
                    radiusY: 6.0,
                },
                fill,
            );
            self.draw_text(
                rt,
                label,
                &self.fmt_pill,
                br,
                if active { &b.accent_text } else { &b.text_sec },
            );
            hit_zones.push(HitZone {
                rect: hit_r,
                action,
            });
            right_x -= pw + 5.0;
        };

        match state.view {
            ViewMode::History => push_pill("Export 30d CSV", UiAction::ExportHistory, true),
            ViewMode::Settings => {
                push_pill("Done", UiAction::CloseSubView, false);
                push_pill("Keys ?", UiAction::ToggleShortcuts, false);
            }
            ViewMode::Shortcuts => {
                push_pill("Done", UiAction::CloseSubView, false);
            }
            // Give long confirmations the whole footer while they are visible.
            ViewMode::Dashboard
                if state.flash.is_some_and(|(text, _)| {
                    self.measure_text_width(text, &self.fmt_small) > w - 235.0
                }) => {}
            ViewMode::Dashboard => {
                let pct_label = match state.config.percent_display {
                    PercentDisplay::Used => "% Used",
                    PercentDisplay::Remaining => "% Left",
                };
                push_pill(pct_label, UiAction::TogglePercentDisplay, false);
                push_pill(
                    if state.config.compact_mode {
                        "Compact"
                    } else {
                        "Full"
                    },
                    UiAction::ToggleCompactMode,
                    state.config.compact_mode,
                );
                let sort_label = match state.config.sort_order {
                    SortOrder::Default => "Sort",
                    SortOrder::Tightest => "Tightest",
                    SortOrder::SoonestReset => "Soonest",
                    SortOrder::MostTokens => "Tokens",
                };
                push_pill(
                    sort_label,
                    UiAction::CycleSortOrder,
                    state.config.sort_order != SortOrder::Default,
                );
            }
        }

        let left_max_r = (right_x - 6.0).max(PAD_X + 40.0);
        let flash_state = state.flash.and_then(|(text, elapsed)| {
            let (alpha, slide_y) =
                flash_envelope(elapsed, FLASH_DURATION_SECS, state.reduced_motion);
            (alpha > 0.01).then_some((text, alpha, slide_y))
        });

        let base_alpha = flash_state.map_or(1.0, |(_, a, _)| (1.0 - a).clamp(0.0, 1.0));
        if base_alpha > 0.02 {
            let base_b = b.set_scratch(with_alpha(pal.text_muted, base_alpha));
            self.draw_text(
                rt,
                &base_left_text,
                &self.fmt_small,
                D2D_RECT_F {
                    left: PAD_X,
                    top: fy,
                    right: left_max_r,
                    bottom: h,
                },
                base_b,
            );
        }

        if let Some((text, alpha, slide_y)) = flash_state {
            let dot_b = b.set_scratch(with_alpha(pal.accent, alpha));
            rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F {
                        x: PAD_X + 3.0,
                        y: fy + FOOTER_H * 0.5 + slide_y,
                    },
                    radiusX: 2.6,
                    radiusY: 2.6,
                },
                dot_b,
            );
            let txt_b = b.set_scratch(with_alpha(pal.accent_text, alpha));
            self.draw_text(
                rt,
                text,
                &self.fmt_small,
                D2D_RECT_F {
                    left: PAD_X + 10.5,
                    top: fy + slide_y,
                    right: left_max_r,
                    bottom: h + slide_y,
                },
                txt_b,
            );
        }
    }

    fn animate_press_hover(
        &self,
        action: UiAction,
        hit_r: D2D_RECT_F,
        hover_pt: Option<(f32, f32)>,
        state: &UiState<'_>,
    ) -> (f32, f32) {
        let hovered = is_hovered(hover_pt, hit_r);
        let mut anim = self.anim.borrow_mut();
        let hv = anim.hover(HoverKey::Action(action), hovered, state.reduced_motion);
        let pv = anim.scalar(
            ScalarKey::Press(action),
            if state.pressed_action == Some(action) && hovered {
                1.0
            } else {
                0.0
            },
            36.0,
            state.reduced_motion,
        );
        (hv, pv)
    }

    unsafe fn draw_text(
        &self,
        rt: &ID2D1RenderTarget,
        text: &str,
        fmt: &IDWriteTextFormat,
        rect: D2D_RECT_F,
        brush: &ID2D1SolidColorBrush,
    ) {
        let mut wide = self.utf16_buf.borrow_mut();
        wide.clear();
        wide.extend(text.encode_utf16());
        rt.DrawText(
            &wide,
            fmt,
            &rect,
            brush,
            D2D1_DRAW_TEXT_OPTIONS_CLIP,
            DWRITE_MEASURING_MODE_NATURAL,
        );
    }

    unsafe fn measure_text_width_uncached(&self, text: &str, fmt: &IDWriteTextFormat) -> f32 {
        if text.is_empty() {
            return 0.0;
        }
        let mut wide = self.utf16_buf.borrow_mut();
        wide.clear();
        wide.extend(text.encode_utf16());
        if let Ok(layout) = self
            .dwrite_factory
            .CreateTextLayout(&wide, fmt, 1000.0, 40.0)
        {
            let mut metrics = Default::default();
            if layout.GetMetrics(&mut metrics).is_ok() {
                return metrics.widthIncludingTrailingWhitespace;
            }
        }
        text.chars().count() as f32 * 7.2
    }

    unsafe fn fit_text_tail<'a>(
        &self,
        text: &'a str,
        fmt: &IDWriteTextFormat,
        limit: f32,
    ) -> &'a str {
        if text.is_empty() || limit <= 0.0 {
            return "";
        }
        if self.measure_text_width_uncached(text, fmt) <= limit {
            return text;
        }
        let offsets: Vec<usize> = text.char_indices().map(|(i, _)| i).collect();
        let mut lo = 0usize;
        let mut hi = offsets.len();
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            if self.measure_text_width_uncached(&text[offsets[mid]..], fmt) <= limit {
                hi = mid;
            } else {
                lo = mid + 1;
            }
        }
        offsets.get(lo).map_or("", |&idx| &text[idx..])
    }

    unsafe fn measure_text_width(&self, text: &str, fmt: &IDWriteTextFormat) -> f32 {
        if text.is_empty() {
            return 0.0;
        }
        let fmt_key = fmt.as_raw() as usize;
        if let Some(hit) = self
            .width_cache
            .borrow()
            .get(&fmt_key)
            .and_then(|m| m.get(text))
            .copied()
        {
            return hit;
        }
        let width = self.measure_text_width_uncached(text, fmt);
        let mut cache = self.width_cache.borrow_mut();
        let total: usize = cache.values().map(HashMap::len).sum();
        if total >= 512 {
            cache.clear();
        }
        cache
            .entry(fmt_key)
            .or_insert_with(|| HashMap::with_capacity(64))
            .insert(text.to_owned(), width);
        width
    }
}

enum PrefControl {
    Toggle(bool),
    ProviderToggle {
        shown: bool,
        live: bool,
    },
    Pill {
        text: String,
        accent: bool,
        swatch: bool,
    },
}

unsafe fn draw_card_shell(
    rt: &ID2D1RenderTarget,
    b: &BrushSet,
    pal: &Palette,
    rect: D2D_RECT_F,
    hv: f32,
    body_hover: Option<(f32, f32)>,
    sheen_alpha: f32,
) {
    let rr = D2D1_ROUNDED_RECT {
        rect,
        radiusX: 11.0,
        radiusY: 11.0,
    };
    rt.FillRoundedRectangle(&rr, &b.card);
    if hv > 0.01 {
        if sheen_alpha > 0.0 && rect.right - rect.left > 24.0 {
            let sheen = b.set_scratch(with_alpha(pal.text_primary, sheen_alpha * hv));
            rt.DrawLine(
                D2D_POINT_2F {
                    x: rect.left + 12.0,
                    y: rect.top + 1.0,
                },
                D2D_POINT_2F {
                    x: rect.right - 12.0,
                    y: rect.top + 1.0,
                },
                sheen,
                1.0,
                None,
            );
        }
        if let Some((hx, _)) = body_hover.filter(|_| rect.right - rect.left > 64.0) {
            let cx = hx.clamp(rect.left + 32.0, rect.right - 32.0);
            let spot = b.set_scratch(with_alpha(pal.accent, 0.46 * hv));
            rt.DrawLine(
                D2D_POINT_2F {
                    x: (cx - 44.0).max(rect.left + 10.0),
                    y: rect.top + 1.0,
                },
                D2D_POINT_2F {
                    x: (cx + 44.0).min(rect.right - 10.0),
                    y: rect.top + 1.0,
                },
                spot,
                1.5,
                None,
            );
        }
        let edge = b.set_scratch(mix(pal.border, with_alpha(pal.accent, 0.60), hv));
        rt.DrawRoundedRectangle(&rr, edge, 1.0, None);
    } else {
        rt.DrawRoundedRectangle(&rr, &b.border, 1.0, None);
    }
}

unsafe fn draw_animated_toggle(
    rt: &ID2D1RenderTarget,
    b: &BrushSet,
    pal: &Palette,
    right: f32,
    cy: f32,
    on_t: f32,
) {
    let t = on_t.clamp(0.0, 1.0);
    let track_col = mix(pal.pill_bg, pal.accent, t);
    let border_col = mix(pal.border, pal.accent, t);
    let thumb_col = mix(pal.text_muted, pal.bg, t);
    // Use scratch sequentially or create no new COM objects by drawing with pre-known brushes?
    // Wait: draw_toggle_switch takes 3 brush refs, so reuse b.accent/b.border? Better: draw directly using b.set_scratch!
    let w = 30.0f32;
    let h = 16.0f32;
    let left = right - w;
    let top = cy - h * 0.5;
    let rr = D2D1_ROUNDED_RECT {
        rect: D2D_RECT_F {
            left,
            top,
            right,
            bottom: top + h,
        },
        radiusX: h * 0.5,
        radiusY: h * 0.5,
    };
    let tb = b.set_scratch(track_col);
    rt.FillRoundedRectangle(&rr, tb);
    let bb = b.set_scratch(border_col);
    rt.DrawRoundedRectangle(&rr, bb, 1.0, None);
    let thumb_cx = left + h * 0.5 + (w - h) * t;
    let kb = b.set_scratch(thumb_col);
    rt.FillEllipse(
        &D2D1_ELLIPSE {
            point: D2D_POINT_2F { x: thumb_cx, y: cy },
            radiusX: 5.4,
            radiusY: 5.4,
        },
        kb,
    );
}

fn collapsed_pill<'a>(
    p: &ProviderSnapshot,
    display: PercentDisplay,
    b: &'a BrushSet,
) -> Option<(String, &'a ID2D1SolidColorBrush, &'a ID2D1SolidColorBrush)> {
    match p.status {
        ProviderStatus::NotDetected => Some(("Offline".into(), &b.pill_bg, &b.text_muted)),
        ProviderStatus::Expired => Some(("Expired".into(), &b.danger_bg, &b.danger_text)),
        ProviderStatus::Error => Some(("Error".into(), &b.danger_bg, &b.danger_text)),
        ProviderStatus::RateLimited => Some(("Limit hit".into(), &b.danger_bg, &b.danger_text)),
        _ => {
            if let Some(bar) = report_text::tightest(p) {
                let text = match display {
                    PercentDisplay::Used => {
                        format!("{}% used", format_percent(bar.used_percent))
                    }
                    PercentDisplay::Remaining => {
                        format!("{}% left", format_percent(bar.remaining_percent()))
                    }
                };
                let (bg, fg) = if bar.used_percent >= 95.0 {
                    (&b.danger_bg, &b.danger_text)
                } else if bar.used_percent >= 80.0 || p.status == ProviderStatus::Stale {
                    (&b.warn_bg, &b.warn_text)
                } else {
                    (&b.accent_bg, &b.accent_text)
                };
                Some((text, bg, fg))
            } else if let Some(badge) = &p.badge {
                Some((badge.clone(), &b.accent_bg, &b.accent_text))
            } else if let Some(tok) = &p.local_tokens {
                if tok.today_tokens > 0 {
                    Some((
                        format!("{} tok", format_tokens(tok.today_tokens)),
                        &b.pill_bg,
                        &b.text_sec,
                    ))
                } else {
                    Some(("Idle".into(), &b.pill_bg, &b.text_muted))
                }
            } else {
                None
            }
        }
    }
}

unsafe fn veil_section(
    rt: &ID2D1RenderTarget,
    b: &BrushSet,
    pal: &Palette,
    w: f32,
    top: f32,
    bottom: f32,
    shown: f32,
) {
    if shown < 1.0 {
        let veil = b.set_scratch(with_alpha(pal.bg, 1.0 - shown));
        rt.FillRectangle(
            &D2D_RECT_F {
                left: 1.0,
                top: top - 2.0,
                right: w - 1.0,
                bottom: bottom + 2.0,
            },
            veil,
        );
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct TokenShareSegment {
    label: String,
    tokens: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct TotalTokensBreakdown {
    count: usize,
    active_total: u64,
    segments: Vec<TokenShareSegment>,
}

fn tokens_for_period(tok: &TokenSummary, period: TokenPeriod) -> u64 {
    match period {
        TokenPeriod::Today => tok.today_tokens,
        TokenPeriod::Week => tok.week_tokens,
        TokenPeriod::Month => tok.month_tokens,
    }
}

fn total_tokens_summary(
    visible: &[&ProviderSnapshot],
    trend: bool,
) -> Option<(u64, u64, u64, usize)> {
    let mut today = 0u64;
    let mut week = 0u64;
    let mut month = 0u64;
    let mut count = 0usize;
    for p in visible {
        if let Some(tok) = &p.local_tokens {
            today = today.saturating_add(tok.today_tokens);
            week = week.saturating_add(tok.week_tokens);
            month = month.saturating_add(tok.month_tokens);
            count += 1;
        }
    }
    (count > 0 || trend).then_some((today, week, month, count))
}

fn trend_rects(start: f32, bottom: f32, heights: [f32; 7]) -> [D2D_RECT_F; 7] {
    std::array::from_fn(|i| {
        let left = start + i as f32 * 9.0;
        D2D_RECT_F {
            left,
            right: left + 6.0,
            top: bottom - heights[i],
            bottom,
        }
    })
}

fn inline_trend_rects(row: D2D_RECT_F, text_width: f32, bars: [f32; 7]) -> Option<[D2D_RECT_F; 7]> {
    let start = row.right - 39.0;
    if start < row.left + text_width.ceil().max(110.0) + 8.0 {
        return None;
    }
    let bottom = row.bottom - 2.0;
    Some(std::array::from_fn(|i| {
        let left = start + 6.0 * i as f32;
        D2D_RECT_F {
            left,
            right: left + 3.0,
            top: bottom - (bars[i] * 0.75).round(),
            bottom,
        }
    }))
}

fn token_sum(days: &[(String, u64)]) -> u64 {
    days.iter()
        .fold(0u64, |total, day| total.saturating_add(day.1))
}

fn contributors<'a>(
    report: &'a UsageReport,
    config: &AppConfig,
) -> Vec<(&'a ProviderSnapshot, u64)> {
    let mut rows: Vec<_> = report
        .providers
        .iter()
        .filter(|p| !config.is_snapshot_hidden(p))
        .map(|p| (p, token_sum(&p.daily_tokens)))
        .filter(|(_, count)| *count > 0)
        .collect();
    rows.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    rows.truncate(6);
    rows
}

fn history_body_height(report: &UsageReport, config: &AppConfig) -> f32 {
    let n = report
        .providers
        .iter()
        .filter(|p| !config.is_snapshot_hidden(p) && p.daily_tokens.iter().any(|d| d.1 > 0))
        .take(6)
        .count()
        .max(1);
    CARD_GAP * 2.0 + HISTORY_CHART_H + 36.0 + 8.0 + n as f32 * CONTRIBUTOR_H
}

fn grouped_count(n: u64) -> String {
    let mut text = n.to_string();
    for pos in (1..text.len()).rev().skip(2).step_by(3) {
        text.insert(pos, ',');
    }
    text
}

fn day_label(date: &str) -> String {
    chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d")
        .map(|d| d.format("%b %-d").to_string())
        .unwrap_or_else(|_| date.to_owned())
}

fn trend_label((date, count): &(String, u64), today: bool) -> String {
    let day = if today {
        "Today".to_owned()
    } else {
        day_label(date)
    };
    format!("{day} · {}", format_tokens(*count))
}

fn week(days: &[(String, u64)]) -> &[(String, u64)] {
    &days[days.len().saturating_sub(7)..]
}

fn sparkline(days: &[(String, u64)]) -> Option<[f32; 7]> {
    let week: &[(String, u64); 7] = week(days).try_into().ok()?;
    let peak = week.iter().map(|(_, v)| *v).max()?;
    (peak > 0).then(|| {
        std::array::from_fn(|i| {
            let count = week[i].1;
            if count == 0 {
                2.0
            } else {
                (16.0 * count as f32 / peak as f32).round().max(4.0)
            }
        })
    })
}

fn total_tokens_card_height(
    visible: &[&ProviderSnapshot],
    period: TokenPeriod,
    trend: bool,
) -> Option<f32> {
    let (today, week, month, _) = total_tokens_summary(visible, trend)?;
    let active_total = match period {
        TokenPeriod::Today => today,
        TokenPeriod::Week => week,
        TokenPeriod::Month => month,
    };
    Some(
        if active_total > 0 {
            TOTAL_TOKENS_INSIGHT_CARD_H
        } else {
            TOTAL_TOKENS_CARD_H
        } + if trend { TREND_ROW_H } else { 0.0 },
    )
}

fn total_tokens_breakdown(
    visible: &[&ProviderSnapshot],
    period: TokenPeriod,
    trend: bool,
) -> Option<TotalTokensBreakdown> {
    let (today, week, month, count) = total_tokens_summary(visible, trend)?;
    let active_total = match period {
        TokenPeriod::Today => today,
        TokenPeriod::Week => week,
        TokenPeriod::Month => month,
    };
    if active_total == 0 {
        return Some(TotalTokensBreakdown {
            count,
            active_total: 0,
            segments: Vec::new(),
        });
    }
    let mut contributors: Vec<TokenShareSegment> = visible
        .iter()
        .filter_map(|p| {
            let tok = p.local_tokens.as_ref()?;
            let amount = tokens_for_period(tok, period);
            (amount > 0).then(|| TokenShareSegment {
                label: p.tooltip_label(),
                tokens: amount,
            })
        })
        .collect();
    contributors.sort_by_key(|a| std::cmp::Reverse(a.tokens));
    if contributors.len() > 3 {
        let other: u64 = contributors[3..]
            .iter()
            .fold(0u64, |acc, s| acc.saturating_add(s.tokens));
        contributors.truncate(3);
        if other > 0 {
            contributors.push(TokenShareSegment {
                label: "Other".to_string(),
                tokens: other,
            });
        }
    }
    Some(TotalTokensBreakdown {
        count,
        active_total,
        segments: contributors,
    })
}

fn share_bar_segments(left: f32, width: f32, gap: f32, counts: &[u64]) -> Vec<(f32, f32)> {
    let n = counts.len();
    if n == 0 || !left.is_finite() || !width.is_finite() || width <= 0.0 {
        return Vec::new();
    }
    let gap = if gap.is_finite() { gap.max(0.0) } else { 0.0 };
    let total: u64 = counts.iter().fold(0u64, |acc, v| acc.saturating_add(*v));
    if total == 0 {
        return Vec::new();
    }
    let total_gap = gap * (n.saturating_sub(1)) as f32;
    let avail = (width - total_gap).max(0.0);
    if avail <= 0.0 {
        return Vec::new();
    }
    let min_w = if n > 1 {
        3.0f32.min(avail / n as f32)
    } else {
        0.0
    };
    let mut widths_stack = [0.0f32; 4];
    let mut locked_stack = [false; 4];
    let mut widths_heap;
    let mut locked_heap;
    let (widths, locked): (&mut [f32], &mut [bool]) = if n <= 4 {
        (&mut widths_stack[..n], &mut locked_stack[..n])
    } else {
        widths_heap = vec![0.0f32; n];
        locked_heap = vec![false; n];
        (&mut widths_heap[..], &mut locked_heap[..])
    };
    let mut remaining_avail = avail;
    let mut remaining_sum = total as f64;
    for _ in 0..n {
        if remaining_sum <= 0.0 {
            break;
        }
        let mut newly_locked = false;
        for i in 0..n {
            if locked[i] {
                continue;
            }
            let w = (counts[i] as f64 / remaining_sum) as f32 * remaining_avail;
            if w < min_w {
                widths[i] = min_w;
                locked[i] = true;
                remaining_avail = (remaining_avail - min_w).max(0.0);
                remaining_sum -= counts[i] as f64;
                newly_locked = true;
            }
        }
        if !newly_locked {
            break;
        }
    }
    for i in 0..n {
        if !locked[i] && remaining_sum > 0.0 {
            widths[i] = (counts[i] as f64 / remaining_sum) as f32 * remaining_avail;
        }
    }
    let mut out = Vec::with_capacity(n);
    let mut x = left;
    let max_right = left + width;
    for (i, &w) in widths.iter().enumerate() {
        let seg_l = x;
        let seg_r = if i + 1 == n {
            max_right
        } else {
            (seg_l + w).min(max_right)
        };
        out.push((seg_l, seg_r));
        x = seg_r + gap;
    }
    out
}

fn format_share_legend(breakdown: &TotalTokensBreakdown, fits: impl Fn(&str) -> bool) -> String {
    if breakdown.active_total == 0 || breakdown.segments.is_empty() {
        return String::new();
    }
    let total = breakdown.active_total as f64;
    let legend = |limit: usize| {
        let mut out = String::with_capacity(64);
        for (idx, seg) in breakdown.segments.iter().enumerate() {
            if idx > 0 {
                out.push_str(" · ");
            }
            let pct = (seg.tokens as f64 / total) * 100.0;
            if seg.label.chars().count() > limit {
                out.extend(seg.label.chars().take(limit.saturating_sub(1)));
                out.push('…');
            } else {
                out.push_str(&seg.label);
            }
            out.push(' ');
            out.push_str(&format_percent(pct));
            out.push('%');
        }
        out
    };
    // Keep every percentage visible when several accounts have long nicknames.
    let full = legend(usize::MAX);
    if fits(&full) {
        return full;
    }
    let (mut lo, mut hi) = (1, crate::config::NICKNAME_LIMIT);
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if fits(&legend(mid)) {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    legend(lo)
}

struct FooterLine {
    text: String,
    trend: Option<[f32; 7]>,
}

fn card_footer_lines(
    p: &ProviderSnapshot,
    compact: bool,
    period: TokenPeriod,
) -> [Option<FooterLine>; 2] {
    let trend = sparkline(&p.daily_tokens);
    let has_trend = trend.is_some();
    if compact && !has_trend && !p.bars.is_empty() && p.status == ProviderStatus::Connected {
        return [None, None];
    }
    let tokens = p
        .local_tokens
        .as_ref()
        .and_then(|tok| {
            tok.has_any().then(|| match period {
                TokenPeriod::Today => format!(
                    "Today {} tok · 7d {} · 30d {}",
                    format_tokens(tok.today_tokens),
                    format_tokens(tok.week_tokens),
                    format_tokens(tok.month_tokens),
                ),
                TokenPeriod::Week => format!(
                    "7d {} tok · Today {} · 30d {}",
                    format_tokens(tok.week_tokens),
                    format_tokens(tok.today_tokens),
                    format_tokens(tok.month_tokens),
                ),
                TokenPeriod::Month => format!(
                    "30d {} tok · 7d {} · Today {}",
                    format_tokens(tok.month_tokens),
                    format_tokens(tok.week_tokens),
                    format_tokens(tok.today_tokens),
                ),
            })
        })
        .or_else(|| has_trend.then(|| "7d trend".to_owned()))
        .map(|text| FooterLine { text, trend });
    let note = p.note.clone().map(|text| FooterLine { text, trend: None });
    match p.status {
        ProviderStatus::Error if !has_trend => [note, None],
        ProviderStatus::Error | ProviderStatus::Expired | ProviderStatus::Stale => [note, tokens],
        _ if p.id == ProviderId::RooCode => [tokens, note],
        _ => [tokens.or(note), None],
    }
}

fn expanded_card_height(p: &ProviderSnapshot, compact: bool, period: TokenPeriod) -> f32 {
    let header_h = if compact { 28.0 } else { 34.0 };
    let bar_row_h = if compact { 27.0 } else { 35.0 };
    let bars_h = (p.bars.len() as f32) * bar_row_h;
    let foot_h = match card_footer_lines(p, compact, period)
        .iter()
        .flatten()
        .count()
    {
        0 => 0.0,
        1 => 20.0,
        _ => 36.0,
    };
    let bottom_pad = if compact {
        8.0
    } else if p.bars.is_empty() && foot_h == 0.0 {
        10.0
    } else {
        11.0
    };
    header_h + bars_h + foot_h + bottom_pad
}

fn card_height(p: &ProviderSnapshot, config: &AppConfig) -> f32 {
    if config.is_snapshot_collapsed(p) {
        return 38.0;
    }
    expanded_card_height(p, config.compact_mode, config.token_period)
}

fn is_hovered(pt: Option<(f32, f32)>, r: D2D_RECT_F) -> bool {
    match pt {
        Some((x, y)) => x >= r.left && x <= r.right && y >= r.top && y <= r.bottom,
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reduced_motion_snaps_instantly_and_settings_fits_all_providers() {
        let mut a = AnimState::default();
        let t0 = Instant::now();
        a.begin(t0);
        assert_eq!(
            a.bar(AccountKey::from_key("claude"), "5h Session", 0.75, true),
            0.75
        );
        assert_eq!(
            a.hover(HoverKey::Action(UiAction::TogglePercentDisplay), true, true),
            1.0
        );
        assert!(!a.busy);
        assert_eq!(reveal(0.0, 7, true), 1.0);
        assert!(reveal(0.55, 7, false) < 1.0);
        assert_eq!(reveal(0.70, 7, false), 1.0);
        let empty = UsageReport::empty();
        let cfg = AppConfig::default();
        let expected_h = (HEADER_H + settings_body_height_dip(&empty) + FOOTER_H)
            .min(MAX_POPUP_HEIGHT_DIP);
        assert_eq!(
            D2dRenderer::desired_height_dip(&empty, &cfg, ViewMode::Settings, false, "", false),
            expected_h
        );
    }

    #[test]
    fn multi_account_provider_renders_distinct_cards_and_settings_rows() {
        let mut renderer = D2dRenderer::new().unwrap();
        let surface = unsafe { OffscreenSurface::new(HDC::default(), 416, 600) }.unwrap();
        let now = Utc::now();
        let mk = |aid: &str, name: &str, pct: f64| ProviderSnapshot {
            id: ProviderId::Antigravity,
            account_id: Some(aid.into()),
            account_label: Some(name.into()),
            nickname: None,
            profile_aliases: None,
            name: name.into(),
            status: ProviderStatus::Connected,
            plan: Some("AI Pro".into()),
            badge: None,
            bars: vec![crate::types::UsageBar {
                window_seconds: None,
                label: "Gemini · 5h".into(),
                used_percent: pct,
                resets_at: None,
                detail: None,
            }],
            daily_tokens: Vec::new(),
            local_tokens: None,
            note: None,
            fetched_at: now,
        };
        let report = UsageReport {
            providers: vec![
                mk("antigravity", "Antigravity Personal", 15.0),
                mk("antigravity_work", "Antigravity ALEXIS", 5.0),
            ],
            daily_tokens: Vec::new(),
            updated_at: now,
        };
        let config = AppConfig {
            ambient_motion: false,
            ..Default::default()
        };
        assert_eq!(report.live_count(&config.hidden_providers, &config.hidden_accounts), 2);
        // Settings expands by 1 extra row for the 2nd account, and all hit_zones stay unique.
        let rows = provider_setting_rows(&report, &config);
        assert_eq!(rows.len(), ProviderId::all().len() + 1);

        for view in [ViewMode::Dashboard, ViewMode::Settings] {
            let state = UiState {
                report: &report,
                config: &config,
                view,
                is_refreshing: false,
                autostart_enabled: false,
                shortcut_enabled: false,
                scroll_y: 0.0,
                hover_point: None,
                pressed_action: None,
                focused_action: None,
                hot_only: false,
                filter_active: false,
                filter_query: "",
                rename: None,
                open_t: 1.0,
                intro_t: 1.0,
                time: 0.0,
                sync_pulse_t: None,
                reduced_motion: true,
                flash: None,
            };
            let outcome = renderer
                .render(surface.mem_dc, 416, 600, 96.0, &state)
                .unwrap();
            let unique: std::collections::HashSet<_> =
                outcome.hit_zones.iter().map(|z| z.action).collect();
            assert_eq!(unique.len(), outcome.hit_zones.len());
            if view == ViewMode::Settings {
                assert!(outcome.card_bounds.is_empty());
                assert!(
                    (outcome.content_height - settings_body_height_dip(&report)).abs()
                        < 0.01
                );
            } else {
                let key = report.providers[1].account_key();
                assert_eq!(outcome.card_bounds.len(), 2);
                assert_eq!(outcome.card_bounds[1].1, key);
                assert!(outcome.card_bounds[0].0.bottom < outcome.card_bounds[1].0.top);
                for theme in [ThemeMode::Dark, ThemeMode::Light] {
                    for compact_mode in [false, true] {
                        for show_provider_icons in [false, true] {
                            let cfg = AppConfig { theme, compact_mode, show_provider_icons, ..config.clone() };
                            let frame = renderer.render(surface.mem_dc, 416, 600, 96.0, &UiState {
                                config: &cfg, focused_action: Some(UiAction::CopyProvider(key)), ..state
                            }).unwrap();
                            let rect = |action| frame.hit_zones.iter().find(|z| z.action == action).unwrap().rect;
                            assert!(rect(UiAction::ToggleCollapseCard(key)).right < rect(UiAction::CopyProvider(key)).left);
                            assert!(rect(UiAction::CopyProvider(key)).right < rect(UiAction::ToggleFavorite(key)).left);
                            capture_frame(&surface, &format!("accounts-{theme:?}-{compact_mode}-{show_provider_icons}"));
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn inline_rename_uses_one_input_row_and_keeps_the_filter_in_both_themes() {
        let mut renderer = D2dRenderer::new().unwrap();
        let surface = unsafe { OffscreenSurface::new(HDC::default(), 416, 420) }.unwrap();
        let mut report = UsageReport::empty();
        let mut cfg = AppConfig {
            ambient_motion: false,
            ..Default::default()
        };
        cfg.set_account_nickname("claude", "Studio");
        report.providers.push(ProviderSnapshot {
            id: ProviderId::Claude,
            account_id: None,
            account_label: None,
            nickname: None,
            profile_aliases: None,
            name: "Claude Code".into(),
            status: ProviderStatus::Connected,
            plan: Some("Pro".into()),
            badge: None,
            bars: vec![crate::types::UsageBar {
                window_seconds: None,
                label: "5h Session".into(),
                used_percent: 75.,
                resets_at: None,
                detail: None,
            }],
            daily_tokens: vec![("2026-12-21".into(), 123)],
            local_tokens: Some(TokenSummary {
                today_tokens: 123,
                ..Default::default()
            }),
            note: None,
            fetched_at: report.updated_at,
        });
        report.apply_nicknames(&cfg.account_nicknames);
        assert_eq!(provider_setting_rows(&report, &cfg)[0].label, "Studio");
        assert_eq!(contributors(&report, &cfg)[0].0.display_name(), "Studio");
        let visible = D2dRenderer::visible_providers(&report, &cfg, "STUDIO", true);
        let breakdown = total_tokens_breakdown(&visible, TokenPeriod::Today, false).unwrap();
        assert_eq!(format_share_legend(&breakdown, |_| true), "Studio 100%");
        let base = D2dRenderer::dashboard_height_dip(&[], &visible, &cfg, false);
        for theme in [ThemeMode::Dark, ThemeMode::Light] {
            cfg.theme = theme;
            let long = "W".repeat(40);
            for (kind, text, selected, query) in [
                ("selected", "Studio", true, ""),
                ("typing", "Research", false, "claude"),
                ("long", long.as_str(), false, "studio"),
                ("clear", "", false, ""),
            ] {
                let state = UiState {
                    report: &report,
                    config: &cfg,
                    view: ViewMode::Dashboard,
                    is_refreshing: false,
                    autostart_enabled: false,
                    shortcut_enabled: false,
                    scroll_y: 0.,
                    hover_point: None,
                    pressed_action: None,
                    focused_action: None,
                    hot_only: !query.is_empty(),
                    filter_active: false,
                    filter_query: query,
                    rename: Some((text, selected)),
                    open_t: 6.,
                    intro_t: 6.,
                    time: 6.,
                    sync_pulse_t: None,
                    reduced_motion: true,
                    flash: None,
                };
                let frame = renderer
                    .render(surface.mem_dc, 416, 420, 96., &state)
                    .unwrap();
                assert_eq!(frame.content_height, base + FILTER_BAR_H);
                assert_eq!(
                    D2dRenderer::desired_height_dip(
                        &report,
                        &cfg,
                        state.view,
                        true,
                        query,
                        state.hot_only
                    ),
                    HEADER_H + frame.content_height + FOOTER_H
                );
                assert!(!frame.caret_blink && !frame.ambient);
                let has = |a| frame.hit_zones.iter().any(|z| z.action == a);
                assert!(has(UiAction::SaveRename) && has(UiAction::CancelRename));
                assert!(!has(UiAction::FocusFilter) && !has(UiAction::ToggleHotOnly));
                assert_eq!(frame.card_bounds.len(), 1);
                capture_frame(&surface, &format!("rename-{theme:?}-{kind}"));
                let active = renderer
                    .render(
                        surface.mem_dc,
                        416,
                        420,
                        96.,
                        &UiState {
                            reduced_motion: false,
                            ..state
                        },
                    )
                    .unwrap();
                assert_eq!(active.caret_blink, !selected);
                assert!(!active.ambient);
            }
        }
    }

    #[test]
    fn settings_drawn_height_matches_expected_height() {
        let mut renderer = D2dRenderer::new().unwrap();
        let surface = unsafe { OffscreenSurface::new(HDC::default(), 416, 600) }.unwrap();
        let config = AppConfig {
            ambient_motion: false,
            ..Default::default()
        };
        let report = UsageReport::empty();
        let state = UiState {
            report: &report,
            config: &config,
            view: ViewMode::Settings,
            is_refreshing: false,
            autostart_enabled: false,
            shortcut_enabled: false,
            scroll_y: 0.0,
            hover_point: None,
            pressed_action: None,
            focused_action: None,
            hot_only: false,
            filter_active: false,
            filter_query: "",
            rename: None,
            open_t: 1.0,
            intro_t: 1.0,
            time: 0.0,
            sync_pulse_t: None,
            reduced_motion: true,
            flash: None,
        };
        let outcome = renderer
            .render(surface.mem_dc, 416, 600, 96.0, &state)
            .unwrap();
        assert!(
            (outcome.content_height - settings_body_height_dip(&report)).abs() < 0.01
        );
        let last = UiAction::ToggleProviderVisibility(*ProviderId::all().last().unwrap());
        assert!(outcome.hit_zones.iter().all(|z| z.action != last));
        let mut seen = std::collections::HashSet::new();
        for scroll_y in [0.0, 250.0, 500.0] {
            let frame = renderer.render(surface.mem_dc, 416, 600, 96., &UiState { scroll_y, ..state }).unwrap();
            seen.extend(frame.hit_zones.into_iter().map(|zone| zone.action));
            capture_frame(&surface, &format!("settings-{scroll_y}"));
        }
        assert!(seen.contains(&UiAction::CycleAlertPreset));
        assert!(seen.contains(&UiAction::ToggleAlertSound));
        assert!(seen.contains(&UiAction::ToggleProviderIcons) && seen.contains(&UiAction::ToggleGlobalHotkey));
        let bottom = UiState { scroll_y: f32::MAX, ..state };
        let outcome = renderer.render(surface.mem_dc, 416, 600, 144., &bottom).unwrap();
        let zone = outcome.hit_zones.iter().find(|z| z.action == last).unwrap();
        capture_frame(&surface, "settings-bottom-144dpi");
        assert!(zone.rect.top >= HEADER_H && zone.rect.bottom <= 400. - FOOTER_H);
        assert!(zone.rect.bottom > zone.rect.top);
    }

    #[test]
    fn sort_and_filter_order_providers_correctly() {
        let now = Utc::now();
        let mk = |id: ProviderId, pct: f64, reset_mins: i64| ProviderSnapshot {
            id,
            account_id: None,
            account_label: None,
            nickname: None,
            profile_aliases: None,
            name: id.display_name().into(),
            status: ProviderStatus::Connected,
            plan: None,
            badge: None,
            bars: vec![crate::types::UsageBar {
                window_seconds: None,
                label: "5h".into(),
                used_percent: pct,
                resets_at: Some(now + chrono::Duration::minutes(reset_mins)),
                detail: None,
            }],
            daily_tokens: Vec::new(),
            local_tokens: None,
            note: None,
            fetched_at: now,
        };
        let report = UsageReport {
            providers: vec![
                mk(ProviderId::Claude, 30.0, 200),
                mk(ProviderId::Codex, 90.0, 60),
                mk(ProviderId::Kiro, 60.0, 10),
            ],
            daily_tokens: Vec::new(),
            updated_at: now,
        };
        let mut cfg = AppConfig {
            sort_order: SortOrder::Tightest,
            ..AppConfig::default()
        };
        let ids: Vec<_> = D2dRenderer::visible_providers(&report, &cfg, "", false)
            .into_iter()
            .map(|p| p.id)
            .collect();
        assert_eq!(ids, [ProviderId::Codex, ProviderId::Kiro, ProviderId::Claude]);

        cfg.sort_order = SortOrder::SoonestReset;
        let ids: Vec<_> = D2dRenderer::visible_providers(&report, &cfg, "", false)
            .into_iter()
            .map(|p| p.id)
            .collect();
        assert_eq!(ids, [ProviderId::Kiro, ProviderId::Codex, ProviderId::Claude]);

        let account = &report.providers[0];
        let before = D2dRenderer::account_offset(&report, &cfg, "", false, account.account_key());
        assert!(before > 0.0);
        cfg.toggle_pinned_account(&account.key());
        assert_eq!(
            D2dRenderer::account_offset(&report, &cfg, "", false, account.account_key()),
            0.0
        );
        cfg.toggle_pinned_account(&account.key());
        assert_eq!(
            D2dRenderer::account_offset(&report, &cfg, "", false, account.account_key()),
            before
        );

        let filtered: Vec<_> = D2dRenderer::visible_providers(&report, &cfg, "cla", false)
            .into_iter()
            .map(|p| p.id)
            .collect();
        assert_eq!(filtered, [ProviderId::Claude]);
        let hot = D2dRenderer::visible_providers(&report, &cfg, "", true);
        assert_eq!(hot.len(), 1);
        assert_eq!(hot[0].id, ProviderId::Codex);
        assert!(D2dRenderer::visible_providers(&report, &cfg, "cla", true).is_empty());
    }

    #[test]
    fn native_dashboard_renders_empty_and_provider_states_in_both_themes() {
        let mut renderer = D2dRenderer::new().unwrap();
        let (width, height) = (416, 460);
        let surface = unsafe { OffscreenSurface::new(HDC::default(), width, height) }.unwrap();
        let mut report = UsageReport::empty();
        for (id, status, note) in [
            (
                ProviderId::Claude,
                ProviderStatus::Error,
                "Usage service unavailable",
            ),
            (
                ProviderId::Codex,
                ProviderStatus::Stale,
                "Last recorded session limits",
            ),
            (
                ProviderId::GeminiCli,
                ProviderStatus::NotDetected,
                "Open Gemini CLI once to sync",
            ),
            (
                ProviderId::MistralVibe,
                ProviderStatus::Connected,
                "Usage: console.mistral.ai",
            ),
        ] {
            report.providers.push(ProviderSnapshot {
                id,
                account_id: None,
                account_label: None,
                nickname: None,
                profile_aliases: None,
                name: id.display_name().into(),
                status,
                plan: None,
                badge: None,
                bars: Vec::new(),
                daily_tokens: Vec::new(),
                local_tokens: None,
                note: Some(note.into()),
                fetched_at: Utc::now(),
            });
        }
        let empty = UsageReport::empty();
        assert_eq!(report.live_count(&Default::default(), &Default::default()), 1);
        assert_eq!(
            report.live_count(&[ProviderId::MistralVibe].into(), &Default::default()),
            0
        );
        for (theme, label) in [(ThemeMode::Dark, "dark"), (ThemeMode::Light, "light")] {
            let config = AppConfig {
                theme,
                show_disconnected: true,
                pinned_accounts: [ProviderId::Codex.as_str().to_owned()].into(),
                ..AppConfig::default()
            };
            for (usage, state_name) in [(&empty, "empty"), (&report, "provider-states")] {
                let state = UiState {
                    report: usage,
                    config: &config,
                    view: ViewMode::Dashboard,
                    is_refreshing: false,
                    autostart_enabled: false,
                    shortcut_enabled: false,
                    scroll_y: 0.0,
                    hover_point: None,
                    pressed_action: None,
                    focused_action: None,
                    hot_only: false,
                    filter_active: false,
                    filter_query: "",
                    rename: None,
                    open_t: 0.0,
                    intro_t: 0.0,
                    time: 0.0,
                    sync_pulse_t: None,
                    reduced_motion: true,
                    flash: None,
                };
                let outcome = renderer
                    .render(surface.mem_dc, width, height, 96.0, &state)
                    .unwrap();
                assert!(!outcome.animating && !outcome.ambient);
                if state_name == "provider-states" {
                    let key = AccountKey::from_key(ProviderId::Codex.as_str());
                    let zone = |action| {
                        outcome
                            .hit_zones
                            .iter()
                            .find(|z| z.action == action)
                            .unwrap()
                            .rect
                    };
                    let favorite = zone(UiAction::ToggleFavorite(key));
                    let idle_copy = zone(UiAction::CopyProvider(key));
                    let title = zone(UiAction::OpenUsagePage(key));
                    let chevron = zone(UiAction::ToggleCollapseCard(key));
                    assert!(chevron.right < title.left && title.right < favorite.left);
                    for compact_mode in [false, true] {
                        let mut title_starts = Vec::new();
                        for show_provider_icons in [false, true] {
                            let cfg = AppConfig {
                                compact_mode,
                                show_provider_icons,
                                ..config.clone()
                            };
                            let frame = renderer
                                .render(
                                    surface.mem_dc,
                                    width,
                                    height,
                                    96.0,
                                    &UiState {
                                        config: &cfg,
                                        hover_point: Some((title.left, title.top)),
                                        ..state
                                    },
                                )
                                .unwrap();
                            let rect = |action| {
                                frame
                                    .hit_zones
                                    .iter()
                                    .find(|z| z.action == action)
                                    .unwrap()
                                    .rect
                            };
                            let name = rect(UiAction::OpenUsagePage(key));
                            let copy = rect(UiAction::CopyProvider(key));
                            assert_eq!(idle_copy.left, copy.left);
                            let star = rect(UiAction::ToggleFavorite(key));
                            for x in [star.left, (star.left + star.right) / 2.0, star.right] {
                                let y = (star.top + star.bottom) / 2.0;
                                let hits: Vec<_> = frame.hit_zones.iter().filter(|z| is_hovered(Some((x, y)), z.rect)).map(|z| z.action).collect();
                                assert_eq!(hits, [UiAction::ToggleFavorite(key)]);
                            }
                            assert!(
                                name.right <= copy.left
                                    && copy.right <= rect(UiAction::ToggleFavorite(key)).left
                            );
                            title_starts.push(name.left);
                        }
                        assert!(title_starts[0] < title_starts[1]);
                    }
                    renderer
                        .render(surface.mem_dc, width, height, 96.0, &state)
                        .unwrap();
                }
                // Ensure no duplicate UiAction in hit_zones (prevents keyboard Tab focus traps).
                let unique: std::collections::HashSet<_> =
                    outcome.hit_zones.iter().map(|z| z.action).collect();
                assert_eq!(unique.len(), outcome.hit_zones.len());
                assert_eq!(
                    outcome.hit_zones.iter().any(|z| z.action
                        == UiAction::OpenConsoleLink(AccountKey::from_key(
                            ProviderId::MistralVibe.as_str()
                        ))),
                    state_name == "provider-states"
                );
                capture_frame(&surface, &format!("{label}-{state_name}"));
            }
        }
    }

    fn capture_frame(surface: &OffscreenSurface, name: &str) {
        let Some(dir) = std::env::var_os("HOVERSAGE_AUDIT_CAPTURE_DIR") else { return };
        let (width, height) = surface.size;
        let length = width * height * 4;
        let pixels =
            unsafe { std::slice::from_raw_parts(surface.bits, length as usize) };
        let mut bmp = Vec::with_capacity((54 + length) as usize);
        bmp.extend(b"BM");
        for value in [54 + length, 0, 54, 40, width, (-(height as i32)) as u32] {
            bmp.extend(value.to_le_bytes());
        }
        bmp.extend(1_u16.to_le_bytes());
        bmp.extend(32_u16.to_le_bytes());
        for value in [0, length, 0, 0, 0, 0] {
            bmp.extend(value.to_le_bytes());
        }
        bmp.extend(pixels);
        std::fs::write(
            std::path::Path::new(&dir).join(format!("{name}.bmp")),
            bmp,
        )
        .unwrap();
    }

    #[test]
    fn settled_dashboard_stops_ambient_timer_and_filter_bar_is_clickable() {
        let mut renderer = D2dRenderer::new().unwrap();
        let surface = unsafe { OffscreenSurface::new(HDC::default(), 416, 460) }.unwrap();
        let now = Utc::now();
        let report = UsageReport {
            providers: vec![ProviderSnapshot {
                id: ProviderId::Claude,
                account_id: None,
                account_label: None,
                nickname: None,
                profile_aliases: None,
                name: "Claude Code".into(),
                status: ProviderStatus::Connected,
                plan: Some("Pro".into()),
                badge: None,
                bars: vec![crate::types::UsageBar {
                    window_seconds: None,
                    label: "5h Session".into(),
                    used_percent: 40.0,
                    resets_at: None,
                    detail: None,
                }],
                daily_tokens: Vec::new(),
                local_tokens: None,
                note: None,
                fetched_at: now,
            }],
            daily_tokens: Vec::new(),
            updated_at: now,
        };
        let config = AppConfig {
            ambient_motion: false,
            ..Default::default()
        };

        // First render at open_t = 0.0 -> animating/ambient active
        let state = UiState {
            report: &report,
            config: &config,
            view: ViewMode::Dashboard,
            is_refreshing: false,
            autostart_enabled: false,
            shortcut_enabled: false,
            scroll_y: 0.0,
            hover_point: None,
            pressed_action: None,
            focused_action: None,
            hot_only: false,
            filter_active: false,
            filter_query: "",
            rename: None,
            open_t: 0.5,
            intro_t: 0.5,
            time: 0.5,
            sync_pulse_t: None,
            reduced_motion: false,
            flash: None,
        };
        let opening = renderer
            .render(surface.mem_dc, 416, 460, 96.0, &state)
            .unwrap();
        assert!(opening.ambient);

        // Once settled (reduced_motion=false, open_t >= 2.4, bar tween finished), timers stop -> 0% idle CPU.
        renderer.restart_intro();
        let settled_state = UiState {
            open_t: 5.0,
            intro_t: 5.0,
            time: 5.0,
            reduced_motion: true,
            ..state
        };
        // Snap bar anim cleanly via reduced_motion first, then render with reduced_motion=false
        let _ = renderer
            .render(surface.mem_dc, 416, 460, 96.0, &settled_state)
            .unwrap();
        let idle = renderer
            .render(
                surface.mem_dc,
                416,
                460,
                96.0,
                &UiState {
                    reduced_motion: false,
                    ..settled_state
                },
            )
            .unwrap();
        assert!(!idle.animating && !idle.ambient && !idle.caret_blink);

        // Active filter uses slow caret_blink (not 25fps ambient) and exposes clickable FocusFilter + ClearFilter.
        let filtering = renderer
            .render(
                surface.mem_dc,
                416,
                460,
                96.0,
                &UiState {
                    reduced_motion: false,
                    filter_active: true,
                    filter_query: "cla",
                    ..settled_state
                },
            )
            .unwrap();
        assert!(!filtering.ambient && filtering.caret_blink);
        assert!(filtering
            .hit_zones
            .iter()
            .any(|z| z.action == UiAction::ToggleHotOnly));
        assert!(filtering
            .hit_zones
            .iter()
            .any(|z| z.action == UiAction::FocusFilter));
        assert!(filtering
            .hit_zones
            .iter()
            .any(|z| z.action == UiAction::ClearFilter));

        let hot = renderer
            .render(
                surface.mem_dc,
                416,
                460,
                96.,
                &UiState {
                    hot_only: true,
                    ..settled_state
                },
            )
            .unwrap();
        assert_eq!(hot.content_height, 160.0 + FILTER_BAR_H);
        assert!(!hot.ambient && !hot.caret_blink);
        capture_frame(&surface, "hot-empty");

        // Sync completion wave & footer flash animate briefly, then settle to 0% idle CPU.
        let syncing_done = renderer
            .render(
                surface.mem_dc,
                416,
                460,
                96.0,
                &UiState {
                    reduced_motion: false,
                    sync_pulse_t: Some(0.2),
                    flash: Some(("Copied", 0.3)),
                    ..settled_state
                },
            )
            .unwrap();
        assert!(syncing_done.animating);
        let settled_again = renderer
            .render(
                surface.mem_dc,
                416,
                460,
                96.0,
                &UiState {
                    reduced_motion: false,
                    sync_pulse_t: Some(2.0),
                    flash: None,
                    ..settled_state
                },
            )
            .unwrap();
        assert!(!settled_again.animating && !settled_again.ambient && !settled_again.caret_blink);
    }

    #[test]
    fn desired_height_and_tightest_sort_handle_nan_safely() {
        let now = Utc::now();
        let mk = |id: ProviderId, pct: f64| ProviderSnapshot {
            id,
            account_id: None,
            account_label: None,
            nickname: None,
            profile_aliases: None,
            name: id.display_name().into(),
            status: ProviderStatus::Connected,
            plan: None,
            badge: None,
            bars: vec![crate::types::UsageBar {
                window_seconds: None,
                label: "5h".into(),
                used_percent: pct,
                resets_at: None,
                detail: None,
            }],
            daily_tokens: Vec::new(),
            local_tokens: None,
            note: None,
            fetched_at: now,
        };
        let report = UsageReport {
            providers: vec![mk(ProviderId::Claude, f64::NAN), mk(ProviderId::Codex, 80.0)],
            daily_tokens: Vec::new(),
            updated_at: now,
        };
        let cfg = AppConfig {
            sort_order: SortOrder::Tightest,
            custom_height_dip: Some(f32::NAN),
            ..AppConfig::default()
        };
        let h =
            D2dRenderer::desired_height_dip(&report, &cfg, ViewMode::Dashboard, false, "", false);
        assert!(h.is_finite() && (MIN_POPUP_HEIGHT_DIP..=MAX_POPUP_HEIGHT_DIP).contains(&h));
        let ids: Vec<_> = D2dRenderer::visible_providers(&report, &cfg, "", false)
            .into_iter()
            .map(|p| p.id)
            .collect();
        assert_eq!(ids, [ProviderId::Codex, ProviderId::Claude]);
    }

    #[test]
    fn renderer_handles_zero_dims_nan_time_and_recreates_after_discard() {
        let mut renderer = D2dRenderer::new().unwrap();
        let surface = unsafe { OffscreenSurface::new(HDC::default(), 416, 300) }.unwrap();
        let now = Utc::now();
        let report = UsageReport {
            providers: vec![ProviderSnapshot {
                id: ProviderId::Claude,
                account_id: None,
                account_label: None,
                nickname: None,
                profile_aliases: None,
                name: "Claude Code".into(),
                status: ProviderStatus::Connected,
                plan: None,
                badge: None,
                bars: vec![crate::types::UsageBar {
                    window_seconds: None,
                    label: "5h".into(),
                    used_percent: f64::NAN,
                    resets_at: None,
                    detail: None,
                }],
                daily_tokens: Vec::new(),
                local_tokens: None,
                note: None,
                fetched_at: now,
            }],
            daily_tokens: Vec::new(),
            updated_at: now,
        };
        let cfg = AppConfig {
            ambient_motion: false,
            ..AppConfig::default()
        };
        let state = UiState {
            report: &report,
            config: &cfg,
            view: ViewMode::Dashboard,
            is_refreshing: false,
            autostart_enabled: false,
            shortcut_enabled: false,
            scroll_y: f32::NAN,
            hover_point: None,
            pressed_action: None,
            focused_action: None,
            hot_only: false,
            filter_active: false,
            filter_query: "",
            rename: None,
            open_t: f32::NAN,
            intro_t: f32::NAN,
            time: f32::NAN,
            sync_pulse_t: Some(f32::NAN),
            reduced_motion: false,
            flash: Some(("Test", f32::NAN)),
        };
        let out = renderer.render(surface.mem_dc, 0, 0, 0.0, &state).unwrap();
        assert!(!out.animating);

        renderer.discard_target();
        let surface2 = unsafe { OffscreenSurface::new(HDC::default(), 416, 400) }.unwrap();
        let out2 = renderer
            .render(surface2.mem_dc, 416, 400, 96.0, &state)
            .unwrap();
        assert!(out2.viewport_height > 0.0);
    }

    #[test]
    fn measure_text_width_caches_and_evicts_per_renderer() {
        let r = D2dRenderer::new().unwrap();
        unsafe {
            assert_eq!(r.measure_text_width("", &r.fmt_pill), 0.0);
            let w1 = r.measure_text_width("Claude Code", &r.fmt_card_title);
            let w2 = r.measure_text_width("Claude Code", &r.fmt_card_title);
            assert!(w1 > 0.0);
            assert_eq!(w1, w2);
            for i in 0..520 {
                let _ = r.measure_text_width(&format!("item-{i}"), &r.fmt_small);
            }
            let total: usize = r.width_cache.borrow().values().map(HashMap::len).sum();
            assert!(total < 512);
        }
    }

    #[test]
    fn total_tokens_breakdown_and_share_bar_segments_handle_top_three_other_and_zero() {
        let now = Utc::now();
        let mk = |id: ProviderId, today: u64, week: u64, month: u64| ProviderSnapshot {
            id,
            account_id: None,
            account_label: None,
            nickname: None,
            profile_aliases: None,
            name: id.display_name().into(),
            status: ProviderStatus::Connected,
            plan: None,
            badge: None,
            bars: Vec::new(),
            daily_tokens: Vec::new(),
            local_tokens: Some(TokenSummary {
                today_tokens: today,
                week_tokens: week,
                month_tokens: month,
                today_sessions: 1,
            }),
            note: None,
            fetched_at: now,
        };
        let p_claude = mk(ProviderId::Claude, 480, 100, 1000);
        let p_ag = mk(ProviderId::Antigravity, 390, 50, 2000);
        let p_codex = mk(ProviderId::Codex, 80, 30, 500);
        let p_kiro = mk(ProviderId::Kiro, 30, 20, 400);
        let p_cline = mk(ProviderId::Cline, 20, 0, 100);
        let p_zero = mk(ProviderId::Copilot, 0, 0, 0);
        let visible = vec![&p_claude, &p_ag, &p_codex, &p_kiro, &p_cline, &p_zero];

        let bd_today = total_tokens_breakdown(&visible, TokenPeriod::Today, false).unwrap();
        assert_eq!(bd_today.count, 6);
        assert_eq!(bd_today.active_total, 1000);
        assert_eq!(
            bd_today.segments,
            vec![
                TokenShareSegment {
                    label: "Claude".into(),
                    tokens: 480
                },
                TokenShareSegment {
                    label: "Antigravity".into(),
                    tokens: 390
                },
                TokenShareSegment {
                    label: "Codex".into(),
                    tokens: 80
                },
                TokenShareSegment {
                    label: "Other".into(),
                    tokens: 50
                },
            ]
        );
        assert_eq!(
            format_share_legend(&bd_today, |_| true),
            "Claude 48% · Antigravity 39% · Codex 8% · Other 5%"
        );
        let narrow = format_share_legend(&bd_today, |text| text.chars().count() <= 41);
        assert!(narrow.contains('…') && narrow.chars().count() <= 41);
        assert_eq!(narrow.matches('%').count(), 4);

        let bd_month = total_tokens_breakdown(&visible, TokenPeriod::Month, false).unwrap();
        assert_eq!(bd_month.segments[0].label, "Antigravity");
        assert_eq!(bd_month.segments[0].tokens, 2000);

        let zero_only = vec![&p_zero];
        let bd_zero = total_tokens_breakdown(&zero_only, TokenPeriod::Today, false).unwrap();
        assert_eq!(bd_zero.active_total, 0);
        assert!(bd_zero.segments.is_empty());
        assert_eq!(
            total_tokens_card_height(&zero_only, TokenPeriod::Today, false),
            Some(TOTAL_TOKENS_CARD_H)
        );
        assert_eq!(
            total_tokens_card_height(&visible, TokenPeriod::Today, false),
            Some(TOTAL_TOKENS_INSIGHT_CARD_H)
        );

        // Share bar segments preserve exact width, 1.5px gaps, and min width for tiny slices
        let segs = share_bar_segments(10.0, 358.0, 1.5, &[10_000, 500, 10, 5]);
        assert_eq!(segs.len(), 4);
        assert!((segs[0].0 - 10.0).abs() < 1e-4);
        assert!((segs[3].1 - 368.0).abs() < 1e-4);
        for i in 0..segs.len() {
            assert!(segs[i].1 - segs[i].0 >= 3.0 - 1e-4);
            if i + 1 < segs.len() {
                assert!((segs[i + 1].0 - segs[i].1 - 1.5).abs() < 1e-4);
            }
        }
    }

    #[test]
    fn trend_readout_matches_bar_and_excludes_gaps() {
        assert_eq!(
            trend_label(&("2026-12-17".into(), 142_300_000), false),
            "Dec 17 · 142.3M"
        );
        assert_eq!(
            trend_label(&("2026-12-19".into(), 68_900_000), true),
            "Today · 68.9M"
        );
        let bars = trend_rects(20., 80., [2., 4., 8., 4., 16., 2., 12.]);
        let hit = |x, y| bars.iter().position(|&r| is_hovered(Some((x, y)), r));
        for i in 0..7 {
            let x = 20. + i as f32 * 9.;
            assert_eq!(hit(x + 3., 79.), Some(i));
            assert_eq!(hit(x + 7., 79.), None);
        }
        assert_eq!(hit(23., 77.), None);
    }

    #[test]
    fn trend_bars_have_a_baseline_floor_and_scaled_peak() {
        let days = [0, 1, 50, 25, 100, 0, 75].map(|v| (String::new(), v));
        assert_eq!(
            sparkline(&days),
            Some([2.0, 4.0, 8.0, 4.0, 16.0, 2.0, 12.0])
        );
        assert_eq!(sparkline(&[0; 7].map(|v| (String::new(), v))), None);
    }

    #[test]
    fn hover_pace_fits_compact_rows_and_urgent_reset_chips() {
        let mut renderer = D2dRenderer::new().unwrap();
        let surface = unsafe { OffscreenSurface::new(HDC::default(), 416, 240) }.unwrap();
        let now = Utc::now();
        let mut report = UsageReport::empty();
        report.providers.push(ProviderSnapshot {
            id: ProviderId::Claude,
            account_id: None,
            account_label: None,
            nickname: None,
            profile_aliases: None,
            name: "Claude Work".into(),
            status: ProviderStatus::Connected,
            plan: None,
            badge: None,
            note: None,
            local_tokens: None,
            daily_tokens: vec![],
            fetched_at: now,
            bars: [("5h Session", 99., 18), ("7d Weekly", 80., 4 * 24 * 60)]
                .map(|(label, used_percent, minutes)| crate::types::UsageBar {
                    label: label.into(),
                    window_seconds: None,
                    used_percent,
                    resets_at: Some(now + chrono::Duration::minutes(minutes)),
                    detail: None,
                })
                .into(),
        });
        for theme in [ThemeMode::Light, ThemeMode::Dark] {
            let config = AppConfig {
                theme,
                compact_mode: true,
                percent_display: PercentDisplay::Remaining,
                ..Default::default()
            };
            for row in 0..2 {
                let state = UiState {
                    report: &report,
                    config: &config,
                    view: ViewMode::Dashboard,
                    is_refreshing: false,
                    autostart_enabled: false,
                    shortcut_enabled: false,
                    scroll_y: 0.,
                    hover_point: Some((100., 104. + row as f32 * 27.)),
                    pressed_action: None,
                    focused_action: None,
                    hot_only: false,
                    filter_active: false,
                    filter_query: "",
                    rename: None,
                    open_t: 5.,
                    intro_t: 5.,
                    time: 5.,
                    sync_pulse_t: None,
                    reduced_motion: true,
                    flash: None,
                };
                renderer
                    .render(surface.mem_dc, 416, 240, 96., &state)
                    .unwrap();
                let pace = report.providers[0].bars[row]
                    .pace_label(ProviderId::Claude, now)
                    .unwrap();
                assert!(renderer.width_cache.borrow().values().any(|entries| entries
                    .iter()
                    .any(|(text, width)| text.ends_with(&pace) && *width < 300.)));
                capture_frame(&surface, &format!("pace-{theme:?}-{row}"));
            }
        }
    }

    #[test]
    fn history_chart_renders_all_days_and_fits_both_themes() {
        let mut renderer = D2dRenderer::new().unwrap();
        let mut report = UsageReport::empty();
        report.daily_tokens = (1..=30)
            .map(|d| (format!("2026-12-{d:02}"), (d * 13 % 31) * 12_345_678))
            .collect();
        let names = [
            "Gemini CLI",
            "Mistral Vibe",
            "Claude Personal",
            "Codex Work",
            "Antigravity",
            "Claude Work",
            "Codex Personal",
        ];
        for (i, name) in names.iter().enumerate() {
            report.providers.push(ProviderSnapshot {
                id: ProviderId::Claude,
                account_id: Some(i.to_string()),
                account_label: None,
                nickname: None,
                profile_aliases: None,
                name: name.to_string(),
                status: ProviderStatus::Connected,
                plan: None,
                badge: None,
                bars: vec![],
                note: None,
                daily_tokens: report
                    .daily_tokens
                    .iter()
                    .map(|(d, n)| (d.clone(), n * (i as u64 + 1) / 28))
                    .collect(),
                local_tokens: None,
                fetched_at: report.updated_at,
            });
        }
        assert_eq!(grouped_count(123_456_789), "123,456,789");
        assert_eq!(grouped_count(1234), "1,234");
        let mut cfg = AppConfig::default();
        let ranked = contributors(&report, &cfg);
        assert_eq!(ranked.len(), 6);
        assert_eq!(ranked[0].0.name, "Codex Personal");
        cfg.hide_account(ranked[0].0);
        assert_eq!(contributors(&report, &cfg)[0].0.name, "Claude Work");
        assert_eq!(
            sparkline(&report.daily_tokens),
            sparkline(&report.daily_tokens[23..])
        );
        for theme in [ThemeMode::Dark, ThemeMode::Light] {
            let config = AppConfig {
                theme,
                ..Default::default()
            };
            for rep in [&UsageReport::empty(), &report] {
                let view = ViewMode::History;
                let height = D2dRenderer::desired_height_dip(rep, &config, view, false, "", false);
                let surface =
                    unsafe { OffscreenSurface::new(HDC::default(), 416, height as u32) }.unwrap();
                let state = UiState {
                    report: rep,
                    config: &config,
                    view,
                    is_refreshing: false,
                    autostart_enabled: false,
                    shortcut_enabled: false,
                    scroll_y: 0.,
                    hover_point: None,
                    pressed_action: None,
                    focused_action: None,
                    hot_only: false,
                    filter_active: false,
                    filter_query: "",
                    rename: None,
                    open_t: 5.,
                    intro_t: 5.,
                    time: 5.,
                    sync_pulse_t: None,
                    reduced_motion: true,
                    flash: None,
                };
                let mut draw = |state: &UiState<'_>| {
                    renderer
                        .render(surface.mem_dc, 416, height as u32, 96., state)
                        .unwrap()
                };
                let frame = draw(&state);
                assert_eq!(frame.content_height, height - HEADER_H - FOOTER_H);
                assert_eq!(frame.content_height, frame.viewport_height);
                assert!(frame.card_bounds.is_empty());
                let zone = |action| {
                    frame
                        .hit_zones
                        .iter()
                        .find(|z| z.action == action)
                        .unwrap()
                        .rect
                };
                assert!(zone(UiAction::CloseSubView).bottom < HEADER_H);
                assert!(zone(UiAction::ExportHistory).top > height - FOOTER_H);
                let settled = draw(&UiState {
                    reduced_motion: false,
                    ..state
                });
                assert!(!settled.animating && !settled.ambient && !settled.caret_blink);
                let pixel = |x: usize| unsafe {
                    let offset = 4 * (203 * 416 + x);
                    std::ptr::read_unaligned(surface.bits.add(offset).cast::<u32>())
                };
                for i in 0..30 {
                    assert_ne!(pixel(34 + i * 12), pixel(28 + i * 12));
                }
                let today = pixel(382);
                assert_ne!(pixel(34), today);
                capture_frame(
                    &surface,
                    &format!("history-{theme:?}-{}", rep.providers.len()),
                );
                draw(&UiState {
                    hover_point: Some((34., 150.)),
                    ..state
                });
                assert_eq!(pixel(34), today);
                assert_eq!(pixel(382), today);
                if !rep.providers.is_empty() {
                    capture_frame(&surface, &format!("history-hover-{theme:?}"));
                }
            }
        }
    }

    #[test]
    fn total_tokens_height_symmetry_and_reset_urgency_render_in_dark_and_light() {
        let mut renderer = D2dRenderer::new().unwrap();
        let (width, height) = (416, 700);
        let surface = unsafe { OffscreenSurface::new(HDC::default(), width, height) }.unwrap();
        let now = Utc::now();
        let mk_tok = |id: ProviderId, today: u64, week: u64, pct: f64, reset_mins: Option<i64>| {
            ProviderSnapshot {
                id,
                account_id: None,
                account_label: None,
                nickname: None,
                profile_aliases: None,
                name: id.display_name().into(),
                status: ProviderStatus::Connected,
                plan: Some("Pro".into()),
                badge: None,
                bars: vec![crate::types::UsageBar {
                    window_seconds: None,
                    label: "5h Session".into(),
                    used_percent: pct,
                    resets_at: reset_mins.map(|m| now + chrono::Duration::minutes(m)),
                    detail: None,
                }],
                daily_tokens: Vec::new(),
                local_tokens: Some(TokenSummary {
                    today_tokens: today,
                    week_tokens: week,
                    month_tokens: week * 2,
                    today_sessions: 1,
                }),
                note: None,
                fetched_at: now,
            }
        };

        let zero_report = UsageReport {
            providers: vec![mk_tok(ProviderId::Claude, 0, 500, 86.0, Some(15))],
            daily_tokens: Vec::new(),
            updated_at: now,
        };
        let mut multi_report = UsageReport {
            providers: vec![
                mk_tok(ProviderId::Claude, 480_000, 2_000_000, 88.0, Some(14)),
                mk_tok(ProviderId::Antigravity, 390_000, 1_500_000, 96.0, Some(5)),
                mk_tok(ProviderId::Codex, 80_000, 400_000, 45.0, Some(120)),
                mk_tok(ProviderId::Kiro, 50_000, 250_000, 20.0, None),
            ],
            daily_tokens: [1, 2, 0, 0, 0, 5, 10]
                .into_iter()
                .enumerate()
                .map(|(i, v)| (format!("2026-12-{}", 13 + i), v * 10_000_000))
                .collect(),
            updated_at: now,
        };

        for p in &mut multi_report.providers {
            p.daily_tokens = multi_report.daily_tokens.clone();
        }
        assert!(inline_trend_rects(
            D2D_RECT_F {
                right: 200.,
                ..Default::default()
            },
            154.,
            [1.; 7]
        )
        .is_none());

        for theme in [ThemeMode::Dark, ThemeMode::Light] {
            for compact_mode in [false, true] {
                for (rep, period, expected_tok_h) in [
                    (&zero_report, TokenPeriod::Today, TOTAL_TOKENS_CARD_H),
                    (&zero_report, TokenPeriod::Week, TOTAL_TOKENS_INSIGHT_CARD_H),
                    (
                        &multi_report,
                        TokenPeriod::Today,
                        TOTAL_TOKENS_INSIGHT_CARD_H,
                    ),
                    (
                        &multi_report,
                        TokenPeriod::Month,
                        TOTAL_TOKENS_INSIGHT_CARD_H,
                    ),
                ] {
                    let config = AppConfig {
                        theme,
                        compact_mode,
                        token_period: period,
                        show_total_tokens: true,
                        ambient_motion: false,
                        ..AppConfig::default()
                    };
                    let visible = D2dRenderer::visible_providers(rep, &config, "", false);
                    assert_eq!(
                        total_tokens_card_height(
                            &visible,
                            period,
                            sparkline(&rep.daily_tokens).is_some()
                        ),
                        Some(
                            expected_tok_h
                                + if rep.daily_tokens.is_empty() {
                                    0.0
                                } else {
                                    TREND_ROW_H
                                }
                        )
                    );
                    let measured = D2dRenderer::dashboard_height_dip(
                        &rep.daily_tokens,
                        &visible,
                        &config,
                        false,
                    );
                    let desired = D2dRenderer::desired_height_dip(
                        rep,
                        &config,
                        ViewMode::Dashboard,
                        false,
                        "",
                        false,
                    );
                    assert_eq!(
                        desired,
                        (HEADER_H + measured + FOOTER_H)
                            .clamp(MIN_POPUP_HEIGHT_DIP, MAX_POPUP_HEIGHT_DIP)
                    );

                    // First render with reduced_motion=true snaps bar tweens; second with reduced_motion=false
                    // verifies settled 0% idle CPU.
                    renderer.restart_intro();
                    let base_state = UiState {
                        report: rep,
                        config: &config,
                        view: ViewMode::Dashboard,
                        is_refreshing: false,
                        autostart_enabled: false,
                        shortcut_enabled: false,
                        scroll_y: 0.0,
                        hover_point: None,
                        pressed_action: None,
                        focused_action: None,
                        hot_only: false,
                        filter_active: false,
                        filter_query: "",
                        rename: None,
                        open_t: 5.0,
                        intro_t: 5.0,
                        time: 5.0,
                        sync_pulse_t: None,
                        reduced_motion: true,
                        flash: None,
                    };
                    let _ = renderer
                        .render(surface.mem_dc, width, height, 96.0, &base_state)
                        .unwrap();
                    let outcome = renderer
                        .render(
                            surface.mem_dc,
                            width,
                            height,
                            96.0,
                            &UiState {
                                reduced_motion: false,
                                ..base_state
                            },
                        )
                        .unwrap();
                    assert!(
                        (outcome.content_height - measured).abs() < 0.01,
                        "height mismatch for {theme:?}/{period:?}: drawn={} measured={measured}",
                        outcome.content_height
                    );
                    if !rep.daily_tokens.is_empty() {
                        let trend = outcome.hit_zones.iter().find(|z| z.action == UiAction::OpenHistory).unwrap();
                        assert_eq!(trend.rect.bottom - trend.rect.top, TREND_ROW_H);
                        let baseline =
                            (HEADER_H + 10.0 + expected_tok_h + TREND_ROW_H - 7.0) as usize;
                        let start = PAD_X as usize + 13;
                        let pixel = |x, y| {
                            let offset = 4 * (y * width as usize + x);
                            unsafe { std::slice::from_raw_parts(surface.bits.add(offset), 3) }
                        };
                        for i in 0..7 {
                            let x = start + i * 9;
                            assert_ne!(pixel(x + 2, baseline - 1), pixel(x + 7, baseline - 1));
                        }
                        assert_ne!(
                            pixel(start + 2, baseline - 1),
                            pixel(start + 56, baseline - 1)
                        );
                        capture_frame(&surface, &format!("trend-{theme:?}-{compact_mode}"));
                        let accent = pixel(start + 56, baseline - 1).to_vec();
                        let hover = UiState {
                            hover_point: Some(((start + 2) as f32, (baseline - 1) as f32)),
                            ..base_state
                        };
                        let frame = renderer
                            .render(surface.mem_dc, width, height, 96., &hover)
                            .unwrap();
                        assert!(!frame.animating && !frame.ambient);
                        assert_eq!(pixel(start + 2, baseline - 1), accent);
                        assert_ne!(pixel(start + 56, baseline - 1), accent);
                        capture_frame(&surface, &format!("hover-{theme:?}-{compact_mode}"));
                        let card_top = baseline
                            + 7
                            + if compact_mode {
                                COMPACT_CARD_GAP
                            } else {
                                CARD_GAP
                            } as usize;
                        let bottom = card_top + if compact_mode { 77 } else { 91 };
                        let left = width as usize - PAD_X as usize - 12 - 39;
                        for i in 0..7 {
                            let x = left + 6 * i;
                            assert_ne!(pixel(x + 1, bottom - 1), pixel(x + 4, bottom - 1));
                            let pointer = UiState {
                                hover_point: Some(((x + 1) as f32, (bottom - 1) as f32)),
                                ..base_state
                            };
                            let frame = renderer
                                .render(surface.mem_dc, width, height, 96., &pointer)
                                .unwrap();
                            assert_eq!(pixel(x + 1, bottom - 1), accent);
                            assert!(!frame.animating && !frame.ambient);
                            assert_eq!(frame.content_height, measured);
                            if i == 6 {
                                capture_frame(
                                    &surface,
                                    &format!("inline-{theme:?}-{compact_mode}"),
                                );
                                let idle = renderer
                                    .render(
                                        surface.mem_dc,
                                        width,
                                        height,
                                        96.,
                                        &UiState {
                                            reduced_motion: false,
                                            ..pointer
                                        },
                                    )
                                    .unwrap();
                                assert!(!idle.animating && !idle.ambient);
                            }
                        }
                    }
                    assert!(!outcome.animating && !outcome.ambient);
                    let unique: std::collections::HashSet<_> =
                        outcome.hit_zones.iter().map(|z| z.action).collect();
                    assert_eq!(unique.len(), outcome.hit_zones.len());
                }
            }

            // Ambient motion on activates ambient timer cleanly for breathing reset chips
            let ambient_cfg = AppConfig {
                theme,
                ambient_motion: true,
                ..AppConfig::default()
            };
            let ambient_out = renderer
                .render(
                    surface.mem_dc,
                    width,
                    height,
                    96.0,
                    &UiState {
                        report: &multi_report,
                        config: &ambient_cfg,
                        view: ViewMode::Dashboard,
                        is_refreshing: false,
                        autostart_enabled: false,
                        shortcut_enabled: false,
                        scroll_y: 0.0,
                        hover_point: None,
                        pressed_action: None,
                        focused_action: None,
                        hot_only: false,
                        filter_active: false,
                        filter_query: "",
                        rename: None,
                        open_t: 5.0,
                        intro_t: 5.0,
                        time: 5.0,
                        sync_pulse_t: None,
                        reduced_motion: false,
                        flash: None,
                    },
                )
                .unwrap();
            assert!(ambient_out.ambient);
        }
    }
}
