use crate::autostart;
use crate::config::{AppConfig, PercentDisplay, ThemeMode};
use crate::icon::{create_tray_icon, fill_for, IconFrame};
use crate::providers;
use crate::types::{ProviderStatus, UsageReport};
use crate::ui::renderer::{
    D2dRenderer, HitZone, UiAction, UiState, ViewMode, HEADER_H, POPUP_WIDTH_DIP,
};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{
    GetLastError, COLORREF, ERROR_ALREADY_EXISTS, HANDLE, HWND, LPARAM, LRESULT, POINT, RECT,
    WPARAM,
};
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE,
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, EndPaint, GetMonitorInfoW, InvalidateRect, MonitorFromPoint, MonitorFromWindow,
    ScreenToClient, HDC, HMONITOR, MONITORINFO, MONITOR_DEFAULTTONEAREST, PAINTSTRUCT,
};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::{
    GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_DOWN, VK_END, VK_ESCAPE, VK_HOME,
    VK_NEXT, VK_PRIOR, VK_RETURN, VK_SHIFT, VK_SPACE, VK_TAB, VK_UP,
};
use windows::Win32::UI::Shell::{
    ShellExecuteW, Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE,
    NIM_MODIFY, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyMenu,
    DestroyWindow, DispatchMessageW, FindWindowW, GetClientRect, GetCursorPos, GetMessageW,
    GetWindowLongPtrW, GetWindowRect, IsWindowVisible, KillTimer, LoadCursorW, PostMessageW,
    PostQuitMessage, RegisterClassW, RegisterWindowMessageW, SetCursor, SetForegroundWindow,
    SetTimer, SetWindowLongPtrW, SetWindowPos, ShowWindow, SystemParametersInfoW, TrackPopupMenu,
    TranslateMessage, CREATESTRUCTW, CS_DBLCLKS, CS_HREDRAW, CS_VREDRAW, GWLP_USERDATA, HICON,
    HTCAPTION, HTCLIENT, HWND_TOPMOST, IDC_ARROW, IDC_HAND, MF_CHECKED, MF_SEPARATOR, MF_STRING,
    MF_UNCHECKED, MSG, SPI_GETCLIENTAREAANIMATION, SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_HIDE,
    SW_SHOW, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RIGHTBUTTON,
    WA_INACTIVE, WM_ACTIVATE, WM_APP, WM_COMMAND, WM_CREATE, WM_DESTROY, WM_DPICHANGED,
    WM_ERASEBKGND, WM_EXITSIZEMOVE, WM_KEYDOWN, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCCREATE, WM_NCHITTEST, WM_NCLBUTTONDBLCLK, WM_NULL, WM_PAINT,
    WM_PRINTCLIENT, WM_RBUTTONUP, WM_SETCURSOR, WM_TIMER, WNDCLASSW, WS_CLIPCHILDREN,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

const CLASS_NAME: PCWSTR = w!("HoversageFlyoutWindow");
const WINDOW_TITLE: PCWSTR = w!("Hoversage");

const WM_APP_TRAY: u32 = WM_APP + 1;
const WM_APP_DATA_READY: u32 = WM_APP + 2;
const WM_APP_SHOW_POPUP: u32 = WM_APP + 3;

const TIMER_REFRESH_ID: usize = 1;
const TIMER_TICK_ID: usize = 2;
const TIMER_ANIM_ID: usize = 3;
const TIMER_ICON_ID: usize = 4;
const ICON_FRAME_MS: u32 = 40;

fn ease_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

/// Where to place the popup when sizing it.
#[derive(Clone, Copy)]
enum Place {
    /// Fresh open: the user's dragged spot, else near the tray (cursor-centered if `cursor`).
    Open { cursor: bool },
    /// Keep the current left/bottom edge; only the height changes.
    Keep,
}

const MENU_OPEN: usize = 1001;
const MENU_REFRESH: usize = 1002;
const MENU_AUTOSTART: usize = 1003;
const MENU_QUIT: usize = 1004;

pub struct RunOptions {
    pub open_on_start: bool,
    pub keep_open: bool,
    pub force_reduced_motion: bool,
}

fn is_reduced_motion(force: bool) -> bool {
    if force {
        return true;
    }
    unsafe {
        let mut enabled: i32 = 1;
        if SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some(&mut enabled as *mut i32 as *mut core::ffi::c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok()
        {
            return enabled == 0;
        }
    }
    false
}

struct MutexHandle(HANDLE);
impl Drop for MutexHandle {
    fn drop(&mut self) {
        unsafe {
            let _ = windows::Win32::Foundation::CloseHandle(self.0);
        }
    }
}

struct ComGuard;
impl Drop for ComGuard {
    fn drop(&mut self) {
        unsafe {
            CoUninitialize();
        }
    }
}

struct AppState {
    hwnd: HWND,
    renderer: D2dRenderer,
    config: AppConfig,
    report: UsageReport,
    shared_result: Arc<Mutex<Option<UsageReport>>>,
    is_refreshing: bool,
    view: ViewMode,
    autostart_enabled: bool,
    scroll_y: f32,
    content_height: f32,
    viewport_height: f32,
    hover_point: Option<(f32, f32)>,
    pressed_action: Option<UiAction>,
    focused_action: Option<UiAction>,
    hit_zones: Vec<HitZone>,
    tracking_mouse: bool,
    tray_icon: Option<HICON>,
    tray_added: bool,
    taskbar_created_msg: u32,
    last_hide_at: Option<Instant>,
    keep_open: bool,
    force_reduced_motion: bool,
    started: Instant,
    shown_at: Instant,
    intro_at: Instant,
    /// Current popup animation timer interval in ms (0 = stopped).
    anim_interval: u32,
    /// Tray gauge tween: (from, to, start).
    icon_fill: (f32, f32, Instant),
    icon_hover_at: Option<Instant>,
    icon_timer_on: bool,
}

impl AppState {
    fn dpi(&self) -> f32 {
        unsafe {
            let d = GetDpiForWindow(self.hwnd);
            if d == 0 {
                96.0
            } else {
                d as f32
            }
        }
    }

    fn sync_dwm_style(&self) {
        unsafe {
            let corner = DWMWCP_ROUND;
            let _ = DwmSetWindowAttribute(
                self.hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                &corner as *const _ as *const core::ffi::c_void,
                std::mem::size_of_val(&corner) as u32,
            );
            let dark: i32 = match self.config.theme {
                ThemeMode::Dark => 1,
                ThemeMode::Light => 0,
            };
            let _ = DwmSetWindowAttribute(
                self.hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                &dark as *const _ as *const core::ffi::c_void,
                std::mem::size_of_val(&dark) as u32,
            );
            let border_color: COLORREF = match self.config.theme {
                ThemeMode::Dark => COLORREF(0x002C2626),
                ThemeMode::Light => COLORREF(0x00E8E2E2),
            };
            let _ = DwmSetWindowAttribute(
                self.hwnd,
                DWMWA_BORDER_COLOR,
                &border_color as *const _ as *const core::ffi::c_void,
                std::mem::size_of_val(&border_color) as u32,
            );
        }
    }

    fn peak_usage_percent(&self) -> Option<f64> {
        let mut peak: Option<f64> = None;
        for p in &self.report.providers {
            if self.config.hidden_providers.contains(&p.id) {
                continue;
            }
            if !matches!(
                p.status,
                ProviderStatus::Connected | ProviderStatus::RateLimited | ProviderStatus::Stale
            ) {
                continue;
            }
            for bar in &p.bars {
                peak = Some(peak.map_or(bar.used_percent, |cur| cur.max(bar.used_percent)));
            }
        }
        peak
    }

    fn build_tooltip(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        for p in &self.report.providers {
            if self.config.hidden_providers.contains(&p.id) {
                continue;
            }
            if !matches!(
                p.status,
                ProviderStatus::Connected | ProviderStatus::RateLimited | ProviderStatus::Stale
            ) {
                continue;
            }
            if let Some(first) = p.bars.first() {
                let pct = match self.config.percent_display {
                    PercentDisplay::Used => format!("{:.0}%", first.used_percent.round()),
                    PercentDisplay::Remaining => {
                        format!("{:.0}% left", first.remaining_percent().round())
                    }
                };
                parts.push(format!("{}: {}", p.id.short_name(), pct));
            }
        }
        if parts.is_empty() {
            if self.is_refreshing {
                "Hoversage - Syncing AI usage...".to_string()
            } else {
                "Hoversage - Click to view AI usage".to_string()
            }
        } else {
            let mut tip = String::from("Hoversage\n");
            for chunk in parts.chunks(2) {
                tip.push_str(&chunk.join(" · "));
                tip.push('\n');
            }
            tip.trim_end().to_string()
        }
    }

    fn icon_frame(&self) -> (IconFrame, bool) {
        let reduced = is_reduced_motion(self.force_reduced_motion);
        if reduced {
            return (
                IconFrame {
                    fill: self.icon_fill.1,
                    peak: self.peak_usage_percent(),
                    spin: None,
                    glow: 0.0,
                },
                false,
            );
        }
        let now = Instant::now();
        let (from, to, start) = self.icon_fill;
        let p = now.duration_since(start).as_secs_f32() / 0.9;
        let fill = from + (to - from) * ease_out_cubic(p);
        let glow_t = self
            .icon_hover_at
            .map_or(1.0, |t| now.duration_since(t).as_secs_f32() / 0.9);
        let glow = if glow_t < 1.0 {
            (std::f32::consts::PI * glow_t).sin()
        } else {
            0.0
        };
        let spin = self
            .is_refreshing
            .then(|| (now.duration_since(self.started).as_secs_f32() / 1.1).fract());
        let active = p < 1.0 || glow_t < 1.0 || spin.is_some();
        (
            IconFrame {
                fill,
                peak: self.peak_usage_percent(),
                spin,
                glow,
            },
            active,
        )
    }

    /// Redraw the tray icon for the current animation frame and keep its timer running only while needed.
    fn tick_icon(&mut self) {
        self.set_tray(false, false);
    }

    fn add_or_update_tray(&mut self, add_new: bool) {
        let target = fill_for(self.peak_usage_percent());
        if (self.icon_fill.1 - target).abs() > 1e-4 {
            let (current, _) = self.icon_frame();
            self.icon_fill = (current.fill, target, Instant::now());
        }
        self.set_tray(add_new, true);
    }

    fn set_tray(&mut self, add_new: bool, with_tip: bool) {
        let (frame, active) = self.icon_frame();
        unsafe {
            if active && !self.icon_timer_on {
                SetTimer(self.hwnd, TIMER_ICON_ID, ICON_FRAME_MS, None);
            } else if !active && self.icon_timer_on {
                let _ = KillTimer(self.hwnd, TIMER_ICON_ID);
            }
        }
        self.icon_timer_on = active;
        let new_icon = create_tray_icon(frame);
        let old_icon = if new_icon.is_some() {
            std::mem::replace(&mut self.tray_icon, new_icon)
        } else {
            None
        };

        let needs_add = add_new || !self.tray_added;
        let include_tip = with_tip || needs_add;
        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: 1,
            uFlags: if include_tip {
                NIF_MESSAGE | NIF_ICON | NIF_TIP
            } else {
                NIF_ICON
            },
            uCallbackMessage: WM_APP_TRAY,
            hIcon: self.tray_icon.unwrap_or_default(),
            ..Default::default()
        };

        if include_tip {
            let tip = self.build_tooltip();
            let wide: Vec<u16> = tip.encode_utf16().take(127).collect();
            for (i, ch) in wide.into_iter().enumerate() {
                nid.szTip[i] = ch;
            }
        }

        unsafe {
            if needs_add {
                let ok = Shell_NotifyIconW(NIM_ADD, &nid).as_bool();
                if ok {
                    self.tray_added = true;
                }
            } else {
                let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
            }
            if let Some(old) = old_icon {
                let _ = DestroyIcon(old);
            }
        }
    }

    fn remove_tray(&mut self) {
        unsafe {
            if self.tray_added {
                let nid = NOTIFYICONDATAW {
                    cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                    hWnd: self.hwnd,
                    uID: 1,
                    ..Default::default()
                };
                let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
                self.tray_added = false;
            }
            if let Some(ic) = self.tray_icon.take() {
                let _ = DestroyIcon(ic);
            }
        }
    }

    fn trigger_refresh(&mut self) {
        if self.is_refreshing {
            return;
        }
        let shared = Arc::clone(&self.shared_result);
        let hwnd_raw = self.hwnd.0 as isize;

        let worker = std::thread::Builder::new().spawn(move || {
            let report = providers::fetch_all();
            *shared.lock().unwrap_or_else(|e| e.into_inner()) = Some(report);
            unsafe {
                let _ = PostMessageW(
                    HWND(hwnd_raw as *mut core::ffi::c_void),
                    WM_APP_DATA_READY,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        });
        match worker {
            Ok(_) => {
                self.is_refreshing = true;
                self.tick_icon();
                self.request_repaint();
            }
            Err(err) => eprintln!("Could not start refresh: {err}"),
        }
    }

    fn finish_refresh(&mut self) {
        let report = self
            .shared_result
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        if let Some(report) = report {
            self.report = report;
            self.is_refreshing = false;
            self.add_or_update_tray(false);
            if unsafe { IsWindowVisible(self.hwnd) }.as_bool() {
                self.position_and_resize(Place::Keep, false);
                self.request_repaint();
            }
        }
    }

    fn reset_refresh_timer(&self) {
        unsafe {
            let _ = KillTimer(self.hwnd, TIMER_REFRESH_ID);
            let ms = (self.config.refresh_interval_secs.clamp(30, 3600) as u32) * 1000;
            SetTimer(self.hwnd, TIMER_REFRESH_ID, ms, None);
        }
    }

    fn position_and_resize(&mut self, place: Place, show: bool) {
        unsafe {
            let dpi = self.dpi();
            let scale = dpi / 96.0;
            let desired_w = (POPUP_WIDTH_DIP * scale).round() as i32;
            let desired_h_dip =
                D2dRenderer::desired_height_dip(&self.report, &self.config, self.view);
            let desired_h = (desired_h_dip * scale).round() as i32;

            let mut cursor = POINT { x: 0, y: 0 };
            let _ = GetCursorPos(&mut cursor);
            let mut current = RECT::default();
            let keep = matches!(place, Place::Keep)
                && GetWindowRect(self.hwnd, &mut current).is_ok()
                && current.right > current.left;
            let saved = match place {
                Place::Open { .. } => self.config.popup_pos,
                Place::Keep => None,
            };

            // Anchor (left, bottom) the popup grows upward from, and the monitor it lives on.
            let (anchor, mon) = if keep {
                (
                    Some((current.left, current.bottom)),
                    MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST),
                )
            } else if let Some((x, bottom)) = saved {
                let probe = POINT {
                    x: x.saturating_add(desired_w / 2),
                    y: bottom.saturating_sub(1),
                };
                (
                    Some((x, bottom)),
                    MonitorFromPoint(probe, MONITOR_DEFAULTTONEAREST),
                )
            } else {
                (None, MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST))
            };
            let work = work_area(mon);
            let margin = if anchor.is_some() {
                0
            } else {
                (12.0 * scale).round() as i32
            };
            let (phys_w, phys_h) = fit_popup(work, desired_w, desired_h, margin);

            let (x, y) = match anchor {
                Some((x, bottom)) => (
                    x.clamp(work.left, (work.right - phys_w).max(work.left)),
                    bottom
                        .saturating_sub(phys_h)
                        .clamp(work.top, (work.bottom - phys_h).max(work.top)),
                ),
                None => {
                    let x = if matches!(place, Place::Open { cursor: true }) {
                        (cursor.x - phys_w / 2).clamp(
                            work.left + margin,
                            (work.right - phys_w - margin).max(work.left + margin),
                        )
                    } else {
                        (work.right - phys_w - margin).max(work.left + margin)
                    };
                    (x, (work.bottom - phys_h - margin).max(work.top + margin))
                }
            };

            let flags = if show { SWP_SHOWWINDOW } else { SWP_NOACTIVATE };
            let _ = SetWindowPos(self.hwnd, HWND_TOPMOST, x, y, phys_w, phys_h, flags);
            self.sync_dwm_style();
        }
    }

    fn show_popup(&mut self, anchor_cursor: bool) {
        self.scroll_y = 0.0;
        let now = Instant::now();
        self.shown_at = now;
        self.intro_at = now;
        self.renderer.restart_intro();
        self.position_and_resize(
            Place::Open {
                cursor: anchor_cursor,
            },
            true,
        );
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOW);
            let _ = SetForegroundWindow(self.hwnd);
        }
        self.request_repaint();
    }

    fn hide_popup(&mut self) {
        if self.keep_open {
            return;
        }
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
        self.hover_point = None;
        self.pressed_action = None;
        self.focused_action = None;
        self.last_hide_at = Some(Instant::now());
        self.set_anim_interval(0);
        // Free GPU/Direct2D swapchain while hidden so idle RAM stays tiny (~5 MB)
        self.renderer.discard_target();
    }

    fn set_anim_interval(&mut self, ms: u32) {
        if ms == self.anim_interval {
            return;
        }
        unsafe {
            if ms == 0 {
                let _ = KillTimer(self.hwnd, TIMER_ANIM_ID);
            } else {
                SetTimer(self.hwnd, TIMER_ANIM_ID, ms, None);
            }
        }
        self.anim_interval = ms;
    }

    fn toggle_popup(&mut self) {
        unsafe {
            if IsWindowVisible(self.hwnd).as_bool() {
                self.hide_popup();
                return;
            }
        }
        // Debounce click-tray-while-open (WM_ACTIVATE hides window just before WM_LBUTTONUP arrives)
        if let Some(t) = self.last_hide_at {
            if t.elapsed().as_millis() < 220 {
                return;
            }
        }
        self.show_popup(true);
    }

    fn show_context_menu(&mut self) {
        unsafe {
            let Ok(menu) = CreatePopupMenu() else {
                return;
            };
            let _ = AppendMenuW(menu, MF_STRING, MENU_OPEN, w!("Open Hoversage"));
            let _ = AppendMenuW(menu, MF_STRING, MENU_REFRESH, w!("Refresh Now"));
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            let auto_flags = if self.autostart_enabled {
                MF_STRING | MF_CHECKED
            } else {
                MF_STRING | MF_UNCHECKED
            };
            let _ = AppendMenuW(menu, auto_flags, MENU_AUTOSTART, w!("Start with Windows"));
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = AppendMenuW(menu, MF_STRING, MENU_QUIT, w!("Quit"));

            let mut pt = POINT { x: 0, y: 0 };
            let _ = GetCursorPos(&mut pt);
            let _ = SetForegroundWindow(self.hwnd);
            let _ = TrackPopupMenu(
                menu,
                TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RIGHTBUTTON,
                pt.x,
                pt.y,
                0,
                self.hwnd,
                None,
            );
            let _ = PostMessageW(self.hwnd, WM_NULL, WPARAM(0), LPARAM(0));
            let _ = DestroyMenu(menu);
        }
    }

    fn request_repaint(&self) {
        unsafe {
            let _ = InvalidateRect(self.hwnd, None, false);
        }
    }

    fn scroll_by(&mut self, delta: f32) {
        let max_scroll = (self.content_height - self.viewport_height).max(0.0);
        self.scroll_y = (self.scroll_y + delta).clamp(0.0, max_scroll);
        self.request_repaint();
    }

    fn focus_next(&mut self, reverse: bool) {
        let count = self.hit_zones.len();
        if count == 0 {
            return;
        }
        let current = self
            .hit_zones
            .iter()
            .position(|z| Some(z.action) == self.focused_action);
        let index = match (current, reverse) {
            (Some(i), false) => (i + 1) % count,
            (Some(i), true) => (i + count - 1) % count,
            (None, false) => 0,
            (None, true) => count - 1,
        };
        self.focused_action = Some(self.hit_zones[index].action);
        self.request_repaint();
    }

    fn handle_action(&mut self, action: UiAction) {
        match action {
            UiAction::Refresh => {
                self.trigger_refresh();
            }
            UiAction::ToggleTheme => {
                self.config.theme = match self.config.theme {
                    ThemeMode::Dark => ThemeMode::Light,
                    ThemeMode::Light => ThemeMode::Dark,
                };
                self.config.save();
                self.sync_dwm_style();
                self.request_repaint();
            }
            UiAction::ToggleSettings => {
                self.view = match self.view {
                    ViewMode::Dashboard => ViewMode::Settings,
                    ViewMode::Settings => ViewMode::Dashboard,
                };
                self.scroll_y = 0.0;
                self.intro_at = Instant::now();
                self.position_and_resize(Place::Keep, false);
                self.request_repaint();
            }
            UiAction::ClosePopup => {
                self.keep_open = false;
                self.hide_popup();
            }
            UiAction::TogglePercentDisplay => {
                self.config.percent_display = match self.config.percent_display {
                    PercentDisplay::Used => PercentDisplay::Remaining,
                    PercentDisplay::Remaining => PercentDisplay::Used,
                };
                self.config.save();
                self.add_or_update_tray(false);
                self.request_repaint();
            }
            UiAction::CycleRefreshInterval => {
                self.config.cycle_refresh_interval();
                self.config.save();
                self.reset_refresh_timer();
                self.request_repaint();
            }
            UiAction::ToggleAutostart => {
                let target = !self.autostart_enabled;
                if autostart::set_enabled(target).is_ok() {
                    self.autostart_enabled = autostart::is_enabled();
                }
                self.request_repaint();
            }
            UiAction::ToggleShowDisconnected => {
                self.config.show_disconnected = !self.config.show_disconnected;
                self.config.save();
                self.position_and_resize(Place::Keep, false);
                self.request_repaint();
            }
            UiAction::ToggleProviderVisibility(pid) => {
                if self.config.hidden_providers.contains(&pid) {
                    self.config.hidden_providers.remove(&pid);
                } else {
                    self.config.hidden_providers.insert(pid);
                }
                self.config.save();
                self.add_or_update_tray(false);
                self.position_and_resize(Place::Keep, false);
                self.request_repaint();
            }
            UiAction::OpenVibeConsole => unsafe {
                let result = ShellExecuteW(
                    self.hwnd,
                    w!("open"),
                    w!("https://console.mistral.ai"),
                    None,
                    None,
                    SW_SHOW,
                );
                if result.0 as usize <= 32 {
                    eprintln!("Could not open the Mistral console");
                }
            },
        }
    }

    fn paint_to_dc(&mut self, hdc: HDC) {
        unsafe {
            let mut rc = RECT::default();
            let _ = GetClientRect(self.hwnd, &mut rc);
            let phys_w = (rc.right - rc.left).max(1) as u32;
            let phys_h = (rc.bottom - rc.top).max(1) as u32;
            let dpi = self.dpi();

            let ui_state = UiState {
                report: &self.report,
                config: &self.config,
                view: self.view,
                is_refreshing: self.is_refreshing,
                autostart_enabled: self.autostart_enabled,
                scroll_y: self.scroll_y,
                hover_point: self.hover_point,
                focused_action: self.focused_action,
                open_t: self.shown_at.elapsed().as_secs_f32(),
                intro_t: self.intro_at.elapsed().as_secs_f32(),
                time: self.started.elapsed().as_secs_f32(),
                reduced_motion: is_reduced_motion(self.force_reduced_motion),
            };

            if let Ok(outcome) = self.renderer.render(hdc, phys_w, phys_h, dpi, &ui_state) {
                self.hit_zones = outcome.hit_zones;
                self.content_height = outcome.content_height;
                self.viewport_height = outcome.viewport_height;
                let max_scroll = (self.content_height - self.viewport_height).max(0.0);
                self.scroll_y = self.scroll_y.clamp(0.0, max_scroll);
                // ~60 fps during transitions, ~25 fps for ambient pulses, idle otherwise
                let ms = if !IsWindowVisible(self.hwnd).as_bool() {
                    0
                } else if outcome.animating {
                    16
                } else if outcome.ambient {
                    40
                } else {
                    0
                };
                self.set_anim_interval(ms);
            } else {
                self.hit_zones.clear();
            }
        }
    }

    fn paint(&mut self) {
        unsafe {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(self.hwnd, &mut ps);
            self.paint_to_dc(hdc);
            let _ = EndPaint(self.hwnd, &ps);
        }
    }
}

