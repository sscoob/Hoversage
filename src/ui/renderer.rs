use crate::config::{AppConfig, PercentDisplay, ThemeMode};
use crate::types::{
    format_reset_countdown, format_tokens, ProviderId, ProviderSnapshot, ProviderStatus,
    UsageReport,
};
use crate::ui::theme::Palette;
use chrono::Utc;
use std::cell::RefCell;
use std::collections::HashMap;
use std::time::Instant;
use windows::core::w;
use windows::Foundation::Numerics::Matrix3x2;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_IGNORE, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_BEGIN_HOLLOW,
    D2D1_FIGURE_END_CLOSED, D2D1_FIGURE_END_OPEN, D2D1_PIXEL_FORMAT, D2D_POINT_2F, D2D_RECT_F,
    D2D_SIZE_F,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1DCRenderTarget, ID2D1Factory, ID2D1SolidColorBrush,
    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_LARGE,
    D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_DEFAULT, D2D1_ROUNDED_RECT,
    D2D1_SWEEP_DIRECTION_CLOCKWISE, D2D1_TEXT_ANTIALIAS_MODE_CLEARTYPE,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_MEDIUM,
    DWRITE_FONT_WEIGHT_REGULAR, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_MEASURING_MODE_NATURAL,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
    DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING,
    DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HDC, SRCCOPY,
};

pub const POPUP_WIDTH_DIP: f32 = 396.0;
pub const MIN_POPUP_HEIGHT_DIP: f32 = 240.0;
pub const MAX_POPUP_HEIGHT_DIP: f32 = 668.0;

pub const HEADER_H: f32 = 52.0;
const FOOTER_H: f32 = 38.0;
const PAD_X: f32 = 16.0;
const CARD_GAP: f32 = 10.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewMode {
    Dashboard,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UiAction {
    Refresh,
    ToggleTheme,
    ToggleSettings,
    ClosePopup,
    TogglePercentDisplay,
    CycleRefreshInterval,
    ToggleAutostart,
    ToggleShowDisconnected,
    ToggleProviderVisibility(ProviderId),
}

#[derive(Debug, Clone, Copy)]
pub struct HitZone {
    pub rect: D2D_RECT_F,
    pub action: UiAction,
}

pub struct UiState<'a> {
    pub report: &'a UsageReport,
    pub config: &'a AppConfig,
    pub view: ViewMode,
    pub is_refreshing: bool,
    pub autostart_enabled: bool,
    pub scroll_y: f32,
    pub hover_point: Option<(f32, f32)>,
    /// Seconds since the popup was shown.
    pub open_t: f32,
    /// Seconds since the popup was shown or the view switched (drives the staggered reveal).
    pub intro_t: f32,
    /// Seconds since app start (spinners, pulses, shimmer).
    pub time: f32,
}

pub struct RenderOutcome {
    pub hit_zones: Vec<HitZone>,
    pub content_height: f32,
    pub viewport_height: f32,
    /// A transition is running: repaint at full frame rate.
    pub animating: bool,
    /// Only slow ambient motion (pulses) is on screen: repaint at a lower rate.
    pub ambient: bool,
}

fn ease_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

/// Staggered entrance progress for the `idx`-th block.
fn reveal(t: f32, idx: usize) -> f32 {
    ease_out_cubic((t - idx as f32 * 0.05) / 0.32)
}

fn mix(a: D2D1_COLOR_F, b: D2D1_COLOR_F, t: f32) -> D2D1_COLOR_F {
    let t = t.clamp(0.0, 1.0);
    D2D1_COLOR_F {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: a.a + (b.a - a.a) * t,
    }
}

