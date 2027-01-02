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
    draw_back_chevron, draw_chevron_icon, draw_close_icon, draw_copy_icon, draw_minimize_icon,
    draw_pin_icon, draw_search_icon, draw_sliders_icon, IconGeometries,
};
use crate::ui::theme::Palette;
use chrono::Utc;
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::HashMap;
use std::time::Instant;
use windows::core::{w, Interface};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_IGNORE, D2D1_COLOR_F, D2D1_GRADIENT_STOP, D2D1_PIXEL_FORMAT, D2D_POINT_2F,
    D2D_RECT_F, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1DCRenderTarget, ID2D1Factory, ID2D1HwndRenderTarget,
    ID2D1LinearGradientBrush, ID2D1RenderTarget, ID2D1SolidColorBrush, ID2D1StrokeStyle,
    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_DASH_STYLE_CUSTOM, D2D1_DRAW_TEXT_OPTIONS_CLIP,
    D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_GAMMA_2_2,
    D2D1_HWND_RENDER_TARGET_PROPERTIES, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
    D2D1_PRESENT_OPTIONS_IMMEDIATELY, D2D1_RENDER_TARGET_PROPERTIES,
    D2D1_RENDER_TARGET_TYPE_DEFAULT, D2D1_ROUNDED_RECT, D2D1_STROKE_STYLE_PROPERTIES,
    D2D1_TEXT_ANTIALIAS_MODE_CLEARTYPE,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, IDWriteTextLayout,
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_FONT_WEIGHT_REGULAR,
    DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
    DWRITE_PARAGRAPH_ALIGNMENT_NEAR, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING,
    DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER,
    DWRITE_WORD_WRAPPING_NO_WRAP, DWRITE_WORD_WRAPPING_WRAP,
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
    CopyHistoryAccount(AccountKey),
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
    ShowAllProviders,
    OpenUsagePage(AccountKey),
    OpenConsoleLink(AccountKey),
    ToggleCollapseCard(AccountKey),
    CopyProvider(AccountKey),
    RenameAccount(AccountKey),
    FocusRename,
    SaveRename,
    CancelRename,
    OpenSearch,
    FocusFilter,
    ClearFilter,
    EmptyShowAll,
    EmptyClearSearch,
    EmptyOpenSettings,
    EmptyRefresh,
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
    pub window_active: bool,
    pub dragging_scrollbar: bool,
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
    pub body_zones: std::ops::Range<usize>,
    pub card_bounds: Vec<(D2D_RECT_F, AccountKey)>,
    pub content_height: f32,
    pub viewport_height: f32,
    /// A transition is running: repaint at full frame rate.
    pub animating: bool,
    /// Active spinner/shimmer or brief open pulse: repaint at 25 fps.
    pub ambient: bool,
    /// Inline input caret blink: repaint at 2 fps.
    pub caret_blink: bool,
    /// One-shot wake delay (ms) during static hold plateaus (e.g. flash message hold).
    pub next_wake_ms: Option<u32>,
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
    /// Smooth linear gradient for top/bottom scroll edge fade masks.
    scroll_fade: ID2D1LinearGradientBrush,
    /// Subtle ambient top header wash.
    header_glow: ID2D1LinearGradientBrush,
    /// Horizontal linear gradients for jewel-like quota progress bars.
    bar_accent: ID2D1LinearGradientBrush,
    bar_warn: ID2D1LinearGradientBrush,
    bar_danger: ID2D1LinearGradientBrush,
    /// Vertical linear gradients for 30-day History bar columns.
    hist_bar_muted: ID2D1LinearGradientBrush,
    hist_bar_accent: ID2D1LinearGradientBrush,
}

impl BrushSet {
    unsafe fn make_linear(
        rt: &ID2D1RenderTarget,
        stops: &[D2D1_GRADIENT_STOP],
        end_x: f32,
        end_y: f32,
    ) -> windows::core::Result<ID2D1LinearGradientBrush> {
        let collection = rt.CreateGradientStopCollection(
            stops,
            D2D1_GAMMA_2_2,
            D2D1_EXTEND_MODE_CLAMP,
        )?;
        rt.CreateLinearGradientBrush(
            &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: D2D_POINT_2F { x: 0.0, y: 0.0 },
                endPoint: D2D_POINT_2F { x: end_x, y: end_y },
            },
            None,
            &collection,
        )
    }

    unsafe fn new(
        rt: &ID2D1RenderTarget,
        mode: ThemeMode,
        accent: AccentColor,
        pal: &Palette,
    ) -> windows::core::Result<Self> {
        let is_light = mode == ThemeMode::Light;
        let scroll_fade = Self::make_linear(
            rt,
            &[
                D2D1_GRADIENT_STOP {
                    position: 0.0,
                    color: with_alpha(pal.bg, 1.0),
                },
                D2D1_GRADIENT_STOP {
                    position: 0.16,
                    color: with_alpha(pal.bg, 1.0),
                },
                D2D1_GRADIENT_STOP {
                    position: 0.56,
                    color: with_alpha(pal.bg, 0.72),
                },
                D2D1_GRADIENT_STOP {
                    position: 1.0,
                    color: with_alpha(pal.bg, 0.0),
                },
            ],
            0.0,
            24.0,
        )?;
        let header_glow = Self::make_linear(
            rt,
            &[
                D2D1_GRADIENT_STOP {
                    position: 0.0,
                    color: with_alpha(pal.accent, if is_light { 0.045 } else { 0.065 }),
                },
                D2D1_GRADIENT_STOP {
                    position: 1.0,
                    color: with_alpha(pal.accent, 0.0),
                },
            ],
            0.0,
            HEADER_H,
        )?;
        let bar_grad = |col: D2D1_COLOR_F| {
            let root = if is_light {
                mix(col, pal.text_primary, 0.08)
            } else {
                mix(col, pal.bg, 0.22)
            };
            let tip = if is_light {
                col
            } else {
                mix(
                    col,
                    D2D1_COLOR_F {
                        r: 1.0,
                        g: 1.0,
                        b: 1.0,
                        a: 1.0,
                    },
                    0.12,
                )
            };
            Self::make_linear(
                rt,
                &[
                    D2D1_GRADIENT_STOP {
                        position: 0.0,
                        color: root,
                    },
                    D2D1_GRADIENT_STOP {
                        position: 0.72,
                        color: col,
                    },
                    D2D1_GRADIENT_STOP {
                        position: 1.0,
                        color: tip,
                    },
                ],
                100.0,
                0.0,
            )
        };
        let bar_accent = bar_grad(pal.accent)?;
        let bar_warn = bar_grad(pal.warn)?;
        let bar_danger = bar_grad(pal.danger)?;
        let hist_bar_muted = Self::make_linear(
            rt,
            &[
                D2D1_GRADIENT_STOP {
                    position: 0.0,
                    color: if is_light {
                        D2D1_COLOR_F {
                            r: 0.45,
                            g: 0.46,
                            b: 0.51,
                            a: 0.42,
                        }
                    } else {
                        D2D1_COLOR_F {
                            r: 0.82,
                            g: 0.84,
                            b: 0.90,
                            a: 0.34,
                        }
                    },
                },
                D2D1_GRADIENT_STOP {
                    position: 1.0,
                    color: if is_light {
                        D2D1_COLOR_F {
                            r: 0.45,
                            g: 0.46,
                            b: 0.51,
                            a: 0.18,
                        }
                    } else {
                        D2D1_COLOR_F {
                            r: 0.82,
                            g: 0.84,
                            b: 0.90,
                            a: 0.16,
                        }
                    },
                },
            ],
            0.0,
            100.0,
        )?;
        let hist_bar_accent = Self::make_linear(
            rt,
            &[
                D2D1_GRADIENT_STOP {
                    position: 0.0,
                    color: pal.accent,
                },
                D2D1_GRADIENT_STOP {
                    position: 1.0,
                    color: mix(pal.accent, pal.card, if is_light { 0.34 } else { 0.42 }),
                },
            ],
            0.0,
            100.0,
        )?;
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
            scroll_fade,
            header_glow,
            bar_accent,
            bar_warn,
            bar_danger,
            hist_bar_muted,
            hist_bar_accent,
        })
    }

    unsafe fn set_scratch(&self, color: D2D1_COLOR_F) -> &ID2D1SolidColorBrush {
        self.scratch.SetColor(&color);
        &self.scratch
    }
}

type LayoutBucketKey = (usize, u32, u32);

#[derive(Default)]
struct TextLayoutCache {
    cur: HashMap<LayoutBucketKey, HashMap<String, IDWriteTextLayout>>,
    prev: HashMap<LayoutBucketKey, HashMap<String, IDWriteTextLayout>>,
    cur_len: usize,
}

impl TextLayoutCache {
    const MAX_PER_GEN: usize = 384;

    unsafe fn get_or_create(
        &mut self,
        dw: &IDWriteFactory,
        utf16_buf: &mut Vec<u16>,
        fmt: &IDWriteTextFormat,
        text: &str,
        max_w: f32,
        max_h: f32,
    ) -> Option<IDWriteTextLayout> {
        let bucket_key = (
            fmt.as_raw() as usize,
            (max_w * 2.0).round().clamp(0.0, u32::MAX as f32) as u32,
            (max_h * 2.0).round().clamp(0.0, u32::MAX as f32) as u32,
        );
        if let Some(layout) = self.cur.get(&bucket_key).and_then(|m| m.get(text)) {
            return Some(layout.clone());
        }
        if let Some(layout) = self
            .prev
            .get_mut(&bucket_key)
            .and_then(|m| m.remove(text))
        {
            let out = layout.clone();
            self.insert(bucket_key, text.to_owned(), layout);
            return Some(out);
        }
        utf16_buf.clear();
        utf16_buf.extend(text.encode_utf16());
        let layout = dw.CreateTextLayout(utf16_buf, fmt, max_w, max_h).ok()?;
        let out = layout.clone();
        self.insert(bucket_key, text.to_owned(), layout);
        Some(out)
    }

    fn insert(&mut self, bucket_key: LayoutBucketKey, text: String, layout: IDWriteTextLayout) {
        if self.cur_len >= Self::MAX_PER_GEN {
            self.prev = std::mem::take(&mut self.cur);
            self.cur_len = 0;
        }
        let bucket = self
            .cur
            .entry(bucket_key)
            .or_insert_with(|| HashMap::with_capacity(2));
        if bucket.insert(text, layout).is_none() {
            self.cur_len += 1;
        }
    }

    fn clear(&mut self) {
        self.cur.clear();
        self.prev.clear();
        self.cur_len = 0;
    }
}

#[derive(Default)]
struct WidthCache {
    cur: HashMap<usize, HashMap<String, f32>>,
    prev: HashMap<usize, HashMap<String, f32>>,
    cur_len: usize,
}

impl WidthCache {
    const MAX_PER_GEN: usize = 512;

    fn get(&mut self, fmt_key: usize, text: &str) -> Option<f32> {
        if let Some(hit) = self.cur.get(&fmt_key).and_then(|m| m.get(text)).copied() {
            return Some(hit);
        }
        let hit = self.prev.get_mut(&fmt_key)?.remove(text)?;
        self.insert(fmt_key, text.to_owned(), hit);
        Some(hit)
    }

    fn insert(&mut self, fmt_key: usize, text: String, width: f32) {
        if self.cur_len >= Self::MAX_PER_GEN {
            self.prev = std::mem::take(&mut self.cur);
            self.cur_len = 0;
        }
        let bucket = self
            .cur
            .entry(fmt_key)
            .or_insert_with(|| HashMap::with_capacity(64));
        if bucket.insert(text, width).is_none() {
            self.cur_len += 1;
        }
    }
}