pub fn run(options: RunOptions) -> Result<(), String> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);

        // Single-instance check (skip only if --keep-open preview mode)
        let _mutex_handle = if !options.keep_open {
            let h = CreateMutexW(None, false, w!("Local\\HoversageSingleInstance"))
                .map_err(|e| format!("Mutex error: {}", e))?;
            let already_running = GetLastError() == ERROR_ALREADY_EXISTS;
            let handle = MutexHandle(h);
            if already_running {
                if let Ok(existing) = FindWindowW(CLASS_NAME, None) {
                    if !existing.0.is_null() {
                        let _ = PostMessageW(existing, WM_APP_SHOW_POPUP, WPARAM(0), LPARAM(0));
                    }
                }
                return Ok(());
            }
            Some(handle)
        } else {
            None
        };

        CoInitializeEx(None, COINIT_APARTMENTTHREADED)
            .ok()
            .map_err(|e| format!("COM init failed: {e}"))?;
        let _com_guard = ComGuard;

        let hinstance = GetModuleHandleW(None).map_err(|e| format!("GetModuleHandleW: {}", e))?;
        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinstance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: CLASS_NAME,
            ..Default::default()
        };
        if RegisterClassW(&wc) == 0 {
            return Err(format!(
                "RegisterClassW failed: {}",
                windows::core::Error::from_win32()
            ));
        }

        let renderer = D2dRenderer::new().map_err(|e| format!("Direct2D init failed: {}", e))?;
        let config = AppConfig::load();
        let autostart_enabled = autostart::is_enabled();
        let taskbar_created_msg = RegisterWindowMessageW(w!("TaskbarCreated"));

        let mut state = Box::new(AppState {
            hwnd: HWND::default(),
            renderer,
            config,
            report: UsageReport::empty(),
            shared_result: Arc::new(Mutex::new(None)),
            is_refreshing: false,
            view: ViewMode::Dashboard,
            autostart_enabled,
            scroll_y: 0.0,
            content_height: 0.0,
            viewport_height: 200.0,
            hover_point: None,
            pressed_action: None,
            focused_action: None,
            hit_zones: Vec::new(),
            tracking_mouse: false,
            tray_icon: None,
            tray_added: false,
            taskbar_created_msg,
            last_hide_at: None,
            keep_open: options.keep_open,
            force_reduced_motion: options.force_reduced_motion,
            started: Instant::now(),
            shown_at: Instant::now(),
            intro_at: Instant::now(),
            anim_interval: 0,
            icon_fill: (0.0, 0.0, Instant::now()),
            icon_hover_at: None,
            icon_timer_on: false,
        });

        let state_ptr = &mut *state as *mut AppState;

        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            CLASS_NAME,
            WINDOW_TITLE,
            WS_POPUP | WS_CLIPCHILDREN,
            0,
            0,
            396,
            300,
            None,
            None,
            hinstance,
            Some(state_ptr as *const core::ffi::c_void),
        )
        .map_err(|e| format!("CreateWindowExW failed: {e}"))?;

        let app = &mut *state_ptr;
        app.hwnd = hwnd;
        app.sync_dwm_style();
        app.add_or_update_tray(true);
        app.reset_refresh_timer();
        // Light 30s tick so "Synced Xm ago" & countdowns stay fresh while popup is open
        SetTimer(hwnd, TIMER_TICK_ID, 30_000, None);
        app.trigger_refresh();

        if options.open_on_start {
            app.show_popup(false);
        }

        let mut msg = MSG::default();
        loop {
            match GetMessageW(&mut msg, None, 0, 0).0 {
                0 => break,
                -1 => {
                    let error = windows::core::Error::from_win32();
                    let _ = DestroyWindow(hwnd);
                    return Err(format!("GetMessageW failed: {error}"));
                }
                _ => {}
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        Ok(())
    }
}