fn with_alpha(c: D2D1_COLOR_F, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        a: c.a * a.clamp(0.0, 1.0),
        ..c
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum HoverKey {
    Action(UiAction),
    Card(ProviderId),
    Footer,
}

struct BarAnim {
    from: f32,
    to: f32,
    start: Instant,
}

const BAR_ANIM_SECS: f32 = 0.8;
const HOVER_ANIM_SECS: f32 = 0.14;

/// Per-frame animation memory: tweened bar fills and hover fades.
#[derive(Default)]
struct AnimState {
    bars: HashMap<(ProviderId, usize), BarAnim>,
    hover: HashMap<HoverKey, f32>,
    last: Option<Instant>,
    now: Option<Instant>,
    dt: f32,
    busy: bool,
}

impl AnimState {
    fn begin(&mut self, now: Instant) {
        // Cap dt so a frame after a long idle gap doesn't skip the whole fade.
        self.dt = self
            .last
            .map_or(0.0, |l| now.duration_since(l).as_secs_f32().min(0.035));
        self.last = Some(now);
        self.now = Some(now);
        self.busy = false;
    }

    fn hover(&mut self, key: HoverKey, on: bool) -> f32 {
        let target = if on { 1.0 } else { 0.0 };
        let step = self.dt / HOVER_ANIM_SECS;
        let v = self.hover.entry(key).or_insert(0.0);
        *v = if *v < target {
            (*v + step).min(target)
        } else {
            (*v - step).max(target)
        };
        let v = *v;
        if v != target {
            self.busy = true;
        }
        v
    }

    /// Tweened bar fill in [0, 1]; starts from 0 the first time a bar is seen.
    fn bar(&mut self, key: (ProviderId, usize), target: f32) -> f32 {
        let now = self.now.unwrap_or_else(Instant::now);
        let e = self.bars.entry(key).or_insert(BarAnim {
            from: 0.0,
            to: target,
            start: now,
        });
        let progress = |e: &BarAnim| now.duration_since(e.start).as_secs_f32() / BAR_ANIM_SECS;
        if (e.to - target).abs() > 1e-4 {
            let p = progress(e);
            e.from = if p >= 1.0 {
                e.to
            } else {
                e.from + (e.to - e.from) * ease_out_cubic(p)
            };
            e.to = target;
            e.start = now;
        }
        let p = progress(e);
        let v = if p >= 1.0 {
            e.to
        } else {
            e.from + (e.to - e.from) * ease_out_cubic(p)
        };
        if p < 1.0 {
            self.busy = true;
        }
        v
    }
}

pub struct D2dRenderer {
    d2d_factory: ID2D1Factory,
    _dwrite_factory: IDWriteFactory,
    target: Option<ID2D1DCRenderTarget>,
    anim: RefCell<AnimState>,
    // Text formats
    fmt_brand: IDWriteTextFormat,
    fmt_card_title: IDWriteTextFormat,
    fmt_label: IDWriteTextFormat,
    fmt_mono_right: IDWriteTextFormat,
    fmt_pill: IDWriteTextFormat,
    fmt_small: IDWriteTextFormat,
    fmt_section: IDWriteTextFormat,
    fmt_center_muted: IDWriteTextFormat,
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
            let fmt_center_muted = make_format(
                &dwrite_factory,
                ui_font,
                DWRITE_FONT_WEIGHT_REGULAR,
                12.5,
                DWRITE_TEXT_ALIGNMENT_CENTER,
                DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
            )?;

            Ok(Self {
                d2d_factory,
                _dwrite_factory: dwrite_factory,
                target: None,
                anim: RefCell::new(AnimState::default()),
                fmt_brand,
                fmt_card_title,
                fmt_label,
                fmt_mono_right,
                fmt_pill,
                fmt_small,
                fmt_section,
                fmt_center_muted,
            })
        }
    }

    pub fn discard_target(&mut self) {
        self.target = None;
    }

    /// Replay entrance animations (bars grow from zero) next time the popup shows.
    pub fn restart_intro(&mut self) {
        *self.anim.get_mut() = AnimState::default();
    }

    fn ensure_target(&mut self, dpi: f32) -> windows::core::Result<ID2D1DCRenderTarget> {
        if self.target.is_none() {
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
        Ok(rt)
    }

    pub fn visible_providers<'a>(
        report: &'a UsageReport,
        config: &AppConfig,
    ) -> Vec<&'a ProviderSnapshot> {
        report
            .providers
            .iter()
            .filter(|p| !config.hidden_providers.contains(&p.id))
            .filter(|p| config.show_disconnected || p.status != ProviderStatus::NotDetected)
            .collect()
    }

    pub fn desired_height_dip(report: &UsageReport, config: &AppConfig, view: ViewMode) -> f32 {
        let body_h = match view {
            ViewMode::Settings => 438.0,
            ViewMode::Dashboard => {
                let visible = Self::visible_providers(report, config);
                if visible.is_empty() {
                    160.0
                } else {
                    let mut h = 10.0;
                    for (idx, p) in visible.iter().enumerate() {
                        if idx > 0 {
                            h += CARD_GAP;
                        }
                        h += card_height(p);
                    }
                    h + 12.0
                }
            }
        };
        (HEADER_H + body_h + FOOTER_H).clamp(MIN_POPUP_HEIGHT_DIP, MAX_POPUP_HEIGHT_DIP)
    }

    pub fn render(
        &mut self,
        target_hdc: HDC,
        phys_w: u32,
        phys_h: u32,
        dpi: f32,
        state: &UiState<'_>,
    ) -> windows::core::Result<RenderOutcome> {
        let rt = self.ensure_target(dpi)?;
        let pal = Palette::for_mode(state.config.theme);
        self.anim.borrow_mut().begin(Instant::now());

        let w = (phys_w as f32) * 96.0 / dpi;
        let h = (phys_h as f32) * 96.0 / dpi;

        let mut hit_zones: Vec<HitZone> = Vec::with_capacity(24);
        let content_height: f32;
        let viewport_height = (h - HEADER_H - FOOTER_H).max(40.0);

        unsafe {
            let mem_dc = CreateCompatibleDC(target_hdc);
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
            let dib = CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0)?;
            let old_obj = SelectObject(mem_dc, dib);

            let bind_rect = RECT {
                left: 0,
                top: 0,
                right: phys_w as i32,
                bottom: phys_h as i32,
            };
            rt.BindDC(mem_dc, &bind_rect)?;

            rt.BeginDraw();
            rt.Clear(Some(&pal.bg));

            // Subtle outer 1px border frame
            let border_brush = rt.CreateSolidColorBrush(&pal.border, None)?;
            let frame_rect = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: 0.5,
                    top: 0.5,
                    right: w - 0.5,
                    bottom: h - 0.5,
                },
                radiusX: 10.0,
                radiusY: 10.0,
            };
            rt.DrawRoundedRectangle(&frame_rect, &border_brush, 1.0, None);

            // Header
            self.draw_header(&rt, &pal, w, state, &mut hit_zones)?;

            // Header divider
            rt.DrawLine(
                D2D_POINT_2F {
                    x: 0.0,
                    y: HEADER_H,
                },
                D2D_POINT_2F { x: w, y: HEADER_H },
                &border_brush,
                1.0,
                None,
            );

            // Scrollable body with clip
            let body_clip = D2D_RECT_F {
                left: 1.0,
                top: HEADER_H + 1.0,
                right: w - 1.0,
                bottom: h - FOOTER_H - 1.0,
            };
            rt.PushAxisAlignedClip(&body_clip, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);

            let body_zones_from = hit_zones.len();
            content_height = match state.view {
                ViewMode::Dashboard => self.draw_dashboard(&rt, &pal, w, state, &mut hit_zones)?,
                ViewMode::Settings => self.draw_settings(&rt, &pal, w, state, &mut hit_zones)?,
            };

            // Minimal scrollbar indicator if content overflows
            if content_height > viewport_height + 2.0 {
                let sb_brush = rt.CreateSolidColorBrush(&pal.scrollbar, None)?;
                let ratio = (viewport_height / content_height).clamp(0.15, 1.0);
                let thumb_h = (viewport_height - 12.0) * ratio;
                let max_scroll = (content_height - viewport_height).max(1.0);
                let frac = (state.scroll_y / max_scroll).clamp(0.0, 1.0);
                let thumb_y = HEADER_H + 6.0 + frac * ((viewport_height - 12.0) - thumb_h);
                let sb_rect = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: w - 6.0,
                        top: thumb_y,
                        right: w - 2.5,
                        bottom: thumb_y + thumb_h,
                    },
                    radiusX: 2.0,
                    radiusY: 2.0,
                };
                rt.FillRoundedRectangle(&sb_rect, &sb_brush);
            }

            rt.PopAxisAlignedClip();

            // Rows scrolled under the header/footer must not be clickable there
            let mut i = body_zones_from;
            while i < hit_zones.len() {
                let r = &mut hit_zones[i].rect;
                r.top = r.top.max(body_clip.top);
                r.bottom = r.bottom.min(body_clip.bottom);
                if r.bottom <= r.top {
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
                &border_brush,
                1.0,
                None,
            );

            // Footer
            self.draw_footer(&rt, &pal, w, h, state, &mut hit_zones)?;

            // Popup entrance: header and footer fade in from the background
            let chrome_fade = 1.0 - ease_out_cubic(state.open_t / 0.22);
            if chrome_fade > 0.0 {
                let veil = rt.CreateSolidColorBrush(&with_alpha(pal.bg, chrome_fade), None)?;
                for (top, bottom) in [(1.0, HEADER_H - 0.5), (footer_y + 0.5, h - 1.0)] {
                    rt.FillRectangle(
                        &D2D_RECT_F {
                            left: 1.0,
                            top,
                            right: w - 1.0,
                            bottom,
                        },
                        &veil,
                    );
                }
            }

            let end_res = rt.EndDraw(None, None);
            if end_res.is_ok() {
                let _ = BitBlt(
                    target_hdc,
                    0,
                    0,
                    phys_w as i32,
                    phys_h as i32,
                    mem_dc,
                    0,
                    0,
                    SRCCOPY,
                );
            } else {
                self.target = None;
            }

            SelectObject(mem_dc, old_obj);
            let _ = DeleteObject(dib);
            let _ = DeleteDC(mem_dc);

            end_res?;
        }

        let animating = self.anim.borrow().busy || state.intro_t < 0.6 || state.open_t < 0.6;
        let ambient = state.is_refreshing
            || (state.view == ViewMode::Dashboard
                && Self::visible_providers(state.report, state.config)
                    .iter()
                    .any(|p| p.status == ProviderStatus::Connected));
        Ok(RenderOutcome {
            hit_zones,
            content_height,
            viewport_height,
            animating,
            ambient,
        })
    }

    unsafe fn draw_header(
        &self,
        rt: &ID2D1DCRenderTarget,
        pal: &Palette,
        w: f32,
        state: &UiState<'_>,
        hit_zones: &mut Vec<HitZone>,
    ) -> windows::core::Result<()> {
        let text_pri = rt.CreateSolidColorBrush(&pal.text_primary, None)?;
        let text_sec = rt.CreateSolidColorBrush(&pal.text_secondary, None)?;
        let accent_brush = rt.CreateSolidColorBrush(&pal.accent, None)?;
        let accent_bg = rt.CreateSolidColorBrush(&pal.accent_bg, None)?;
        let pill_bg = rt.CreateSolidColorBrush(&pal.pill_bg, None)?;
        let btn_hover = rt.CreateSolidColorBrush(&pal.btn_hover, None)?;
        let track_brush = rt.CreateSolidColorBrush(&pal.track, None)?;

        // Brand gauge mark (mini crisp ring + sage dot)
        let cy = HEADER_H * 0.5;
        let logo_cx = PAD_X + 9.0;
        rt.DrawEllipse(
            &D2D1_ELLIPSE {
                point: D2D_POINT_2F { x: logo_cx, y: cy },
                radiusX: 7.5,
                radiusY: 7.5,
            },
            &track_brush,
            2.2,
            None,
        );
        rt.DrawEllipse(
            &D2D1_ELLIPSE {
                point: D2D_POINT_2F { x: logo_cx, y: cy },
                radiusX: 7.5,
                radiusY: 7.5,
            },
            &accent_brush,
            1.6,
            None,
        );
        rt.FillEllipse(
            &D2D1_ELLIPSE {
                point: D2D_POINT_2F { x: logo_cx, y: cy },
                radiusX: 2.5,
                radiusY: 2.5,
            },
            &text_pri,
        );

        // Brand title
        let title_rect = D2D_RECT_F {
            left: PAD_X + 24.0,
            top: 0.0,
            right: PAD_X + 120.0,
            bottom: HEADER_H,
        };
        draw_text(rt, "Hoversage", &self.fmt_brand, title_rect, &text_pri);

        // Live status pill
        let connected = state.report.connected_count();
        let pill_text = if state.is_refreshing {
            "Syncing".to_string()
        } else if connected > 0 {
            format!("{} live", connected)
        } else {
            "0 live".to_string()
        };
        let pill_w = if state.is_refreshing { 60.0 } else { 48.0 };
        let pill_rect = D2D_RECT_F {
            left: PAD_X + 104.0,
            top: cy - 10.0,
            right: PAD_X + 104.0 + pill_w,
            bottom: cy + 10.0,
        };
        rt.FillRoundedRectangle(
            &D2D1_ROUNDED_RECT {
                rect: pill_rect,
                radiusX: 10.0,
                radiusY: 10.0,
            },
            if connected > 0 && !state.is_refreshing {
                &accent_bg
            } else {
                &pill_bg
            },
        );
        draw_text(
            rt,
            &pill_text,
            &self.fmt_pill,
            pill_rect,
            if connected > 0 && !state.is_refreshing {
                &accent_brush
            } else {
                &text_sec
            },
        );

        // Right-side compact icon buttons: Refresh, Theme, Settings, Close
        let btn_size = 28.0;
        let btn_gap = 4.0;
        let buttons = [
            UiAction::Refresh,
            UiAction::ToggleTheme,
            UiAction::ToggleSettings,
            UiAction::ClosePopup,
        ];
        let total_w = (buttons.len() as f32) * btn_size + ((buttons.len() - 1) as f32) * btn_gap;
        let mut bx = w - PAD_X - total_w;
        let by = cy - btn_size * 0.5;

        for action in buttons {
            let r = D2D_RECT_F {
                left: bx,
                top: by,
                right: bx + btn_size,
                bottom: by + btn_size,
            };
            let hovered = is_hovered(state.hover_point, r);
            let hv = self
                .anim
                .borrow_mut()
                .hover(HoverKey::Action(action), hovered);
            let active_settings =
                action == UiAction::ToggleSettings && state.view == ViewMode::Settings;
            let rr = D2D1_ROUNDED_RECT {
                rect: r,
                radiusX: 7.0,
                radiusY: 7.0,
            };
            if active_settings {
                rt.FillRoundedRectangle(&rr, &accent_bg);
            } else if hv > 0.0 {
                btn_hover.SetOpacity(hv);
                rt.FillRoundedRectangle(&rr, &btn_hover);
                btn_hover.SetOpacity(1.0);
            }

            let hover_icon =
                rt.CreateSolidColorBrush(&mix(pal.text_secondary, pal.text_primary, hv), None)?;
            let icon_brush = if active_settings {
                &accent_brush
            } else {
                &hover_icon
            };

            let icx = bx + btn_size * 0.5;
            let icy = by + btn_size * 0.5;
            match action {
                UiAction::Refresh => {
                    // Spin while syncing; a quarter-turn nudge on hover otherwise
                    let angle = if state.is_refreshing {
                        state.time * 400.0
                    } else {
                        hv * 90.0
                    };
                    rt.SetTransform(&Matrix3x2::rotation(angle, icx, icy));
                    draw_refresh_icon(rt, &self.d2d_factory, icx, icy, icon_brush)?;
                    rt.SetTransform(&Matrix3x2::identity());
                }
                UiAction::ToggleTheme => {
                    draw_theme_icon(rt, icx, icy, state.config.theme, icon_brush)
                }
                UiAction::ToggleSettings => draw_sliders_icon(rt, icx, icy, icon_brush),
                UiAction::ClosePopup => draw_close_icon(rt, icx, icy, icon_brush),
                _ => {}
            }

            hit_zones.push(HitZone { rect: r, action });
            bx += btn_size + btn_gap;
        }

        Ok(())
    }

    unsafe fn draw_dashboard(
        &self,
        rt: &ID2D1DCRenderTarget,
        pal: &Palette,
        w: f32,
        state: &UiState<'_>,
        _hit_zones: &mut Vec<HitZone>,
    ) -> windows::core::Result<f32> {
        let visible = Self::visible_providers(state.report, state.config);

        if visible.is_empty() && state.is_refreshing {
            // Pulsing skeleton card while the first sync runs
            let pulse = 0.55 + 0.45 * (state.time * 4.0).sin().abs();
            let card = rt.CreateSolidColorBrush(&pal.card, None)?;
            let border = rt.CreateSolidColorBrush(&pal.border, None)?;
            let ghost = rt.CreateSolidColorBrush(&with_alpha(pal.track, pulse), None)?;
            let text_muted = rt.CreateSolidColorBrush(&pal.text_muted, None)?;
            let top = HEADER_H + 10.0;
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
            rt.FillRoundedRectangle(&rr, &card);
            rt.DrawRoundedRectangle(&rr, &border, 1.0, None);
            for (y, width) in [(14.0, 0.38), (44.0, 1.0), (70.0, 0.7)] {
                let full = w - PAD_X * 2.0 - 26.0;
                rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: PAD_X + 13.0,
                            top: top + y,
                            right: PAD_X + 13.0 + full * width,
                            bottom: top + y + if y < 20.0 { 12.0 } else { 6.0 },
                        },
                        radiusX: 3.0,
                        radiusY: 3.0,
                    },
                    &ghost,
                );
            }
            draw_text(
                rt,
                "Checking connected AI subscriptions...",
                &self.fmt_center_muted,
                D2D_RECT_F {
                    left: PAD_X,
                    top: top + 110.0,
                    right: w - PAD_X,
                    bottom: top + 130.0,
                },
                &text_muted,
            );
            return Ok(160.0);
        }

        if visible.is_empty() {
            let text_pri = rt.CreateSolidColorBrush(&pal.text_primary, None)?;
            let text_muted = rt.CreateSolidColorBrush(&pal.text_muted, None)?;
            let msg = if state.is_refreshing {
                "Checking connected AI subscriptions..."
            } else {
                "No AI subscriptions detected yet.\nSign into Claude Code, Codex, Antigravity, or gh CLI."
            };
            let title_r = D2D_RECT_F {
                left: PAD_X,
                top: HEADER_H + 46.0,
                right: w - PAD_X,
                bottom: HEADER_H + 72.0,
            };
            draw_text(
                rt,
                if state.is_refreshing {
                    "Syncing..."
                } else {
                    "Nothing connected"
                },
                &self.fmt_brand,
                title_r,
                &text_pri,
            );
            let sub_r = D2D_RECT_F {
                left: PAD_X + 12.0,
                top: HEADER_H + 76.0,
                right: w - PAD_X - 12.0,
                bottom: HEADER_H + 140.0,
            };
            draw_text(rt, msg, &self.fmt_center_muted, sub_r, &text_muted);
            return Ok(160.0);
        }

        let card_brush = rt.CreateSolidColorBrush(&pal.card, None)?;
        let border_brush = rt.CreateSolidColorBrush(&pal.border, None)?;
        let track_brush = rt.CreateSolidColorBrush(&pal.track, None)?;
        let pill_bg = rt.CreateSolidColorBrush(&pal.pill_bg, None)?;
        let text_pri = rt.CreateSolidColorBrush(&pal.text_primary, None)?;
        let text_sec = rt.CreateSolidColorBrush(&pal.text_secondary, None)?;
        let text_muted = rt.CreateSolidColorBrush(&pal.text_muted, None)?;
        let accent_brush = rt.CreateSolidColorBrush(&pal.accent, None)?;
        let accent_bg = rt.CreateSolidColorBrush(&pal.accent_bg, None)?;
        let warn_brush = rt.CreateSolidColorBrush(&pal.warn, None)?;
        let warn_bg = rt.CreateSolidColorBrush(&pal.warn_bg, None)?;
        let danger_brush = rt.CreateSolidColorBrush(&pal.danger, None)?;
        let danger_bg = rt.CreateSolidColorBrush(&pal.danger_bg, None)?;

        let now = Utc::now();
        let mut y = HEADER_H + 10.0 - state.scroll_y;
        let start_y = y;

        for (idx, provider) in visible.iter().enumerate() {
            if idx > 0 {
                y += CARD_GAP;
            }
            let ch = card_height(provider);
            let shown = reveal(state.intro_t, idx);
            let top = y + (1.0 - shown) * 14.0;
            let card_rect = D2D_RECT_F {
                left: PAD_X,
                top,
                right: w - PAD_X,
                bottom: top + ch,
            };

            let rr = D2D1_ROUNDED_RECT {
                rect: card_rect,
                radiusX: 11.0,
                radiusY: 11.0,
            };
            let hv = self.anim.borrow_mut().hover(
                HoverKey::Card(provider.id),
                is_hovered(state.hover_point, card_rect),
            );
            rt.FillRoundedRectangle(&rr, &card_brush);
            if hv > 0.0 {
                let edge = rt.CreateSolidColorBrush(
                    &mix(pal.border, with_alpha(pal.accent, 0.55), hv),
                    None,
                )?;
                rt.DrawRoundedRectangle(&rr, &edge, 1.0, None);
            } else {
                rt.DrawRoundedRectangle(&rr, &border_brush, 1.0, None);
            }

            let inner_l = card_rect.left + 13.0;
            let inner_r = card_rect.right - 13.0;

            // Card header row
            let hdr_top = top + 10.0;
            let hdr_bot = hdr_top + 22.0;

            // Small status dot
            let dot_brush = match provider.status {
                ProviderStatus::Connected => &accent_brush,
                ProviderStatus::RateLimited | ProviderStatus::Error => &danger_brush,
                ProviderStatus::Stale => &warn_brush,
                ProviderStatus::NotDetected => &text_muted,
            };
            let dot_center = D2D_POINT_2F {
                x: inner_l + 3.5,
                y: (hdr_top + hdr_bot) * 0.5,
            };
            if provider.status == ProviderStatus::Connected {
                // Live heartbeat: a ring expands and fades every 2.4s (staggered per card)
                let phase = ((state.time + idx as f32 * 0.6) / 2.4).fract();
                let halo =
                    rt.CreateSolidColorBrush(&with_alpha(pal.accent, 0.5 * (1.0 - phase)), None)?;
                let r = 3.2 + 5.5 * ease_out_cubic(phase);
                rt.DrawEllipse(
                    &D2D1_ELLIPSE {
                        point: dot_center,
                        radiusX: r,
                        radiusY: r,
                    },
                    &halo,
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

            // Provider name (measure exact DirectWrite width so plan pill sits cleanly 8px away)
            let name_left = inner_l + 13.0;
            let name_w =
                measure_text_width(&self._dwrite_factory, &provider.name, &self.fmt_card_title)
                    .clamp(20.0, 175.0);
            draw_text(
                rt,
                &provider.name,
                &self.fmt_card_title,
                D2D_RECT_F {
                    left: name_left,
                    top: hdr_top,
                    right: (name_left + name_w + 4.0).min(inner_r - 70.0),
                    bottom: hdr_bot,
                },
                &text_pri,
            );

            // Plan pill next to name
            if let Some(plan) = &provider.plan {
                let px = name_left + name_w + 8.0;
                let pw = (measure_text_width(&self._dwrite_factory, plan, &self.fmt_pill) + 14.0)
                    .clamp(32.0, 78.0);
                if px + pw < inner_r - 58.0 {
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
                        &pill_bg,
                    );
                    draw_text(rt, plan, &self.fmt_pill, pr, &text_sec);
                }
            }

            // Right header badge (status or credits)
            let right_pill: Option<(String, &ID2D1SolidColorBrush, &ID2D1SolidColorBrush)> =
                match provider.status {
                    ProviderStatus::RateLimited => {
                        Some(("Limit hit".to_string(), &danger_bg, &danger_brush))
                    }
                    // Cached balance stays visible, tinted as cached.
                    ProviderStatus::Stale => Some((
                        provider
                            .badge
                            .clone()
                            .unwrap_or_else(|| "Cached".to_string()),
                        &warn_bg,
                        &warn_brush,
                    )),
                    ProviderStatus::Error => Some(("Error".to_string(), &danger_bg, &danger_brush)),
                    ProviderStatus::NotDetected => {
                        Some(("Offline".to_string(), &pill_bg, &text_muted))
                    }
                    ProviderStatus::Connected => provider
                        .badge
                        .as_ref()
                        .map(|b| (b.clone(), &accent_bg, &accent_brush)),
                };

            if let Some((btext, bg_b, fg_b)) = right_pill {
                let bw = (btext.len() as f32 * 6.2 + 16.0).clamp(48.0, 128.0);
                let br = D2D_RECT_F {
                    left: inner_r - bw,
                    top: hdr_top + 2.0,
                    right: inner_r,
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
                draw_text(rt, &btext, &self.fmt_pill, br, fg_b);
            }

            // Usage bars
            let mut row_y = hdr_bot + 9.0;
            for (bar_idx, bar) in provider.bars.iter().enumerate() {
                let label_text = match &bar.detail {
                    Some(detail) if bar.resets_at.is_some() => {
                        format!("{} · {}", bar.label, detail)
                    }
                    _ => bar.label.clone(),
                };
                let label_rect = D2D_RECT_F {
                    left: inner_l,
                    top: row_y,
                    right: inner_l + 205.0,
                    bottom: row_y + 16.0,
                };
                draw_text(rt, &label_text, &self.fmt_label, label_rect, &text_sec);

                // Right-aligned tabular percentage + reset / detail.
                // Fill and number tween together, so values count up/down smoothly.
                let target_pct = match state.config.percent_display {
                    PercentDisplay::Used => bar.used_percent,
                    PercentDisplay::Remaining => bar.remaining_percent(),
                };
                let fill_frac = self.anim.borrow_mut().bar(
                    (provider.id, bar_idx),
                    (target_pct / 100.0).clamp(0.0, 1.0) as f32,
                );
                let pct_val = fill_frac as f64 * 100.0;
                let pct_str = if state.config.percent_display == PercentDisplay::Used {
                    format!("{:.0}%", pct_val.round())
                } else {
                    format!("{:.0}% left", pct_val.round())
                };
                let meta_str = if let Some(resets) = bar.resets_at {
                    format!("{} · {}", pct_str, format_reset_countdown(resets, now))
                } else if let Some(detail) = &bar.detail {
                    format!("{} · {}", pct_str, detail)
                } else {
                    pct_str
                };

                let val_rect = D2D_RECT_F {
                    left: inner_l + 140.0,
                    top: row_y,
                    right: inner_r,
                    bottom: row_y + 16.0,
                };
                draw_text(rt, &meta_str, &self.fmt_mono_right, val_rect, &text_pri);

                // 6px rounded progress track + fill
                let bar_top = row_y + 21.0;
                let bar_bot = bar_top + 6.0;
                let track_rect = D2D_RECT_F {
                    left: inner_l,
                    top: bar_top,
                    right: inner_r,
                    bottom: bar_bot,
                };
                rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: track_rect,
                        radiusX: 3.0,
                        radiusY: 3.0,
                    },
                    &track_brush,
                );

                if fill_frac > 0.005 {
                    let full_w = inner_r - inner_l;
                    let fill_w = (full_w * fill_frac).max(6.0);
                    let fill_color = pal.bar_color(bar.used_percent);
                    let fill_brush = rt.CreateSolidColorBrush(&fill_color, None)?;
                    let fill_rect = D2D_RECT_F {
                        left: inner_l,
                        top: bar_top,
                        right: (inner_l + fill_w).min(inner_r),
                        bottom: bar_bot,
                    };
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: fill_rect,
                            radiusX: 3.0,
                            radiusY: 3.0,
                        },
                        &fill_brush,
                    );
                    if state.is_refreshing {
                        // Light sweep across the fill while syncing
                        let sweep = ((state.time * 0.8 + bar_idx as f32 * 0.15).fract() * 1.4
                            - 0.2)
                            * full_w;
                        let shine = rt.CreateSolidColorBrush(
                            &D2D1_COLOR_F {
                                r: 1.0,
                                g: 1.0,
                                b: 1.0,
                                a: 0.35,
                            },
                            None,
                        )?;
                        rt.PushAxisAlignedClip(&fill_rect, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                        rt.FillRectangle(
                            &D2D_RECT_F {
                                left: inner_l + sweep,
                                top: bar_top,
                                right: inner_l + sweep + 36.0,
                                bottom: bar_bot,
                            },
                            &shine,
                        );
                        rt.PopAxisAlignedClip();
                    }
                }

                row_y += 35.0;
            }

            // Optional micro footer (local token telemetry or short note)
            if let Some(foot_text) = card_footer_text(provider) {
                let foot_r = D2D_RECT_F {
                    left: inner_l,
                    top: row_y + 1.0,
                    right: inner_r,
                    bottom: row_y + 17.0,
                };
                draw_text(rt, &foot_text, &self.fmt_small, foot_r, &text_muted);
            }

            // Entrance: card fades in from the background while sliding up
            if shown < 1.0 {
                let veil = rt.CreateSolidColorBrush(&with_alpha(pal.bg, 1.0 - shown), None)?;
                rt.FillRectangle(
                    &D2D_RECT_F {
                        left: card_rect.left - 2.0,
                        top: card_rect.top - 2.0,
                        right: card_rect.right + 2.0,
                        bottom: card_rect.bottom + 2.0,
                    },
                    &veil,
                );
            }

            y += ch;
        }

        Ok((y - start_y) + 22.0)
    }

    unsafe fn draw_settings(
        &self,
        rt: &ID2D1DCRenderTarget,
        pal: &Palette,
        w: f32,
        state: &UiState<'_>,
        hit_zones: &mut Vec<HitZone>,
    ) -> windows::core::Result<f32> {
        let card_brush = rt.CreateSolidColorBrush(&pal.card, None)?;
        let border_brush = rt.CreateSolidColorBrush(&pal.border, None)?;
        let pill_bg = rt.CreateSolidColorBrush(&pal.pill_bg, None)?;
        let btn_hover = rt.CreateSolidColorBrush(&pal.btn_hover, None)?;
        let text_pri = rt.CreateSolidColorBrush(&pal.text_primary, None)?;
        let text_sec = rt.CreateSolidColorBrush(&pal.text_secondary, None)?;
        let text_muted = rt.CreateSolidColorBrush(&pal.text_muted, None)?;
        let accent_brush = rt.CreateSolidColorBrush(&pal.accent, None)?;
        let accent_bg = rt.CreateSolidColorBrush(&pal.accent_bg, None)?;

        let mut y = HEADER_H + 12.0 - state.scroll_y;
        let start_y = y;
        let shown0 = reveal(state.intro_t, 0);
        let off0 = (1.0 - shown0) * 12.0;
        y += off0;
        let sec0_top = y;

        // Section: PREFERENCES
        draw_text(
            rt,
            "PREFERENCES",
            &self.fmt_section,
            D2D_RECT_F {
                left: PAD_X + 2.0,
                top: y,
                right: w - PAD_X,
                bottom: y + 16.0,
            },
            &text_muted,
        );
        y += 22.0;

        let prefs: [(&str, String, bool, UiAction); 5] = [
            (
                "Appearance",
                match state.config.theme {
                    ThemeMode::Dark => "Dark".to_string(),
                    ThemeMode::Light => "Light".to_string(),
                },
                false,
                UiAction::ToggleTheme,
            ),
            (
                "Bar Display",
                match state.config.percent_display {
                    PercentDisplay::Used => "% Used".to_string(),
                    PercentDisplay::Remaining => "% Remaining".to_string(),
                },
                false,
                UiAction::TogglePercentDisplay,
            ),
            (
                "Auto-Refresh",
                format!("Every {}", state.config.refresh_label()),
                false,
                UiAction::CycleRefreshInterval,
            ),
            (
                "Start with Windows",
                if state.autostart_enabled {
                    "On".to_string()
                } else {
                    "Off".to_string()
                },
                state.autostart_enabled,
                UiAction::ToggleAutostart,
            ),
            (
                "Show Offline Providers",
                if state.config.show_disconnected {
                    "On".to_string()
                } else {
                    "Off".to_string()
                },
                state.config.show_disconnected,
                UiAction::ToggleShowDisconnected,
            ),
        ];

        let box_h = prefs.len() as f32 * 36.0;
        let box_rect = D2D_RECT_F {
            left: PAD_X,
            top: y,
            right: w - PAD_X,
            bottom: y + box_h,
        };
        let rr = D2D1_ROUNDED_RECT {
            rect: box_rect,
            radiusX: 11.0,
            radiusY: 11.0,
        };
        rt.FillRoundedRectangle(&rr, &card_brush);
        rt.DrawRoundedRectangle(&rr, &border_brush, 1.0, None);

        for (i, (label, value, is_on, action)) in prefs.into_iter().enumerate() {
            let ry = y + i as f32 * 36.0;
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
                    &border_brush,
                    1.0,
                    None,
                );
            }
            let row_rect = D2D_RECT_F {
                left: PAD_X + 1.0,
                top: ry + 1.0,
                right: w - PAD_X - 1.0,
                bottom: ry + 35.0,
            };
            let hv = self.anim.borrow_mut().hover(
                HoverKey::Action(action),
                is_hovered(state.hover_point, row_rect),
            );
            if hv > 0.0 {
                btn_hover.SetOpacity(hv);
                rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: row_rect,
                        radiusX: 8.0,
                        radiusY: 8.0,
                    },
                    &btn_hover,
                );
                btn_hover.SetOpacity(1.0);
            }
            draw_text(
                rt,
                label,
                &self.fmt_label,
                D2D_RECT_F {
                    left: PAD_X + 13.0,
                    top: ry,
                    right: w - PAD_X - 110.0,
                    bottom: ry + 36.0,
                },
                &text_pri,
            );
            let pw = (value.len() as f32 * 6.8 + 18.0).clamp(48.0, 102.0);
            let pr = D2D_RECT_F {
                left: w - PAD_X - 12.0 - pw,
                top: ry + 7.0,
                right: w - PAD_X - 12.0,
                bottom: ry + 29.0,
            };
            rt.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: pr,
                    radiusX: 6.0,
                    radiusY: 6.0,
                },
                if is_on { &accent_bg } else { &pill_bg },
            );
            draw_text(
                rt,
                &value,
                &self.fmt_pill,
                pr,
                if is_on { &accent_brush } else { &text_sec },
            );
            hit_zones.push(HitZone {
                rect: row_rect,
                action,
            });
        }

        veil_section(rt, pal, w, sec0_top, y + box_h, shown0)?;
        y += box_h + 14.0 - off0;
        let shown1 = reveal(state.intro_t, 1);
        let off1 = (1.0 - shown1) * 12.0;
        y += off1;
        let sec1_top = y;

        // Section: PROVIDERS
        draw_text(
            rt,
            "PROVIDERS",
            &self.fmt_section,
            D2D_RECT_F {
                left: PAD_X + 2.0,
                top: y,
                right: w - PAD_X,
                bottom: y + 16.0,
            },
            &text_muted,
        );
        y += 22.0;

        let all_ids = ProviderId::all();
        let pbox_h = all_ids.len() as f32 * 34.0;
        let pbox_rect = D2D_RECT_F {
            left: PAD_X,
            top: y,
            right: w - PAD_X,
            bottom: y + pbox_h,
        };
        let prr = D2D1_ROUNDED_RECT {
            rect: pbox_rect,
            radiusX: 11.0,
            radiusY: 11.0,
        };
        rt.FillRoundedRectangle(&prr, &card_brush);
        rt.DrawRoundedRectangle(&prr, &border_brush, 1.0, None);

        for (i, pid) in all_ids.iter().enumerate() {
            let ry = y + i as f32 * 34.0;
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
                    &border_brush,
                    1.0,
                    None,
                );
            }
            let row_rect = D2D_RECT_F {
                left: PAD_X + 1.0,
                top: ry + 1.0,
                right: w - PAD_X - 1.0,
                bottom: ry + 33.0,
            };
            let hv = self.anim.borrow_mut().hover(
                HoverKey::Action(UiAction::ToggleProviderVisibility(*pid)),
                is_hovered(state.hover_point, row_rect),
            );
            if hv > 0.0 {
                btn_hover.SetOpacity(hv);
                rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: row_rect,
                        radiusX: 8.0,
                        radiusY: 8.0,
                    },
                    &btn_hover,
                );
                btn_hover.SetOpacity(1.0);
            }
            let shown = !state.config.hidden_providers.contains(pid);
            draw_text(
                rt,
                pid.display_name(),
                &self.fmt_label,
                D2D_RECT_F {
                    left: PAD_X + 13.0,
                    top: ry,
                    right: w - PAD_X - 90.0,
                    bottom: ry + 34.0,
                },
                if shown { &text_pri } else { &text_muted },
            );
            let pill_r = D2D_RECT_F {
                left: w - PAD_X - 66.0,
                top: ry + 6.5,
                right: w - PAD_X - 12.0,
                bottom: ry + 27.5,
            };
            rt.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: pill_r,
                    radiusX: 6.0,
                    radiusY: 6.0,
                },
                if shown { &accent_bg } else { &pill_bg },
            );
            draw_text(
                rt,
                if shown { "Shown" } else { "Hidden" },
                &self.fmt_pill,
                pill_r,
                if shown { &accent_brush } else { &text_muted },
            );
            hit_zones.push(HitZone {
                rect: row_rect,
                action: UiAction::ToggleProviderVisibility(*pid),
            });
        }

        veil_section(rt, pal, w, sec1_top, y + pbox_h, shown1)?;
        y += pbox_h + 16.0 - off1;
        Ok((y - start_y) + 12.0)
    }

    unsafe fn draw_footer(
        &self,
        rt: &ID2D1DCRenderTarget,
        pal: &Palette,
        w: f32,
        h: f32,
        state: &UiState<'_>,
        hit_zones: &mut Vec<HitZone>,
    ) -> windows::core::Result<()> {
        let fy = h - FOOTER_H;
        let text_muted = rt.CreateSolidColorBrush(&pal.text_muted, None)?;
        let text_sec = rt.CreateSolidColorBrush(&pal.text_secondary, None)?;

        let left_text = match state.view {
            ViewMode::Settings => {
                format!("Hoversage v{} · Local only", env!("CARGO_PKG_VERSION"))
            }
            ViewMode::Dashboard => {
                if state.is_refreshing {
                    "Refreshing usage...".to_string()
                } else {
                    let ago = (Utc::now() - state.report.updated_at).num_seconds().max(0);
                    let ago_str = if ago < 15 {
                        "just now".to_string()
                    } else if ago < 60 {
                        format!("{}s ago", ago)
                    } else {
                        format!("{}m ago", ago / 60)
                    };
                    format!(
                        "Synced {} · Every {}",
                        ago_str,
                        state.config.refresh_label()
                    )
                }
            }
        };

        draw_text(
            rt,
            &left_text,
            &self.fmt_small,
            D2D_RECT_F {
                left: PAD_X,
                top: fy,
                right: w - PAD_X - 90.0,
                bottom: h,
            },
            &text_muted,
        );

        let (btn_label, btn_action) = match state.view {
            ViewMode::Settings => ("Done", UiAction::ToggleSettings),
            ViewMode::Dashboard => (
                match state.config.percent_display {
                    PercentDisplay::Used => "% Used",
                    PercentDisplay::Remaining => "% Left",
                },
                UiAction::TogglePercentDisplay,
            ),
        };

        let bw = 62.0;
        let br = D2D_RECT_F {
            left: w - PAD_X - bw,
            top: fy + 8.0,
            right: w - PAD_X,
            bottom: h - 8.0,
        };
        let hv = self
            .anim
            .borrow_mut()
            .hover(HoverKey::Footer, is_hovered(state.hover_point, br));
        let fill = rt.CreateSolidColorBrush(&mix(pal.pill_bg, pal.btn_hover, hv), None)?;
        rt.FillRoundedRectangle(
            &D2D1_ROUNDED_RECT {
                rect: br,
                radiusX: 6.0,
                radiusY: 6.0,
            },
            &fill,
        );
        draw_text(rt, btn_label, &self.fmt_pill, br, &text_sec);
        hit_zones.push(HitZone {
            rect: br,
            action: btn_action,
        });

        Ok(())
    }
}