pub struct D2dRenderer {
    d2d_factory: ID2D1Factory,
    dwrite_factory: IDWriteFactory,
    icons: IconGeometries,
    dash_stroke: Option<ID2D1StrokeStyle>,
    hwnd_target: Option<(HWND, ID2D1HwndRenderTarget)>,
    target: Option<ID2D1DCRenderTarget>,
    last_dpi: f32,
    brushes: Option<BrushSet>,
    surface: Option<OffscreenSurface>,
    anim: RefCell<AnimState>,
    dashboard_order: Option<Vec<usize>>,
    dashboard_today_tokens: Option<u64>,
    dashboard_header_stats: Option<(Option<f64>, usize)>,
    width_cache: RefCell<WidthCache>,
    layout_cache: RefCell<TextLayoutCache>,
    tail_cache: RefCell<Option<(String, u32, usize, f32)>>,
    utf16_buf: RefCell<Vec<u16>>,
    // Text formats
    fmt_brand: IDWriteTextFormat,
    fmt_hero: IDWriteTextFormat,
    fmt_stat: IDWriteTextFormat,
    fmt_card_title: IDWriteTextFormat,
    fmt_label: IDWriteTextFormat,
    fmt_mono_right: IDWriteTextFormat,
    fmt_mono_left: IDWriteTextFormat,
    fmt_pill: IDWriteTextFormat,
    fmt_small: IDWriteTextFormat,
    fmt_small_right: IDWriteTextFormat,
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

mod history;
mod settings;
pub(crate) use history::grouped_count;
use history::{history_body_height, trend_label};
#[cfg(test)]
use history::contributors;
use settings::{settings_body_height_dip, ProviderCounts};
#[cfg(test)]
use settings::provider_setting_rows;

const SHORTCUT_ROWS: &[(&str, &str)] = &[
    ("Ctrl + Alt + H", "Show or hide Hoversage globally"),
    ("R  /  F5", "Refresh usage now"),
    ("A", "Pin / unpin Always on Top"),
    ("M", "Toggle Compact mode"),
    ("F", "Favorite or unfavorite the focused account"),
    ("F2", "Rename the focused account"),
    ("C", "Copy summary for the focused account"),
    ("O", "Cycle card sort order"),
    ("T", "Open or close token history (30 days)"),
    ("Shift + T", "Switch Dark / Light theme"),
    ("P", "Switch % Used / % Remaining"),
    ("K", "Switch token window (Today / 7d / 30d)"),
    ("[  /  ]", "Adjust window opacity"),
    ("H", "Show 70%+ usage or account issues"),
    ("Tab / Shift + Tab", "Move between controls"),
    ("Enter / Space", "Use the focused control"),
    ("/  or  Ctrl + F", "Find a provider or account"),
    ("Ctrl + Backspace", "Clear search text while typing"),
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
            let fmt_hero = make_format(
                &dwrite_factory,
                ui_font,
                DWRITE_FONT_WEIGHT_BOLD,
                21.5,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
            )?;
            let fmt_stat = make_format(
                &dwrite_factory,
                ui_font,
                DWRITE_FONT_WEIGHT_BOLD,
                15.5,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
            )?;
            let fmt_card_title = make_format(
                &dwrite_factory,
                ui_font,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                14.0,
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
                ui_font,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                11.5,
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
                11.5,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
            )?;
            let fmt_small_right = make_format(
                &dwrite_factory,
                ui_font,
                DWRITE_FONT_WEIGHT_REGULAR,
                11.5,
                DWRITE_TEXT_ALIGNMENT_TRAILING,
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

            set_ellipsis_trimming(&dwrite_factory, &fmt_hero);
            set_ellipsis_trimming(&dwrite_factory, &fmt_stat);
            set_ellipsis_trimming(&dwrite_factory, &fmt_card_title);
            set_ellipsis_trimming(&dwrite_factory, &fmt_label);
            set_ellipsis_trimming(&dwrite_factory, &fmt_mono_right);
            set_ellipsis_trimming(&dwrite_factory, &fmt_pill);
            set_ellipsis_trimming(&dwrite_factory, &fmt_small);
            set_ellipsis_trimming(&dwrite_factory, &fmt_small_right);
            set_ellipsis_trimming(&dwrite_factory, &fmt_section);

            let dash_stroke = d2d_factory
                .CreateStrokeStyle(
                    &D2D1_STROKE_STYLE_PROPERTIES {
                        dashStyle: D2D1_DASH_STYLE_CUSTOM,
                        ..Default::default()
                    },
                    Some(&[5.0, 4.0]),
                )
                .ok();

            Ok(Self {
                d2d_factory,
                dwrite_factory,
                icons,
                dash_stroke,
                hwnd_target: None,
                target: None,
                last_dpi: 0.0,
                brushes: None,
                surface: None,
                anim: RefCell::new(AnimState::default()),
                dashboard_order: None,
                dashboard_today_tokens: None,
                dashboard_header_stats: None,
                width_cache: RefCell::new(WidthCache::default()),
                layout_cache: RefCell::new(TextLayoutCache::default()),
                tail_cache: RefCell::new(None),
                utf16_buf: RefCell::new(Vec::with_capacity(128)),
                fmt_brand,
                fmt_hero,
                fmt_stat,
                fmt_card_title,
                fmt_label,
                fmt_mono_right,
                fmt_mono_left,
                fmt_pill,
                fmt_small,
                fmt_small_right,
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
        self.last_dpi = 0.0;
        self.layout_cache.borrow_mut().clear();
    }

    /// Replay entrance animations (bars grow from zero) next time the window shows.
    pub fn restart_intro(&mut self) {
        *self.anim.get_mut() = AnimState::default();
    }

    /// Snap kinetic scroll immediately (used on view switches so scroll never glides across views).
    pub fn snap_scroll(&mut self, y: f32) {
        self.anim.get_mut().snap_scroll(y);
    }

    pub fn clear_hover(&mut self) {
        self.anim.get_mut().clear_hover();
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
                self.last_dpi = dpi;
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
            if (self.last_dpi - dpi).abs() > 0.01 {
                rt.SetDpi(dpi, dpi);
                self.last_dpi = dpi;
            }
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
                self.last_dpi = dpi;
            }
        }
        let rt = self.target.as_ref().unwrap().clone();
        if (self.last_dpi - dpi).abs() > 0.01 {
            unsafe {
                rt.SetDpi(dpi, dpi);
            }
            self.last_dpi = dpi;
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

    /// The tray opts into reuse across paints and invalidates on report, action
    /// and filter changes. Standalone renders always read their supplied state.
    pub(crate) fn prepare_dashboard(&mut self, state: &UiState<'_>) {
        if state.view == ViewMode::Dashboard && self.dashboard_order.is_none() {
            let mut order: Vec<_> = Self::filtered(
                state.report,
                state.config,
                state.filter_query,
                state.hot_only,
            )
            .map(|(i, _)| i)
            .collect();
            crate::tray::sort_by_provider(&mut order, state.config, |&i| &state.report.providers[i]);
            self.dashboard_order = Some(order);
        }
        if state.view == ViewMode::Dashboard && self.dashboard_today_tokens.is_none() {
            let today = state
                .report
                .providers
                .iter()
                .filter(|p| !state.config.is_snapshot_hidden(p))
                .filter_map(|p| p.local_tokens.as_ref().map(|t| t.today_tokens))
                .fold(0u64, u64::saturating_add);
            self.dashboard_today_tokens = Some(today);
        }
        if self.dashboard_header_stats.is_none() {
            let mut peak_used: Option<f64> = None;
            let mut connected = 0usize;
            for p in &state.report.providers {
                if state.config.is_snapshot_hidden(p) {
                    continue;
                }
                if matches!(
                    p.status,
                    ProviderStatus::Connected | ProviderStatus::RateLimited
                ) {
                    connected += 1;
                }
                if matches!(
                    p.status,
                    ProviderStatus::Connected
                        | ProviderStatus::RateLimited
                        | ProviderStatus::Stale
                ) {
                    for bar in &p.bars {
                        if bar.used_percent.is_finite() {
                            peak_used = Some(
                                peak_used.map_or(bar.used_percent, |c| c.max(bar.used_percent)),
                            );
                        }
                    }
                }
            }
            self.dashboard_header_stats = Some((peak_used, connected));
        }
    }

    pub(crate) fn invalidate_dashboard(&mut self) {
        self.dashboard_order = None;
        self.dashboard_today_tokens = None;
        self.dashboard_header_stats = None;
    }

    fn filtered<'a, 'cfg>(
        report: &'a UsageReport,
        config: &'cfg AppConfig,
        filter_query: &str,
        hot_only: bool,
    ) -> impl Iterator<Item = (usize, &'a ProviderSnapshot)> + 'cfg
    where
        'a: 'cfg,
    {
        let q = filter_query.trim().to_lowercase();
        report.providers.iter().enumerate().filter(move |(_, p)| {
            !config.is_snapshot_hidden(p)
                && (!hot_only || report_text::is_attention_needed(p))
                && (config.show_disconnected || p.status != ProviderStatus::NotDetected)
                && (q.is_empty() || report_text::matches_provider(p, &q))
        })
    }

    pub fn visible_providers<'a>(
        report: &'a UsageReport,
        config: &AppConfig,
        filter_query: &str,
        hot_only: bool,
    ) -> Vec<&'a ProviderSnapshot> {
        let mut list: Vec<_> = Self::filtered(report, config, filter_query, hot_only)
            .map(|(_, p)| p)
            .collect();
        crate::tray::sort_providers(&mut list, config);
        list
    }

    fn dashboard_height_dip(
        daily_tokens: &[(chrono::NaiveDate, u64)],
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
            ViewMode::Settings => settings_body_height_dip(&ProviderCounts::new(report)),
            ViewMode::Shortcuts => shortcuts_body_height_dip(),
            ViewMode::Dashboard => {
                // The total height is independent of account order.
                let visible: Vec<_> = Self::filtered(report, config, filter_query, hot_only)
                    .map(|(_, p)| p)
                    .collect();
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

        let visible = if state.view != ViewMode::Dashboard {
            Vec::new()
        } else if let Some(order) = &self.dashboard_order {
            order
                .iter()
                .filter_map(|&i| state.report.providers.get(i))
                .collect()
        } else {
            Self::visible_providers(
                state.report,
                state.config,
                state.filter_query,
                state.hot_only,
            )
        };
        let input_active = state.filter_active || state.rename.is_some();
        let show_filter = state.hot_only || input_active || !state.filter_query.is_empty();
        let counts = if state.view == ViewMode::Settings {
            ProviderCounts::new(state.report)
        } else {
            ProviderCounts::default()
        };
        let expected_height = match state.view {
            ViewMode::History => history_body_height(state.report, state.config),
            ViewMode::Settings => settings_body_height_dip(&counts),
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
        let max_scroll = (expected_height - viewport_height).max(0.0);
        let clamped_scroll = scroll_target.clamp(0.0, max_scroll);
        let visual_scroll = self
            .anim
            .borrow_mut()
            .scroll(clamped_scroll, state.reduced_motion)
            .min(max_scroll);
        if visual_scroll == max_scroll {
            self.anim.borrow_mut().snap_scroll(visual_scroll);
        }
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

        let mut hit_zones: Vec<HitZone> = Vec::with_capacity(48);
        let mut body_zones = 0..0;
        let mut card_bounds = Vec::with_capacity(visible.len().min(12));
        let content_height: f32;
        let reveal_busy: bool;

        unsafe {
            self.ensure_brushes(rt, state.config.theme, state.config.accent, &pal)?;
            let brushes = self.brushes.as_ref().unwrap();

            rt.BeginDraw();
            rt.Clear(Some(&pal.bg));

                // Whisper-subtle ambient header wash for flagship hardware depth
                rt.FillRectangle(
                    &D2D_RECT_F {
                        left: 1.0,
                        top: 1.0,
                        right: (w - 1.0).max(1.0),
                        bottom: HEADER_H,
                    },
                    &brushes.header_glow,
                );

                // Subtle outer 1px border frame (8 DIP matches Windows 11 DWMWCP_ROUND)
                let frame_rect = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: 0.5,
                        top: 0.5,
                        right: (w - 0.5).max(0.5),
                        bottom: (h - 0.5).max(0.5),
                    },
                    radiusX: 8.0,
                    radiusY: 8.0,
                };
                rt.DrawRoundedRectangle(&frame_rect, &brushes.border, 1.0, None);

                // Header
                self.draw_header(rt, brushes, &pal, w, state, &mut hit_zones);

                // Crisp 1px header divider
                rt.FillRectangle(
                    &D2D_RECT_F {
                        left: 0.0,
                        top: HEADER_H,
                        right: w,
                        bottom: HEADER_H + 1.0,
                    },
                    &brushes.border,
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
                        ViewMode::History => self.draw_history(
                            rt,
                            brushes,
                            &pal,
                            w,
                            body_clip.bottom,
                            state,
                            body_hover,
                            &mut hit_zones,
                        ),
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
                            self.draw_settings(rt, brushes, &pal, w, body_clip.bottom,
                                &counts, state, body_hover, &mut hit_zones)
                        }
                        ViewMode::Shortcuts => {
                            self.draw_shortcuts(rt, brushes, &pal, w, body_clip.bottom, state)
                        }
                    };
                    content_height = ch;
                    reveal_busy = busy;

                    // Smooth 24px linear-gradient scroll edge fade masks (hits opaque 3.8px before edge so nothing peeks)
                    if content_height > viewport_height + 2.0 {
                        const FADE_H: f32 = 24.0;
                        let max_scroll = (content_height - viewport_height).max(1.0);
                        let top_fade = (state.scroll_y / 12.0).clamp(0.0, 1.0);
                        if top_fade > 0.01 {
                            let bottom_y = (body_clip.top + FADE_H).min(body_clip.bottom);
                            brushes.scroll_fade.SetStartPoint(D2D_POINT_2F {
                                x: 0.0,
                                y: body_clip.top,
                            });
                            brushes.scroll_fade.SetEndPoint(D2D_POINT_2F {
                                x: 0.0,
                                y: bottom_y,
                            });
                            brushes.scroll_fade.SetOpacity(top_fade);
                            rt.FillRectangle(
                                &D2D_RECT_F {
                                    left: body_clip.left,
                                    top: body_clip.top,
                                    right: body_clip.right,
                                    bottom: bottom_y,
                                },
                                &brushes.scroll_fade,
                            );
                        }
                        let bot_fade = ((max_scroll - state.scroll_y) / 12.0).clamp(0.0, 1.0);
                        if bot_fade > 0.01 {
                            let top_y = (body_clip.bottom - FADE_H).max(body_clip.top);
                            brushes.scroll_fade.SetStartPoint(D2D_POINT_2F {
                                x: 0.0,
                                y: body_clip.bottom,
                            });
                            brushes.scroll_fade.SetEndPoint(D2D_POINT_2F {
                                x: 0.0,
                                y: top_y,
                            });
                            brushes.scroll_fade.SetOpacity(bot_fade);
                            rt.FillRectangle(
                                &D2D_RECT_F {
                                    left: body_clip.left,
                                    top: top_y,
                                    right: body_clip.right,
                                    bottom: body_clip.bottom,
                                },
                                &brushes.scroll_fade,
                            );
                        }
                    }

                    // Minimal scrollbar indicator that wakes up while scrolling, dragging, or hovering the body edge
                    if content_height > viewport_height + 2.0 {
                        let near_edge = body_hover.is_some_and(|(px, _)| px >= w - 18.0);
                        let sb_target = if scroll_moving || near_edge || state.dragging_scrollbar {
                            1.0
                        } else {
                            0.52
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
                            let thumb_w = 2.6 + 1.1 * ((sb_vis - 0.52).max(0.0) / 0.48);
                            let sb_rect = D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F {
                                    left: w - 4.0 - thumb_w,
                                    top: thumb_y,
                                    right: w - 4.0,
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
                body_zones = body_zones_from..hit_zones.len();

                // Crisp 1px footer divider
                let footer_y = h - FOOTER_H;
                rt.FillRectangle(
                    &D2D_RECT_F {
                        left: 0.0,
                        top: footer_y,
                        right: w,
                        bottom: footer_y + 1.0,
                    },
                    &brushes.border,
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
                        let focus_b = brushes.set_scratch(with_alpha(pal.accent, 0.85));
                        rt.DrawRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect,
                                radiusX: 6.0,
                                radiusY: 6.0,
                            },
                            focus_b,
                            1.5,
                            None,
                        );
                    }
                }

            rt.EndDraw(None, None)?;
        }

        let sync_pulse_active = state.sync_pulse_t.is_some_and(|t| t < 0.72);
        let flash_fade_out_at = FLASH_DURATION_SECS - 0.28;
        let flash_animating = state.flash.is_some_and(|(_, elapsed)| {
            elapsed < 0.18 || (elapsed >= flash_fade_out_at && elapsed < FLASH_DURATION_SECS)
        });
        let flash_wake_ms = if state.reduced_motion {
            None
        } else {
            state.flash.and_then(|(_, elapsed)| {
                (elapsed >= 0.18 && elapsed < flash_fade_out_at).then(|| {
                    ((flash_fade_out_at - elapsed) * 1000.0)
                        .ceil()
                        .clamp(16.0, 2000.0) as u32
                })
            })
        };
        let animating = !state.reduced_motion
            && (self.anim.borrow().busy
                || reveal_busy
                || state.open_t < 0.22
                || sync_pulse_active
                || flash_animating);

        // Smart ambient motion: keep active frame cadence ONLY while syncing, during initial open,
        // when urgent/critical bars or status halos pulse, or during an active 0.95s sheen sweep.
        // Between sheen sweeps on calm dashboards, sleep until the next sweep via `next_wake_ms`
        // instead of burning continuous repaints on identical frames.
        let mut ambient = false;
        let mut ambient_wake_ms: Option<u32> = None;
        if !state.reduced_motion {
            if state.is_refreshing {
                ambient = true;
            } else if state.view == ViewMode::Dashboard && !visible.is_empty() {
                let has_connected = visible.iter().any(|p| {
                    matches!(
                        p.status,
                        ProviderStatus::Connected | ProviderStatus::RateLimited
                    )
                });
                if state.open_t < 2.4 && has_connected && !state.config.show_provider_icons {
                    ambient = true;
                } else if state.config.ambient_motion {
                    let visible_connected = visible.iter().any(|p| {
                        matches!(
                            p.status,
                            ProviderStatus::Connected | ProviderStatus::RateLimited
                        ) && card_bounds.iter().any(|(_, k)| *k == p.account_key())
                    });
                    let mut needs_continuous =
                        !state.config.show_provider_icons && visible_connected;
                    let mut min_wait_secs = f32::INFINITY;
                    if !needs_continuous {
                        let now = Utc::now();
                        let cycle = 8.5f32;
                        for (idx, p) in visible.iter().enumerate() {
                            if state.config.is_snapshot_collapsed(p)
                                || !card_bounds.iter().any(|(_, k)| *k == p.account_key())
                            {
                                continue;
                            }
                            for (bar_idx, bar) in p.bars.iter().enumerate() {
                                if !bar.used_percent.is_finite() {
                                    continue;
                                }
                                let target_fill = match state.config.percent_display {
                                    PercentDisplay::Used => bar.used_percent as f32 / 100.0,
                                    PercentDisplay::Remaining => {
                                        bar.remaining_percent() as f32 / 100.0
                                    }
                                };
                                let has_fill = target_fill.is_finite() && target_fill > 0.005;
                                if bar.used_percent >= 95.0 && has_fill {
                                    needs_continuous = true;
                                    break;
                                }
                                if bar.used_percent >= 80.0
                                    && bar.resets_at.is_some_and(|r| {
                                        let secs = (r - now).num_seconds();
                                        secs > 0 && secs <= 1800
                                    })
                                {
                                    needs_continuous = true;
                                    break;
                                }
                                if !has_fill {
                                    continue;
                                }
                                let rem = (state.time + idx as f32 * 0.16 + bar_idx as f32 * 0.08)
                                    .rem_euclid(cycle);
                                if rem <= 0.92 {
                                    needs_continuous = true;
                                    break;
                                }
                                min_wait_secs = min_wait_secs.min(cycle - rem);
                            }
                            if needs_continuous {
                                break;
                            }
                        }
                    }
                    if needs_continuous {
                        ambient = true;
                    } else if min_wait_secs.is_finite() {
                        ambient_wake_ms =
                            Some((min_wait_secs * 1000.0).ceil().clamp(84.0, 8500.0) as u32);
                    }
                }
            }
        }
        let next_wake_ms = match (flash_wake_ms, ambient_wake_ms) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        let caret_blink = state.window_active
            && !state.reduced_motion
            && (state.filter_active || matches!(state.rename, Some((_, false))));
        Ok(RenderOutcome {
            hit_zones,
            body_zones,
            card_bounds,
            content_height,
            viewport_height,
            animating,
            ambient,
            caret_blink,
            next_wake_ms,
        })
    }

    unsafe fn draw_brand(
        &self,
        rt: &ID2D1RenderTarget,
        b: &BrushSet,
        pal: &Palette,
        state: &UiState<'_>,
        max_right: f32,
    ) {
        let cy = HEADER_H * 0.5;
        let logo_cx = PAD_X + 9.0;
        let (peak_used, connected) = if let Some(cached) = self.dashboard_header_stats {
            cached
        } else {
            let mut peak_used: Option<f64> = None;
            let mut connected = 0usize;
            for p in &state.report.providers {
                if state.config.is_snapshot_hidden(p) {
                    continue;
                }
                if matches!(
                    p.status,
                    ProviderStatus::Connected | ProviderStatus::RateLimited
                ) {
                    connected += 1;
                }
                if matches!(
                    p.status,
                    ProviderStatus::Connected
                        | ProviderStatus::RateLimited
                        | ProviderStatus::Stale
                ) {
                    for bar in &p.bars {
                        if bar.used_percent.is_finite() {
                            peak_used = Some(
                                peak_used.map_or(bar.used_percent, |c| c.max(bar.used_percent)),
                            );
                        }
                    }
                }
            }
            (peak_used, connected)
        };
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
        if !state.reduced_motion && (state.is_refreshing || state.config.ambient_motion) {
            let (aura_r, aura_alpha) = if state.is_refreshing {
                let breath = 0.5 + 0.5 * (state.time * 2.1).sin();
                (10.5 + 2.2 * breath, 0.10 + 0.14 * breath)
            } else {
                (11.4, 0.13)
            };
            let aura_b = b.set_scratch(with_alpha(gauge_arc_color, aura_alpha));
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
        let title_right = (PAD_X + 24.0 + brand_w + 4.0).min(max_right);
        let title_rect = D2D_RECT_F {
            left: PAD_X + 24.0,
            top: 0.0,
            right: title_right,
            bottom: HEADER_H,
        };
        self.draw_text(rt, "Hoversage", &self.fmt_brand, title_rect, &b.text_pri);

        // Live status pill (breathing dot while syncing, one-shot confirmation ring on sync finish)
        let pill_text: Cow<str> = if state.is_refreshing {
            "Syncing".into()
        } else if connected > 0 {
            format!("{connected} live").into()
        } else {
            "No live data".into()
        };
        let dot_pad = if state.is_refreshing { 9.0 } else { 0.0 };
        let pill_left = PAD_X + 24.0 + brand_w + 8.0;
        let avail_pill_w = max_right - pill_left;
        if avail_pill_w >= 46.0 {
            let pill_w = (self.measure_text_width(&pill_text, &self.fmt_pill) + 16.0 + dot_pad)
                .clamp(46.0, avail_pill_w.min(82.0));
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
        // Compute button strip bounds first so brand/title never collides with header actions.
        let btn_size = 28.0;
        let btn_gap = 2.5;
        let sep_gap = 9.0; // Subtle vertical divider between utility tools and OS window controls
        let buttons = [
            UiAction::OpenSearch,
            UiAction::ToggleAlwaysOnTop,
            UiAction::Refresh,
            UiAction::ToggleSettings,
            UiAction::MinimizeWindow,
            UiAction::ClosePopup,
        ];
        let buttons = if state.view == ViewMode::Dashboard && state.rename.is_none() {
            &buttons[..]
        } else {
            &buttons[1..]
        };
        let total_w =
            (buttons.len() as f32) * btn_size + ((buttons.len() - 1) as f32) * btn_gap + sep_gap;
        let mut bx = w - PAD_X - total_w;
        let max_left_right = (bx - 8.0).max(PAD_X + 60.0);

        if state.view == ViewMode::Dashboard {
            self.draw_brand(rt, b, pal, state, max_left_right);
        } else {
            let rect = D2D_RECT_F {
                left: PAD_X,
                right: PAD_X + 58.0,
                top: cy - 12.0,
                bottom: cy + 12.0,
            };
            let action = UiAction::CloseSubView;
            let (hover, press) = self.animate_press_hover(action, rect, state.hover_point, state);
            let back_rr = D2D1_ROUNDED_RECT {
                rect,
                radiusX: 6.5,
                radiusY: 6.5,
            };
            rt.FillRoundedRectangle(
                &back_rr,
                b.set_scratch(mix(pal.pill_bg, pal.btn_hover, hover.max(press))),
            );
            rt.DrawRoundedRectangle(
                &back_rr,
                b.set_scratch(with_alpha(pal.border, 0.72)),
                1.0,
                None,
            );
            draw_back_chevron(rt, rect.left + 12.0, cy, &b.text_pri);
            self.draw_text(
                rt,
                "Back",
                &self.fmt_pill,
                D2D_RECT_F {
                    left: rect.left + 16.0,
                    right: rect.right - 4.0,
                    ..rect
                },
                &b.text_pri,
            );
            hit_zones.push(HitZone { rect, action });
            let title = match state.view {
                ViewMode::History => "Token History",
                ViewMode::Settings => "Settings",
                ViewMode::Shortcuts => "Shortcuts",
                ViewMode::Dashboard => unreachable!(),
            };
            self.draw_text(
                rt,
                title,
                &self.fmt_brand,
                D2D_RECT_F {
                    left: rect.right + 12.0,
                    right: max_left_right,
                    top: 0.0,
                    bottom: HEADER_H,
                },
                &b.text_pri,
            );
        }

        // Desktop app header controls: Search, Pin, Refresh, Settings | Minimize, Close to Tray
        let by = cy - btn_size * 0.5;

        for &action in buttons {
            if action == UiAction::MinimizeWindow {
                // Dead-center the vertical hairline between Settings' right edge (bx - btn_gap) and Minimize's left edge (bx + sep_gap)
                let div_x = (bx - btn_gap + (btn_gap + sep_gap) * 0.5).floor();
                rt.FillRectangle(
                    &D2D_RECT_F {
                        left: div_x,
                        top: cy - 7.0,
                        right: div_x + 1.0,
                        bottom: cy + 7.0,
                    },
                    b.set_scratch(with_alpha(pal.border, 0.85)),
                );
                bx += sep_gap;
            }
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
            let active = (action == UiAction::OpenSearch
                && (state.filter_active || state.hot_only || !state.filter_query.is_empty()))
                || (action == UiAction::ToggleSettings && state.view == ViewMode::Settings)
                || (action == UiAction::ToggleAlwaysOnTop && state.config.always_on_top);
            let rr = D2D1_ROUNDED_RECT {
                rect: r,
                radiusX: 7.0,
                radiusY: 7.0,
            };
            if active {
                // Calm monochrome active capsule + crisp accent icon (avoids neon box clutter)
                rt.FillRoundedRectangle(&rr, b.set_scratch(pal.btn_hover));
                rt.DrawRoundedRectangle(
                    &rr,
                    b.set_scratch(with_alpha(pal.border, 0.90)),
                    1.0,
                    None,
                );
            } else if hv > 0.0 {
                let hover_bg = b.set_scratch(with_alpha(pal.btn_hover, hv * (1.0 - 0.15 * pv)));
                rt.FillRoundedRectangle(&rr, hover_bg);
            }

            let icon_brush = if active {
                &b.accent_text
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
                UiAction::OpenSearch => draw_search_icon(rt, icx, icy, icon_brush),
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
            let input_focused = active && state.window_active;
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
            rt.DrawRoundedRectangle(
                &frr,
                if input_focused { &b.accent } else { &b.border },
                1.0,
                None,
            );
            let caret = if input_focused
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
            if !renaming {
                let count = format!("{} found", visible.len());
                let width = self.measure_text_width(&count, &self.fmt_small).ceil() + 4.0;
                let counter = D2D_RECT_F {
                    left: field.right - width - 3.0,
                    ..field
                };
                field.right = counter.left - 8.0;
                self.draw_text(rt, &count, &self.fmt_small, counter, &b.text_sec);
            }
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
                    let (tail, tail_w) = self.fit_text_tail(draft, &self.fmt_label, limit);
                    if selected {
                        rt.FillRectangle(
                            &D2D_RECT_F {
                                left: field.left - 2.0,
                                right: field.left + tail_w + 2.0,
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
                (format!("{caret}Find provider or account"), &b.text_muted)
            } else {
                let limit = field.right - field.left - 6.0;
                let (tail, _) = self.fit_text_tail(state.filter_query, &self.fmt_label, limit);
                (format!("{tail}{caret}"), &b.text_pri)
            };
            if !renaming {
                draw_search_icon(rt, fr.left + 14.0, fr.top + 14.0, &b.text_muted);
            }
            if input_focused {
                self.draw_text_uncached(rt, &display, &self.fmt_label, field, brush);
            } else {
                self.draw_text(rt, &display, &self.fmt_label, field, brush);
            }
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
            let pill_rr = D2D1_ROUNDED_RECT {
                rect: button,
                radiusX: 10.0,
                radiusY: 10.0,
            };
            rt.FillRoundedRectangle(&pill_rr, b.set_scratch(bg));
            if !highlighted {
                rt.DrawRoundedRectangle(
                    &pill_rr,
                    b.set_scratch(with_alpha(pal.border, 0.72)),
                    1.0,
                    None,
                );
            }
            self.draw_text(
                rt,
                if renaming { "Save" } else { "Hot" },
                &self.fmt_pill,
                button,
                if highlighted {
                    &b.accent_text
                } else {
                    &b.text_muted
                },
            );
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
            let (title, msg, primary_btn, secondary_btn) = if !state.filter_query.trim().is_empty()
            {
                if state.hot_only {
                    (
                        "No matches in Hot",
                        "Turn off Hot to search all visible accounts.",
                        Some(("Turn off Hot", UiAction::EmptyShowAll)),
                        Some(("Clear search", UiAction::EmptyClearSearch)),
                    )
                } else {
                    (
                        "No matching accounts",
                        "Try a shorter name or clear your search.",
                        Some(("Clear search", UiAction::EmptyClearSearch)),
                        None,
                    )
                }
            } else if state.hot_only {
                (
                    "Nothing needs attention",
                    "Hot shows 70% usage or higher and account issues.",
                    Some(("Show all accounts", UiAction::EmptyShowAll)),
                    None,
                )
            } else {
                (
                    "No accounts to show",
                    "Sign in to an AI tool, then refresh or check Settings.",
                    Some(("Open Settings", UiAction::EmptyOpenSettings)),
                    Some(("Refresh", UiAction::EmptyRefresh)),
                )
            };
            self.draw_text(
                rt,
                title,
                &self.fmt_center_title,
                D2D_RECT_F {
                    left: PAD_X,
                    top: y + 22.0,
                    right: w - PAD_X,
                    bottom: y + 48.0,
                },
                &b.text_pri,
            );
            self.draw_text(
                rt,
                msg,
                &self.fmt_center_muted,
                D2D_RECT_F {
                    left: PAD_X + 12.0,
                    top: y + 52.0,
                    right: w - PAD_X - 12.0,
                    bottom: y + 96.0,
                },
                &b.text_muted,
            );
            let btns: [Option<(&str, UiAction, bool)>; 2] = [
                primary_btn.map(|(l, a)| (l, a, true)),
                secondary_btn.map(|(l, a)| (l, a, false)),
            ];
            let mut widths = [0.0f32; 2];
            let mut count = 0usize;
            for (i, slot) in btns.iter().enumerate() {
                if let Some((label, _, _)) = slot {
                    widths[i] = (self.measure_text_width(label, &self.fmt_pill) + 22.0)
                        .clamp(78.0, 148.0);
                    count += 1;
                }
            }
            if count > 0 {
                let gap = 8.0;
                let total_w = widths[0] + widths[1] + if count == 2 { gap } else { 0.0 };
                let mut bx = (w - total_w) * 0.5;
                let bt = y + 104.0;
                let bb = bt + 26.0;
                for (i, slot) in btns.iter().enumerate() {
                    let Some((label, action, accent)) = *slot else {
                        continue;
                    };
                    let bw = widths[i];
                    let hit_r = D2D_RECT_F {
                        left: bx,
                        top: bt,
                        right: bx + bw,
                        bottom: bb,
                    };
                    let (hv, pv) = self.animate_press_hover(action, hit_r, body_hover, state);
                    let br = D2D_RECT_F {
                        left: hit_r.left + pv * 0.5,
                        top: hit_r.top + pv * 0.8,
                        right: hit_r.right - pv * 0.5,
                        bottom: hit_r.bottom + pv * 0.4,
                    };
                    let rr = D2D1_ROUNDED_RECT {
                        rect: br,
                        radiusX: 7.0,
                        radiusY: 7.0,
                    };
                    if accent {
                        let fill = b.set_scratch(mix(pal.accent_bg, pal.btn_hover, hv * 0.35));
                        rt.FillRoundedRectangle(&rr, fill);
                        let border = b.set_scratch(with_alpha(pal.accent, 0.35 + 0.35 * hv));
                        rt.DrawRoundedRectangle(&rr, border, 1.0, None);
                        self.draw_text(rt, label, &self.fmt_pill, br, &b.accent_text);
                    } else {
                        let fill = b.set_scratch(mix(pal.pill_bg, pal.btn_hover, hv));
                        rt.FillRoundedRectangle(&rr, fill);
                        rt.DrawRoundedRectangle(&rr, &b.border, 1.0, None);
                        self.draw_text(rt, label, &self.fmt_pill, br, &b.text_pri);
                    }
                    hit_zones.push(HitZone {
                        rect: hit_r,
                        action,
                    });
                    bx += bw + gap;
                }
            }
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
            if y + TOTAL_TOKENS_INSIGHT_CARD_H + TREND_ROW_H <= HEADER_H {
                self.anim.borrow_mut().clear_total_tokens_hover();
                if let Some(height) = total_tokens_card_height(visible, active_period, bars.is_some()) {
                    y += height + gap;
                }
            } else if let Some(breakdown) = total_tokens_breakdown(visible, active_period, bars.is_some())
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
                draw_card_shell(rt, b, pal, card_rect, tok_hv, body_hover, 0.0, None);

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

                // Segmented Today / 7d / 30d toggle on the right with sleek elevated monochrome thumb
                let seg_h = 22.0;
                let seg_top = card_rect.top + (TOTAL_TOKENS_CARD_H - seg_h) * 0.5;
                let seg_widths: [(TokenPeriod, f32); 3] = [
                    (TokenPeriod::Today, 44.0),
                    (TokenPeriod::Week, 31.0),
                    (TokenPeriod::Month, 35.0),
                ];
                let seg_gap = 2.0;
                let seg_pad = 3.0;
                let group_w =
                    seg_widths.iter().map(|(_, sw)| *sw).sum::<f32>() + seg_gap * 2.0 + seg_pad * 2.0;
                let group_rect = D2D_RECT_F {
                    left: card_rect.right - 13.0 - group_w,
                    top: seg_top - seg_pad,
                    right: card_rect.right - 13.0,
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
                let is_light_tok = pal.bg.r > 0.5;
                let thumb_fill = if is_light_tok {
                    pal.card
                } else {
                    mix(
                        pal.card,
                        D2D1_COLOR_F {
                            r: 1.0,
                            g: 1.0,
                            b: 1.0,
                            a: 1.0,
                        },
                        0.09,
                    )
                };
                let thumb_border = if is_light_tok {
                    with_alpha(pal.border, 0.92)
                } else {
                    D2D1_COLOR_F {
                        r: 1.0,
                        g: 1.0,
                        b: 1.0,
                        a: 0.16,
                    }
                };
                rt.FillRoundedRectangle(&sliding_rr, b.set_scratch(thumb_fill));
                rt.DrawRoundedRectangle(&sliding_rr, b.set_scratch(thumb_border), 1.0, None);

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
                    }
                    self.draw_text(
                        rt,
                        period.label(),
                        &self.fmt_pill,
                        sr,
                        if selected {
                            &b.text_pri
                        } else if hovered {
                            &b.text_sec
                        } else {
                            &b.text_muted
                        },
                    );
                    hit_zones.push(HitZone { rect: sr, action });
                    sx += sw + seg_gap;
                }

                // Left side: uppercase eyebrow + commanding 21.5pt Bold hero count + account count
                let left_r = group_rect.left - 8.0;
                self.draw_text(
                    rt,
                    "TOTAL TOKENS",
                    &self.fmt_section,
                    D2D_RECT_F {
                        left: card_rect.left + 13.0,
                        top: card_rect.top + 6.0,
                        right: left_r,
                        bottom: card_rect.top + 18.0,
                    },
                    &b.text_muted,
                );
                let total_label = format_tokens_clean(shown_total);
                let total_w = if rolling {
                    self.measure_text_width_uncached(&total_label, &self.fmt_hero)
                } else {
                    self.measure_text_width(&total_label, &self.fmt_hero)
                };
                let val_brush = if rolling {
                    b.set_scratch(mix(pal.text_primary, pal.accent_text, 0.55))
                } else {
                    &b.text_pri
                };
                let total_rect = D2D_RECT_F {
                    left: card_rect.left + 13.0,
                    top: card_rect.top + 18.0,
                    right: (card_rect.left + 13.0 + total_w + 4.0).min(left_r),
                    bottom: card_rect.top + 46.0,
                };
                if rolling {
                    self.draw_text_uncached(rt, &total_label, &self.fmt_hero, total_rect, val_brush);
                } else {
                    self.draw_text(rt, &total_label, &self.fmt_hero, total_rect, val_brush);
                }
                let sub_left = card_rect.left + 13.0 + total_w + 7.0;
                if sub_left + 36.0 < left_r {
                    let sub = format!(
                        "{} {}",
                        breakdown.count,
                        if breakdown.count == 1 { "account" } else { "accounts" }
                    );
                    self.draw_text(
                        rt,
                        &sub,
                        &self.fmt_small,
                        D2D_RECT_F {
                            left: sub_left,
                            top: card_rect.top + 25.0,
                            right: left_r,
                            bottom: card_rect.top + 43.0,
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
                    let strip_top = card_rect.bottom - TREND_ROW_H;
                    let strip_r = D2D_RECT_F {
                        top: strip_top,
                        ..card_rect
                    };
                    let strip_hover = is_hovered(body_hover, strip_r);
                    if strip_hover {
                        rt.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F {
                                    left: card_rect.left + 4.0,
                                    top: strip_top + 1.0,
                                    right: card_rect.right - 4.0,
                                    bottom: card_rect.bottom - 3.0,
                                },
                                radiusX: 6.0,
                                radiusY: 6.0,
                            },
                            b.set_scratch(with_alpha(pal.btn_hover, 0.65)),
                        );
                    }
                    // Subtle hairline separator above the 7d trend footer strip
                    rt.FillRectangle(
                        &D2D_RECT_F {
                            left: card_rect.left + 13.0,
                            top: strip_top - 2.0,
                            right: card_rect.right - 13.0,
                            bottom: strip_top - 1.0,
                        },
                        b.set_scratch(with_alpha(pal.border, 0.55)),
                    );
                    hit_zones.push(HitZone {
                        rect: strip_r,
                        action: UiAction::OpenHistory,
                    });
                    let bottom = card_rect.bottom - 7.0;
                    let start = card_rect.left + 13.0;
                    let rects = trend_rects(start, bottom, bars);
                    // Subtle 1px baseline rail beneath the 7d sparkline (sits below bar bottom so pixel gaps stay crisp)
                    rt.FillRectangle(
                        &D2D_RECT_F {
                            left: start,
                            top: bottom + 1.0,
                            right: start + 60.0,
                            bottom: bottom + 2.0,
                        },
                        b.set_scratch(with_alpha(pal.border, 0.60)),
                    );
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
                        let bar_r = ((rect.bottom - rect.top) * 0.45).min(1.0);
                        rt.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect,
                                radiusX: bar_r,
                                radiusY: bar_r,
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
                            right: card_rect.right - 118.0,
                            top: bottom - 15.0,
                            bottom: bottom + 1.0,
                        },
                        if hovered.is_some() {
                            &b.text_pri
                        } else {
                            &b.text_muted
                        },
                    );
                    self.draw_text(
                        rt,
                        "30-day history ›",
                        &self.fmt_small_right,
                        D2D_RECT_F {
                            left: card_rect.right - 114.0,
                            right: card_rect.right - 13.0,
                            top: bottom - 15.0,
                            bottom: bottom + 1.0,
                        },
                        if strip_hover {
                            &b.accent_text
                        } else {
                            &b.text_sec
                        },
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
            let expanded_h = expanded_card_height(provider, compact);
            let ch = expanded_h + (38.0 - expanded_h) * collapse_t;
            let shown = reveal(state.intro_t, idx, state.reduced_motion);
            let top = y + (1.0 - shown) * 14.0;
            let card_rect = D2D_RECT_F {
                left: PAD_X,
                top,
                right: w - PAD_X,
                bottom: top + ch,
            };
            // Viewport culling: skip off-screen cards before setting `reveal_busy` so culled cards
            // never keep 60fps running after visible cards finish revealing.
            if card_rect.bottom < HEADER_H - 6.0 || y > h - FOOTER_H + 6.0 {
                self.anim.borrow_mut().clear_account_hover(akey);
                y += ch;
                continue;
            }
            if shown < 1.0 {
                reveal_busy = true;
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
            let max_bar_pct = provider
                .bars
                .iter()
                .filter_map(|bar| bar.used_percent.is_finite().then_some(bar.used_percent))
                .fold(0.0f64, f64::max);
            // Smooth rounded semantic border tint (replaces awkward straight left-edge stripe)
            let border_tint = match provider.status {
                ProviderStatus::RateLimited | ProviderStatus::Expired | ProviderStatus::Error => {
                    Some(with_alpha(pal.danger, 0.42))
                }
                ProviderStatus::Stale => Some(with_alpha(pal.warn, 0.38)),
                ProviderStatus::Connected if max_bar_pct >= 95.0 => {
                    Some(with_alpha(pal.danger, 0.34))
                }
                _ => None,
            };
            draw_card_shell(rt, b, pal, card_rect, hv, body_hover, sheen_alpha, border_tint);

            let inner_l = card_rect.left + 12.0;
            let inner_r = card_rect.right - 12.0;

            let hdr_top = top + if compact { 8.0 } else { 10.0 - 2.0 * collapse_t };
            let hdr_bot = hdr_top + 22.0;
            let hdr_mid = (hdr_top + hdr_bot) * 0.5;

            let has_collapsible_body = card_has_collapsible_body(provider, compact);
            let show_icons = state.config.show_provider_icons;
            let chev_right = inner_l + if show_icons { 22.0 } else { 14.0 };
            let chev_r = D2D_RECT_F {
                left: card_rect.left + 2.0,
                top: hdr_top + 1.0,
                right: chev_right,
                bottom: hdr_bot - 1.0,
            };
            let chev_hover = is_hovered(body_hover, chev_r);
            // Reveal whisper-quiet collapse chevron in the left gutter on hover/collapsed so the icon axis stays flush.
            let chev_vis = if has_collapsible_body {
                hv.max(collapse_t)
            } else {
                collapse_t
            };
            if chev_vis > 0.05 {
                let chev_col = if chev_hover {
                    pal.text_primary
                } else {
                    pal.text_muted
                };
                draw_chevron_icon(
                    rt,
                    card_rect.left + 8.0,
                    hdr_mid,
                    collapse_t,
                    b.set_scratch(with_alpha(chev_col, chev_vis * 0.85)),
                );
            }
            if has_collapsible_body || collapsed {
                hit_zones.push(HitZone {
                    rect: chev_r,
                    action: UiAction::ToggleCollapseCard(akey),
                });
            }
            let header_zones_from = hit_zones.len();

            // Clean 1-emblem left axis aligned flush with bar labels below
            let dot_brush = match provider.status {
                ProviderStatus::Connected => &b.accent,
                ProviderStatus::RateLimited | ProviderStatus::Expired | ProviderStatus::Error => {
                    &b.danger
                }
                ProviderStatus::Stale => &b.warn,
                ProviderStatus::NotDetected => &b.text_muted,
            };
            let name_left = if show_icons {
                let icon_cx = inner_l + 8.0;
                crate::ui::icons::draw_provider_icon(
                    rt,
                    provider.id,
                    icon_cx,
                    hdr_mid,
                    15.0,
                    if matches!(provider.status, ProviderStatus::NotDetected) {
                        &b.text_muted
                    } else {
                        &b.text_pri
                    },
                );
                // Crisp status presence pip tucked cleanly past the icon corner so strokes never clip
                let pip = D2D_POINT_2F {
                    x: icon_cx + 7.5,
                    y: hdr_mid + 6.1,
                };
                rt.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: pip,
                        radiusX: 2.5,
                        radiusY: 2.5,
                    },
                    &b.card,
                );
                rt.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: pip,
                        radiusX: 1.8,
                        radiusY: 1.8,
                    },
                    dot_brush,
                );
                inner_l + 24.0
            } else {
                let dot_center = D2D_POINT_2F {
                    x: inner_l + 4.5,
                    y: hdr_mid,
                };
                if matches!(
                    provider.status,
                    ProviderStatus::Connected | ProviderStatus::RateLimited
                ) {
                    let pulse_active = !state.reduced_motion
                        && (state.config.ambient_motion
                            || state.is_refreshing
                            || state.open_t < 2.4);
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
                        (0.55 * (1.0 - phase), 3.2 + 5.0 * ease_out_cubic(phase))
                    } else {
                        (0.24, 5.0)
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
                        radiusX: 3.1,
                        radiusY: 3.1,
                    },
                    dot_brush,
                );
                inner_l + 16.0
            };

            // Right header badge (collapsed shows tightest bar summary!)
            let right_pill: Option<(Cow<'_, str>, &ID2D1SolidColorBrush, &ID2D1SolidColorBrush)> =
                if collapsed {
                    collapsed_pill(provider, state.config.percent_display, b)
                } else {
                    match provider.status {
                        ProviderStatus::RateLimited => {
                            Some((Cow::Borrowed("Limit hit"), &b.danger_bg, &b.danger_text))
                        }
                        ProviderStatus::Stale => Some((
                            provider
                                .badge
                                .as_deref()
                                .map(Cow::Borrowed)
                                .unwrap_or(Cow::Borrowed("Cached")),
                            &b.warn_bg,
                            &b.warn_text,
                        )),
                        ProviderStatus::Expired => {
                            Some((Cow::Borrowed("Expired"), &b.danger_bg, &b.danger_text))
                        }
                        ProviderStatus::Error => {
                            Some((Cow::Borrowed("Error"), &b.danger_bg, &b.danger_text))
                        }
                        ProviderStatus::NotDetected => {
                            Some((Cow::Borrowed("Offline"), &b.pill_bg, &b.text_muted))
                        }
                        ProviderStatus::Connected => provider
                            .badge
                            .as_deref()
                            .map(|txt| (Cow::Borrowed(txt), &b.accent_bg, &b.accent_text)),
                    }
                };

            let star_rect = D2D_RECT_F {
                left: inner_r - 20.0,
                right: inner_r,
                top: hdr_top,
                bottom: hdr_bot,
            };
            let pinned = provider.in_keys(&state.config.pinned_accounts);
            let focused = state.focused_action.and_then(UiAction::card_account) == Some(akey);
            if is_hovered(body_hover, star_rect) {
                rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT { rect: star_rect, radiusX: 5.0, radiusY: 5.0 },
                    b.set_scratch(pal.btn_hover),
                );
            }
            if pinned || focused || hv > 0.01 {
                let is_status_alert = matches!(
                    provider.status,
                    ProviderStatus::RateLimited
                        | ProviderStatus::Expired
                        | ProviderStatus::Error
                        | ProviderStatus::Stale
                );
                let brush = if pinned {
                    if is_status_alert {
                        &b.text_pri
                    } else {
                        &b.accent_text
                    }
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
                if copy_alpha > 0.01 {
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
                }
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
            // Header controls are laid out right-to-left (star, copy, name); reverse so Tab steps left-to-right.
            hit_zones[header_zones_from..].reverse();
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
                    let prr = D2D1_ROUNDED_RECT {
                        rect: pr,
                        radiusX: 5.0,
                        radiusY: 5.0,
                    };
                    rt.FillRoundedRectangle(&prr, &b.pill_bg);
                    rt.DrawRoundedRectangle(
                        &prr,
                        b.set_scratch(with_alpha(pal.border, 0.70)),
                        1.0,
                        None,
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
                // Balance vertical breathing room cleanly on single-note state cards with no bars
                let mut row_y = hdr_bot
                    + if compact {
                        5.0
                    } else if provider.bars.is_empty() {
                        5.5
                    } else {
                        9.0
                    };

                for (bar_idx, bar) in provider.bars.iter().enumerate() {
                    if row_y >= h - FOOTER_H {
                        let mut anim = self.anim.borrow_mut();
                        for rest in bar_idx..provider.bars.len() {
                            anim.hover(HoverKey::BarRow(akey, rest), false, true);
                        }
                        break;
                    }
                    if row_y + row_step <= HEADER_H {
                        self.anim
                            .borrow_mut()
                            .hover(HoverKey::BarRow(akey, bar_idx), false, true);
                        row_y += row_step;
                        continue;
                    }
                    let label_text: Cow<str> = match &bar.detail {
                        Some(detail) if bar.resets_at.is_some() => {
                            format!("{} · {}", bar.label, detail).into()
                        }
                        _ => bar.label.as_str().into(),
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
                    let bar_tweening = (fill_frac - (target_pct / 100.0) as f32).abs() > 1e-4;
                    let pct_val = fill_frac as f64 * 100.0;
                    let pct_str = if !bar.used_percent.is_finite() {
                        "—".to_owned()
                    } else if state.config.percent_display == PercentDisplay::Used {
                        format!("{}% used", format_percent(settle(pct_val, target_pct)))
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
                        let hover_bot = (row_y + bar_offset + base_bar_h + 5.0)
                            .min(card_rect.bottom - 3.5)
                            .max(row_y + 10.0);
                        rt.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F {
                                    left: inner_l - 6.0,
                                    top: row_y - 2.0,
                                    right: inner_r + 6.0,
                                    bottom: hover_bot,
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
                        let pct_w = if bar_tweening {
                            self.measure_text_width_uncached(&pct_str, &self.fmt_mono_right)
                        } else {
                            self.measure_text_width(&pct_str, &self.fmt_mono_right)
                        }
                        .ceil();
                        let val_left = (pct_right - pct_w - 4.0).max(inner_l + 84.0).min(pct_right);
                        let label_r = (val_left - 8.0).max(inner_l + 48.0);
                        let pct_rect = D2D_RECT_F {
                            left: val_left,
                            top: row_y,
                            right: pct_right,
                            bottom: row_y + 15.0,
                        };
                        if bar_tweening {
                            self.draw_text_uncached(rt, &pct_str, &self.fmt_mono_right, pct_rect, meta_brush);
                        } else {
                            self.draw_text(rt, &pct_str, &self.fmt_mono_right, pct_rect, meta_brush);
                        }

                        let breath = if !state.reduced_motion && state.config.ambient_motion {
                            0.5 + 0.5 * (state.time * 2.4 + bar_idx as f32 * 0.7).sin()
                        } else {
                            0.0
                        };
                        let (chip_bg, chip_border, chip_text) =
                            pal.reset_chip_colors_for(bar.used_percent, breath);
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
                        // Two-tier hierarchy: bold primary percentage + calm muted secondary reset/pace metadata.
                        let secondary: Option<String> = if let Some(resets) = bar.resets_at {
                            let when = if let Some(eta) = &eta {
                                format!("resets {} · {eta}", format_reset_at(resets, now))
                            } else if row_hover && resets > now {
                                format!("resets {}", format_reset_at(resets, now))
                            } else {
                                format_reset_countdown(resets, now)
                            };
                            Some(format!("· {when}"))
                        } else {
                            bar.detail.as_ref().map(|detail| format!("· {detail}"))
                        };

                        if let Some(sec_str) = secondary {
                            let sec_w = self
                                .measure_text_width(&sec_str, &self.fmt_small_right)
                                .ceil();
                            let pct_w = if bar_tweening {
                                self.measure_text_width_uncached(&pct_str, &self.fmt_mono_right)
                            } else {
                                self.measure_text_width(&pct_str, &self.fmt_mono_right)
                            }
                            .ceil();
                            let max_sec_w = (inner_r - inner_l - 64.0 - pct_w - 6.0).max(24.0);
                            let sec_draw_w = sec_w.min(max_sec_w);
                            let sec_left = (inner_r - sec_draw_w).max(inner_l + 64.0);
                            self.draw_text(
                                rt,
                                &sec_str,
                                &self.fmt_small_right,
                                D2D_RECT_F {
                                    left: sec_left,
                                    top: row_y,
                                    right: inner_r,
                                    bottom: row_y + 15.0,
                                },
                                &b.text_sec,
                            );
                            let pct_right = (sec_left - 2.5).max(inner_l + 48.0);
                            let val_left =
                                (pct_right - pct_w - 4.0).max(inner_l + 56.0).min(pct_right);
                            let pct_rect = D2D_RECT_F {
                                left: val_left,
                                top: row_y,
                                right: pct_right,
                                bottom: row_y + 15.0,
                            };
                            if bar_tweening {
                                self.draw_text_uncached(rt, &pct_str, &self.fmt_mono_right, pct_rect, meta_brush);
                            } else {
                                self.draw_text(rt, &pct_str, &self.fmt_mono_right, pct_rect, meta_brush);
                            }
                            (val_left - 8.0).max(inner_l + 48.0)
                        } else {
                            let pct_w = if bar_tweening {
                                self.measure_text_width_uncached(&pct_str, &self.fmt_mono_right)
                            } else {
                                self.measure_text_width(&pct_str, &self.fmt_mono_right)
                            }
                            .ceil();
                            let val_left = (inner_r - pct_w - 4.0).max(inner_l + 56.0);
                            let pct_rect = D2D_RECT_F {
                                left: val_left,
                                top: row_y,
                                right: inner_r,
                                bottom: row_y + 15.0,
                            };
                            if bar_tweening {
                                self.draw_text_uncached(rt, &pct_str, &self.fmt_mono_right, pct_rect, meta_brush);
                            } else {
                                self.draw_text(rt, &pct_str, &self.fmt_mono_right, pct_rect, meta_brush);
                            }
                            (val_left - 8.0).max(inner_l + 48.0)
                        }
                    };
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
                            right: label_right,
                            bottom: row_y + 15.0,
                        },
                        label_brush,
                    );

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
                        let track_tick = b.set_scratch(with_alpha(
                            pal.text_muted,
                            if pal.bg.r > 0.5 { 0.42 } else { 0.38 },
                        ));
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
                            let fill_w = (full_w * fill_frac).max(bar_h.max(7.0));
                            let fill_col = pal.bar_color(bar.used_percent);
                            let fill_rect = D2D_RECT_F {
                                left: inner_l,
                                top: bar_top,
                                right: (inner_l + fill_w).min(inner_r),
                                bottom: bar_bot,
                            };
                            // Smooth horizontal gradient fill for jewel-like depth
                            let bar_grad = if bar.used_percent >= 95.0 {
                                &b.bar_danger
                            } else if bar.used_percent >= 80.0 {
                                &b.bar_warn
                            } else {
                                &b.bar_accent
                            };
                            bar_grad.SetStartPoint(D2D_POINT_2F {
                                x: fill_rect.left,
                                y: 0.0,
                            });
                            bar_grad.SetEndPoint(D2D_POINT_2F {
                                x: fill_rect.right.max(fill_rect.left + 1.0),
                                y: 0.0,
                            });
                            // Subtle ambient glow halo on critical bars (>=95% used) or hovered bars
                            if !state.reduced_motion
                                && (bar.used_percent >= 95.0 || row_hv > 0.05)
                            {
                                let pulse = if state.config.ambient_motion {
                                    0.5 + 0.5 * (state.time * 2.8 + bar_idx as f32).sin()
                                } else {
                                    0.4
                                };
                                let glow_a = if bar.used_percent >= 95.0 {
                                    0.16 + 0.10 * pulse
                                } else {
                                    0.14 * row_hv
                                };
                                rt.FillRoundedRectangle(
                                    &D2D1_ROUNDED_RECT {
                                        rect: D2D_RECT_F {
                                            left: fill_rect.left,
                                            top: fill_rect.top - 1.5,
                                            right: (fill_rect.right + 1.0).min(inner_r),
                                            bottom: fill_rect.bottom + 1.5,
                                        },
                                        radiusX: rad + 1.5,
                                        radiusY: rad + 1.5,
                                    },
                                    b.set_scratch(with_alpha(fill_col, glow_a)),
                                );
                            }
                            rt.FillRoundedRectangle(
                                &D2D1_ROUNDED_RECT {
                                    rect: fill_rect,
                                    radiusX: rad,
                                    radiusY: rad,
                                },
                                bar_grad,
                            );
                            // Crisp top specular micro-highlight inside filled bar
                            if fill_rect.right - fill_rect.left > bar_h + 2.0 {
                                rt.FillRectangle(
                                    &D2D_RECT_F {
                                        left: fill_rect.left + rad,
                                        top: fill_rect.top + 0.5,
                                        right: fill_rect.right - rad,
                                        bottom: fill_rect.top + 1.5,
                                    },
                                    b.set_scratch(D2D1_COLOR_F {
                                        r: 1.0,
                                        g: 1.0,
                                        b: 1.0,
                                        a: if pal.bg.r > 0.5 { 0.24 } else { 0.18 },
                                    }),
                                );
                            }
                            // Whisper-subtle reserve notches when the bar extends past the threshold marks
                            let fill_tick = b.set_scratch(with_alpha(pal.bg, 0.30));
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
                                let cycle = 8.5;
                                let phase = ((state.time + idx as f32 * 0.16 + bar_idx as f32 * 0.08)
                                    .rem_euclid(cycle))
                                    / 0.90;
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
                                // Horizontally clamp to `fill_rect` directly instead of PushAxisAlignedClip
                                // to avoid splitting Direct2D GPU draw batches per animated bar.
                                // Requiring width >= bar_h keeps the sheen strictly inside the rounded endcaps.
                                let shine_l = (inner_l + sweep).max(fill_rect.left);
                                let shine_r = (inner_l + sweep + 36.0).min(fill_rect.right);
                                if shine_r - shine_l >= bar_h {
                                    let shine = b.set_scratch(D2D1_COLOR_F {
                                        r: 1.0,
                                        g: 1.0,
                                        b: 1.0,
                                        a: sweep_alpha,
                                    });
                                    rt.FillRoundedRectangle(
                                        &D2D1_ROUNDED_RECT {
                                            rect: D2D_RECT_F {
                                                left: shine_l,
                                                top: bar_top,
                                                right: shine_r,
                                                bottom: bar_bot,
                                            },
                                            radiusX: rad,
                                            radiusY: rad,
                                        },
                                        shine,
                                    );
                                }
                            }
                        }
                        if let Some(pace) = bar.pace_position(provider.id, now, state.config.percent_display) {
                            // Pixel-snapped 2px in-track pace tick with clean knockout halo (no fractional distortion)
                            let px = (inner_l + full_w * pace)
                                .clamp(inner_l + 3.0, inner_r - 3.0)
                                .round();
                            let bt = bar_top.round();
                            let bb = bar_bot.round();
                            let on_fill = fill_frac > 0.005
                                && full_w * pace <= (full_w * fill_frac).max(bar_h.max(7.0));
                            let light_theme = pal.bg.r > 0.5;
                            let (halo_col, halo_alpha) = if on_fill {
                                if light_theme {
                                    (pal.card, 0.88)
                                } else {
                                    (pal.bg, 0.80)
                                }
                            } else {
                                (pal.track, 0.80)
                            };
                            rt.FillRectangle(
                                &D2D_RECT_F {
                                    left: px - 2.0,
                                    top: bt,
                                    right: px + 2.0,
                                    bottom: bb,
                                },
                                b.set_scratch(with_alpha(halo_col, halo_alpha)),
                            );
                            let marker_col = if on_fill && !light_theme {
                                D2D1_COLOR_F {
                                    r: 1.0,
                                    g: 1.0,
                                    b: 1.0,
                                    a: 0.94,
                                }
                            } else {
                                with_alpha(pal.text_primary, if on_fill { 0.90 } else { 0.88 })
                            };
                            rt.FillRectangle(
                                &D2D_RECT_F {
                                    left: px - 1.0,
                                    top: bt,
                                    right: px + 1.0,
                                    bottom: bb,
                                },
                                b.set_scratch(marker_col),
                            );
                        }
                    }

                    row_y += row_step;
                }

                for (line, footer) in card_footer_lines(provider, compact)
                    .into_iter()
                    .flatten()
                    .enumerate()
                {
                    let ftop = row_y + 1.0 + line as f32 * 16.0;
                    if ftop + 16.0 <= HEADER_H || ftop >= h - FOOTER_H {
                        if matches!(footer, FooterLine::Tokens(_)) {
                            let mut a = self.anim.borrow_mut();
                            for i in 0..7usize {
                                a.hover(HoverKey::AccountTrend(akey, i), false, true);
                            }
                        }
                        continue;
                    }
                    let mut foot_text = footer.text(state.config.token_period);
                    let trend = match footer {
                        FooterLine::Tokens(_) => sparkline(&provider.daily_tokens),
                        FooterLine::Note(_) => None,
                    };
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
                            // Quiet 1px baseline rail below the 7 inline sparkline bars
                            rt.FillRectangle(
                                &D2D_RECT_F {
                                    left: rects[0].left,
                                    top: rects[0].bottom + 1.0,
                                    right: rects[6].right,
                                    bottom: rects[0].bottom + 2.0,
                                },
                                b.set_scratch(with_alpha(pal.border, 0.55)),
                            );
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
                                foot_text = trend_label(&week(&provider.daily_tokens)[i], i == 6).into();
                            }
                        }
                    }
                    let console_link = provider.id == ProviderId::MistralVibe
                        && provider.status == ProviderStatus::Connected
                        && matches!(footer, FooterLine::Note(_));
                    if console_link && !foot_text.ends_with('↗') {
                        foot_text = format!("{foot_text} ↗").into();
                    }
                    let brush = if console_link {
                        let width = self.measure_text_width(&foot_text, &self.fmt_small);
                        let link_rect = D2D_RECT_F {
                            right: (foot_r.left + width + 6.0).min(foot_r.right),
                            ..foot_r
                        };
                        let link_hover = !folding && is_hovered(body_hover, link_rect);
                        if !folding {
                            hit_zones.push(HitZone {
                                rect: link_rect,
                                action: UiAction::OpenConsoleLink(akey),
                            });
                        }
                        if link_hover {
                            rt.FillRectangle(
                                &D2D_RECT_F {
                                    left: foot_r.left,
                                    top: foot_r.bottom - 1.5,
                                    right: (foot_r.left + width).min(foot_r.right),
                                    bottom: foot_r.bottom - 0.5,
                                },
                                &b.accent_text,
                            );
                            &b.accent_text
                        } else {
                            &b.text_sec
                        }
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

    unsafe fn draw_shortcuts(
        &self,
        rt: &ID2D1RenderTarget,
        b: &BrushSet,
        pal: &Palette,
        w: f32,
        bottom: f32,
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
        let box_rect = D2D_RECT_F {
            left: PAD_X,
            top: box_y,
            right: w - PAD_X,
            bottom: box_y + box_h,
        };
        draw_card_shell(rt, b, pal, box_rect, 0.0, None, 0.0, None);

        for (i, (key, desc)) in SHORTCUT_ROWS.iter().enumerate() {
            let ry = box_y + i as f32 * 28.0;
            if ry + 28.0 <= HEADER_H {
                continue;
            }
            if ry >= bottom {
                break;
            }
            if i > 0 {
                rt.FillRectangle(
                    &D2D_RECT_F {
                        left: PAD_X + 12.0,
                        top: ry,
                        right: w - PAD_X - 12.0,
                        bottom: ry + 1.0,
                    },
                    &b.border,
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

        let flash_state = state.flash.and_then(|(text, elapsed)| {
            let (alpha, slide_y) =
                flash_envelope(elapsed, FLASH_DURATION_SECS, state.reduced_motion);
            (alpha > 0.01).then_some((text, alpha, slide_y))
        });
        let base_alpha = flash_state.map_or(1.0, |(_, a, _)| (1.0 - a).clamp(0.0, 1.0));
        let long_dashboard_flash = state.view == ViewMode::Dashboard
            && flash_state.is_some_and(|(text, _, _)| {
                self.measure_text_width(text, &self.fmt_small) > w - 235.0
            });
        let pill_alpha = if long_dashboard_flash { base_alpha } else { 1.0 };

        let footer_zones_from = hit_zones.len();
        // Right-side pill buttons with subtle press detent
        let mut right_x = w - PAD_X;
        let mut push_pill = |label: &str, action: UiAction, active: bool, primary_cta: bool| {
            let dot_pad = if active && !primary_cta { 8.0 } else { 0.0 };
            let pw = (self.measure_text_width(label, &self.fmt_pill) + 16.0 + dot_pad)
                .clamp(44.0, 114.0);
            let hit_r = D2D_RECT_F {
                left: right_x - pw,
                top: fy + 8.0,
                right: right_x,
                bottom: h - 8.0,
            };
            let (hv, pv) = self.animate_press_hover(action, hit_r, state.hover_point, state);
            if pill_alpha > 0.02 {
                let br = D2D_RECT_F {
                    left: hit_r.left + pv * 0.5,
                    top: hit_r.top + pv * 0.8,
                    right: hit_r.right - pv * 0.5,
                    bottom: hit_r.bottom + pv * 0.4,
                };
                let pill_rr = D2D1_ROUNDED_RECT {
                    rect: br,
                    radiusX: 6.5,
                    radiusY: 6.5,
                };
                let fill_col = if primary_cta {
                    mix(pal.accent_bg, pal.btn_hover, hv * 0.30)
                } else if active {
                    mix(pal.btn_hover, pal.pill_bg, 0.25)
                } else {
                    mix(pal.pill_bg, pal.btn_hover, hv)
                };
                rt.FillRoundedRectangle(&pill_rr, b.set_scratch(with_alpha(fill_col, pill_alpha)));
                let border_col = if primary_cta {
                    with_alpha(pal.accent, (0.42 + 0.22 * hv) * pill_alpha)
                } else {
                    with_alpha(pal.border, (if active { 0.92 } else { 0.72 }) * pill_alpha)
                };
                rt.DrawRoundedRectangle(&pill_rr, b.set_scratch(border_col), 1.0, None);
                if active && !primary_cta {
                    // Subtle accent indicator dot on active monochrome footer pills
                    rt.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: D2D_POINT_2F {
                                x: br.left + 8.5,
                                y: (br.top + br.bottom) * 0.5,
                            },
                            radiusX: 2.1,
                            radiusY: 2.1,
                        },
                        b.set_scratch(with_alpha(pal.accent, pill_alpha)),
                    );
                }
                let text_col = if primary_cta {
                    pal.accent_text
                } else if active {
                    pal.text_primary
                } else {
                    pal.text_secondary
                };
                let text_b = b.set_scratch(with_alpha(text_col, pill_alpha));
                self.draw_text(
                    rt,
                    label,
                    &self.fmt_pill,
                    D2D_RECT_F {
                        left: br.left + dot_pad,
                        ..br
                    },
                    text_b,
                );
            }
            if !long_dashboard_flash {
                hit_zones.push(HitZone {
                    rect: hit_r,
                    action,
                });
            }
            right_x -= pw + 5.0;
        };

        match state.view {
            ViewMode::History => push_pill("Export 30d CSV", UiAction::ExportHistory, true, true),
            ViewMode::Settings => {
                push_pill("? Shortcuts", UiAction::ToggleShortcuts, false, false);
            }
            ViewMode::Shortcuts => {}
            ViewMode::Dashboard => {
                let pct_label = match state.config.percent_display {
                    PercentDisplay::Used => "% Used",
                    PercentDisplay::Remaining => "% Left",
                };
                push_pill(pct_label, UiAction::TogglePercentDisplay, false, false);
                push_pill(
                    if state.config.compact_mode {
                        "Compact"
                    } else {
                        "Full"
                    },
                    UiAction::ToggleCompactMode,
                    state.config.compact_mode,
                    false,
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
                    false,
                );
            }
        }
        // Footer pills are laid out right-to-left; reverse so keyboard Tab steps left-to-right.
        hit_zones[footer_zones_from..].reverse();

        let left_max_r = if long_dashboard_flash {
            (w - PAD_X).max(PAD_X + 40.0)
        } else {
            (right_x - 6.0).max(PAD_X + 40.0)
        };

        if base_alpha > 0.02 {
            let hint = footer_hint(state, hit_zones);
            let text = hint
                .map(Cow::Borrowed)
                .unwrap_or_else(|| footer_status(state, self.dashboard_today_tokens));
            let color = if hint.is_some() { pal.text_primary } else { pal.text_secondary };
            let base_b = b.set_scratch(with_alpha(color, base_alpha));
            self.draw_text(
                rt,
                &text,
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
        if text.is_empty() {
            return;
        }
        let max_w = (rect.right - rect.left).max(0.0);
        let max_h = (rect.bottom - rect.top).max(0.0);
        if max_w <= 0.0 || max_h <= 0.0 {
            return;
        }
        let layout = {
            let mut cache = self.layout_cache.borrow_mut();
            let mut wide = self.utf16_buf.borrow_mut();
            cache.get_or_create(&self.dwrite_factory, &mut wide, fmt, text, max_w, max_h)
        };
        if let Some(layout) = layout {
            rt.DrawTextLayout(
                D2D_POINT_2F {
                    x: rect.left,
                    y: rect.top,
                },
                &layout,
                brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
            );
        }
    }

    unsafe fn draw_text_uncached(
        &self,
        rt: &ID2D1RenderTarget,
        text: &str,
        fmt: &IDWriteTextFormat,
        rect: D2D_RECT_F,
        brush: &ID2D1SolidColorBrush,
    ) {
        if text.is_empty() {
            return;
        }
        let max_w = (rect.right - rect.left).max(0.0);
        let max_h = (rect.bottom - rect.top).max(0.0);
        if max_w <= 0.0 || max_h <= 0.0 {
            return;
        }
        let mut wide = self.utf16_buf.borrow_mut();
        wide.clear();
        wide.extend(text.encode_utf16());
        if let Ok(layout) = self.dwrite_factory.CreateTextLayout(&wide, fmt, max_w, max_h) {
            rt.DrawTextLayout(
                D2D_POINT_2F {
                    x: rect.left,
                    y: rect.top,
                },
                &layout,
                brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
            );
        }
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
    ) -> (&'a str, f32) {
        if text.is_empty() || limit <= 0.0 {
            return ("", 0.0);
        }
        let limit_bits = limit.to_bits();
        if let Some((cached_text, cached_limit, offset, width)) = self.tail_cache.borrow().as_ref()
        {
            if *cached_limit == limit_bits && cached_text == text && text.is_char_boundary(*offset)
            {
                return (&text[*offset..], *width);
            }
        }
        let full_w = self.measure_text_width_uncached(text, fmt);
        let (offset, width) = if full_w <= limit {
            (0usize, full_w)
        } else {
            // Inputs are short. Binary-search by character without allocating an offset table.
            let tail_at = |n| {
                text.char_indices()
                    .nth(n)
                    .map_or((text.len(), ""), |(i, _)| (i, &text[i..]))
            };
            let mut lo = 0usize;
            let mut hi = text.chars().count();
            while lo < hi {
                let mid = lo + (hi - lo) / 2;
                if self.measure_text_width_uncached(tail_at(mid).1, fmt) <= limit {
                    hi = mid;
                } else {
                    lo = mid + 1;
                }
            }
            let (idx, slice) = tail_at(lo);
            (idx, self.measure_text_width_uncached(slice, fmt))
        };
        *self.tail_cache.borrow_mut() = Some((text.to_owned(), limit_bits, offset, width));
        (&text[offset..], width)
    }

    unsafe fn measure_text_width(&self, text: &str, fmt: &IDWriteTextFormat) -> f32 {
        if text.is_empty() {
            return 0.0;
        }
        let fmt_key = fmt.as_raw() as usize;
        if let Some(hit) = self.width_cache.borrow_mut().get(fmt_key, text) {
            return hit;
        }
        let width = self.measure_text_width_uncached(text, fmt);
        self.width_cache
            .borrow_mut()
            .insert(fmt_key, text.to_owned(), width);
        width
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_card_shell(
    rt: &ID2D1RenderTarget,
    b: &BrushSet,
    pal: &Palette,
    rect: D2D_RECT_F,
    hv: f32,
    _body_hover: Option<(f32, f32)>,
    sheen_alpha: f32,
    border_tint: Option<D2D1_COLOR_F>,
) {
    let rr = D2D1_ROUNDED_RECT {
        rect,
        radiusX: 11.0,
        radiusY: 11.0,
    };
    let is_light = pal.bg.r > 0.5;
    if is_light {
        // Two-layer grounded elevation shadow beneath white cards on light canvas
        for (dy, alpha) in [(2.5f32, 0.025 + 0.015 * hv), (1.0, 0.042 + 0.020 * hv)] {
            let shadow_b = b.set_scratch(D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: alpha,
            });
            rt.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: rect.left,
                        top: rect.top + dy,
                        right: rect.right,
                        bottom: rect.bottom + dy,
                    },
                    radiusX: 11.0,
                    radiusY: 11.0,
                },
                shadow_b,
            );
        }
    }
    rt.FillRoundedRectangle(&rr, &b.card);
    if !is_light && rect.right - rect.left > 24.0 {
        // Refined full-width inner top specular rim (harmonizes with semantic tint on urgent cards)
        let top_col = if let Some(tint) = border_tint {
            with_alpha(tint, 0.22 + 0.14 * hv)
        } else {
            D2D1_COLOR_F {
                r: 1.0,
                g: 1.0,
                b: 1.0,
                a: 0.055 + sheen_alpha * hv,
            }
        };
        let top_edge = b.set_scratch(top_col);
        rt.FillRectangle(
            &D2D_RECT_F {
                left: rect.left + 11.0,
                top: rect.top + 1.0,
                right: rect.right - 11.0,
                bottom: rect.top + 2.0,
            },
            top_edge,
        );
    }
    let base_border = border_tint.unwrap_or(pal.border);
    if hv > 0.01 {
        // Calm monochrome hover border brightening (or boosted semantic tint on urgent cards)
        let hover_target = if let Some(tint) = border_tint {
            with_alpha(tint, (tint.a + 0.24).min(0.80))
        } else if is_light {
            D2D1_COLOR_F {
                r: 0.05,
                g: 0.05,
                b: 0.07,
                a: 0.24,
            }
        } else {
            D2D1_COLOR_F {
                r: 1.0,
                g: 1.0,
                b: 1.0,
                a: 0.20,
            }
        };
        let edge = b.set_scratch(mix(base_border, hover_target, hv));
        rt.DrawRoundedRectangle(&rr, edge, 1.0, None);
    } else if let Some(tint) = border_tint {
        rt.DrawRoundedRectangle(&rr, b.set_scratch(tint), 1.0, None);
    } else {
        rt.DrawRoundedRectangle(&rr, &b.border, 1.0, None);
    }
}

/// Editorial token formatting for UI surfaces: strips redundant `.0` (e.g. `480K`, `2M`, `8.3M`).
pub(super) fn format_tokens_clean(count: u64) -> String {
    let raw = format_tokens(count);
    for suffix in ['B', 'M', 'K'] {
        if let Some(prefix) = raw.strip_suffix(suffix) {
            if let Some(whole) = prefix.strip_suffix(".0") {
                return format!("{whole}{suffix}");
            }
        }
    }
    raw
}

fn collapsed_pill<'a>(
    p: &'a ProviderSnapshot,
    display: PercentDisplay,
    b: &'a BrushSet,
) -> Option<(Cow<'a, str>, &'a ID2D1SolidColorBrush, &'a ID2D1SolidColorBrush)> {
    match p.status {
        ProviderStatus::NotDetected => Some((Cow::Borrowed("Offline"), &b.pill_bg, &b.text_muted)),
        ProviderStatus::Expired => Some((Cow::Borrowed("Expired"), &b.danger_bg, &b.danger_text)),
        ProviderStatus::Error => Some((Cow::Borrowed("Error"), &b.danger_bg, &b.danger_text)),
        ProviderStatus::RateLimited => Some((Cow::Borrowed("Limit hit"), &b.danger_bg, &b.danger_text)),
        _ => {
            if let Some(bar) = report_text::tightest(p).filter(|bar| bar.used_percent.is_finite()) {
                let text = match display {
                    PercentDisplay::Used => {
                        format!("{}% used", format_percent(bar.used_percent))
                    }
                    PercentDisplay::Remaining => {
                        format!("{}% left", format_percent(bar.remaining_percent()))
                    }
                };
                let text = if p.status == ProviderStatus::Stale {
                    format!("Cached · {text}")
                } else {
                    text
                };
                let (bg, fg) = if bar.used_percent >= 95.0 {
                    (&b.danger_bg, &b.danger_text)
                } else if bar.used_percent >= 80.0 || p.status == ProviderStatus::Stale {
                    (&b.warn_bg, &b.warn_text)
                } else {
                    (&b.accent_bg, &b.accent_text)
                };
                Some((Cow::Owned(text), bg, fg))
            } else if p.status == ProviderStatus::Stale {
                Some((Cow::Borrowed("Cached"), &b.warn_bg, &b.warn_text))
            } else if let Some(badge) = p.badge.as_deref() {
                Some((Cow::Borrowed(badge), &b.accent_bg, &b.accent_text))
            } else if let Some(tok) = &p.local_tokens {
                if tok.today_tokens > 0 {
                    Some((
                        Cow::Owned(format!("{} tok", format_tokens_clean(tok.today_tokens))),
                        &b.pill_bg,
                        &b.text_sec,
                    ))
                } else {
                    Some((Cow::Borrowed("Idle"), &b.pill_bg, &b.text_muted))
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
struct TokenShareSegment<'a> {
    label: Cow<'a, str>,
    tokens: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct TotalTokensBreakdown<'a> {
    count: usize,
    active_total: u64,
    segments: Vec<TokenShareSegment<'a>>,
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

fn week(days: &[(chrono::NaiveDate, u64)]) -> &[(chrono::NaiveDate, u64)] {
    &days[days.len().saturating_sub(7)..]
}

fn sparkline(days: &[(chrono::NaiveDate, u64)]) -> Option<[f32; 7]> {
    let week: &[(chrono::NaiveDate, u64); 7] = week(days).try_into().ok()?;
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

fn total_tokens_breakdown<'a>(
    visible: &[&'a ProviderSnapshot],
    period: TokenPeriod,
    trend: bool,
) -> Option<TotalTokensBreakdown<'a>> {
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
    let mut contributors: Vec<TokenShareSegment<'a>> = visible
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
                label: Cow::Borrowed("Other"),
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
            out.push_str(format_percent(pct));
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

enum FooterLine<'a> {
    Note(&'a str),
    Tokens(Option<&'a TokenSummary>),
}

impl<'a> FooterLine<'a> {
    fn text(&self, period: TokenPeriod) -> Cow<'a, str> {
        match self {
            Self::Note(note) => (*note).into(),
            Self::Tokens(None) => "7d trend".into(),
            Self::Tokens(Some(tok)) => match period {
                TokenPeriod::Today => format!(
                    "Today {} · 7d {} · 30d {}",
                    format_tokens_clean(tok.today_tokens),
                    format_tokens_clean(tok.week_tokens),
                    format_tokens_clean(tok.month_tokens),
                ),
                TokenPeriod::Week => format!(
                    "7d {} · Today {} · 30d {}",
                    format_tokens_clean(tok.week_tokens),
                    format_tokens_clean(tok.today_tokens),
                    format_tokens_clean(tok.month_tokens),
                ),
                TokenPeriod::Month => format!(
                    "30d {} · 7d {} · Today {}",
                    format_tokens_clean(tok.month_tokens),
                    format_tokens_clean(tok.week_tokens),
                    format_tokens_clean(tok.today_tokens),
                ),
            }
            .into(),
        }
    }
}

// Sizing and painting share the same row decisions. Only visible rows format text.
fn card_footer_lines(p: &ProviderSnapshot, compact: bool) -> [Option<FooterLine<'_>>; 2] {
    let days = week(&p.daily_tokens);
    let has_trend = days.len() == 7 && days.iter().any(|(_, n)| *n > 0);
    if compact && !has_trend && !p.bars.is_empty() && p.status == ProviderStatus::Connected {
        return [None, None];
    }
    let summary = p.local_tokens.as_ref().filter(|t| t.has_any());
    let tokens = (summary.is_some() || has_trend).then_some(FooterLine::Tokens(summary));
    let note = p.note.as_deref().map(FooterLine::Note);
    match p.status {
        ProviderStatus::Error if !has_trend => [note, None],
        ProviderStatus::Error | ProviderStatus::Expired | ProviderStatus::Stale => [note, tokens],
        _ if p.id == ProviderId::RooCode => [tokens, note],
        _ => [tokens.or(note), None],
    }
}

pub fn card_has_collapsible_body(p: &ProviderSnapshot, compact: bool) -> bool {
    !p.bars.is_empty() || card_footer_lines(p, compact).iter().any(Option::is_some)
}

fn expanded_card_height(p: &ProviderSnapshot, compact: bool) -> f32 {
    let header_h = if compact { 28.0 } else { 34.0 };
    let bar_row_h = if compact { 27.0 } else { 35.0 };
    let bars_h = (p.bars.len() as f32) * bar_row_h;
    let foot_h = match card_footer_lines(p, compact)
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
    expanded_card_height(p, config.compact_mode)
}

fn footer_status(state: &UiState<'_>, cached_today: Option<u64>) -> Cow<'static, str> {
    match state.view {
        ViewMode::History => return "30 days · Hover a bar for details".into(),
        ViewMode::Settings => return concat!("Hoversage v", env!("CARGO_PKG_VERSION")).into(),
        ViewMode::Shortcuts => return "Double-click header to reset position".into(),
        ViewMode::Dashboard if state.is_refreshing => return "Refreshing usage…".into(),
        ViewMode::Dashboard => {}
    }
    let ago = (Utc::now() - state.report.updated_at).num_seconds().max(0);
    let ago_str: Cow<str> = match ago {
        0..=14 => "just now".into(),
        15..=59 => format!("{ago}s ago").into(),
        60..=3599 => format!("{}m ago", ago / 60).into(),
        _ => format!("{}h ago", ago / 3600).into(),
    };
    let today = cached_today.unwrap_or_else(|| {
        state
            .report
            .providers
            .iter()
            .filter(|p| !state.config.is_snapshot_hidden(p))
            .filter_map(|p| p.local_tokens.as_ref().map(|t| t.today_tokens))
            .fold(0, u64::saturating_add)
    });
    if today > 0 {
        format!("Synced {ago_str} · {} today", format_tokens_clean(today)).into()
    } else {
        format!("Synced {ago_str} · Every {}", state.config.refresh_label()).into()
    }
}

fn footer_hint(state: &UiState<'_>, zones: &[HitZone]) -> Option<&'static str> {
    let action = zones.iter().find(|z| is_hovered(state.hover_point, z.rect))
        .or_else(|| zones.iter().find(|z| Some(z.action) == state.focused_action))
        .map(|z| z.action);
    match action {
        Some(UiAction::OpenSearch) => Some("Search accounts · Ctrl+F"),
        Some(UiAction::Refresh | UiAction::EmptyRefresh) => Some("Refresh usage · F5"),
        Some(UiAction::ToggleSettings | UiAction::EmptyOpenSettings) => Some("Settings · S"),
        Some(UiAction::ToggleAlwaysOnTop) => Some("Always on top · A"),
        Some(UiAction::ClosePopup) => Some("Hide to tray · Esc"),
        Some(UiAction::MinimizeWindow) => Some("Minimize"),
        Some(UiAction::ToggleHotOnly | UiAction::EmptyShowAll) => {
            Some("70%+ usage or account issues")
        }
        Some(UiAction::ClearFilter | UiAction::EmptyClearSearch) => {
            Some("Clear all filters · Esc")
        }
        Some(UiAction::OpenHistory) => Some("30-day token history · T"),
        Some(UiAction::ExportHistory) => Some("Save 30-day history as CSV"),
        Some(UiAction::CopyHistoryAccount(_)) => Some("Copy 30-day token total"),
        Some(UiAction::ToggleFavorite(_)) => Some("Toggle favorite · F"),
        Some(UiAction::CopyProvider(_)) => Some("Copy account summary · C"),
        Some(UiAction::ToggleCollapseCard(_)) => Some("Expand or collapse"),
        Some(UiAction::OpenUsagePage(_)) => Some("Open usage dashboard in browser"),
        Some(UiAction::OpenConsoleLink(_)) => Some("Open provider console in browser"),
        Some(UiAction::SetTokenPeriod(_)) => Some("Switch token window · K"),
        Some(UiAction::ToggleShortcuts) => Some("Keyboard shortcuts · ?"),
        Some(UiAction::CycleSortOrder) => Some("Change order · O"),
        Some(UiAction::TogglePercentDisplay) => Some("Switch used / left · P"),
        Some(UiAction::ToggleCompactMode) => Some("Toggle compact mode · M"),
        Some(UiAction::CloseSubView) => Some("Back to dashboard · Esc"),
        Some(UiAction::ShowAllProviders) => Some("Restore all hidden providers"),
        Some(UiAction::SettingsAlwaysOnTop) => Some("Keep window above other apps · A"),
        Some(UiAction::ToggleAutoHide) => Some("Hide popup when clicking away"),
        Some(UiAction::CycleOpacity) => Some("Rest opacity; full on hover"),
        Some(UiAction::ToggleGlobalHotkey) => Some("Cycle global toggle shortcut"),
        Some(UiAction::ToggleAutostart) => Some("Launch automatically at Windows sign-in"),
        Some(UiAction::ToggleShortcut) => Some("Add or remove Start Menu shortcut"),
        Some(UiAction::CycleTheme) => Some("Switch Auto, Dark, or Light theme"),
        Some(UiAction::CycleAccent) => Some("Cycle accent color"),
        Some(UiAction::ToggleProviderIcons) => Some("Show or hide provider glyphs"),
        Some(UiAction::ToggleShowTotalTokens) => Some("Show combined token card at top"),
        Some(UiAction::CycleTokenPeriod) => Some("Switch Today, 7d, or 30d window · K"),
        Some(UiAction::CycleRefreshInterval) => Some("Cycle background refresh frequency"),
        Some(UiAction::ToggleShowDisconnected) => Some("Include providers with no data"),
        Some(UiAction::ToggleAmbientMotion) => Some("Subtle live pulse on active bars"),
        Some(UiAction::ToggleLimitAlerts) => Some("Notify at high quota thresholds"),
        Some(UiAction::ToggleAlertSound) => Some("Play subtle sound on limit alerts"),
        Some(UiAction::CycleAlertPreset) => Some("Cycle warning alert percentages"),
        Some(UiAction::ToggleProviderVisibility(_) | UiAction::ToggleAccountVisibility(_)) => {
            Some("Show or hide on dashboard")
        }
        _ if state.rename.is_some() => Some("Enter to save · Esc to cancel"),
        _ if state.filter_active => Some("Enter to finish · Esc to clear"),
        _ => None,
    }
}

fn is_hovered(pt: Option<(f32, f32)>, r: D2D_RECT_F) -> bool {
    match pt {
        Some((x, y)) => x >= r.left && x <= r.right && y >= r.top && y <= r.bottom,
        None => false,
    }
}

#[cfg(test)]
pub(crate) fn bench_render_dc(
    renderer: &mut D2dRenderer,
    phys_w: u32,
    phys_h: u32,
    dpi: f32,
    iters: usize,
    mut make_state: impl FnMut(usize) -> UiState<'static>,
) -> Vec<u128> {
    let surface = unsafe { OffscreenSurface::new(HDC::default(), phys_w, phys_h) }.unwrap();
    // Warmup 5 frames
    for i in 0..5 {
        let st = make_state(i);
        let _ = renderer.render(surface.mem_dc, phys_w, phys_h, dpi, &st).unwrap();
    }
    let mut times = Vec::with_capacity(iters);
    for i in 0..iters {
        let st = make_state(i + 5);
        let t0 = Instant::now();
        let out = renderer.render(surface.mem_dc, phys_w, phys_h, dpi, &st).unwrap();
        let dt = t0.elapsed().as_micros();
        std::hint::black_box(out.hit_zones.len());
        times.push(dt);
    }
    times
}

#[cfg(test)]
pub(crate) fn bench_render_hwnd(
    renderer: &mut D2dRenderer,
    phys_w: u32,
    phys_h: u32,
    dpi: f32,
    iters: usize,
    mut make_state: impl FnMut(usize) -> UiState<'static>,
) -> Vec<u128> {
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, WS_EX_TOOLWINDOW, WS_POPUP,
    };
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            w!("STATIC"),
            w!("HoversageBench"),
            WS_POPUP,
            -32000,
            -32000,
            phys_w as i32,
            phys_h as i32,
            None,
            None,
            None,
            None,
        )
    }
    .unwrap();
    for i in 0..5 {
        let st = make_state(i);
        let _ = renderer.render_hwnd(hwnd, phys_w, phys_h, dpi, &st).unwrap();
    }
    let mut times = Vec::with_capacity(iters);
    for i in 0..iters {
        let st = make_state(i + 5);
        let t0 = Instant::now();
        let out = renderer.render_hwnd(hwnd, phys_w, phys_h, dpi, &st).unwrap();
        let dt = t0.elapsed().as_micros();
        std::hint::black_box(out.hit_zones.len());
        times.push(dt);
    }
    renderer.discard_target();
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
    times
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
        let expected_h = (HEADER_H + settings_body_height_dip(&ProviderCounts::new(&empty)) + FOOTER_H)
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
        for id in [None, Some(""), Some("work:☀")] {
            let mut p = report.providers[0].clone();
            p.account_id = id.map(str::to_owned);
            assert_eq!(p.account_key(), AccountKey::from_key(&p.key()));
            assert!(p.in_keys(&[p.key()].into_iter().collect()));
            assert!(!p.in_keys(&config.hidden_accounts));
        }
        assert_eq!(report.live_count(&config.hidden_providers, &config.hidden_accounts), 2);
        // Settings expands by 1 extra row for the 2nd account, and all hit_zones stay unique.
        let rows = provider_setting_rows(&report, &config, &ProviderCounts::new(&report));
        assert_eq!(rows.len(), ProviderId::all().len() + 1);
        let mut mixed = report.clone();
        let mut single = report.providers[0].clone();
        single.id = ProviderId::Claude;
        single.nickname = Some("Studio".into());
        mixed.providers.insert(1, single.clone());
        let mut hidden = config.clone();
        hidden.hidden_accounts.insert(single.key());
        let rows = provider_setting_rows(&mixed, &hidden, &ProviderCounts::new(&mixed));
        assert_eq!(rows[0].0, "Studio");
        assert_eq!(rows[0].2, UiAction::ToggleAccountVisibility(single.account_key()));
        assert!(matches!(
            rows[0].1,
            settings::PrefControl::ProviderToggle {
                shown: false,
                live: true,
                ..
            }
        ));
        assert_eq!(rows[1].2, UiAction::ToggleProviderVisibility(ProviderId::Codex));
        for (i, p) in report.providers.iter().enumerate() {
            assert_eq!(rows[i + 2].2, UiAction::ToggleAccountVisibility(p.account_key()));
        }

        for view in [ViewMode::Dashboard, ViewMode::Settings] {
            let state = UiState {
                report: &report,
                config: &config,
                view,
                is_refreshing: false,
                autostart_enabled: false,
                shortcut_enabled: false,
                window_active: true,
                    dragging_scrollbar: false,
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
                    (outcome.content_height - settings_body_height_dip(&ProviderCounts::new(&report))).abs()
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
            daily_tokens: vec![(chrono::NaiveDate::from_ymd_opt(2026, 12, 21).unwrap(), 123)],
            local_tokens: Some(TokenSummary {
                today_tokens: 123,
                ..Default::default()
            }),
            note: None,
            fetched_at: report.updated_at,
        });
        report.apply_nicknames(&cfg.account_nicknames);
        assert_eq!(provider_setting_rows(&report, &cfg, &ProviderCounts::new(&report))[0].0, "Studio");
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
                    window_active: true,
                    dragging_scrollbar: false,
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
            window_active: true,
                    dragging_scrollbar: false,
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
            (outcome.content_height - settings_body_height_dip(&ProviderCounts::new(&report))).abs() < 0.01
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
        let light = AppConfig { theme: ThemeMode::Light, ..config.clone() };
        let partial = UiState { scroll_y: 38.0, config: &light, ..state };
        let frame = renderer.render(surface.mem_dc, 416, 600, 96., &partial).unwrap();
        let first = frame.hit_zones.iter().find(|z| z.action == UiAction::SettingsAlwaysOnTop).unwrap();
        assert_eq!(first.rect.top, HEADER_H + 1.0);
        assert!(first.rect.bottom > first.rect.top);
        capture_frame(&surface, "settings-light-partial");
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
                    window_active: true,
                    dragging_scrollbar: false,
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

        // With provider icons on (default), no dot halo animates past 0.22s, so open_t=0.5 stays calm.
        let state = UiState {
            report: &report,
            config: &config,
            view: ViewMode::Dashboard,
            is_refreshing: false,
            autostart_enabled: false,
            shortcut_enabled: false,
            window_active: true,
                    dragging_scrollbar: false,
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
        assert!(!opening.ambient);
        let dots_cfg = AppConfig {
            show_provider_icons: false,
            ..config.clone()
        };
        let opening_dots = renderer
            .render(
                surface.mem_dc,
                416,
                460,
                96.0,
                &UiState {
                    config: &dots_cfg,
                    ..state
                },
            )
            .unwrap();
        assert!(opening_dots.ambient);

        // Unfocused search/rename must not schedule caret-blink wakeups.
        let unfocused_search = renderer
            .render(
                surface.mem_dc,
                416,
                460,
                96.0,
                &UiState {
                    filter_active: true,
                    window_active: false,
                    dragging_scrollbar: false,
                    ..state
                },
            )
            .unwrap();
        assert!(!unfocused_search.caret_blink);

        // TextLayoutCache keeps distinct layouts per quantized width without SetMaxWidth thrashing.
        unsafe {
            let mut cache = TextLayoutCache::default();
            let mut buf = Vec::new();
            let l1 = cache
                .get_or_create(&renderer.dwrite_factory, &mut buf, &renderer.fmt_label, "5h Session", 100.0, 16.0)
                .unwrap();
            let l2 = cache
                .get_or_create(&renderer.dwrite_factory, &mut buf, &renderer.fmt_label, "5h Session", 180.0, 16.0)
                .unwrap();
            assert_eq!(cache.cur_len, 2);
            assert!((l1.GetMaxWidth() - 100.0).abs() < 0.01);
            assert!((l2.GetMaxWidth() - 180.0).abs() < 0.01);
        }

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

        let search = idle.hit_zones.iter().find(|z| z.action == UiAction::OpenSearch).unwrap();
        assert!(search.rect.bottom < HEADER_H);
        assert!(idle.hit_zones.iter().all(|z| z.action != UiAction::FocusFilter));
        let hovered = UiState {
            hover_point: Some((search.rect.left + 4., search.rect.top + 4.)),
            ..settled_state
        };
        assert_eq!(footer_hint(&hovered, &idle.hit_zones), Some("Search accounts · Ctrl+F"));
        let focused = UiState { focused_action: Some(UiAction::Refresh), ..settled_state };
        assert_eq!(footer_hint(&focused, &idle.hit_zones), Some("Refresh usage · F5"));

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

        capture_frame(&surface, "filter-match");
        renderer.snap_scroll(800.);
        for (query, expected) in [("work", 0), (" CLA ", 1), ("", 1)] {
            let search = UiState { filter_query: query, filter_active: true, reduced_motion: false, ..settled_state };
            renderer.invalidate_dashboard();
            renderer.prepare_dashboard(&search);
            assert_eq!(renderer.dashboard_order.as_ref().unwrap().len(), expected);
            for _ in 0..2 {
                renderer.prepare_dashboard(&search);
                let frame = renderer.render(surface.mem_dc, 416, 460, 96., &search).unwrap();
                assert_eq!(frame.card_bounds.len(), expected);
                assert!(frame.hit_zones.iter().any(|z| z.action == UiAction::FocusFilter && z.rect.top >= HEADER_H));
            }
            if expected == 0 {
                capture_frame(&surface, "filter-empty");
            }
        }
        renderer.invalidate_dashboard();
        assert!(renderer.dashboard_order.is_none());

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

        // Local opt-in audit uses the installed settings and read-only startup cache.
        if std::env::var_os("HOVERSAGE_AUDIT_LOCAL").is_some() {
            let mut renderer = D2dRenderer::new().unwrap();
            let config = AppConfig::load();
            let mut cached = crate::providers::cached_report(&config.hidden_providers, &config.hidden_accounts)
                .unwrap_or_else(UsageReport::empty);
            cached.apply_nicknames(&config.account_nicknames);
            let local = UiState { report: &cached, config: &config, ..settled_state };
            renderer.prepare_dashboard(&local);
            let frame = renderer.render(surface.mem_dc, 416, 460, 96., &local).unwrap();
            assert!(frame.hit_zones.iter().any(|z| z.action == UiAction::OpenSearch));
            assert_eq!(renderer.dashboard_order.as_ref().unwrap().len(),
                       D2dRenderer::visible_providers(&cached, &config, "", false).len());
        }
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
            window_active: true,
                    dragging_scrollbar: false,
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
            let total: usize = r.width_cache.borrow().cur.values().map(HashMap::len).sum();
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
        let d17 = chrono::NaiveDate::from_ymd_opt(2026, 12, 17).unwrap();
        let d19 = chrono::NaiveDate::from_ymd_opt(2026, 12, 19).unwrap();
        assert_eq!(trend_label(&(d17, 142_300_000), false), "Dec 17 · 142.3M");
        assert_eq!(trend_label(&(d19, 68_900_000), true), "Today · 68.9M");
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
        let d0 = chrono::NaiveDate::from_ymd_opt(2026, 12, 19).unwrap();
        let days = [0, 1, 50, 25, 100, 0, 75].map(|v| (d0, v));
        assert_eq!(
            sparkline(&days),
            Some([2.0, 4.0, 8.0, 4.0, 16.0, 2.0, 12.0])
        );
        assert_eq!(sparkline(&[0; 7].map(|v| (d0, v))), None);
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
                    window_active: true,
                    dragging_scrollbar: false,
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
                assert!(renderer.width_cache.borrow().cur.values().any(|entries| entries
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
            .map(|d| {
                (
                    chrono::NaiveDate::from_ymd_opt(2026, 12, d as u32).unwrap(),
                    (d * 13 % 31) * 12_345_678,
                )
            })
            .collect();
        let entries = [
            (ProviderId::GeminiCli, "Gemini CLI"),
            (ProviderId::MistralVibe, "Mistral Vibe"),
            (ProviderId::Claude, "Claude Personal"),
            (ProviderId::Codex, "Codex Work"),
            (ProviderId::Antigravity, "Antigravity"),
            (ProviderId::Claude, "Claude Work"),
            (ProviderId::Codex, "Codex Personal"),
        ];
        for (i, (id, name)) in entries.iter().enumerate() {
            report.providers.push(ProviderSnapshot {
                id: *id,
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
                    .map(|&(d, n)| (d, n * (i as u64 + 1) / 28))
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
                    window_active: true,
                    dragging_scrollbar: false,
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
                // Single-focus hover: Dec 1 glows full accent while Today dims subtly
                assert_eq!(pixel(34), today);
                assert_ne!(pixel(382), today);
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
                .map(|(i, v)| {
                    (
                        chrono::NaiveDate::from_ymd_opt(2026, 12, 13 + i as u32).unwrap(),
                        v * 10_000_000,
                    )
                })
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
                        window_active: true,
                    dragging_scrollbar: false,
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
                        window_active: true,
                    dragging_scrollbar: false,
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

    #[test]
    fn empty_states_and_subviews_expose_quick_recovery_and_back_actions() {
        let mut renderer = D2dRenderer::new().unwrap();
        let surface = unsafe { OffscreenSurface::new(HDC::default(), 416, 520) }.unwrap();
        let empty = UsageReport::empty();
        let mut cfg = AppConfig {
            theme: ThemeMode::Dark,
            ..AppConfig::default()
        };
        let render = |renderer: &mut D2dRenderer,
                      cfg: &AppConfig,
                      view: ViewMode,
                      scroll_y: f32,
                      hot_only: bool,
                      filter_query: &str| {
            renderer
                .render(
                    surface.mem_dc,
                    416,
                    520,
                    96.0,
                    &UiState {
                        report: &empty,
                        config: cfg,
                        view,
                        is_refreshing: false,
                        autostart_enabled: false,
                        shortcut_enabled: false,
                        window_active: true,
                    dragging_scrollbar: false,
                        scroll_y,
                        hover_point: None,
                        pressed_action: None,
                        focused_action: None,
                        hot_only,
                        filter_active: !filter_query.is_empty(),
                        filter_query,
                        rename: None,
                        open_t: 5.0,
                        intro_t: 5.0,
                        time: 5.0,
                        sync_pulse_t: None,
                        reduced_motion: true,
                        flash: None,
                    },
                )
                .unwrap()
        };

        // Empty dashboard exposes Open Settings & Refresh inside the body with unique actions
        let dash = render(&mut renderer, &cfg, ViewMode::Dashboard, 0.0, false, "");
        assert!(dash.hit_zones.iter().any(|z| z.action == UiAction::EmptyOpenSettings && z.rect.top > HEADER_H));
        assert!(dash.hit_zones.iter().any(|z| z.action == UiAction::EmptyRefresh && z.rect.top > HEADER_H));

        // Hot-only empty exposes Show all accounts inside the body
        let hot = render(&mut renderer, &cfg, ViewMode::Dashboard, 0.0, true, "");
        assert!(hot.hit_zones.iter().any(|z| z.action == UiAction::EmptyShowAll && z.rect.top > HEADER_H + FILTER_BAR_H));

        // Search empty exposes Clear search inside the body
        let search = render(&mut renderer, &cfg, ViewMode::Dashboard, 0.0, false, "zzz");
        assert!(search.hit_zones.iter().any(|z| z.action == UiAction::EmptyClearSearch && z.rect.top > HEADER_H + FILTER_BAR_H));

        // Settings & Shortcuts headers both have the top-left Back pill
        let settings = render(&mut renderer, &cfg, ViewMode::Settings, 0.0, false, "");
        assert!(settings.hit_zones.iter().any(|z| z.action == UiAction::CloseSubView && z.rect.bottom <= HEADER_H));
        assert!(!settings.hit_zones.iter().any(|z| z.action == UiAction::ShowAllProviders));

        let shortcuts = render(&mut renderer, &cfg, ViewMode::Shortcuts, 0.0, false, "");
        assert!(shortcuts.hit_zones.iter().any(|z| z.action == UiAction::CloseSubView && z.rect.bottom <= HEADER_H));

        // When a provider is hidden, scrolling to the PROVIDERS header reveals "Show all"
        cfg.hidden_providers.insert(ProviderId::Kiro);
        let settings_hidden = render(&mut renderer, &cfg, ViewMode::Settings, 520.0, false, "");
        assert!(settings_hidden.hit_zones.iter().any(|z| z.action == UiAction::ShowAllProviders));
    }

    #[test]
    fn width_cache_eviction_and_promotion_does_not_panic() {
        let mut cache = WidthCache::default();
        for i in 0..(WidthCache::MAX_PER_GEN + 4) {
            cache.insert(1, format!("k{i}"), i as f32);
        }
        // k0 is now in `prev`; fill `cur` back up to MAX_PER_GEN, then promote k0.
        for i in 0..WidthCache::MAX_PER_GEN {
            cache.insert(1, format!("g2_{i}"), i as f32);
        }
        assert_eq!(cache.get(1, "k0"), None); // rotated out after 2 generations
        // Populate gen 1, rotate once, fill cur to MAX_PER_GEN, and promote an entry from prev.
        let mut cache = WidthCache::default();
        for i in 0..WidthCache::MAX_PER_GEN {
            cache.insert(1, format!("a{i}"), i as f32);
        }
        // Trigger single rotation into `prev`
        cache.insert(1, "b0".into(), 1.0);
        // Fill `cur` to MAX_PER_GEN so promoting from `prev` triggers a rotation inside `get`
        for i in 1..WidthCache::MAX_PER_GEN {
            cache.insert(1, format!("b{i}"), i as f32);
        }
        assert_eq!(cache.get(1, "a0"), Some(0.0));
        assert_eq!(cache.get(1, "a0"), Some(0.0));
    }
}