fn fit_popup(work: RECT, width: i32, height: i32, margin: i32) -> (i32, i32) {
    (
        width.min((work.right - work.left - 2 * margin).max(1)),
        height.min((work.bottom - work.top - 2 * margin).max(1)),
    )
}

fn work_area(mon: HMONITOR) -> RECT {
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if unsafe { GetMonitorInfoW(mon, &mut mi) }.as_bool() {
        mi.rcWork
    } else {
        RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
        }
    }
}

fn dip_point(hwnd: HWND, lparam: LPARAM) -> (f32, f32) {
    let px = (lparam.0 & 0xFFFF) as i16 as f32;
    let py = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
    let dpi = unsafe {
        let d = GetDpiForWindow(hwnd);
        if d == 0 {
            96.0
        } else {
            d as f32
        }
    };
    (px * 96.0 / dpi, py * 96.0 / dpi)
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_NCCREATE {
        let cs = lparam.0 as *const CREATESTRUCTW;
        if !cs.is_null() {
            let raw = (*cs).lpCreateParams as *mut AppState;
            if !raw.is_null() {
                (*raw).hwnd = hwnd;
            }
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, raw as isize);
        }
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }

    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut AppState;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let state = &mut *ptr;

    if state.taskbar_created_msg != 0 && msg == state.taskbar_created_msg {
        state.tray_added = false;
        state.add_or_update_tray(true);
        return LRESULT(0);
    }

    match msg {
        WM_CREATE => LRESULT(0),
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            state.paint();
            LRESULT(0)
        }
        WM_PRINTCLIENT => {
            state.paint_to_dc(HDC(wparam.0 as *mut core::ffi::c_void));
            LRESULT(0)
        }
        WM_APP_TRAY => {
            let event = (lparam.0 & 0xFFFF) as u32;
            match event {
                WM_LBUTTONUP => state.toggle_popup(),
                WM_RBUTTONUP => state.show_context_menu(),
                WM_MOUSEMOVE => {
                    // Hover glow on the tray icon (at most once per 1.5s)
                    if state
                        .icon_hover_at
                        .is_none_or(|t| t.elapsed().as_millis() > 1500)
                    {
                        state.icon_hover_at = Some(Instant::now());
                        state.tick_icon();
                    }
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_APP_SHOW_POPUP => {
            state.show_popup(false);
            LRESULT(0)
        }
        WM_APP_DATA_READY => {
            state.finish_refresh();
            LRESULT(0)
        }
        WM_TIMER => {
            match wparam.0 {
                TIMER_REFRESH_ID => {
                    state.finish_refresh();
                    state.trigger_refresh();
                }
                TIMER_ANIM_ID => {
                    if IsWindowVisible(hwnd).as_bool() {
                        state.request_repaint();
                    } else {
                        state.set_anim_interval(0);
                    }
                }
                TIMER_ICON_ID => state.tick_icon(),
                TIMER_TICK_ID if IsWindowVisible(hwnd).as_bool() => state.request_repaint(),
                _ => {}
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            let cmd = wparam.0 & 0xFFFF;
            match cmd {
                MENU_OPEN => state.show_popup(false),
                MENU_REFRESH => state.trigger_refresh(),
                MENU_AUTOSTART => state.handle_action(UiAction::ToggleAutostart),
                MENU_QUIT => {
                    let _ = DestroyWindow(hwnd);
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_ACTIVATE => {
            let active = (wparam.0 & 0xFFFF) as u32;
            if active == WA_INACTIVE {
                state.hide_popup();
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            match wparam.0 as u16 {
                k if k == VK_ESCAPE.0 => state.hide_popup(),
                k if k == VK_TAB.0 => state.focus_next(GetKeyState(VK_SHIFT.0 as i32) < 0),
                k if k == VK_RETURN.0 || k == VK_SPACE.0 => {
                    if lparam.0 & (1 << 30) == 0 {
                        if let Some(action) = state.focused_action.filter(|action| {
                            state.hit_zones.iter().any(|zone| zone.action == *action)
                        }) {
                            state.handle_action(action);
                        }
                    }
                }
                k if k == VK_UP.0 => state.scroll_by(-42.0),
                k if k == VK_DOWN.0 => state.scroll_by(42.0),
                k if k == VK_PRIOR.0 => state.scroll_by(-state.viewport_height),
                k if k == VK_NEXT.0 => state.scroll_by(state.viewport_height),
                k if k == VK_HOME.0 => state.scroll_by(f32::NEG_INFINITY),
                k if k == VK_END.0 => state.scroll_by(f32::INFINITY),
                _ => return DefWindowProcW(hwnd, msg, wparam, lparam),
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let pt = dip_point(hwnd, lparam);
            state.hover_point = Some(pt);
            if !state.tracking_mouse {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                let _ = TrackMouseEvent(&mut tme);
                state.tracking_mouse = true;
            }
            state.request_repaint();
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            state.tracking_mouse = false;
            state.hover_point = None;
            state.pressed_action = None;
            state.request_repaint();
            LRESULT(0)
        }
        WM_SETCURSOR => {
            if (lparam.0 & 0xFFFF) as u32 != HTCLIENT {
                return DefWindowProcW(hwnd, msg, wparam, lparam);
            }
            let over_hit = state.hover_point.is_some_and(|(x, y)| {
                state.hit_zones.iter().any(|z| {
                    x >= z.rect.left && x <= z.rect.right && y >= z.rect.top && y <= z.rect.bottom
                })
            });
            let cursor =
                LoadCursorW(None, if over_hit { IDC_HAND } else { IDC_ARROW }).unwrap_or_default();
            SetCursor(cursor);
            LRESULT(1)
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            state.focused_action = None;
            let (x, y) = dip_point(hwnd, lparam);
            state.pressed_action = state
                .hit_zones
                .iter()
                .find(|z| {
                    x >= z.rect.left && x <= z.rect.right && y >= z.rect.top && y <= z.rect.bottom
                })
                .map(|z| z.action);
            state.request_repaint();
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (x, y) = dip_point(hwnd, lparam);
            let clicked = state
                .hit_zones
                .iter()
                .find(|z| {
                    x >= z.rect.left && x <= z.rect.right && y >= z.rect.top && y <= z.rect.bottom
                })
                .map(|z| z.action);
            let pressed = state.pressed_action.take();
            if let Some(action) = clicked.filter(|action| pressed == Some(*action)) {
                state.handle_action(action);
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) as i16) as f32;
            state.scroll_by(-(delta / 120.0) * 42.0);
            LRESULT(0)
        }
        WM_NCHITTEST => {
            // Empty header space drags the popup; buttons stay clickable.
            let hit = DefWindowProcW(hwnd, msg, wparam, lparam);
            if hit.0 == HTCLIENT as isize {
                let mut pt = POINT {
                    x: (lparam.0 & 0xFFFF) as i16 as i32,
                    y: ((lparam.0 >> 16) & 0xFFFF) as i16 as i32,
                };
                let _ = ScreenToClient(hwnd, &mut pt);
                let scale = state.dpi() / 96.0;
                let (x, y) = (pt.x as f32 / scale, pt.y as f32 / scale);
                let on_button = state.hit_zones.iter().any(|z| {
                    x >= z.rect.left && x <= z.rect.right && y >= z.rect.top && y <= z.rect.bottom
                });
                if y < HEADER_H && !on_button {
                    return LRESULT(HTCAPTION as isize);
                }
            }
            hit
        }
        WM_EXITSIZEMOVE => {
            let mut r = RECT::default();
            if GetWindowRect(hwnd, &mut r).is_ok() {
                state.config.popup_pos = Some((r.left, r.bottom));
                state.config.save();
            }
            LRESULT(0)
        }
        WM_NCLBUTTONDBLCLK => {
            if wparam.0 != HTCAPTION as usize {
                return DefWindowProcW(hwnd, msg, wparam, lparam);
            }
            // Double-click the header: snap back to the tray (also blocks caption maximize)
            state.config.popup_pos = None;
            state.config.save();
            state.position_and_resize(Place::Open { cursor: false }, false);
            LRESULT(0)
        }
        WM_DPICHANGED => {
            let new_dpi = ((wparam.0 >> 16) & 0xFFFF) as f32;
            let suggested = lparam.0 as *const RECT;
            if new_dpi > 0.0 && !suggested.is_null() {
                let r = *suggested;
                let scale = new_dpi / 96.0;
                let desired_h_dip =
                    D2dRenderer::desired_height_dip(&state.report, &state.config, state.view);
                let work = work_area(MonitorFromPoint(
                    POINT {
                        x: r.left,
                        y: r.top,
                    },
                    MONITOR_DEFAULTTONEAREST,
                ));
                let (phys_w, phys_h) = fit_popup(
                    work,
                    (POPUP_WIDTH_DIP * scale).round() as i32,
                    (desired_h_dip * scale).round() as i32,
                    0,
                );
                let _ = SetWindowPos(
                    hwnd,
                    HWND_TOPMOST,
                    r.left.clamp(work.left, work.right - phys_w),
                    r.top.clamp(work.top, work.bottom - phys_h),
                    phys_w,
                    phys_h,
                    SWP_NOACTIVATE,
                );
                state.sync_dwm_style();
            } else {
                state.position_and_resize(Place::Keep, false);
            }
            state.request_repaint();
            LRESULT(0)
        }
        WM_DESTROY => {
            let _ = KillTimer(hwnd, TIMER_REFRESH_ID);
            let _ = KillTimer(hwnd, TIMER_TICK_ID);
            let _ = KillTimer(hwnd, TIMER_ANIM_ID);
            let _ = KillTimer(hwnd, TIMER_ICON_ID);
            state.remove_tray();
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn popup_dimensions_fit_the_monitor_work_area_at_high_dpi() {
        let work = RECT {
            left: -800,
            top: 0,
            right: 0,
            bottom: 440,
        };
        assert_eq!(fit_popup(work, 594, 1002, 18), (594, 404));
        assert_eq!(fit_popup(work, 900, 1002, 0), (800, 440));
    }
}