/// Fade a settings section in from the background (no-op once fully shown).
unsafe fn veil_section(
    rt: &ID2D1DCRenderTarget,
    pal: &Palette,
    w: f32,
    top: f32,
    bottom: f32,
    shown: f32,
) -> windows::core::Result<()> {
    if shown < 1.0 {
        let veil = rt.CreateSolidColorBrush(&with_alpha(pal.bg, 1.0 - shown), None)?;
        rt.FillRectangle(
            &D2D_RECT_F {
                left: 1.0,
                top: top - 2.0,
                right: w - 1.0,
                bottom: bottom + 2.0,
            },
            &veil,
        );
    }
    Ok(())
}

fn card_footer_text(p: &ProviderSnapshot) -> Option<String> {
    if p.status == ProviderStatus::Error {
        return p.note.clone();
    }
    if let Some(tok) = &p.local_tokens {
        if tok.today_tokens > 0 || tok.week_tokens > 0 {
            return Some(format!(
                "Today {} tok · 7d {} tok",
                format_tokens(tok.today_tokens),
                format_tokens(tok.week_tokens)
            ));
        }
    }
    p.note.clone()
}

fn card_height(p: &ProviderSnapshot) -> f32 {
    let header_h = 34.0;
    let bars_h = (p.bars.len() as f32) * 35.0;
    let foot_h = if card_footer_text(p).is_some() {
        20.0
    } else {
        0.0
    };
    let bottom_pad = if p.bars.is_empty() && foot_h == 0.0 {
        10.0
    } else {
        11.0
    };
    header_h + bars_h + foot_h + bottom_pad
}

fn is_hovered(pt: Option<(f32, f32)>, r: D2D_RECT_F) -> bool {
    match pt {
        Some((x, y)) => x >= r.left && x <= r.right && y >= r.top && y <= r.bottom,
        None => false,
    }
}

unsafe fn measure_text_width(dw: &IDWriteFactory, text: &str, fmt: &IDWriteTextFormat) -> f32 {
    let wide: Vec<u16> = text.encode_utf16().collect();
    if let Ok(layout) = dw.CreateTextLayout(&wide, fmt, 1000.0, 40.0) {
        let mut metrics = Default::default();
        if layout.GetMetrics(&mut metrics).is_ok() {
            return metrics.widthIncludingTrailingWhitespace;
        }
    }
    text.len() as f32 * 7.2
}

unsafe fn draw_text(
    rt: &ID2D1DCRenderTarget,
    text: &str,
    fmt: &IDWriteTextFormat,
    rect: D2D_RECT_F,
    brush: &ID2D1SolidColorBrush,
) {
    let wide: Vec<u16> = text.encode_utf16().collect();
    rt.DrawText(
        &wide,
        fmt,
        &rect,
        brush,
        D2D1_DRAW_TEXT_OPTIONS_CLIP,
        DWRITE_MEASURING_MODE_NATURAL,
    );
}

unsafe fn draw_refresh_icon(
    rt: &ID2D1DCRenderTarget,
    factory: &ID2D1Factory,
    cx: f32,
    cy: f32,
    brush: &ID2D1SolidColorBrush,
) -> windows::core::Result<()> {
    // Circular arrow: a 300° clockwise arc ending at the top, with an arrowhead pointing right
    let r = 5.5;
    let start = (-30.0f32).to_radians();
    let ring = factory.CreatePathGeometry()?;
    let sink = ring.Open()?;
    sink.BeginFigure(
        D2D_POINT_2F {
            x: cx + r * start.cos(),
            y: cy + r * start.sin(),
        },
        D2D1_FIGURE_BEGIN_HOLLOW,
    );
    sink.AddArc(&D2D1_ARC_SEGMENT {
        point: D2D_POINT_2F { x: cx, y: cy - r },
        size: D2D_SIZE_F {
            width: r,
            height: r,
        },
        rotationAngle: 0.0,
        sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
        arcSize: D2D1_ARC_SIZE_LARGE,
    });
    sink.EndFigure(D2D1_FIGURE_END_OPEN);
    sink.Close()?;
    rt.DrawGeometry(&ring, brush, 1.5, None);

    let head = factory.CreatePathGeometry()?;
    let sink = head.Open()?;
    sink.BeginFigure(
        D2D_POINT_2F {
            x: cx + 3.0,
            y: cy - r,
        },
        D2D1_FIGURE_BEGIN_FILLED,
    );
    sink.AddLine(D2D_POINT_2F {
        x: cx - 0.6,
        y: cy - r - 3.0,
    });
    sink.AddLine(D2D_POINT_2F {
        x: cx - 0.6,
        y: cy - r + 3.0,
    });
    sink.EndFigure(D2D1_FIGURE_END_CLOSED);
    sink.Close()?;
    rt.FillGeometry(&head, brush, None);
    Ok(())
}

unsafe fn draw_theme_icon(
    rt: &ID2D1DCRenderTarget,
    cx: f32,
    cy: f32,
    mode: ThemeMode,
    brush: &ID2D1SolidColorBrush,
) {
    match mode {
        ThemeMode::Dark => {
            // Minimal Sun (click to switch to Light)
            rt.DrawEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: cx, y: cy },
                    radiusX: 3.4,
                    radiusY: 3.4,
                },
                brush,
                1.4,
                None,
            );
            for i in 0..8 {
                let a = (i as f32) * std::f32::consts::FRAC_PI_4;
                let (s, c) = a.sin_cos();
                rt.DrawLine(
                    D2D_POINT_2F {
                        x: cx + c * 5.2,
                        y: cy + s * 5.2,
                    },
                    D2D_POINT_2F {
                        x: cx + c * 7.0,
                        y: cy + s * 7.0,
                    },
                    brush,
                    1.3,
                    None,
                );
            }
        }
        ThemeMode::Light => {
            // Minimal Moon circle
            rt.DrawEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: cx, y: cy },
                    radiusX: 5.2,
                    radiusY: 5.2,
                },
                brush,
                1.5,
                None,
            );
            rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F {
                        x: cx - 1.5,
                        y: cy + 0.5,
                    },
                    radiusX: 2.2,
                    radiusY: 2.2,
                },
                brush,
            );
        }
    }
}

unsafe fn draw_sliders_icon(
    rt: &ID2D1DCRenderTarget,
    cx: f32,
    cy: f32,
    brush: &ID2D1SolidColorBrush,
) {
    let rows = [(-4.0f32, -2.0f32), (0.0, 2.5), (4.0, -1.0)];
    for (dy, knob_dx) in rows {
        rt.DrawLine(
            D2D_POINT_2F {
                x: cx - 6.0,
                y: cy + dy,
            },
            D2D_POINT_2F {
                x: cx + 6.0,
                y: cy + dy,
            },
            brush,
            1.3,
            None,
        );
        rt.FillEllipse(
            &D2D1_ELLIPSE {
                point: D2D_POINT_2F {
                    x: cx + knob_dx,
                    y: cy + dy,
                },
                radiusX: 1.9,
                radiusY: 1.9,
            },
            brush,
        );
    }
}

unsafe fn draw_close_icon(
    rt: &ID2D1DCRenderTarget,
    cx: f32,
    cy: f32,
    brush: &ID2D1SolidColorBrush,
) {
    let d = 4.5;
    rt.DrawLine(
        D2D_POINT_2F {
            x: cx - d,
            y: cy - d,
        },
        D2D_POINT_2F {
            x: cx + d,
            y: cy + d,
        },
        brush,
        1.5,
        None,
    );
    rt.DrawLine(
        D2D_POINT_2F {
            x: cx + d,
            y: cy - d,
        },
        D2D_POINT_2F {
            x: cx - d,
            y: cy + d,
        },
        brush,
        1.5,
        None,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bars_tween_from_zero_and_settle() {
        let mut a = AnimState::default();
        let t0 = Instant::now();
        a.begin(t0);
        let key = (ProviderId::Claude, 0);
        assert_eq!(a.bar(key, 0.6), 0.0);
        assert!(a.busy);
        a.begin(t0 + std::time::Duration::from_millis(400));
        let mid = a.bar(key, 0.6);
        assert!(mid > 0.0 && mid < 0.6);
        a.begin(t0 + std::time::Duration::from_secs(1));
        assert_eq!(a.bar(key, 0.6), 0.6);
        assert!(!a.busy);
        // Retarget starts from the current value, not from zero
        a.begin(t0 + std::time::Duration::from_millis(1100));
        assert_eq!(a.bar(key, 0.2), 0.6);
    }

    #[test]
    fn hover_fades_in_and_out() {
        let mut a = AnimState::default();
        let t0 = Instant::now();
        a.begin(t0);
        let key = HoverKey::Footer;
        assert_eq!(a.hover(key, true), 0.0);
        let mut v = 0.0;
        for i in 1..=10 {
            a.begin(t0 + std::time::Duration::from_millis(16 * i));
            v = a.hover(key, true);
        }
        assert_eq!(v, 1.0);
        a.begin(t0 + std::time::Duration::from_millis(176));
        assert!(a.hover(key, false) < 1.0);
    }
}
