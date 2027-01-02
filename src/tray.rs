use crate::autostart;
use crate::config::{AppConfig, HotkeyPreset, PercentDisplay, SortOrder, ThemeMode, TokenPeriod};
use crate::icon::{create_tray_icon, create_window_icon, fill_for, IconFrame, IconFrameKey};
use crate::providers;
use crate::report_text;
use crate::shortcut;
use crate::types::{AccountKey, ProviderSnapshot, ProviderStatus, UsageReport};
use crate::ui::anim::ease_out_cubic;
use crate::ui::renderer::{
    card_has_collapsible_body, grouped_count, D2dRenderer, HitZone, UiAction, UiState, ViewMode,
    FOOTER_H, HEADER_H, MAX_POPUP_HEIGHT_DIP, MIN_POPUP_HEIGHT_DIP, POPUP_WIDTH_DIP,
    RESIZE_BORDER_DIP,
};
use crate::win_util::{
    clamp_window_size, copy_text, dip_point, dock_margin, dock_position, dpi_for_monitor,
    dpi_for_window, fit_popup, open_url, query_reduced_motion, read_clipboard_text,
    set_app_user_model_id, set_window_opacity, snap_edges, system_theme, window_exe, work_area,
    ComGuard, SnapPreset,
};
use chrono::Utc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{
    GetLastError, COLORREF, ERROR_ALREADY_EXISTS, HANDLE, HWND, LPARAM, LRESULT, POINT, RECT,
    WPARAM,
};
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE,
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Gdi::{
    BeginPaint, EndPaint, InvalidateRect, MonitorFromPoint, MonitorFromRect, MonitorFromWindow,
    ClientToScreen, ScreenToClient, HDC, MONITOR_DEFAULTTONEAREST, PAINTSTRUCT,
};
use windows::Win32::System::Diagnostics::Debug::MessageBeep;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::{
    GetSystemMetricsForDpi, SetProcessDpiAwarenessContext,
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetCapture, GetKeyState, RegisterHotKey, ReleaseCapture, SetCapture, TrackMouseEvent,
    UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_NOREPEAT, TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT,
    VK_BACK, VK_CONTROL, VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE, VK_F2, VK_F5, VK_HOME, VK_LEFT,
    VK_MENU, VK_NEXT, VK_OEM_2, VK_OEM_4, VK_OEM_6, VK_PRIOR, VK_RETURN, VK_RIGHT, VK_SHIFT,
    VK_SPACE, VK_TAB, VK_UP,
};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIIF_WARNING, NIM_ADD,
    NIIF_NOSOUND, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    WindowFromPoint,
    AllowSetForegroundWindow, AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
    DestroyIcon, DestroyMenu, DestroyWindow, DispatchMessageW, EndMenu, FindWindowExW, FindWindowW,
    GetClientRect, GetCursorPos, GetForegroundWindow, GetMessageW, GetSystemMetrics,
    GetWindowLongPtrW, GetWindowRect, GetWindowThreadProcessId, IsIconic, IsWindow,
    IsWindowVisible,
    KillTimer, LoadCursorW, LoadImageW, PostMessageW, PostQuitMessage, RegisterClassExW,
    RegisterWindowMessageW, SendMessageW, SetCursor, SetForegroundWindow, SetTimer,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, TrackPopupMenu, TranslateMessage, CREATESTRUCTW,
    CS_DBLCLKS, CS_HREDRAW, CS_VREDRAW, GWLP_USERDATA, GWL_EXSTYLE, HCURSOR, HICON, HMENU,
    HTBOTTOM, HTCAPTION, HTCLIENT, HWND_NOTOPMOST, HWND_TOPMOST, ICON_BIG, ICON_SMALL, IDC_ARROW,
    IDC_HAND, IDC_SIZENS, IMAGE_ICON, LR_DEFAULTCOLOR, LR_SHARED, MB_ICONEXCLAMATION, MF_CHECKED,
    MF_GRAYED, MF_SEPARATOR, MF_STRING, MF_UNCHECKED, MINMAXINFO, MSG, SIZE_MINIMIZED, SM_CXICON,
    SM_CXSMICON, SM_CYICON, SM_CYSMICON, SPI_SETWORKAREA, SWP_FRAMECHANGED, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOSIZE,
    SWP_NOZORDER, SWP_SHOWWINDOW, SW_HIDE, SW_MINIMIZE, SW_RESTORE, SW_SHOW, TPM_BOTTOMALIGN,
    TPM_LEFTALIGN, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, WA_INACTIVE, WM_ACTIVATE, WM_APP,
    WM_CANCELMODE, WM_CAPTURECHANGED, WM_CHAR, WM_CLOSE, WM_COMMAND, WM_CREATE, WM_DESTROY,
    WM_DISPLAYCHANGE, WM_DPICHANGED, WM_DWMCOMPOSITIONCHANGED, WM_ENDSESSION, WM_ENTERSIZEMOVE,
    WM_ERASEBKGND, WM_EXITSIZEMOVE, WM_GETMINMAXINFO, WM_HOTKEY, WM_KEYDOWN, WM_LBUTTONDBLCLK,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_MOVING,
    WM_NCCREATE, WM_NCHITTEST, WM_NCLBUTTONDBLCLK, WM_NCMOUSELEAVE, WM_NCMOUSEMOVE, WM_NULL,
    WM_PAINT, WM_POWERBROADCAST, WM_PRINTCLIENT, WM_QUERYENDSESSION, WM_RBUTTONUP, WM_SETCURSOR,
    WM_SETICON, WM_SETTINGCHANGE, WM_SHOWWINDOW, WM_SIZE, WM_TIMER, WM_WINDOWPOSCHANGING,
    WINDOWPOS, WNDCLASSEXW, WS_CLIPCHILDREN, WS_EX_APPWINDOW, WS_EX_LAYERED, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_MINIMIZEBOX, WS_POPUP, WS_SYSMENU,
};

const CLASS_NAME: PCWSTR = w!("HoversageFlyoutWindow");
const WINDOW_TITLE: PCWSTR = w!("Hoversage");
const REPLACE_MSG_NAME: PCWSTR = w!("HoversageReplaceInstance");

const WM_APP_TRAY: u32 = WM_APP + 1;
const WM_APP_DATA_READY: u32 = WM_APP + 2;
const WM_APP_SHOW_POPUP: u32 = WM_APP + 3;

const TIMER_REFRESH_ID: usize = 1;
const TIMER_TICK_ID: usize = 2;
const TIMER_ANIM_ID: usize = 3;
const TIMER_ICON_ID: usize = 4;
/// One-shot: refresh just after a limit's reset time, or a few seconds after waking from sleep.
const TIMER_SOON_ID: usize = 5;
const TIMER_FLASH_ID: usize = 6;
const TIMER_OPACITY_ID: usize = 7;

const HOTKEY_TOGGLE_ID: i32 = 1;

const RELEASES_URL: &str = "https://github.com/sscoob/Hoversage/releases/latest";
const ICON_FRAME_MS: u32 = 90;

/// Where to place the window when sizing it.
#[derive(Clone, Copy)]
enum Place {
    /// Fresh open: the user's dragged spot, else near the tray (cursor-centered if `cursor`).
    Open { cursor: bool },
    /// Keep the current left edge and vertical anchor during auto-fit.
    Keep,
    /// Snap to a preset monitor anchor.
    Snap(SnapPreset),
}

const MENU_HOT: usize = 1017;
const MENU_HISTORY: usize = 1018;
const MENU_SNOOZE: usize = 1019;
const MENU_UNSNOOZE: usize = 1020;
const MENU_OPEN: usize = 1001;
const MENU_REFRESH: usize = 1002;
const MENU_AUTOSTART: usize = 1003;
const MENU_QUIT: usize = 1004;
const MENU_COPY: usize = 1005;
const MENU_SETTINGS: usize = 1006;
const MENU_ALERTS: usize = 1007;
const MENU_UPDATES: usize = 1008;
const MENU_PIN: usize = 1009;
const MENU_COMPACT: usize = 1010;
const MENU_SHORTCUT: usize = 1011;
const MENU_SNAP_BR: usize = 1012;
const MENU_SNAP_TR: usize = 1013;
const MENU_SNAP_CENTER: usize = 1014;
const MENU_EXPORT: usize = 1016;
const MENU_HOTKEY: usize = 1015;

pub struct RunOptions {
    pub open_on_start: bool,
    pub keep_open: bool,
    pub force_reduced_motion: bool,
}

struct MutexHandle(HANDLE);
impl Drop for MutexHandle {
    fn drop(&mut self) {
        unsafe {
            let _ = windows::Win32::Foundation::CloseHandle(self.0);
        }
    }
}

enum RefreshUpdate {
    Progress(UsageReport),
    Finished(Option<UsageReport>),
}

type RefreshMailbox = Arc<Mutex<Option<RefreshUpdate>>>;

struct RefreshSignal {
    hwnd_raw: isize,
    shared: RefreshMailbox,
    result: Option<UsageReport>,
}

impl RefreshSignal {
    fn publish(&self, update: RefreshUpdate) {
        // One slot: a slow UI can skip progress, never the final signal.
        let pending = self
            .shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .replace(update);
        if pending.is_none() {
            unsafe {
                let _ = PostMessageW(
                    HWND(self.hwnd_raw as *mut core::ffi::c_void),
                    WM_APP_DATA_READY,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }
    }
}

impl Drop for RefreshSignal {
    fn drop(&mut self) {
        let result = self.result.take();
        self.publish(RefreshUpdate::Finished(result));
    }
}

#[derive(Default)]
struct RefreshState {
    is_refreshing: bool,
    refresh_queued: bool,
    baseline: Option<UsageReport>,
}

impl RefreshState {
    fn apply(
        &mut self,
        update: RefreshUpdate,
        shown: &mut UsageReport,
        config: &AppConfig,
    ) -> Option<Vec<String>> {
        match update {
            RefreshUpdate::Progress(mut report) => {
                report.apply_nicknames(&config.account_nicknames);
                let prior = std::mem::replace(shown, report);
                self.baseline.get_or_insert(prior);
                None
            }
            RefreshUpdate::Finished(result) => {
                self.is_refreshing = false;
                if let Some(old) = self.baseline.take() {
                    *shown = old;
                    shown.apply_nicknames(&config.account_nicknames);
                }
                let mut report = result?;
                report.apply_nicknames(&config.account_nicknames);
                let crossed = report_text::crossings(
                    config.alert_preset.thresholds(),
                    shown,
                    &report,
                    &config.hidden_providers,
                    &config.hidden_accounts,
                );
                *shown = report;
                Some(crossed)
            }
        }
    }
}

struct CachedCursors {
    arrow: HCURSOR,
    hand: HCURSOR,
    size_ns: HCURSOR,
}

impl CachedCursors {
    unsafe fn load() -> Self {
        Self {
            arrow: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hand: LoadCursorW(None, IDC_HAND).unwrap_or_default(),
            size_ns: LoadCursorW(None, IDC_SIZENS).unwrap_or_default(),
        }
    }
}

// A Unicode Win32 window receives non-BMP characters as two WM_CHAR messages.
fn input_char(high_surrogate: &mut Option<u16>, unit: u16) -> Option<char> {
    if (0xd800..=0xdbff).contains(&unit) {
        *high_surrogate = Some(unit);
        return None;
    }
    match high_surrogate.take() {
        Some(high) if (0xdc00..=0xdfff).contains(&unit) => {
            char::decode_utf16([high, unit]).next().and_then(Result::ok)
        }
        _ => char::from_u32(unit.into()),
    }
    .filter(|c| !c.is_control())
}

struct RenameEdit {
    key: String,
    text: String,
    selected: bool,
    high_surrogate: Option<u16>,
    previous_scroll: f32,
}

impl RenameEdit {
    fn new(account: &ProviderSnapshot, previous_scroll: f32) -> Self {
        Self {
            key: account.key(),
            text: account.display_name().to_owned(),
            selected: true,
            high_surrogate: None,
            previous_scroll,
        }
    }

    fn type_unit(&mut self, unit: u16) -> bool {
        let Some(ch) = input_char(&mut self.high_surrogate, unit) else {
            return false;
        };
        if std::mem::take(&mut self.selected) {
            self.text.clear();
        }
        if self.text.chars().count() >= crate::config::NICKNAME_LIMIT {
            return false;
        }
        self.text.push(ch);
        true
    }

    fn backspace(&mut self, ctrl: bool) {
        self.high_surrogate = None;
        if std::mem::take(&mut self.selected) || ctrl {
            self.text.clear();
        } else {
            self.text.pop();
        }
    }

    fn delete(&mut self) -> bool {
        self.high_surrogate = None;
        if std::mem::take(&mut self.selected) {
            self.text.clear();
            true
        } else {
            false
        }
    }

    fn paste(&mut self, raw: &str) -> bool {
        self.high_surrogate = None;
        let clean: String = raw
            .chars()
            .filter(|c| !c.is_control())
            .collect();
        if clean.is_empty() {
            return false;
        }
        if std::mem::take(&mut self.selected) {
            self.text.clear();
        }
        let remaining = crate::config::NICKNAME_LIMIT.saturating_sub(self.text.chars().count());
        let mut added = false;
        for ch in clean.chars().take(remaining) {
            self.text.push(ch);
            added = true;
        }
        added
    }
}

const ALERT_SNOOZE: Duration = Duration::from_secs(3600);

// Check on demand so a snooze needs no timer or background wakeups.
fn snooze_minutes_left(until: &mut Option<Instant>, now: Instant) -> Option<u64> {
    let remaining = (*until)?.saturating_duration_since(now);
    if remaining.is_zero() {
        *until = None;
        return None;
    }
    Some(
        remaining
            .as_nanos()
            .div_ceil(Duration::from_secs(60).as_nanos()) as u64,
    )
}

struct AppState {
    hwnd: HWND,
    renderer: Option<D2dRenderer>,
    cached_dpi: f32,
    window_active: bool,
    config: AppConfig,
    alerts_snoozed_until: Option<Instant>,
    report: UsageReport,
    shared_result: RefreshMailbox,
    refresh: RefreshState,
    view: ViewMode,
    autostart_enabled: bool,
    shortcut_enabled: bool,
    hotkey_registered: bool,
    reduced_motion: bool,
    force_reduced_motion: bool,
    scroll_y: f32,
    content_height: f32,
    viewport_height: f32,
    hover_point: Option<(f32, f32)>,
    last_hover_action: Option<UiAction>,
    pressed_action: Option<UiAction>,
    pressed_collapsed_card: Option<AccountKey>,
    dragging_scrollbar: bool,
    focused_action: Option<UiAction>,
    hot_only: bool,
    filter_active: bool,
    suppress_next_filter_char: bool,
    filter_query: String,
    filter_high_surrogate: Option<u16>,
    rename: Option<RenameEdit>,
    hit_zones: Vec<HitZone>,
    body_zones: std::ops::Range<usize>,
    pending_focus_scroll: Option<bool>,
    card_bounds: Vec<(D2D_RECT_F, AccountKey)>,
    tracking_mouse: bool,
    client_leave_armed: bool,
    nc_leave_armed: bool,
    was_minimized: bool,
    syncing_style: bool,
    hiding: bool,
    in_size_move: bool,
    sizing_start_h_dip: Option<f32>,
    tray_icon: Option<HICON>,
    last_tray_icon_frame: Option<IconFrameKey>,
    tray_icon_cache: std::collections::HashMap<IconFrameKey, HICON>,
    win_icon_big: Option<HICON>,
    win_icon_small: Option<HICON>,
    last_win_icon_key: Option<(crate::config::AccentColor, u8, u8, i32, i32)>,
    tray_added: bool,
    taskbar_created_msg: u32,
    replace_msg: u32,
    last_hide_at: Option<Instant>,
    last_deactivated_at: Option<Instant>,
    keep_open: bool,
    started: Instant,
    shown_at: Instant,
    intro_at: Instant,
    last_sync_at: Option<Instant>,
    /// Current animation timer interval in ms (0 = stopped).
    anim_interval: u32,
    /// Tray gauge tween: (from, to, start).
    icon_fill: (f32, f32, Instant),
    icon_hover_at: Option<Instant>,
    icon_timer_on: bool,
    /// Smooth window opacity transition: (from_pct, to_pct, start).
    opacity_anim: (f32, f32, Instant),
    opacity_timer_on: bool,
    /// Footer confirmation and when it was set.
    flash: Option<(String, Instant)>,
    cursors: CachedCursors,
}

impl AppState {
    fn dpi(&self) -> f32 {
        if self.cached_dpi.is_finite() && self.cached_dpi > 0.0 {
            self.cached_dpi
        } else {
            dpi_for_window(self.hwnd)
        }
    }

    fn refresh_dpi(&mut self) -> f32 {
        self.cached_dpi = dpi_for_window(self.hwnd);
        self.cached_dpi
    }

    fn ensure_renderer(&mut self) -> Option<&mut D2dRenderer> {
        if self.renderer.is_none() {
            match D2dRenderer::new() {
                Ok(r) => self.renderer = Some(r),
                Err(err) => {
                    eprintln!("Direct2D init failed: {err}");
                    return None;
                }
            }
        }
        self.renderer.as_mut()
    }

    fn discard_renderer_target(&mut self) {
        if let Some(r) = self.renderer.as_mut() {
            r.discard_target();
        }
    }

    fn invalidate_dashboard(&mut self) {
        if let Some(r) = self.renderer.as_mut() {
            r.invalidate_dashboard();
        }
    }

    fn snap_scroll(&mut self, y: f32) {
        if let Some(r) = self.renderer.as_mut() {
            r.snap_scroll(y);
        }
    }

    fn clear_hover(&mut self) {
        if let Some(r) = self.renderer.as_mut() {
            r.clear_hover();
        }
    }

    fn z_order(&self) -> HWND {
        if self.config.always_on_top {
            HWND_TOPMOST
        } else {
            HWND_NOTOPMOST
        }
    }

    fn kill_timer(&self, id: usize) {
        unsafe {
            let _ = KillTimer(self.hwnd, id);
        }
    }

    fn is_visible_unminimized(&self) -> bool {
        unsafe { IsWindowVisible(self.hwnd).as_bool() && !IsIconic(self.hwnd).as_bool() }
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
                ThemeMode::Dark => COLORREF(0x00322F2F),
                ThemeMode::Light => COLORREF(0x00DFDADA),
            };
            let _ = DwmSetWindowAttribute(
                self.hwnd,
                DWMWA_BORDER_COLOR,
                &border_color as *const _ as *const core::ffi::c_void,
                std::mem::size_of_val(&border_color) as u32,
            );
        }
    }

    /// Sync taskbar presence (WS_EX_APPWINDOW vs WS_EX_TOOLWINDOW) and Always-on-Top state.
    /// When `force_z_order` is false and `always_on_top` is false, preserves any external
    /// `WS_EX_TOPMOST` set by tools like PowerToys Always On Top instead of fighting them.
    fn sync_window_styles(&mut self, re_show_if_visible: bool, force_z_order: bool) {
        unsafe {
            let was_visible = IsWindowVisible(self.hwnd).as_bool();
            let cur_ex = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE) as u32;
            let mut next_ex = cur_ex & !(WS_EX_APPWINDOW.0 | WS_EX_TOOLWINDOW.0);
            if self.config.auto_hide_on_blur {
                next_ex |= WS_EX_TOOLWINDOW.0;
            } else {
                next_ex |= WS_EX_APPWINDOW.0;
            }
            if next_ex != cur_ex {
                self.syncing_style = true;
                if was_visible && re_show_if_visible {
                    let _ = ShowWindow(self.hwnd, SW_HIDE);
                }
                SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, next_ex as isize);
                let _ = SetWindowPos(
                    self.hwnd,
                    None,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                );
                if was_visible && re_show_if_visible {
                    let _ = ShowWindow(self.hwnd, SW_SHOW);
                    let _ = SetForegroundWindow(self.hwnd);
                }
                self.syncing_style = false;
            }
            if self.config.always_on_top || force_z_order {
                let z = self.z_order();
                let _ = SetWindowPos(
                    self.hwnd,
                    z,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
            self.apply_opacity();
        }
    }

    fn current_opacity_pct(&self) -> f32 {
        let (from, to, start) = self.opacity_anim;
        if self.reduced_motion || (to - from).abs() < 0.2 {
            return to;
        }
        let p = (start.elapsed().as_secs_f32() / 0.14).clamp(0.0, 1.0);
        from + (to - from) * ease_out_cubic(p)
    }

    fn apply_opacity(&mut self) {
        let want_layered = self.config.window_opacity < 100;
        let target = if self.tracking_mouse {
            100.0
        } else {
            self.config.window_opacity as f32
        };
        let current = self.current_opacity_pct();
        if self.reduced_motion || (target - current).abs() < 0.5 {
            self.opacity_anim = (target, target, Instant::now());
            if set_window_opacity(self.hwnd, target.round() as u8, want_layered) {
                self.discard_renderer_target();
                self.request_repaint();
            }
            if self.opacity_timer_on {
                self.kill_timer(TIMER_OPACITY_ID);
                self.opacity_timer_on = false;
            }
            return;
        }
        if (self.opacity_anim.1 - target).abs() > 0.2 {
            self.opacity_anim = (current, target, Instant::now());
        }
        self.tick_opacity();
    }

    fn tick_opacity(&mut self) {
        let want_layered = self.config.window_opacity < 100;
        let (from, to, start) = self.opacity_anim;
        let p = (start.elapsed().as_secs_f32() / 0.14).clamp(0.0, 1.0);
        let pct = from + (to - from) * ease_out_cubic(p);
        if set_window_opacity(self.hwnd, pct.round() as u8, want_layered) {
            self.discard_renderer_target();
            self.request_repaint();
        }
        let active = p < 1.0 && !self.reduced_motion;
        unsafe {
            if active && !self.opacity_timer_on {
                SetTimer(self.hwnd, TIMER_OPACITY_ID, 16, None);
            } else if !active && self.opacity_timer_on {
                let _ = KillTimer(self.hwnd, TIMER_OPACITY_ID);
            }
        }
        self.opacity_timer_on = active;
    }

    fn sync_window_icons(&mut self) {
        // Skip rasterizing Taskbar/Alt+Tab icons while tucked in `--tray` or in tool-window mode.
        if self.config.auto_hide_on_blur || !unsafe { IsWindowVisible(self.hwnd).as_bool() } {
            return;
        }
        let peak = self.peak_usage_percent();
        let tier = match peak {
            Some(p) if p >= 95.0 => 2,
            Some(p) if p >= 80.0 => 1,
            _ => 0,
        };
        let fill_step = (crate::icon::fill_for(peak) * 20.0).round() as u8;
        let dpi_u32 = self.dpi().round().clamp(96.0, 480.0) as u32;
        let (big_sz, small_sz) = unsafe {
            let b = GetSystemMetricsForDpi(SM_CXICON, dpi_u32);
            let s = GetSystemMetricsForDpi(SM_CXSMICON, dpi_u32);
            (
                if b > 0 { b } else { GetSystemMetrics(SM_CXICON) }.clamp(16, 64),
                if s > 0 { s } else { GetSystemMetrics(SM_CXSMICON) }.clamp(16, 32),
            )
        };
        let key = (self.config.accent, tier, fill_step, big_sz, small_sz);
        if self.last_win_icon_key == Some(key) {
            return;
        }
        let big = create_window_icon(big_sz, self.config.accent, peak);
        let small = create_window_icon(small_sz, self.config.accent, peak);
        if big.is_some() && small.is_some() {
            self.last_win_icon_key = Some(key);
        }
        unsafe {
            if let Some(ic) = big {
                let _ = SendMessageW(self.hwnd, WM_SETICON, WPARAM(ICON_BIG as usize), LPARAM(ic.0 as isize));
                if let Some(old) = self.win_icon_big.replace(ic) {
                    let _ = DestroyIcon(old);
                }
            }
            if let Some(ic) = small {
                let _ = SendMessageW(self.hwnd, WM_SETICON, WPARAM(ICON_SMALL as usize), LPARAM(ic.0 as isize));
                if let Some(old) = self.win_icon_small.replace(ic) {
                    let _ = DestroyIcon(old);
                }
            }
        }
    }

    fn sync_hotkey(&mut self, notify_on_fail: bool) -> bool {
        let preset = self.config.effective_hotkey_preset();
        match sync_global_hotkey(self.hwnd, preset) {
            Ok(registered) => {
                self.hotkey_registered = registered;
                true
            }
            Err(()) => {
                self.hotkey_registered = false;
                if notify_on_fail {
                    self.show_toast(
                        format!("{} already used by another app", preset.label()),
                        true,
                    );
                }
                false
            }
        }
    }

    fn cycle_hotkey_preset(&mut self) {
        let next = self.config.cycle_hotkey_preset();
        self.config.save_async();
        if self.sync_hotkey(true) {
            self.show_toast(format!("Global Hotkey: {}", next.label()), false);
        } else {
            self.request_repaint();
        }
    }

    fn peak_usage_percent(&self) -> Option<f64> {
        let mut peak: Option<f64> = None;
        for p in &self.report.providers {
            if self.config.is_snapshot_hidden(p) {
                continue;
            }
            if !matches!(
                p.status,
                ProviderStatus::Connected | ProviderStatus::RateLimited | ProviderStatus::Stale
            ) {
                continue;
            }
            for bar in &p.bars {
                if !bar.used_percent.is_finite() {
                    continue;
                }
                peak = Some(peak.map_or(bar.used_percent, |cur| cur.max(bar.used_percent)));
            }
        }
        peak
    }

    fn build_tooltip(&self) -> String {
        report_text::tooltip(
            &self.report,
            &self.config.hidden_providers,
            &self.config.hidden_accounts,
            self.config.percent_display,
            self.refresh.is_refreshing,
        )
    }

    fn resolve_theme(&mut self) -> bool {
        if !self.config.theme_follows_system {
            return false;
        }
        let theme = system_theme();
        let changed = theme != self.config.theme;
        self.config.theme = theme;
        changed
    }

    fn show_flash(&mut self, text: impl Into<String>) {
        self.flash = Some((text.into(), Instant::now()));
        unsafe {
            SetTimer(self.hwnd, TIMER_FLASH_ID, 2200, None);
        }
        self.request_repaint();
    }

    /// Show the in-app footer flash, plus a tray balloon toast when the window is hidden.
    fn show_toast(&mut self, text: impl Into<String>, warning: bool) {
        let msg: String = text.into();
        self.show_flash(msg.clone());
        if !self.is_visible_unminimized() && self.tray_added {
            let mut nid = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: self.hwnd,
                uID: 1,
                uFlags: NIF_INFO,
                dwInfoFlags: if warning { NIIF_WARNING } else { NIIF_INFO },
                ..Default::default()
            };
            crate::win_util::copy_wide(&mut nid.szInfoTitle, "Hoversage");
            crate::win_util::copy_wide(&mut nid.szInfo, &msg);
            unsafe {
                let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
            }
        }
    }

    fn export_snapshot(&mut self) {
        let filtered = UsageReport {
            providers: self
                .report
                .providers
                .iter()
                .filter(|p| !self.config.is_snapshot_hidden(p))
                .cloned()
                .collect(),
            updated_at: self.report.updated_at,
            daily_tokens: self.report.daily_tokens.clone(),
        };
        match report_text::save_csv_snapshot(&filtered) {
            Ok(name) => self.show_toast(format!("Saved {name}"), false),
            Err(err) => self.show_toast(format!("CSV export failed: {err}"), true),
        }
    }

    fn copy_summary(&mut self) {
        let text = report_text::summary(
            &self.report,
            &self.config.hidden_providers,
            &self.config.hidden_accounts,
            Utc::now(),
        );
        if copy_text(self.hwnd, &text) {
            self.show_flash("Copied usage summary");
        } else {
            self.show_flash("Could not copy to clipboard");
        }
    }

    fn copy_provider(&mut self, akey: AccountKey) {
        let Some(p) = self.report.providers.iter().find(|p| p.account_key() == akey) else {
            return;
        };
        let label = p.alert_label();
        let text = report_text::provider_summary(p, Utc::now());
        if copy_text(self.hwnd, &text) {
            self.show_flash(format!("Copied {label}"));
        } else {
            self.show_flash("Could not copy to clipboard");
        }
    }

    fn alert(&mut self, lines: &[String]) {
        if snooze_minutes_left(&mut self.alerts_snoozed_until, Instant::now()).is_some()
            || lines.is_empty()
            || !self.config.limit_alerts
            || !self.tray_added
        {
            return;
        }
        let title = if lines.iter().any(|l| l.ends_with("used up")) {
            "Usage limit reached"
        } else {
            "Usage limit getting close"
        };
        let mut body = lines.iter().take(4).cloned().collect::<Vec<_>>().join("\n");
        if lines.len() > 4 {
            body.push_str(&format!("\n+{} more", lines.len() - 4));
        }
        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: 1,
            uFlags: NIF_INFO,
            dwInfoFlags: NIIF_WARNING | NIIF_NOSOUND,
            ..Default::default()
        };
        for (dst, src) in [
            (&mut nid.szInfoTitle[..], title),
            (&mut nid.szInfo[..], body.as_str()),
        ] {
            crate::win_util::copy_wide(dst, src);
        }
        unsafe {
            if Shell_NotifyIconW(NIM_MODIFY, &nid).as_bool() && self.config.alert_sound {
                let _ = MessageBeep(MB_ICONEXCLAMATION);
            }
        }
    }

    /// Refresh shortly after the next visible limit resets, clearing any stale earlier timer.
    fn schedule_reset_refresh(&self) {
        self.kill_timer(TIMER_SOON_ID);
        if let Some(ms) = next_reset_refresh_delay_ms(&self.report, &self.config, Utc::now()) {
            unsafe {
                SetTimer(self.hwnd, TIMER_SOON_ID, ms, None);
            }
        }
    }

    fn icon_frame(&self) -> (IconFrame, bool) {
        let peak = self.peak_usage_percent();
        if self.reduced_motion {
            return (
                IconFrame {
                    fill: self.icon_fill.1,
                    peak,
                    spin: None,
                    glow: 0.0,
                    accent: self.config.accent,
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
            .refresh
            .is_refreshing
            .then(|| (now.duration_since(self.started).as_secs_f32() / 1.1).fract());
        let active = p < 1.0 || glow_t < 1.0 || spin.is_some();
        (
            IconFrame {
                fill,
                peak,
                spin,
                glow,
                accent: self.config.accent,
            },
            active,
        )
    }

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
        self.sync_window_icons();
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
        let needs_add = add_new || !self.tray_added;
        let include_tip = with_tip || needs_add;
        let frame_key = frame.key();
        let icon_changed =
            needs_add || self.tray_icon.is_none() || self.last_tray_icon_frame != Some(frame_key);
        if !icon_changed && !include_tip {
            return;
        }
        if icon_changed {
            let cached = self.tray_icon_cache.get(&frame_key).copied().or_else(|| {
                let created = create_tray_icon(frame)?;
                if self.tray_icon_cache.len() >= 24 {
                    let active_icon = self.tray_icon;
                    let old_entries: Vec<_> = self.tray_icon_cache.drain().collect();
                    unsafe {
                        for (_, ic) in old_entries {
                            if Some(ic) != active_icon {
                                let _ = DestroyIcon(ic);
                            }
                        }
                    }
                    if let (Some(k), Some(ic)) = (self.last_tray_icon_frame, active_icon) {
                        self.tray_icon_cache.insert(k, ic);
                    }
                }
                self.tray_icon_cache.insert(frame_key, created);
                Some(created)
            });
            if let Some(ic) = cached {
                self.last_tray_icon_frame = Some(frame_key);
                self.tray_icon = Some(ic);
            }
        }

        let mut flags = windows::Win32::UI::Shell::NOTIFY_ICON_DATA_FLAGS(0);
        if needs_add || include_tip {
            flags |= NIF_MESSAGE | NIF_TIP;
        }
        if needs_add || icon_changed {
            flags |= NIF_ICON;
        }
        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: 1,
            uFlags: flags,
            uCallbackMessage: WM_APP_TRAY,
            hIcon: self.tray_icon.unwrap_or_default(),
            ..Default::default()
        };

        if include_tip {
            let tip = self.build_tooltip();
            crate::win_util::copy_wide(&mut nid.szTip, &tip);
        }

        unsafe {
            let mut ok = if needs_add {
                Shell_NotifyIconW(NIM_ADD, &nid).as_bool()
            } else {
                Shell_NotifyIconW(NIM_MODIFY, &nid).as_bool()
            };
            if !needs_add && !ok {
                // Explorer may have restarted without delivering TaskbarCreated; re-add cleanly.
                self.tray_added = false;
                nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
                let tip = self.build_tooltip();
                crate::win_util::copy_wide(&mut nid.szTip, &tip);
                ok = Shell_NotifyIconW(NIM_ADD, &nid).as_bool();
            }
            if ok {
                self.tray_added = true;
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
            let current = self.tray_icon.take();
            let mut destroyed_current = false;
            for (_, ic) in self.tray_icon_cache.drain() {
                if Some(ic) == current {
                    destroyed_current = true;
                }
                let _ = DestroyIcon(ic);
            }
            if let Some(ic) = current {
                if !destroyed_current {
                    let _ = DestroyIcon(ic);
                }
            }
            self.last_tray_icon_frame = None;
            if let Some(ic) = self.win_icon_big.take() {
                let _ = SendMessageW(self.hwnd, WM_SETICON, WPARAM(ICON_BIG as usize), LPARAM(0));
                let _ = DestroyIcon(ic);
            }
            if let Some(ic) = self.win_icon_small.take() {
                let _ = SendMessageW(self.hwnd, WM_SETICON, WPARAM(ICON_SMALL as usize), LPARAM(0));
                let _ = DestroyIcon(ic);
            }
            self.last_win_icon_key = None;
        }
    }

    fn trigger_refresh(&mut self, manual: bool) {
        self.trigger_refresh_inner(manual, manual);
    }

    fn trigger_refresh_inner(&mut self, manual: bool, queue_if_busy: bool) {
        if manual {
            providers::clear_transient_backoffs();
        }
        if self.refresh.is_refreshing {
            if queue_if_busy {
                self.refresh.refresh_queued = true;
            }
            return;
        }
        let shared = Arc::clone(&self.shared_result);
        let previous = self.report.clone();
        let hwnd_raw = self.hwnd.0 as isize;
        let hidden = self.config.hidden_providers.clone();
        let hidden_accounts = self.config.hidden_accounts.clone();
        let aliases = self.config.hidden_profile_aliases.clone();

        let worker = std::thread::Builder::new().spawn(move || {
            let mut signal = RefreshSignal {
                hwnd_raw,
                shared,
                result: None,
            };
            signal.result = Some(providers::fetch_all_streaming(
                &hidden,
                &hidden_accounts,
                &aliases,
                Some(&previous),
                |report| signal.publish(RefreshUpdate::Progress(report)),
            ));
        });
        match worker {
            Ok(_) => {
                self.refresh.is_refreshing = true;
                self.refresh.refresh_queued = false;
                self.tick_icon();
                self.request_repaint();
            }
            Err(err) => eprintln!("Could not start refresh: {err}"),
        }
    }

    fn receive_refresh(&mut self) {
        let update = self
            .shared_result
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        let Some(update) = update else { return };
        self.invalidate_dashboard();
        if let Some(crossed) = self.refresh.apply(update, &mut self.report, &self.config) {
            self.last_sync_at = Some(Instant::now());
            self.alert(&crossed);
            self.schedule_reset_refresh();
        }
        if !self.refresh.is_refreshing {
            self.add_or_update_tray(false);
        }
        if self.is_visible_unminimized() {
            if !self.in_size_move {
                self.position_and_resize(Place::Keep, false);
            }
            self.request_repaint();
        }
        if !self.refresh.is_refreshing && std::mem::take(&mut self.refresh.refresh_queued) {
            self.trigger_refresh(false);
        }
    }

    fn reset_refresh_timer(&self) {
        self.kill_timer(TIMER_REFRESH_ID);
        unsafe {
            let ms = (self.config.refresh_interval_secs.clamp(30, 3600) as u32) * 1000;
            SetTimer(self.hwnd, TIMER_REFRESH_ID, ms, None);
        }
    }

    fn position_and_resize(&mut self, place: Place, show: bool) {
        unsafe {
            let mut cursor = POINT { x: 0, y: 0 };
            let _ = GetCursorPos(&mut cursor);
            let mut current = RECT::default();
            let has_rect =
                GetWindowRect(self.hwnd, &mut current).is_ok() && current.right > current.left;
            let keep = matches!(place, Place::Keep) && has_rect;
            let saved = match place {
                Place::Open { .. } => self.config.popup_pos,
                Place::Keep | Place::Snap(_) => None,
            };
            let approx_w = (POPUP_WIDTH_DIP * self.dpi() / 96.0).round() as i32;

            let (anchor, mon) = if keep {
                (
                    Some((current.left, current.bottom)),
                    MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST),
                )
            } else if let Some((x, bottom)) = saved {
                let probe = POINT {
                    x: x.saturating_add(approx_w / 2),
                    y: bottom.saturating_sub(1),
                };
                (
                    Some((x, bottom)),
                    MonitorFromPoint(probe, MONITOR_DEFAULTTONEAREST),
                )
            } else if matches!(place, Place::Snap(_)) && has_rect {
                (None, MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST))
            } else {
                (None, MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST))
            };
            let dpi = dpi_for_monitor(mon, self.dpi());
            let scale = dpi / 96.0;
            let desired_w = (POPUP_WIDTH_DIP * scale).round() as i32;
            let desired_h_dip = D2dRenderer::desired_height_dip(
                &self.report,
                &self.config,
                self.view,
                self.filter_active || self.rename.is_some(),
                &self.filter_query,
                self.hot_only,
            );
            let desired_h = (desired_h_dip * scale).round() as i32;
            let work = work_area(mon);
            let top_dock = anchor.is_some() && self.config.popup_docked_top;
            let inset = dock_margin(dpi);
            let margin = if anchor.is_none()
                || top_dock
                || anchor.is_some_and(|(_, b)| b == work.bottom - inset)
            {
                inset
            } else {
                0
            };
            let (phys_w, phys_h) = fit_popup(work, desired_w, desired_h, margin);

            let (x, y) = match (place, anchor) {
                (Place::Snap(preset), _) => dock_position(work, phys_w, phys_h, dpi, preset),
                (_, Some((ax, _))) if top_dock => (
                    ax.clamp(work.left, (work.right - phys_w).max(work.left)),
                    dock_position(work, phys_w, phys_h, dpi, SnapPreset::TopLeft).1,
                ),
                (_, Some((ax, bottom))) => (
                    ax.clamp(work.left, (work.right - phys_w).max(work.left)),
                    bottom
                        .saturating_sub(phys_h)
                        .clamp(work.top, (work.bottom - phys_h).max(work.top)),
                ),
                (_, None) => {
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

            let flags = SWP_NOZORDER | if show { SWP_SHOWWINDOW } else { SWP_NOACTIVATE };
            let _ = SetWindowPos(self.hwnd, None, x, y, phys_w, phys_h, flags);
        }
    }

    fn show_popup(&mut self, anchor_cursor: bool) {
        let already_visible = unsafe { IsWindowVisible(self.hwnd).as_bool() };
        let minimized = unsafe { IsIconic(self.hwnd).as_bool() };

        if (Utc::now() - self.report.updated_at).num_seconds() > 60 {
            self.trigger_refresh(false);
        }

        if already_visible && !minimized {
            unsafe {
                let _ = SetForegroundWindow(self.hwnd);
            }
            self.request_repaint();
            return;
        }

        if minimized {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_RESTORE);
                let _ = SetForegroundWindow(self.hwnd);
                SetTimer(self.hwnd, TIMER_TICK_ID, 30_000, None);
            }
            self.position_and_resize(Place::Keep, false);
            self.apply_opacity();
            self.request_repaint();
            return;
        }

        self.scroll_y = 0.0;
        let now = Instant::now();
        self.shown_at = now;
        self.intro_at = now;
        self.window_active = true;
        if let Some(r) = self.renderer.as_mut() {
            r.restart_intro();
            r.snap_scroll(0.0);
        }
        self.sync_window_styles(false, false);
        let place = Place::Open {
            cursor: anchor_cursor,
        };
        let prev_dpi = self.refresh_dpi();
        self.position_and_resize(place, true);
        if (self.refresh_dpi() - prev_dpi).abs() > 0.5 {
            self.position_and_resize(place, false);
        }
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOW);
            let _ = SetForegroundWindow(self.hwnd);
            SetTimer(self.hwnd, TIMER_TICK_ID, 30_000, None);
        }
        self.sync_window_icons();
        self.apply_opacity();
        self.request_repaint();
    }

    fn hide_popup(&mut self) {
        if self.keep_open || self.hiding {
            return;
        }
        self.hiding = true;
        self.window_active = false;
        self.tracking_mouse = false;
        self.client_leave_armed = false;
        self.nc_leave_armed = false;
        self.was_minimized = false;
        self.hover_point = None;
        self.last_hover_action = None;
        self.pressed_action = None;
        self.pressed_collapsed_card = None;
        self.dragging_scrollbar = false;
        self.in_size_move = false;
        unsafe {
            if GetCapture() == self.hwnd {
                let _ = ReleaseCapture();
            }
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
        self.focused_action = None;
        self.pending_focus_scroll = None;
        self.rename = None;
        self.filter_active = false;
        self.filter_high_surrogate = None;
        self.suppress_next_filter_char = false;
        self.last_hide_at = Some(Instant::now());
        self.flash = None;
        self.kill_timer(TIMER_TICK_ID);
        self.kill_timer(TIMER_FLASH_ID);
        self.set_anim_interval(0);
        if self.opacity_timer_on {
            self.kill_timer(TIMER_OPACITY_ID);
            self.opacity_timer_on = false;
        }
        let rest = self.config.window_opacity as f32;
        self.opacity_anim = (rest, rest, Instant::now());
        // Free GPU/Direct2D swapchain while hidden so idle RAM stays tiny
        self.discard_renderer_target();
        self.hiding = false;
    }

    fn minimize_window(&mut self) {
        if self.config.auto_hide_on_blur {
            self.hide_popup();
            return;
        }
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_MINIMIZE);
        }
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

    /// Smart tray / global-hotkey toggle:
    /// - Hidden or minimized -> show & focus
    /// - Visible & behind another window -> bring to front & focus
    /// - Visible & already foreground (or just deactivated by clicking tray) -> hide to tray
    fn toggle_popup(&mut self, from_tray: bool) {
        unsafe {
            if IsWindowVisible(self.hwnd).as_bool() {
                if IsIconic(self.hwnd).as_bool() {
                    self.show_popup(false);
                    return;
                }
                let is_fg = GetForegroundWindow() == self.hwnd;
                let just_deactivated = from_tray
                    && self
                        .last_deactivated_at
                        .is_some_and(|t| t.elapsed().as_millis() < 260);
                if is_fg || just_deactivated {
                    self.hide_popup();
                } else {
                    self.show_popup(false);
                }
                return;
            }
        }
        // Debounce click-tray-while-open in auto-hide mode
        if from_tray {
            if let Some(t) = self.last_hide_at {
                if t.elapsed().as_millis() < 220 {
                    return;
                }
            }
        }
        self.show_popup(from_tray);
    }

    fn reset_window(&mut self) {
        self.config.popup_pos = None;
        self.config.popup_docked_top = false;
        self.config.custom_height_dip = None;
        self.config.save_async();
        let prev_dpi = self.refresh_dpi();
        self.position_and_resize(Place::Open { cursor: false }, false);
        if (self.refresh_dpi() - prev_dpi).abs() > 0.5 {
            self.position_and_resize(Place::Open { cursor: false }, false);
        }
        self.show_flash("Reset window position & size");
    }

    fn snap_window(&mut self, preset: SnapPreset, label: &'static str) {
        self.position_and_resize(Place::Snap(preset), false);
        let mut r = RECT::default();
        if unsafe { GetWindowRect(self.hwnd, &mut r) }.is_ok() {
            self.config.popup_pos = Some((r.left, r.bottom));
            self.config.popup_docked_top =
                matches!(preset, SnapPreset::TopLeft | SnapPreset::TopRight);
            self.config.save_async();
        }
        self.show_flash(label);
    }

    fn build_context_menu(&mut self) -> Option<(PopupMenu, HWND)> {
        unsafe {
            let menu = CreatePopupMenu().ok()?;
            let owner = PopupMenu(menu);
            let check = |on: bool| {
                if on {
                    MF_STRING | MF_CHECKED
                } else {
                    MF_STRING | MF_UNCHECKED
                }
            };
            let visible =
                IsWindowVisible(self.hwnd).as_bool() && !IsIconic(self.hwnd).as_bool();
            let version =
                windows::core::HSTRING::from(format!("Hoversage {}", env!("CARGO_PKG_VERSION")));
            let _ = AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, &version);
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = AppendMenuW(
                menu,
                MF_STRING,
                MENU_OPEN,
                if visible {
                    w!("Hide to Tray")
                } else {
                    w!("Open Hoversage")
                },
            );
            let _ = AppendMenuW(menu, MF_STRING, MENU_REFRESH, w!("Refresh Now"));
            let _ = AppendMenuW(menu, MF_STRING, MENU_COPY, w!("Copy Usage Summary"));
            let _ = AppendMenuW(menu, MF_STRING, MENU_HISTORY, w!("Token History (30d)"));
            let _ = AppendMenuW(menu, MF_STRING, MENU_EXPORT, w!("Export CSV Snapshot"));
            let _ = AppendMenuW(menu, MF_STRING, MENU_SETTINGS, w!("Settings"));
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = AppendMenuW(
                menu,
                check(self.config.always_on_top),
                MENU_PIN,
                w!("Always on Top"),
            );
            let _ = AppendMenuW(
                menu,
                check(self.config.compact_mode),
                MENU_COMPACT,
                w!("Compact Mode"),
            );
            let _ = AppendMenuW(menu, MF_STRING, MENU_SNAP_BR, w!("Snap Bottom-Right"));
            let _ = AppendMenuW(menu, MF_STRING, MENU_SNAP_TR, w!("Snap Top-Right"));
            let _ = AppendMenuW(menu, MF_STRING, MENU_SNAP_CENTER, w!("Snap Center"));
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = AppendMenuW(
                menu,
                check(self.autostart_enabled),
                MENU_AUTOSTART,
                w!("Start with Windows"),
            );
            let _ = AppendMenuW(
                menu,
                check(self.shortcut_enabled),
                MENU_SHORTCUT,
                w!("Windows Search Shortcut"),
            );
            let _ = AppendMenuW(
                menu,
                check(self.config.limit_alerts),
                MENU_ALERTS,
                w!("Limit Alerts"),
            );
            if let Some(left) = snooze_minutes_left(&mut self.alerts_snoozed_until, Instant::now()) {
                let label = windows::core::HSTRING::from(format!("Unsnooze Alerts ({left}m left)"));
                let _ = AppendMenuW(menu, MF_STRING, MENU_UNSNOOZE, &label);
            } else {
                let _ = AppendMenuW(menu, MF_STRING, MENU_SNOOZE, w!("Snooze Alerts (1h)"));
            }
            let _ = AppendMenuW(menu, check(self.hot_only), MENU_HOT, w!("Show Hot Only"));
            let hotkey_label = windows::core::HSTRING::from(format!(
                "Global Hotkey: {}",
                self.config.effective_hotkey_preset().label()
            ));
            let _ = AppendMenuW(menu, MF_STRING, MENU_HOTKEY, &hotkey_label);
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = AppendMenuW(menu, MF_STRING, MENU_UPDATES, w!("Check for Updates"));
            let _ = AppendMenuW(menu, MF_STRING, MENU_QUIT, w!("Quit"));

            Some((owner, self.hwnd))
        }
    }

    fn request_repaint(&self) {
        unsafe {
            let _ = InvalidateRect(self.hwnd, None, false);
        }
    }

    fn scroll_by(&mut self, delta: f32) {
        let max_scroll = (self.content_height - self.viewport_height).max(0.0);
        let next = (self.scroll_y + delta).clamp(0.0, max_scroll);
        if (next - self.scroll_y).abs() > 0.01 {
            self.scroll_y = next;
            self.request_repaint();
        }
    }

    fn is_in_scrollbar_zone(&self, x: f32, y: f32) -> bool {
        self.rename.is_none()
            && self.content_height > self.viewport_height + 2.0
            && x >= POPUP_WIDTH_DIP - 12.0
            && y >= HEADER_H
            && y <= HEADER_H + self.viewport_height
    }

    fn scroll_to_scrollbar_y(&mut self, y: f32) {
        let max_scroll = (self.content_height - self.viewport_height).max(0.0);
        if max_scroll <= 0.0 {
            return;
        }
        let ratio = (self.viewport_height / self.content_height).clamp(0.15, 1.0);
        let track_h = (self.viewport_height - 12.0).max(1.0);
        let thumb_h = track_h * ratio;
        let travel = (track_h - thumb_h).max(1.0);
        let track_top = HEADER_H + 6.0;
        let frac = ((y - track_top - thumb_h * 0.5) / travel).clamp(0.0, 1.0);
        let next = frac * max_scroll;
        if (next - self.scroll_y).abs() > 0.1 {
            self.scroll_y = next;
            self.snap_scroll(next);
            self.request_repaint();
        }
    }

    fn update_filter(&mut self) {
        self.invalidate_dashboard();
        self.focused_action = None;
        self.scroll_y = 0.0;
        self.snap_scroll(0.0);
        self.clear_hover();
        self.position_and_resize(Place::Keep, false);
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
        let max_scroll = (self.content_height - self.viewport_height).max(0.0);
        // When Tab reaches the edge of the visible body while more scrollable items exist off-screen,
        // scroll to reveal them and let the next paint focus the newly exposed control.
        if !self.body_zones.is_empty() && max_scroll > 0.5 {
            let step = (self.viewport_height * 0.45).max(80.0);
            if !reverse
                && current == Some(self.body_zones.end.saturating_sub(1))
                && self.scroll_y < max_scroll - 0.5
            {
                self.scroll_by(step);
                self.snap_scroll(self.scroll_y);
                self.pending_focus_scroll = Some(false);
                self.request_repaint();
                return;
            }
            if reverse && current == Some(self.body_zones.start) && self.scroll_y > 0.5 {
                self.scroll_by(-step);
                self.snap_scroll(self.scroll_y);
                self.pending_focus_scroll = Some(true);
                self.request_repaint();
                return;
            }
        }
        self.pending_focus_scroll = None;
        let index = match (current, reverse) {
            (Some(i), false) => (i + 1) % count,
            (Some(i), true) => (i + count - 1) % count,
            (None, false) => 0,
            (None, true) => count - 1,
        };
        self.focused_action = Some(self.hit_zones[index].action);
        // Nudge scroll when Tab lands on a partially clipped row at the top/bottom of the body.
        let r = self.hit_zones[index].rect;
        let body_top = HEADER_H + 1.0;
        let body_bottom = body_top + self.viewport_height - 2.0;
        if r.top >= body_top - 0.5 && r.bottom <= body_bottom + 0.5 {
            if r.top < body_top + 6.0 && self.scroll_y > 0.0 {
                self.scroll_by(-34.0);
            } else if r.bottom > body_bottom - 6.0 && self.scroll_y < max_scroll {
                self.scroll_by(34.0);
            }
        }
        self.request_repaint();
    }

    fn set_view(&mut self, view: ViewMode) {
        self.hit_zones.clear();
        self.body_zones = 0..0;
        self.pending_focus_scroll = None;
        self.card_bounds.clear();
        self.rename = None;
        self.filter_active = false;
        self.filter_high_surrogate = None;
        self.suppress_next_filter_char = false;
        self.focused_action = None;
        self.view = view;
        self.scroll_y = 0.0;
        self.snap_scroll(0.0);
        self.clear_hover();
        self.intro_at = Instant::now();
        self.position_and_resize(Place::Keep, false);
        self.request_repaint();
    }

    fn hit_test_action(&self, x: f32, y: f32) -> Option<(usize, UiAction)> {
        self.hit_zones.iter().enumerate().find_map(|(idx, z)| {
            (x >= z.rect.left && x <= z.rect.right && y >= z.rect.top && y <= z.rect.bottom)
                .then_some((idx, z.action))
        })
    }

    fn finish_rename(&mut self, save: bool) {
        let Some(edit) = self.rename.take() else {
            return;
        };
        if save {
            let mut config = self.config.clone();
            let nickname = config.set_account_nickname(&edit.key, &edit.text);
            if !config.save() {
                self.rename = Some(edit);
                self.show_toast("Could not save nickname", true);
                return;
            }
            self.config = config;
            self.invalidate_dashboard();
            self.report.apply_nicknames(&self.config.account_nicknames);
            self.add_or_update_tray(false);
            let message = if nickname.is_some() {
                "Nickname saved"
            } else {
                "Default name restored"
            };
            self.show_toast(message, false);
        }
        self.scroll_y = edit.previous_scroll;
        self.snap_scroll(self.scroll_y);
        self.hit_zones.clear();
        self.card_bounds.clear();
        self.position_and_resize(Place::Keep, false);
        self.request_repaint();
    }

    fn handle_action(&mut self, action: UiAction) {
        // All sort, visibility, pin and period changes go through this entry point.
        self.invalidate_dashboard();
        match action {
            UiAction::OpenHistory => {
                if self.view == ViewMode::History {
                    self.set_view(ViewMode::Dashboard);
                } else {
                    self.set_view(ViewMode::History);
                }
            }
            UiAction::ExportHistory => match report_text::save_history_csv(&self.report) {
                Ok(name) => self.show_toast(format!("Saved {name}"), false),
                Err(err) => self.show_toast(format!("CSV export failed: {err}"), true),
            },
            UiAction::CopyHistoryAccount(akey) => {
                if let Some(snap) = self.report.providers.iter().find(|p| p.account_key() == akey) {
                    let days = crate::history::recent(&self.report, 30);
                    let total: u64 = days
                        .iter()
                        .fold(0u64, |acc, day| acc.saturating_add(day.1));
                    let count: u64 = snap
                        .daily_tokens
                        .iter()
                        .fold(0u64, |acc, day| acc.saturating_add(day.1));
                    let share = report_text::format_share(count, total);
                    let text = format!(
                        "{} (30d): {} tokens ({share} of 30d total)",
                        snap.display_name(),
                        grouped_count(count)
                    );
                    if copy_text(self.hwnd, &text) {
                        self.show_flash(format!("Copied 30d: {}", snap.display_name()));
                    } else {
                        self.show_toast("Could not copy to clipboard", true);
                    }
                }
            }
            UiAction::Refresh | UiAction::EmptyRefresh => {
                self.trigger_refresh(true);
            }
            UiAction::ToggleAlwaysOnTop | UiAction::SettingsAlwaysOnTop => {
                self.config.always_on_top = !self.config.always_on_top;
                self.config.save_async();
                self.sync_window_styles(false, true);
                self.show_flash(if self.config.always_on_top {
                    "Pinned on top"
                } else {
                    "Unpinned"
                });
            }
            UiAction::ToggleTheme => {
                self.config.theme_follows_system = false;
                self.config.theme = match self.config.theme {
                    ThemeMode::Dark => ThemeMode::Light,
                    ThemeMode::Light => ThemeMode::Dark,
                };
                self.config.save_async();
                self.sync_dwm_style();
                self.request_repaint();
            }
            UiAction::CycleTheme => {
                self.config.cycle_theme(system_theme());
                self.config.save_async();
                self.sync_dwm_style();
                self.request_repaint();
            }
            UiAction::CycleAccent => {
                self.config.accent = self.config.accent.cycle();
                self.config.save_async();
                self.add_or_update_tray(false);
                self.show_flash(format!("Accent: {}", self.config.accent.label()));
            }
            UiAction::ToggleSettings | UiAction::EmptyOpenSettings => {
                let next = match self.view {
                    ViewMode::Settings => ViewMode::Dashboard,
                    _ => ViewMode::Settings,
                };
                self.set_view(next);
            }
            UiAction::CloseSubView => {
                self.set_view(ViewMode::Dashboard);
            }
            UiAction::ToggleShortcuts => {
                let next = match self.view {
                    ViewMode::Shortcuts => ViewMode::Dashboard,
                    _ => ViewMode::Shortcuts,
                };
                self.set_view(next);
            }
            UiAction::MinimizeWindow => {
                self.minimize_window();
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
                self.config.save_async();
                self.add_or_update_tray(false);
                self.request_repaint();
            }
            UiAction::SetTokenPeriod(period) => {
                if self.config.token_period != period {
                    self.config.token_period = period;
                    self.config.save_async();
                    self.position_and_resize(Place::Keep, false);
                    self.show_flash(format!("Tokens: {}", period.label()));
                }
            }
            UiAction::CycleTokenPeriod => {
                self.handle_action(UiAction::SetTokenPeriod(self.config.token_period.cycle()));
            }
            UiAction::ToggleProviderIcons => {
                self.config.show_provider_icons = !self.config.show_provider_icons;
                self.config.save_async();
                self.request_repaint();
            }
            UiAction::ToggleFavorite(akey) => {
                if let Some(p) = self
                    .report
                    .providers
                    .iter()
                    .find(|p| p.account_key() == akey)
                {
                    let offset = |cfg: &AppConfig| {
                        D2dRenderer::account_offset(
                            &self.report,
                            cfg,
                            &self.filter_query,
                            self.hot_only,
                            akey,
                        )
                    };
                    let anchor = self
                        .focused_action
                        .and_then(UiAction::card_account)
                        .filter(|&key| key == akey)
                        .map(|_| offset(&self.config));
                    let pinned = self.config.toggle_pinned_account(&p.key());
                    let verb = if pinned { "Pinned" } else { "Unpinned" };
                    let message = format!("{verb} {}", p.alert_label());
                    if let Some(before) = anchor {
                        self.scroll_by(offset(&self.config) - before);
                        self.snap_scroll(self.scroll_y);
                    }
                    self.config.save_async();
                    self.show_toast(message, false);
                }
            }
            UiAction::ToggleShowTotalTokens => {
                self.config.show_total_tokens = !self.config.show_total_tokens;
                self.config.save_async();
                self.position_and_resize(Place::Keep, false);
                self.request_repaint();
            }
            UiAction::ToggleAmbientMotion => {
                self.config.ambient_motion = !self.config.ambient_motion;
                self.config.save_async();
                self.show_flash(if self.config.ambient_motion {
                    "Ambient motion: On"
                } else {
                    "Ambient motion: Off"
                });
            }
            UiAction::CycleSortOrder => {
                self.config.sort_order = self.config.sort_order.cycle();
                self.config.save_async();
                self.show_flash(format!("Order: {}", self.config.sort_order.label()));
            }
            UiAction::CycleRefreshInterval => {
                self.config.cycle_refresh_interval();
                self.config.save_async();
                self.reset_refresh_timer();
                self.schedule_reset_refresh();
                self.request_repaint();
            }
            UiAction::ToggleAutostart => {
                let target = !self.autostart_enabled;
                match autostart::set_enabled(target) {
                    Ok(()) => {
                        self.autostart_enabled = autostart::is_enabled();
                        self.request_repaint();
                    }
                    Err(_) => self.show_flash("Could not update Startup setting"),
                }
            }
            UiAction::ToggleShortcut => {
                let target = !self.shortcut_enabled;
                match shortcut::set_enabled(target) {
                    Ok(()) => {
                        self.shortcut_enabled = shortcut::is_installed();
                        self.show_flash(if self.shortcut_enabled {
                            "Added to Windows Search"
                        } else {
                            "Removed Windows Search shortcut"
                        });
                    }
                    Err(_) => self.show_flash("Could not update Start Menu shortcut"),
                }
            }
            UiAction::ToggleShowDisconnected => {
                self.config.show_disconnected = !self.config.show_disconnected;
                self.config.save_async();
                self.position_and_resize(Place::Keep, false);
                self.request_repaint();
            }
            UiAction::CycleAlertPreset => {
                self.config.alert_preset = self.config.alert_preset.cycle();
                self.config.save_async();
                self.request_repaint();
            }
            UiAction::ToggleHotOnly | UiAction::EmptyShowAll => {
                self.hot_only = !self.hot_only;
                if self.view == ViewMode::Dashboard {
                    self.filter_active = false;
                    self.update_filter();
                }
            }
            UiAction::ToggleAlertSound => {
                self.config.alert_sound = !self.config.alert_sound;
                if !self.config.save() {
                    self.config.alert_sound = !self.config.alert_sound;
                    self.show_toast("Could not save alert sound", true);
                }
                self.request_repaint();
            }
            UiAction::ToggleLimitAlerts => {
                self.config.limit_alerts = !self.config.limit_alerts;
                self.config.save_async();
                self.request_repaint();
            }
            UiAction::ToggleAutoHide => {
                self.config.auto_hide_on_blur = !self.config.auto_hide_on_blur;
                self.config.save_async();
                self.sync_window_styles(true, false);
                self.sync_window_icons();
                self.show_flash(if self.config.auto_hide_on_blur {
                    "Auto-hide on click away: On"
                } else {
                    "Window stays open on screen"
                });
            }
            UiAction::ToggleCompactMode => {
                self.config.compact_mode = !self.config.compact_mode;
                self.config.save_async();
                self.position_and_resize(Place::Keep, false);
                self.show_flash(if self.config.compact_mode {
                    "Compact mode: On"
                } else {
                    "Full mode: On"
                });
            }
            UiAction::CycleOpacity => {
                self.config.cycle_opacity();
                self.config.save_async();
                self.apply_opacity();
                self.show_flash(format!("Opacity: {}", self.config.opacity_label()));
            }
            UiAction::ToggleGlobalHotkey => {
                self.cycle_hotkey_preset();
            }
            UiAction::ToggleProviderVisibility(pid) => {
                let mut needs_fetch = false;
                if self.config.hidden_providers.contains(&pid) {
                    self.config.hidden_providers.remove(&pid);
                    let now = Utc::now();
                    let mut found_any = false;
                    for p in self.report.providers.iter().filter(|p| p.id == pid) {
                        found_any = true;
                        if matches!(p.status, ProviderStatus::NotDetected | ProviderStatus::Stale)
                            || (now - p.fetched_at).num_seconds() > 60
                        {
                            needs_fetch = true;
                        }
                    }
                    if !found_any {
                        needs_fetch = true;
                    }
                } else {
                    self.config.hidden_providers.insert(pid);
                }
                self.config.save_async();
                if needs_fetch {
                    self.trigger_refresh_inner(false, true);
                }
                self.add_or_update_tray(false);
                self.position_and_resize(Place::Keep, false);
                self.request_repaint();
            }
            UiAction::ShowAllProviders => {
                let had_hidden = !self.config.hidden_providers.is_empty()
                    || !self.config.hidden_accounts.is_empty();
                if had_hidden {
                    self.config.hidden_providers.clear();
                    self.config.hidden_accounts.clear();
                    self.config.hidden_profile_aliases.clear();
                    self.config.save_async();
                    self.trigger_refresh_inner(false, true);
                    self.add_or_update_tray(false);
                    self.position_and_resize(Place::Keep, false);
                    self.show_flash("All providers visible");
                }
            }
            UiAction::ToggleAccountVisibility(akey) => {
                if let Some(snap) = self.report.providers.iter().find(|p| p.account_key() == akey) {
                    let key = snap.key();
                    let pid = snap.id;
                    let was_not_detected = snap.status == ProviderStatus::NotDetected;
                    let is_stale = snap.status == ProviderStatus::Stale
                        || (Utc::now() - snap.fetched_at).num_seconds() > 60;
                    let name = snap.display_name().to_owned();
                    let mut unhid = false;
                    if self.config.hidden_providers.contains(&pid) {
                        self.config.hidden_providers.remove(&pid);
                        for sibling in self.report.providers.iter().filter(|p| p.id == pid) {
                            let sk = sibling.key();
                            if sk != key {
                                self.config.hide_account(sibling);
                            }
                        }
                        self.config.show_account(&key);
                        unhid = true;
                    } else if self.config.show_account(&key) {
                        unhid = true;
                    } else {
                        self.config.hide_account(snap);
                    }
                    self.config.save_async();
                    if unhid && (was_not_detected || is_stale) {
                        self.trigger_refresh_inner(false, true);
                    }
                    if !unhid && self.view == ViewMode::Dashboard {
                        self.show_toast(format!("Hidden {name} — re-enable in Settings"), false);
                    }
                    self.add_or_update_tray(false);
                    self.position_and_resize(Place::Keep, false);
                    self.request_repaint();
                }
            }
            UiAction::ToggleCollapseCard(akey) => {
                if let Some(snap) = self.report.providers.iter().find(|p| p.account_key() == akey) {
                    let key = snap.key();
                    if !self.config.collapsed_providers.remove(&key) {
                        self.config.collapsed_providers.insert(key);
                    }
                    self.config.save_async();
                    self.position_and_resize(Place::Keep, false);
                    self.request_repaint();
                }
            }
            UiAction::CopyProvider(akey) => {
                self.copy_provider(akey);
            }
            UiAction::RenameAccount(key) => {
                let Some(p) = self.report.providers.iter().find(|p| p.account_key() == key) else {
                    return;
                };
                self.rename = Some(RenameEdit::new(p, self.scroll_y));
                self.filter_active = false;
                self.suppress_next_filter_char = false;
                self.scroll_y = 0.0;
                self.snap_scroll(0.0);
                self.hit_zones.clear();
                self.card_bounds.clear();
                self.position_and_resize(Place::Keep, false);
                self.request_repaint();
            }
            UiAction::FocusRename => {
                if let Some(edit) = &mut self.rename {
                    edit.selected = false;
                    self.request_repaint();
                }
            }
            UiAction::SaveRename => self.finish_rename(true),
            UiAction::CancelRename => self.finish_rename(false),
            UiAction::OpenSearch => {
                self.filter_high_surrogate = None;
                self.suppress_next_filter_char = false;
                if self.filter_active || !self.filter_query.is_empty() || self.hot_only {
                    self.filter_active = false;
                    self.filter_query.clear();
                    self.hot_only = false;
                } else {
                    self.filter_active = true;
                }
                self.update_filter();
            }
            UiAction::FocusFilter => {
                self.filter_high_surrogate = None;
                self.filter_active = true;
                self.suppress_next_filter_char = false;
                self.update_filter();
            }
            UiAction::ClearFilter | UiAction::EmptyClearSearch => {
                self.filter_high_surrogate = None;
                self.filter_active = false;
                self.suppress_next_filter_char = false;
                self.filter_query.clear();
                self.hot_only = false;
                self.update_filter();
            }
            UiAction::OpenUsagePage(akey) | UiAction::OpenConsoleLink(akey) => {
                if let Some(url) = self
                    .report
                    .providers
                    .iter()
                    .find(|p| p.account_key() == akey)
                    .and_then(|p| p.id.usage_url())
                {
                    open_url(self.hwnd, url);
                }
            }
        }
    }

    fn paint_to_dc(&mut self, hdc: HDC, use_hwnd: bool) {
        unsafe {
            let mut rc = RECT::default();
            let _ = GetClientRect(self.hwnd, &mut rc);
            let phys_w = (rc.right - rc.left).max(1) as u32;
            let phys_h = (rc.bottom - rc.top).max(1) as u32;
            let dpi = self.dpi();

            // Lazy Direct2D initialization so `--tray` mode never loads d2d1.dll / dwrite.dll until opened.
            if self.ensure_renderer().is_none() {
                return;
            }
            let ui_state = UiState {
                report: &self.report,
                config: &self.config,
                view: self.view,
                is_refreshing: self.refresh.is_refreshing,
                autostart_enabled: self.autostart_enabled,
                shortcut_enabled: self.shortcut_enabled,
                window_active: self.window_active,
                dragging_scrollbar: self.dragging_scrollbar,
                scroll_y: self.scroll_y,
                hover_point: self.hover_point,
                pressed_action: self.pressed_action,
                focused_action: self.focused_action,
                hot_only: self.hot_only,
                filter_active: self.filter_active,
                filter_query: &self.filter_query,
                rename: self.rename.as_ref().map(|edit| (edit.text.as_str(), edit.selected)),
                open_t: self.shown_at.elapsed().as_secs_f32(),
                intro_t: self.intro_at.elapsed().as_secs_f32(),
                time: self.started.elapsed().as_secs_f32(),
                sync_pulse_t: self.last_sync_at.map(|t| t.elapsed().as_secs_f32()),
                reduced_motion: self.reduced_motion,
                flash: self
                    .flash
                    .as_ref()
                    .map(|(text, at)| (text.as_str(), at.elapsed().as_secs_f32())),
            };

            let renderer = self.renderer.as_mut().unwrap();
            renderer.prepare_dashboard(&ui_state);
            let is_layered =
                (GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE) as u32 & WS_EX_LAYERED.0) != 0;
            let render_res = if use_hwnd && !is_layered {
                renderer
                    .render_hwnd(self.hwnd, phys_w, phys_h, dpi, &ui_state)
                    .or_else(|_| renderer.render(hdc, phys_w, phys_h, dpi, &ui_state))
            } else {
                renderer.render(hdc, phys_w, phys_h, dpi, &ui_state)
            };

            if let Ok(outcome) = render_res {
                self.hit_zones = outcome.hit_zones;
                self.body_zones = outcome.body_zones;
                self.card_bounds = outcome.card_bounds;
                self.content_height = outcome.content_height;
                self.viewport_height = outcome.viewport_height;
                let max_scroll = (self.content_height - self.viewport_height).max(0.0);
                self.scroll_y = self.scroll_y.clamp(0.0, max_scroll);
                if let Some(reverse) = self.pending_focus_scroll.take() {
                    let body = &self.hit_zones[self.body_zones.clone()];
                    let prev_idx = body
                        .iter()
                        .position(|z| Some(z.action) == self.focused_action);
                    let next = match (prev_idx, reverse) {
                        (Some(i), false) if i + 1 < body.len() => Some(body[i + 1].action),
                        (Some(_), false) if self.scroll_y >= max_scroll - 0.5 => self
                            .hit_zones
                            .get(self.body_zones.end)
                            .or_else(|| self.hit_zones.first())
                            .map(|z| z.action),
                        (Some(_), false) => None,
                        (Some(i), true) if i > 0 => Some(body[i - 1].action),
                        (Some(_), true) if self.scroll_y <= 0.5 => self
                            .body_zones
                            .start
                            .checked_sub(1)
                            .and_then(|i| self.hit_zones.get(i))
                            .or_else(|| self.hit_zones.last())
                            .map(|z| z.action),
                        (Some(_), true) => None,
                        (None, false) => body.first().map(|z| z.action),
                        (None, true) => body.last().map(|z| z.action),
                    };
                    if let Some(action) = next {
                        self.focused_action = Some(action);
                        self.request_repaint();
                    }
                }
                let visible = self.is_visible_unminimized();
                // Pause idle ambient repaints completely when unfocused & not hovered/syncing
                // so desktop mode burns ~0.0% idle CPU in the background.
                let allow_ambient =
                    self.window_active || self.tracking_mouse || self.refresh.is_refreshing;
                let ms = if !visible {
                    0
                } else if outcome.animating {
                    16
                } else if outcome.ambient && allow_ambient {
                    84
                } else if outcome.caret_blink && self.window_active {
                    outcome.next_wake_ms.map_or(500, |w| w.min(500))
                } else if allow_ambient || self.flash.is_some() {
                    outcome.next_wake_ms.unwrap_or(0)
                } else {
                    0
                };
                self.set_anim_interval(ms);
            } else {
                self.hit_zones.clear();
                self.card_bounds.clear();
                self.set_anim_interval(0);
            }
        }
    }

    fn paint(&mut self) {
        unsafe {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(self.hwnd, &mut ps);
            self.paint_to_dc(hdc, true);
            let _ = EndPaint(self.hwnd, &ps);
        }
    }
}

/// Gracefully ask any running Hoversage instance to quit (removing its tray icon cleanly).
/// Returns true if a running instance was found and exited (or none was running).
pub fn request_quit() -> bool {
    use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
    use windows::Win32::System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE};
    unsafe {
        let replace_msg = RegisterWindowMessageW(REPLACE_MSG_NAME);
        let mut pids = Vec::new();
        let mut prev = HWND::default();
        while let Ok(existing) = FindWindowExW(None, prev, CLASS_NAME, None) {
            if existing.0.is_null() {
                break;
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(existing, Some(&mut pid));
            if pid != 0 && !pids.contains(&pid) {
                pids.push(pid);
            }
            if replace_msg != 0 {
                let _ = PostMessageW(existing, replace_msg, WPARAM(0), LPARAM(0));
            }
            prev = existing;
        }
        if pids.is_empty() {
            return true;
        }
        let deadline = Instant::now() + Duration::from_secs(3);
        for pid in pids {
            let rem_ms = deadline
                .saturating_duration_since(Instant::now())
                .as_millis()
                .min(3000) as u32;
            if rem_ms == 0 {
                break;
            }
            if let Ok(proc_h) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
                let _ = WaitForSingleObject(proc_h, rem_ms) == WAIT_OBJECT_0;
                let _ = CloseHandle(proc_h);
            }
        }
        FindWindowW(CLASS_NAME, None)
            .ok()
            .filter(|h| !h.0.is_null())
            .is_none()
    }
}

pub fn run(options: RunOptions) -> Result<(), String> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        set_app_user_model_id();

        let replace_msg = RegisterWindowMessageW(REPLACE_MSG_NAME);

        // Single instance (skipped in --keep-open preview mode). Launching the same exe
        // again brings the running window to front; a copy from another folder takes over.
        let _mutex_handle = if !options.keep_open {
            let acquire = || -> Result<(MutexHandle, bool), String> {
                let h = CreateMutexW(None, false, w!("Local\\HoversageSingleInstance"))
                    .map_err(|e| format!("Mutex error: {e}"))?;
                Ok((MutexHandle(h), GetLastError() == ERROR_ALREADY_EXISTS))
            };
            let (mut handle, mut running) = acquire()?;
            if running {
                let existing = FindWindowW(CLASS_NAME, None)
                    .ok()
                    .filter(|h| !h.0.is_null());
                let this = std::env::current_exe().ok();
                let other = existing.and_then(window_exe);
                let replace = match (&this, &other) {
                    (Some(a), Some(b)) => !a
                        .to_string_lossy()
                        .eq_ignore_ascii_case(&b.to_string_lossy()),
                    _ => false,
                };
                if let (true, Some(old)) = (replace, existing) {
                    // Send dedicated replace message first (v0.6.0+), then fallback to WM_CLOSE
                    // after 500ms in case the running instance is an older v0.5.0 build.
                    if replace_msg != 0 {
                        let _ = PostMessageW(old, replace_msg, WPARAM(0), LPARAM(0));
                    }
                    for attempt in 0..50 {
                        drop(handle);
                        std::thread::sleep(std::time::Duration::from_millis(100));
                        (handle, running) = acquire()?;
                        if !running {
                            break;
                        }
                        if attempt == 5 {
                            let _ = PostMessageW(old, WM_CLOSE, WPARAM(0), LPARAM(0));
                        }
                    }
                }
                if running {
                    if options.open_on_start {
                        if let Some(existing) = existing {
                            let mut pid = 0u32;
                            GetWindowThreadProcessId(existing, Some(&mut pid));
                            if pid != 0 {
                                let _ = AllowSetForegroundWindow(pid);
                            }
                            let _ =
                                PostMessageW(existing, WM_APP_SHOW_POPUP, WPARAM(0), LPARAM(0));
                        }
                    }
                    return Ok(());
                }
            }
            Some(handle)
        } else {
            None
        };

        let _com_guard =
            ComGuard::init_apartment().map_err(|e| format!("COM init failed: {e}"))?;

        let hinstance = GetModuleHandleW(None).map_err(|e| format!("GetModuleHandleW: {e}"))?;
        let cursors = CachedCursors::load();
        let res_icon_id = PCWSTR(std::ptr::without_provenance(1));
        let class_icon_big = LoadImageW(
            hinstance,
            res_icon_id,
            IMAGE_ICON,
            GetSystemMetrics(SM_CXICON),
            GetSystemMetrics(SM_CYICON),
            LR_DEFAULTCOLOR | LR_SHARED,
        )
        .ok()
        .map(|h| HICON(h.0))
        .unwrap_or_default();
        let class_icon_small = LoadImageW(
            hinstance,
            res_icon_id,
            IMAGE_ICON,
            GetSystemMetrics(SM_CXSMICON),
            GetSystemMetrics(SM_CYSMICON),
            LR_DEFAULTCOLOR | LR_SHARED,
        )
        .ok()
        .map(|h| HICON(h.0))
        .unwrap_or(class_icon_big);
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinstance.into(),
            hIcon: class_icon_big,
            hIconSm: class_icon_small,
            hCursor: cursors.arrow,
            lpszClassName: CLASS_NAME,
            ..Default::default()
        };
        if RegisterClassExW(&wc) == 0 {
            return Err(format!(
                "RegisterClassExW failed: {}",
                windows::core::Error::from_win32()
            ));
        }

        // Defer Direct2D / DirectWrite init until the window is actually opened (`--tray` stays ultra-light).
        let config = AppConfig::load();
        let (autostart_enabled, shortcut_enabled) = if !options.keep_open {
            (autostart::sync_path(), shortcut::sync_if_installed())
        } else {
            (autostart::is_enabled(), shortcut::is_installed())
        };
        let mut report =
            providers::cached_report(&config.hidden_providers, &config.hidden_accounts)
                .unwrap_or_else(UsageReport::empty);
        report.apply_nicknames(&config.account_nicknames);
        let taskbar_created_msg = RegisterWindowMessageW(w!("TaskbarCreated"));
        let reduced_motion = query_reduced_motion(options.force_reduced_motion);

        let ex_style = if config.window_opacity < 100 {
            WS_EX_LAYERED
        } else {
            windows::Win32::UI::WindowsAndMessaging::WINDOW_EX_STYLE(0)
        } | if config.auto_hide_on_blur {
            WS_EX_TOOLWINDOW
        } else {
            WS_EX_APPWINDOW
        } | if config.always_on_top {
            WS_EX_TOPMOST
        } else {
            windows::Win32::UI::WindowsAndMessaging::WINDOW_EX_STYLE(0)
        };

        let init_opacity = config.window_opacity as f32;
        let mut state = Box::new(AppState {
            hwnd: HWND::default(),
            renderer: None,
            cached_dpi: 96.0,
            window_active: false,
            config,
            report,
            alerts_snoozed_until: None,
            shared_result: Arc::new(Mutex::new(None)),
            refresh: RefreshState::default(),
            view: ViewMode::Dashboard,
            autostart_enabled,
            shortcut_enabled,
            hotkey_registered: false,
            reduced_motion,
            force_reduced_motion: options.force_reduced_motion,
            scroll_y: 0.0,
            content_height: 0.0,
            viewport_height: 200.0,
            hover_point: None,
            last_hover_action: None,
            pressed_action: None,
            pressed_collapsed_card: None,
            dragging_scrollbar: false,
            focused_action: None,
            hot_only: false,
            filter_active: false,
            suppress_next_filter_char: false,
            filter_query: String::new(),
            filter_high_surrogate: None,
            rename: None,
            hit_zones: Vec::new(),
            body_zones: 0..0,
            pending_focus_scroll: None,
            card_bounds: Vec::new(),
            tracking_mouse: false,
            client_leave_armed: false,
            nc_leave_armed: false,
            was_minimized: false,
            syncing_style: false,
            hiding: false,
            in_size_move: false,
            sizing_start_h_dip: None,
            tray_icon: None,
            last_tray_icon_frame: None,
            tray_icon_cache: std::collections::HashMap::new(),
            win_icon_big: None,
            win_icon_small: None,
            last_win_icon_key: None,
            tray_added: false,
            taskbar_created_msg,
            replace_msg,
            last_hide_at: None,
            last_deactivated_at: None,
            keep_open: options.keep_open,
            started: Instant::now(),
            shown_at: Instant::now(),
            intro_at: Instant::now(),
            last_sync_at: None,
            anim_interval: 0,
            icon_fill: (0.0, 0.0, Instant::now()),
            icon_hover_at: None,
            icon_timer_on: false,
            opacity_anim: (init_opacity, init_opacity, Instant::now()),
            opacity_timer_on: false,
            flash: None,
            cursors,
        });

        let state_ptr = &mut *state as *mut AppState;

        let hwnd = CreateWindowExW(
            ex_style,
            CLASS_NAME,
            WINDOW_TITLE,
            WS_POPUP | WS_CLIPCHILDREN | WS_MINIMIZEBOX | WS_SYSMENU,
            0,
            0,
            POPUP_WIDTH_DIP as i32,
            300,
            None,
            None,
            hinstance,
            Some(state_ptr as *const core::ffi::c_void),
        )
        .map_err(|e| format!("CreateWindowExW failed: {e}"))?;

        {
            let app = &mut *state_ptr;
            app.hwnd = hwnd;
            app.refresh_dpi();
            app.resolve_theme();
            app.sync_dwm_style();
            app.apply_opacity();
            app.add_or_update_tray(true);
            app.sync_hotkey(false);
            app.reset_refresh_timer();
            app.trigger_refresh(false);

            if options.open_on_start {
                app.show_popup(false);
            }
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

        if IsWindow(hwnd).as_bool() {
            let _ = DestroyWindow(hwnd);
        }
        Ok(())
    }
}

fn search_focus(zones: &[HitZone], reverse: bool) -> Option<UiAction> {
    let mut actions = zones.iter().map(|z| z.action);
    if !reverse {
        if let Some(card) = actions.clone().find(|a| a.card_account().is_some()) {
            return Some(card);
        }
    }
    actions.find(|a| *a == UiAction::OpenSearch)
}

mod card_menu;
use card_menu::{card_at, card_menu, track_card_menu, PopupMenu};
#[cfg(test)]
use card_menu::{build_card_menu, card_command};

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        wnd_proc_inner(hwnd, msg, wparam, lparam)
    })) {
        Ok(res) => res,
        Err(_) => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut AppState;
            if !ptr.is_null() {
                if (*ptr).hotkey_registered {
                    let _ = UnregisterHotKey(hwnd, HOTKEY_TOGGLE_ID);
                    (*ptr).hotkey_registered = false;
                }
                AppConfig::flush_pending_saves();
                (*ptr).remove_tray();
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            }
            let _ = DestroyWindow(hwnd);
            PostQuitMessage(1);
            LRESULT(0)
        }
    }
}

unsafe fn wnd_proc_inner(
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
    if state.replace_msg != 0 && msg == state.replace_msg {
        let _ = EndMenu();
        let _ = DestroyWindow(hwnd);
        return LRESULT(0);
    }

    match msg {
        WM_CREATE => LRESULT(0),
        WM_ERASEBKGND => LRESULT(1),
        WM_CLOSE => {
            // Closing the desktop window (Alt+F4 or taskbar X) tucks it back into the tray.
            state.keep_open = false;
            state.hide_popup();
            LRESULT(0)
        }
        WM_QUERYENDSESSION => LRESULT(1),
        WM_ENDSESSION => {
            if wparam.0 != 0 {
                AppConfig::flush_pending_saves();
                state.remove_tray();
            }
            LRESULT(0)
        }
        WM_SIZE => {
            if wparam.0 == SIZE_MINIMIZED as usize {
                state.window_active = false;
                state.tracking_mouse = false;
                state.client_leave_armed = false;
                state.nc_leave_armed = false;
                state.was_minimized = true;
                state.hover_point = None;
                state.last_hover_action = None;
                state.pressed_action = None;
                state.pressed_collapsed_card = None;
                state.dragging_scrollbar = false;
                state.kill_timer(TIMER_TICK_ID);
                if state.opacity_timer_on {
                    state.kill_timer(TIMER_OPACITY_ID);
                    state.opacity_timer_on = false;
                }
                let rest = state.config.window_opacity as f32;
                state.opacity_anim = (rest, rest, Instant::now());
                state.set_anim_interval(0);
                state.discard_renderer_target();
            } else {
                let restored = std::mem::take(&mut state.was_minimized);
                if IsWindowVisible(hwnd).as_bool() {
                    SetTimer(hwnd, TIMER_TICK_ID, 30_000, None);
                }
                if restored {
                    state.apply_opacity();
                }
                state.request_repaint();
            }
            LRESULT(0)
        }
        WM_WINDOWPOSCHANGING => {
            let wp = lparam.0 as *mut WINDOWPOS;
            if !wp.is_null() && ((*wp).flags.0 & SWP_NOSIZE.0) == 0 && !IsIconic(hwnd).as_bool() {
                let mon = if ((*wp).flags.0 & SWP_NOMOVE.0) == 0 {
                    let proposed = RECT {
                        left: (*wp).x,
                        top: (*wp).y,
                        right: (*wp).x.saturating_add((*wp).cx),
                        bottom: (*wp).y.saturating_add((*wp).cy),
                    };
                    MonitorFromRect(&proposed, MONITOR_DEFAULTTONEAREST)
                } else {
                    MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST)
                };
                let (cx, cy) = clamp_window_size(
                    work_area(mon),
                    dpi_for_monitor(mon, state.dpi()),
                    POPUP_WIDTH_DIP,
                    MIN_POPUP_HEIGHT_DIP,
                    MAX_POPUP_HEIGHT_DIP,
                    (*wp).cy,
                );
                (*wp).cx = cx;
                (*wp).cy = cy;
            }
            LRESULT(0)
        }
        WM_SHOWWINDOW => {
            if wparam.0 != 0 {
                state.request_repaint();
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_DWMCOMPOSITIONCHANGED => {
            state.discard_renderer_target();
            state.sync_dwm_style();
            state.apply_opacity();
            state.request_repaint();
            LRESULT(0)
        }
        WM_GETMINMAXINFO => {
            let mmi = lparam.0 as *mut MINMAXINFO;
            if !mmi.is_null() {
                let scale = state.dpi() / 96.0;
                let w = (POPUP_WIDTH_DIP * scale).round() as i32;
                let min_h = (MIN_POPUP_HEIGHT_DIP * scale).round() as i32;
                let work = work_area(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST));
                let max_h = (work.bottom - work.top - 16)
                    .min((MAX_POPUP_HEIGHT_DIP * scale).round() as i32)
                    .max(min_h);
                (*mmi).ptMinTrackSize = POINT { x: w, y: min_h };
                (*mmi).ptMaxTrackSize = POINT { x: w, y: max_h };
            }
            LRESULT(0)
        }
        WM_PAINT => {
            state.paint();
            LRESULT(0)
        }
        WM_PRINTCLIENT => {
            state.paint_to_dc(HDC(wparam.0 as *mut core::ffi::c_void), false);
            LRESULT(0)
        }
        WM_HOTKEY => {
            if wparam.0 == HOTKEY_TOGGLE_ID as usize {
                let _ = EndMenu();
                state.toggle_popup(false);
            }
            LRESULT(0)
        }
        WM_APP_TRAY => {
            let event = (lparam.0 & 0xFFFF) as u32;
            match event {
                WM_LBUTTONUP => state.toggle_popup(true),
                WM_RBUTTONUP => {
                    // Drop the `&mut AppState` borrow before entering the modal menu loop,
                    // which re-enters `wnd_proc` for timers, paint, commands, and destroy.
                    if let Some((menu, menu_hwnd)) = state.build_context_menu() {
                        let _ = state;
                        let mut pt = POINT { x: 0, y: 0 };
                        let _ = GetCursorPos(&mut pt);
                        let _ = SetForegroundWindow(menu_hwnd);
                        let _ = TrackPopupMenu(
                            menu.0,
                            TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RIGHTBUTTON,
                            pt.x,
                            pt.y,
                            0,
                            menu_hwnd,
                            None,
                        );
                        let _ = PostMessageW(menu_hwnd, WM_NULL, WPARAM(0), LPARAM(0));
                    }
                }
                WM_MBUTTONUP => state.trigger_refresh(true),
                WM_MOUSEMOVE
                    if state
                        .icon_hover_at
                        .is_none_or(|t| t.elapsed().as_millis() > 1500) =>
                {
                    state.icon_hover_at = Some(Instant::now());
                    state.tick_icon();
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
            state.receive_refresh();
            LRESULT(0)
        }
        WM_TIMER => {
            match wparam.0 {
                TIMER_REFRESH_ID => {
                    state.receive_refresh();
                    state.trigger_refresh(false);
                }
                TIMER_ANIM_ID => {
                    if IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool() {
                        state.request_repaint();
                    } else {
                        state.set_anim_interval(0);
                    }
                }
                TIMER_ICON_ID => state.tick_icon(),
                TIMER_SOON_ID => {
                    let _ = KillTimer(hwnd, TIMER_SOON_ID);
                    state.receive_refresh();
                    state.trigger_refresh_inner(false, true);
                }
                TIMER_FLASH_ID => {
                    let _ = KillTimer(hwnd, TIMER_FLASH_ID);
                    state.flash = None;
                    state.request_repaint();
                }
                TIMER_OPACITY_ID => state.tick_opacity(),
                TIMER_TICK_ID
                    if state.view == ViewMode::Dashboard
                        && IsWindowVisible(hwnd).as_bool()
                        && !IsIconic(hwnd).as_bool() =>
                {
                    state.request_repaint();
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            let cmd = wparam.0 & 0xFFFF;
            match cmd {
                MENU_OPEN => {
                    if state.is_visible_unminimized() {
                        state.keep_open = false;
                        state.hide_popup();
                    } else {
                        state.show_popup(false);
                    }
                }
                MENU_REFRESH => state.trigger_refresh(true),
                MENU_PIN => state.handle_action(UiAction::ToggleAlwaysOnTop),
                MENU_COMPACT => state.handle_action(UiAction::ToggleCompactMode),
                MENU_AUTOSTART => state.handle_action(UiAction::ToggleAutostart),
                MENU_SHORTCUT => state.handle_action(UiAction::ToggleShortcut),
                MENU_HOT => state.handle_action(UiAction::ToggleHotOnly),
                MENU_ALERTS => state.handle_action(UiAction::ToggleLimitAlerts),
                MENU_SNOOZE => {
                    state.alerts_snoozed_until = Some(Instant::now() + ALERT_SNOOZE);
                    state.show_toast("Limit alerts snoozed for 1 hour", false);
                }
                MENU_UNSNOOZE => {
                    state.alerts_snoozed_until = None;
                    state.show_toast("Limit alerts unsnoozed", false);
                }
                MENU_HOTKEY => state.cycle_hotkey_preset(),
                MENU_EXPORT => state.export_snapshot(),
                MENU_COPY => state.copy_summary(),
                MENU_UPDATES => open_url(hwnd, RELEASES_URL),
                MENU_SNAP_BR => {
                    state.show_popup(false);
                    state.snap_window(SnapPreset::BottomRight, "Docked bottom-right");
                }
                MENU_SNAP_TR => {
                    state.show_popup(false);
                    state.snap_window(SnapPreset::TopRight, "Docked top-right");
                }
                MENU_SNAP_CENTER => {
                    state.show_popup(false);
                    state.snap_window(SnapPreset::Center, "Snapped to center");
                }
                MENU_HISTORY => {
                    state.show_popup(false);
                    if state.view != ViewMode::History {
                        state.set_view(ViewMode::History);
                    }
                }
                MENU_SETTINGS => {
                    state.show_popup(false);
                    if state.view != ViewMode::Settings {
                        state.set_view(ViewMode::Settings);
                    }
                }
                MENU_QUIT => {
                    let _ = DestroyWindow(hwnd);
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_ACTIVATE => {
            if state.syncing_style {
                return LRESULT(0);
            }
            let active = (wparam.0 & 0xFFFF) as u32;
            if active == WA_INACTIVE {
                state.window_active = false;
                state.last_deactivated_at = Some(Instant::now());
                state.pressed_action = None;
                state.pressed_collapsed_card = None;
                state.dragging_scrollbar = false;
                if GetCapture() == hwnd {
                    let _ = ReleaseCapture();
                }
                if state.config.auto_hide_on_blur {
                    state.hide_popup();
                } else {
                    state.apply_opacity();
                    state.request_repaint();
                }
            } else {
                state.window_active = true;
                state.last_deactivated_at = None;
                state.request_repaint();
            }
            LRESULT(0)
        }
        WM_SETTINGCHANGE => {
            let old_rm = state.reduced_motion;
            state.reduced_motion = query_reduced_motion(state.force_reduced_motion);
            let theme_changed = state.resolve_theme();
            let rm_changed = state.reduced_motion != old_rm;
            if theme_changed {
                state.sync_dwm_style();
            }
            let work_area_changed = wparam.0 == SPI_SETWORKAREA.0 as usize
                && state.is_visible_unminimized()
                && !state.in_size_move;
            if work_area_changed {
                state.position_and_resize(Place::Keep, false);
            }
            if theme_changed || rm_changed || work_area_changed {
                if theme_changed || rm_changed {
                    state.add_or_update_tray(false);
                }
                if rm_changed {
                    state.apply_opacity();
                }
                state.request_repaint();
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_DISPLAYCHANGE => {
            state.refresh_dpi();
            if state.is_visible_unminimized() && !state.in_size_move {
                state.position_and_resize(Place::Keep, false);
                state.request_repaint();
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_POWERBROADCAST => {
            const PBT_APMRESUMESUSPEND: usize = 0x07;
            const PBT_APMRESUMEAUTOMATIC: usize = 0x12;
            if matches!(wparam.0, PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND) {
                state.reset_refresh_timer();
                SetTimer(hwnd, TIMER_SOON_ID, 6_000, None);
                if state.is_visible_unminimized() {
                    state.request_repaint();
                }
            }
            LRESULT(1)
        }
        WM_CHAR => {
            if let Some(edit) = &mut state.rename {
                if edit.type_unit(wparam.0 as u16) {
                    state.request_repaint();
                }
                return LRESULT(0);
            }
            if state.filter_active && state.view == ViewMode::Dashboard {
                if std::mem::take(&mut state.suppress_next_filter_char) {
                    return LRESULT(0);
                }
                if let Some(ch) = input_char(&mut state.filter_high_surrogate, wparam.0 as u16) {
                    if state.filter_query.chars().count() < 32 {
                        state.filter_query.push(ch);
                        state.update_filter();
                    }
                }
                return LRESULT(0);
            }
            state.suppress_next_filter_char = false;
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_KEYDOWN => {
            let first = lparam.0 & (1 << 30) == 0;
            // Ignore AltGr (Ctrl+Alt on European layouts) so typing `@`/`€` never triggers Ctrl shortcuts.
            let alt = GetKeyState(VK_MENU.0 as i32) < 0;
            let ctrl = GetKeyState(VK_CONTROL.0 as i32) < 0 && !alt;
            let shift = GetKeyState(VK_SHIFT.0 as i32) < 0;
            let vk = wparam.0 as u16;

            if vk == VK_ESCAPE.0 && !first {
                return LRESULT(0);
            }

            if let Some(edit) = &mut state.rename {
                if alt {
                return DefWindowProcW(hwnd, msg, wparam, lparam);
            }

            match vk {
                    k if k == VK_ESCAPE.0 => state.finish_rename(false),
                    k if k == VK_RETURN.0 && first => state.finish_rename(true),
                    k if k == VK_BACK.0 => edit.backspace(ctrl),
                    k if k == VK_DELETE.0 => {
                        let _ = edit.delete();
                    }
                    k if k == VK_END.0 || k == VK_HOME.0 || k == VK_LEFT.0 || k == VK_RIGHT.0 => {
                        edit.selected = false;
                    }
                    k if ctrl && k == u16::from(b'A') => edit.selected = !edit.text.is_empty(),
                    k if ctrl && k == u16::from(b'V') => {
                        if let Some(clip) = read_clipboard_text(hwnd) {
                            let _ = edit.paste(&clip);
                        }
                    }
                    _ => return DefWindowProcW(hwnd, msg, wparam, lparam),
                }
                state.request_repaint();
                return LRESULT(0);
            }

            if ctrl && vk == u16::from(b'S') {
                if first {
                    state.export_snapshot();
                }
                return LRESULT(0);
            }

            if ctrl && vk == u16::from(b'Q') && first {
                let _ = DestroyWindow(hwnd);
                return LRESULT(0);
            }

            if state.filter_active && state.view == ViewMode::Dashboard {
                if alt {
                return DefWindowProcW(hwnd, msg, wparam, lparam);
            }

            match vk {
                    k if k == VK_ESCAPE.0 => {
                        state.handle_action(UiAction::ClearFilter);
                        return LRESULT(0);
                    }
                    k if k == VK_RETURN.0 || k == VK_TAB.0 => {
                        state.filter_active = false;
                        state.filter_high_surrogate = None;
                        if k == VK_TAB.0 {
                            state.focused_action = search_focus(&state.hit_zones, shift);
                        }
                        if state.filter_query.is_empty() {
                            state.position_and_resize(Place::Keep, false);
                        }
                        state.request_repaint();
                        return LRESULT(0);
                    }
                    k if k == VK_BACK.0 => {
                        state.filter_high_surrogate = None;
                        let changed = if ctrl {
                            let had = !state.filter_query.is_empty();
                            state.filter_query.clear();
                            had
                        } else {
                            state.filter_query.pop().is_some()
                        };
                        if changed {
                            state.update_filter();
                        }
                        return LRESULT(0);
                    }
                    k if ctrl && k == u16::from(b'V') => {
                        state.filter_high_surrogate = None;
                        if let Some(clip) = read_clipboard_text(hwnd) {
                            let remaining = 32usize.saturating_sub(state.filter_query.chars().count());
                            let mut added = false;
                            for ch in clip.chars().filter(|c| !c.is_control()).take(remaining) {
                                state.filter_query.push(ch);
                                added = true;
                            }
                            if added {
                                state.update_filter();
                            }
                        }
                        return LRESULT(0);
                    }
                    k if k == VK_UP.0 => {
                        state.scroll_by(-42.0);
                        return LRESULT(0);
                    }
                    k if k == VK_DOWN.0 => {
                        state.scroll_by(42.0);
                        return LRESULT(0);
                    }
                    k if k == VK_PRIOR.0 => {
                        state.scroll_by(-state.viewport_height);
                        return LRESULT(0);
                    }
                    k if k == VK_NEXT.0 => {
                        state.scroll_by(state.viewport_height);
                        return LRESULT(0);
                    }
                    _ => return DefWindowProcW(hwnd, msg, wparam, lparam),
                }
            }

            if alt {
                return DefWindowProcW(hwnd, msg, wparam, lparam);
            }

            match vk {
                k if k == VK_ESCAPE.0 && state.view == ViewMode::Dashboard && (state.hot_only || !state.filter_query.is_empty()) => {
                    state.handle_action(UiAction::ClearFilter);
                }
                k if k == VK_ESCAPE.0 && state.view != ViewMode::Dashboard => {
                    state.set_view(ViewMode::Dashboard);
                }
                k if k == VK_ESCAPE.0 => state.hide_popup(),
                k if k == u16::from(b'C') && ctrl && first => state.copy_summary(),
                k if ((k == u16::from(b'F') && ctrl) || (k == VK_OEM_2.0 && !shift && !ctrl))
                    && state.view == ViewMode::Dashboard
                    && first =>
                {
                    state.handle_action(UiAction::FocusFilter);
                    state.suppress_next_filter_char = k == VK_OEM_2.0 && !ctrl;
                }
                k if k == VK_OEM_2.0 && shift && !ctrl && first => {
                    state.handle_action(UiAction::ToggleShortcuts);
                }
                k if k == u16::from(b'H')
                    && first
                    && !ctrl
                    && !shift
                    && state.view == ViewMode::Dashboard =>
                {
                    state.handle_action(UiAction::ToggleHotOnly);
                }
                k if (k == u16::from(b'R') || k == VK_F5.0) && first => {
                    state.handle_action(UiAction::Refresh);
                }
                k if (k == u16::from(b'F') || k == u16::from(b'C') || k == VK_F2.0)
                    && !ctrl
                    && !shift
                    && first
                    && state.view == ViewMode::Dashboard =>
                {
                    if let Some(key) = state
                        .focused_action
                        .filter(|a| state.hit_zones.iter().any(|z| z.action == *a))
                        .and_then(UiAction::card_account)
                    {
                        state.handle_action(if k == VK_F2.0 {
                            UiAction::RenameAccount(key)
                        } else if k == u16::from(b'C') {
                            UiAction::CopyProvider(key)
                        } else {
                            UiAction::ToggleFavorite(key)
                        });
                    }
                }
                k if k == u16::from(b'A') && !ctrl && first => {
                    state.handle_action(UiAction::ToggleAlwaysOnTop);
                }
                k if k == u16::from(b'M') && !ctrl && first => {
                    state.handle_action(UiAction::ToggleCompactMode);
                }
                k if k == u16::from(b'O') && !ctrl && first => {
                    state.handle_action(UiAction::CycleSortOrder);
                }
                k if k == u16::from(b'T') && !ctrl && first => {
                    state.handle_action(if shift { UiAction::ToggleTheme } else { UiAction::OpenHistory });
                }
                k if k == u16::from(b'S') && !ctrl && first => {
                    state.handle_action(UiAction::ToggleSettings);
                }
                k if k == u16::from(b'P') && !ctrl && first => {
                    state.handle_action(UiAction::TogglePercentDisplay);
                }
                k if k == u16::from(b'K') && !ctrl && first => {
                    state.handle_action(UiAction::CycleTokenPeriod);
                }
                k if k == VK_OEM_4.0 && !ctrl && first => {
                    state.config.step_opacity(false);
                    state.config.save_async();
                    state.apply_opacity();
                    state.show_flash(format!("Opacity: {}", state.config.opacity_label()));
                }
                k if k == VK_OEM_6.0 && !ctrl && first => {
                    state.config.step_opacity(true);
                    state.config.save_async();
                    state.apply_opacity();
                    state.show_flash(format!("Opacity: {}", state.config.opacity_label()));
                }
                k if ctrl && !shift && first && (0x30..=0x34).contains(&k) => match k {
                    0x31 => state.snap_window(SnapPreset::BottomRight, "Docked bottom-right"),
                    0x32 => state.snap_window(SnapPreset::TopRight, "Docked top-right"),
                    0x33 => state.snap_window(SnapPreset::TopLeft, "Docked top-left"),
                    0x34 => state.snap_window(SnapPreset::BottomLeft, "Docked bottom-left"),
                    _ => state.reset_window(),
                },
                k if k == VK_TAB.0 => state.focus_next(shift),
                k if k == VK_RETURN.0 || k == VK_SPACE.0 => {
                    if first {
                        if let Some(action) = state.focused_action.filter(|action| {
                            state.hit_zones.iter().any(|zone| zone.action == *action)
                        }) {
                            state.handle_action(action);
                            if k == VK_SPACE.0 && matches!(action, UiAction::OpenSearch | UiAction::FocusFilter) {
                                state.suppress_next_filter_char = true;
                            }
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
            if state.dragging_scrollbar {
                state.hover_point = Some(pt);
                state.scroll_to_scrollbar_y(pt.1);
                return LRESULT(0);
            }
            let prev = state.hover_point.replace(pt);
            let moved = prev != Some(pt);
            if !state.client_leave_armed {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                if TrackMouseEvent(&mut tme).is_ok() {
                    state.client_leave_armed = true;
                }
            }
            if !state.tracking_mouse {
                state.tracking_mouse = true;
                state.apply_opacity();
            }
            if moved {
                let hover_act = state.hit_test_action(pt.0, pt.1).map(|(_, a)| a);
                let act_changed = state.last_hover_action != hover_act;
                state.last_hover_action = hover_act;
                let in_body = pt.1 >= HEADER_H
                    && pt.1 <= HEADER_H + state.viewport_height;
                let was_in_body = prev.is_some_and(|(_, y)| {
                    y >= HEADER_H && y <= HEADER_H + state.viewport_height
                });
                let needs_fine = (in_body || was_in_body)
                    && matches!(state.view, ViewMode::Dashboard | ViewMode::History);
                let grip_y = HEADER_H + state.viewport_height + FOOTER_H - RESIZE_BORDER_DIP - 2.0;
                let near_bottom = |p: Option<(f32, f32)>| p.is_some_and(|(_, y)| y >= grip_y);
                let near_sb = |p: Option<(f32, f32)>| {
                    state.content_height > state.viewport_height + 2.0
                        && p.is_some_and(|(x, y)| {
                            x >= POPUP_WIDTH_DIP - 18.0
                                && y >= HEADER_H
                                && y <= HEADER_H + state.viewport_height
                        })
                };
                if act_changed
                    || needs_fine
                    || near_bottom(prev) != near_bottom(Some(pt))
                    || near_sb(prev) != near_sb(Some(pt))
                {
                    state.request_repaint();
                }
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            state.client_leave_armed = false;
            let still_in_window = {
                let mut pt = POINT::default();
                GetCursorPos(&mut pt).is_ok() && WindowFromPoint(pt) == hwnd
            };
            if !still_in_window {
                state.tracking_mouse = false;
                state.hover_point = None;
                state.last_hover_action = None;
                state.apply_opacity();
                state.request_repaint();
            }
            LRESULT(0)
        }
        WM_NCMOUSEMOVE => {
            let mut pt = POINT {
                x: (lparam.0 & 0xFFFF) as i16 as i32,
                y: ((lparam.0 >> 16) & 0xFFFF) as i16 as i32,
            };
            let _ = ScreenToClient(hwnd, &mut pt);
            let scale = state.dpi() / 96.0;
            let dip = (pt.x as f32 / scale, pt.y as f32 / scale);
            let prev = state.hover_point.replace(dip);
            if !state.nc_leave_armed {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE | TME_NONCLIENT,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                if TrackMouseEvent(&mut tme).is_ok() {
                    state.nc_leave_armed = true;
                }
            }
            if !state.tracking_mouse {
                state.tracking_mouse = true;
                state.apply_opacity();
            }
            let hover_act = state.hit_test_action(dip.0, dip.1).map(|(_, a)| a);
            let act_changed = state.last_hover_action != hover_act;
            state.last_hover_action = hover_act;
            let was_in_body = prev.is_some_and(|(_, y)| {
                y >= HEADER_H && y <= HEADER_H + state.viewport_height
            });
            let grip_y = HEADER_H + state.viewport_height + FOOTER_H - RESIZE_BORDER_DIP - 2.0;
            let near_bottom = |p: Option<(f32, f32)>| p.is_some_and(|(_, y)| y >= grip_y);
            if act_changed || was_in_body || near_bottom(prev) != near_bottom(Some(dip)) {
                state.request_repaint();
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_NCMOUSELEAVE => {
            state.nc_leave_armed = false;
            let still_in_window = {
                let mut pt = POINT::default();
                GetCursorPos(&mut pt).is_ok() && WindowFromPoint(pt) == hwnd
            };
            if !still_in_window {
                state.tracking_mouse = false;
                state.hover_point = None;
                state.last_hover_action = None;
                state.apply_opacity();
                state.request_repaint();
            }
            LRESULT(0)
        }
        WM_SETCURSOR => {
            let hit = (lparam.0 & 0xFFFF) as u32;
            if hit == HTBOTTOM {
                SetCursor(state.cursors.size_ns);
                return LRESULT(1);
            }
            if hit != HTCLIENT {
                return DefWindowProcW(hwnd, msg, wparam, lparam);
            }
            let mut pt = POINT::default();
            let over_hit = GetCursorPos(&mut pt).is_ok()
                && ScreenToClient(hwnd, &mut pt).as_bool()
                && {
                    let scale = state.dpi() / 96.0;
                    let (dx, dy) = (pt.x as f32 / scale, pt.y as f32 / scale);
                    state.hit_test_action(dx, dy).is_some() || state.is_in_scrollbar_zone(dx, dy)
                };
            SetCursor(if over_hit {
                state.cursors.hand
            } else {
                state.cursors.arrow
            });
            LRESULT(1)
        }
        WM_RBUTTONUP => {
            if state.rename.is_some() {
                return LRESULT(0);
            }
            let Some(key) = card_at(state.view, &state.card_bounds, dip_point(hwnd, lparam)) else {
                return LRESULT(0);
            };
            let Some(p) = state.report.providers.iter()
                .find(|p| p.account_key() == key && !state.config.is_snapshot_hidden(p))
            else {
                return LRESULT(0);
            };
            let items = card_menu(p, &state.config);
            // The modal loop can refresh, reorder cards or destroy the window. Do not
            // retain any AppState references across it or dispatch by row index.
            if let Some(action) = track_card_menu(hwnd, lparam, &items) {
                let current = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut AppState;
                if current == ptr {
                    let state = &mut *current;
                    if state.view == ViewMode::Dashboard && state.report.providers.iter().any(|p| {
                        p.account_key() == key && !state.config.is_snapshot_hidden(p)
                    }) {
                        state.handle_action(action);
                    }
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            state.focused_action = None;
            state.pressed_collapsed_card = None;
            let (x, y) = dip_point(hwnd, lparam);
            if state.is_in_scrollbar_zone(x, y) {
                state.dragging_scrollbar = true;
                state.pressed_action = None;
                let _ = SetCapture(hwnd);
                state.scroll_to_scrollbar_y(y);
                return LRESULT(0);
            }
            let hit = state.hit_test_action(x, y).map(|(_, a)| a);
            state.pressed_action = hit;
            if hit.is_some() {
                let _ = SetCapture(hwnd);
            } else if state.rename.is_some() {
                state.finish_rename(false);
            } else if state.filter_active {
                state.filter_active = false;
                state.filter_high_surrogate = None;
                if state.filter_query.is_empty() {
                    state.position_and_resize(Place::Keep, false);
                }
            } else if msg == WM_LBUTTONDBLCLK {
                if let Some(key) = card_at(state.view, &state.card_bounds, (x, y)) {
                    let compact = state.config.compact_mode;
                    let can_toggle = state.report.providers.iter().any(|p| {
                        p.account_key() == key
                            && !state.config.is_snapshot_hidden(p)
                            && (state.config.is_snapshot_collapsed(p)
                                || card_has_collapsible_body(p, compact))
                    });
                    if can_toggle {
                        state.handle_action(UiAction::ToggleCollapseCard(key));
                        return LRESULT(0);
                    }
                }
            } else if let Some(key) = card_at(state.view, &state.card_bounds, (x, y)) {
                let is_collapsed = state.report.providers.iter().any(|p| {
                    p.account_key() == key
                        && !state.config.is_snapshot_hidden(p)
                        && state.config.is_snapshot_collapsed(p)
                });
                if is_collapsed {
                    state.pressed_collapsed_card = Some(key);
                    let _ = SetCapture(hwnd);
                }
            }
            state.request_repaint();
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (x, y) = dip_point(hwnd, lparam);
            let was_dragging_sb = std::mem::take(&mut state.dragging_scrollbar);
            let pressed_collapsed = state.pressed_collapsed_card.take();
            let clicked = state.hit_test_action(x, y).map(|(_, a)| a);
            let pressed = state.pressed_action.take();
            if GetCapture() == hwnd {
                let _ = ReleaseCapture();
            }
            if was_dragging_sb {
                state.request_repaint();
                return LRESULT(0);
            }
            if let Some(action) = clicked.filter(|action| pressed == Some(*action)) {
                if state.rename.is_some()
                    && !matches!(action, UiAction::FocusRename | UiAction::SaveRename | UiAction::CancelRename)
                {
                    state.finish_rename(false);
                }
                if state.filter_active
                    && !matches!(
                        action,
                        UiAction::OpenSearch
                            | UiAction::FocusFilter
                            | UiAction::ClearFilter
                            | UiAction::EmptyClearSearch
                            | UiAction::ToggleHotOnly
                    )
                {
                    state.filter_active = false;
                    state.filter_high_surrogate = None;
                    if state.filter_query.is_empty() {
                        state.position_and_resize(Place::Keep, false);
                    }
                }
                state.handle_action(action);
            } else if pressed.is_some() {
                state.request_repaint();
            } else if clicked.is_none() {
                // Single-click anywhere on a collapsed card pill expands it smoothly (only when press started on it).
                if let Some(key) = pressed_collapsed
                    .filter(|&k| card_at(state.view, &state.card_bounds, (x, y)) == Some(k))
                {
                    let is_collapsed = state.report.providers.iter().any(|p| {
                        p.account_key() == key
                            && !state.config.is_snapshot_hidden(p)
                            && state.config.is_snapshot_collapsed(p)
                    });
                    if is_collapsed {
                        state.handle_action(UiAction::ToggleCollapseCard(key));
                    }
                }
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            if state.rename.is_some() {
                return LRESULT(0);
            }
            let delta = ((wparam.0 >> 16) as i16) as f32;
            state.scroll_by(-(delta / 120.0) * 42.0);
            LRESULT(0)
        }
        WM_NCHITTEST => {
            let hit = DefWindowProcW(hwnd, msg, wparam, lparam);
            if hit.0 == HTCLIENT as isize {
                let mut pt = POINT {
                    x: (lparam.0 & 0xFFFF) as i16 as i32,
                    y: ((lparam.0 >> 16) & 0xFFFF) as i16 as i32,
                };
                let _ = ScreenToClient(hwnd, &mut pt);
                let mut rc = RECT::default();
                let _ = GetClientRect(hwnd, &mut rc);
                let scale = state.dpi() / 96.0;
                let (x, y) = (pt.x as f32 / scale, pt.y as f32 / scale);
                let h_dip = (rc.bottom - rc.top) as f32 / scale;
                if y >= h_dip - RESIZE_BORDER_DIP {
                    return LRESULT(HTBOTTOM as isize);
                }
                if y < HEADER_H && state.hit_test_action(x, y).is_none() {
                    return LRESULT(HTCAPTION as isize);
                }
            }
            hit
        }
        WM_CANCELMODE | WM_CAPTURECHANGED => {
            state.pressed_collapsed_card = None;
            let was_sb = std::mem::take(&mut state.dragging_scrollbar);
            if state.pressed_action.take().is_some() || was_sb {
                state.request_repaint();
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_ENTERSIZEMOVE => {
            state.in_size_move = true;
            let mut r = RECT::default();
            state.sizing_start_h_dip = GetWindowRect(hwnd, &mut r)
                .ok()
                .map(|()| (r.bottom - r.top) as f32 * 96.0 / state.dpi());
            LRESULT(0)
        }
        WM_MOVING => {
            // Moving across monitors can trigger DPI/work-area height clamping; only
            // an actual resize edge drag should persist `custom_height_dip`.
            state.sizing_start_h_dip = None;
            // WM_MOVING supplies a writable screen-space RECT for this call only.
            let proposed = lparam.0 as *mut RECT;
            if proposed.is_null() {
                return LRESULT(0);
            }
            let r = *proposed;
            let mon = MonitorFromRect(&r, MONITOR_DEFAULTTONEAREST);
            *proposed = snap_edges(r, work_area(mon), dpi_for_monitor(mon, state.dpi()));
            LRESULT(1)
        }
        WM_EXITSIZEMOVE => {
            state.in_size_move = false;
            let start_h_dip = state.sizing_start_h_dip.take();
            let mut r = RECT::default();
            if GetWindowRect(hwnd, &mut r).is_ok() {
                state.config.popup_pos = Some((r.left, r.bottom));
                let work = work_area(MonitorFromRect(&r, MONITOR_DEFAULTTONEAREST));
                state.config.popup_docked_top = r.top == work.top + dock_margin(state.dpi());
                let h_dip = (r.bottom - r.top) as f32 * 96.0 / state.dpi();
                if start_h_dip.is_some_and(|h0| (h_dip - h0).abs() > 2.0) {
                    state.config.custom_height_dip =
                        Some(h_dip.clamp(MIN_POPUP_HEIGHT_DIP, MAX_POPUP_HEIGHT_DIP));
                }
                state.config.save_async();
            }
            LRESULT(0)
        }
        WM_NCLBUTTONDBLCLK => {
            if wparam.0 != HTCAPTION as usize {
                return DefWindowProcW(hwnd, msg, wparam, lparam);
            }
            state.reset_window();
            LRESULT(0)
        }
        WM_DPICHANGED => {
            state.sizing_start_h_dip = None;
            let new_dpi = ((wparam.0 >> 16) & 0xFFFF) as f32;
            if new_dpi > 0.0 {
                state.cached_dpi = new_dpi;
            } else {
                state.refresh_dpi();
            }
            let suggested = lparam.0 as *const RECT;
            if new_dpi > 0.0 && !suggested.is_null() {
                let r = *suggested;
                let scale = new_dpi / 96.0;
                let desired_h_dip = D2dRenderer::desired_height_dip(
                    &state.report,
                    &state.config,
                    state.view,
                    state.filter_active || state.rename.is_some(),
                    &state.filter_query,
                    state.hot_only,
                );
                let work = work_area(MonitorFromRect(&r, MONITOR_DEFAULTTONEAREST));
                let (phys_w, phys_h) = fit_popup(
                    work,
                    (POPUP_WIDTH_DIP * scale).round() as i32,
                    (desired_h_dip * scale).round() as i32,
                    0,
                );
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    r.left.clamp(work.left, (work.right - phys_w).max(work.left)),
                    r.top.clamp(work.top, (work.bottom - phys_h).max(work.top)),
                    phys_w,
                    phys_h,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
                state.sync_dwm_style();
            } else {
                state.position_and_resize(Place::Keep, false);
            }
            state.sync_window_icons();
            state.request_repaint();
            LRESULT(0)
        }
        WM_DESTROY => {
            if state.hotkey_registered {
                let _ = UnregisterHotKey(hwnd, HOTKEY_TOGGLE_ID);
                state.hotkey_registered = false;
            }
            for id in [
                TIMER_REFRESH_ID,
                TIMER_TICK_ID,
                TIMER_ANIM_ID,
                TIMER_ICON_ID,
                TIMER_SOON_ID,
                TIMER_FLASH_ID,
                TIMER_OPACITY_ID,
            ] {
                state.kill_timer(id);
            }
            AppConfig::flush_pending_saves();
            state.remove_tray();
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// Unregisters any previous toggle hotkey on `hwnd` and registers `preset` if enabled.
/// Returns `Ok(true)` if registered, `Ok(false)` for `HotkeyPreset::Off`, or `Err(())` when
/// Windows rejects the shortcut (e.g. another app holds that binding).
pub(crate) fn sync_global_hotkey(hwnd: HWND, preset: HotkeyPreset) -> Result<bool, ()> {
    unsafe {
        let _ = UnregisterHotKey(hwnd, HOTKEY_TOGGLE_ID);
        let Some((mods, vk)) = preset.win32_combo() else {
            return Ok(false);
        };
        if RegisterHotKey(
            hwnd,
            HOTKEY_TOGGLE_ID,
            HOT_KEY_MODIFIERS(mods | MOD_NOREPEAT.0),
            vk,
        )
        .is_ok()
        {
            Ok(true)
        } else {
            Err(())
        }
    }
}

/// Token count for `p` in the active `period` (`0` when unavailable).
pub(crate) fn tokens_for_period(p: &ProviderSnapshot, period: TokenPeriod) -> u64 {
    p.local_tokens.as_ref().map_or(0, |t| match period {
        TokenPeriod::Today => t.today_tokens,
        TokenPeriod::Week => t.week_tokens,
        TokenPeriod::Month => t.month_tokens,
    })
}

/// Sort visible provider/account snapshots according to `config.sort_order`,
/// preserving incoming order on ties.
pub(crate) fn sort_providers(list: &mut [&ProviderSnapshot], config: &AppConfig) {
    sort_by_provider(list, config, |p| *p);
}

pub(crate) fn sort_by_provider<'a, T>(
    list: &mut [T],
    config: &AppConfig,
    provider: impl Fn(&T) -> &'a ProviderSnapshot,
) {
    match config.sort_order {
        SortOrder::Default => {}
        SortOrder::Tightest => {
            list.sort_by(|a, b| {
                let pa = report_text::tightest(provider(a))
                    .map(|bar| bar.used_percent)
                    .filter(|v| v.is_finite())
                    .unwrap_or(-1.0);
                let pb = report_text::tightest(provider(b))
                    .map(|bar| bar.used_percent)
                    .filter(|v| v.is_finite())
                    .unwrap_or(-1.0);
                pb.total_cmp(&pa)
            });
        }
        SortOrder::SoonestReset => {
            list.sort_by_key(|p| {
                provider(p).bars
                    .iter()
                    .filter_map(|b| b.resets_at)
                    .min()
                    .map_or(i64::MAX, |dt| dt.timestamp())
            });
        }
        SortOrder::MostTokens => {
            list.sort_by_key(|row| {
                let p = provider(row);
                std::cmp::Reverse((p.local_tokens.is_some(), tokens_for_period(p, config.token_period)))
            });
        }
    }
    if !config.pinned_accounts.is_empty() {
        // Stable partition preserves the selected order and its tie breakers.
        list.sort_by_cached_key(|p| !provider(p).in_keys(&config.pinned_accounts));
    }
}

fn next_reset_refresh_delay_ms(
    report: &UsageReport,
    config: &AppConfig,
    now: chrono::DateTime<Utc>,
) -> Option<u32> {
    let next = report
        .providers
        .iter()
        .filter(|p| !config.is_snapshot_hidden(p))
        .flat_map(|p| p.bars.iter().filter_map(|b| b.resets_at))
        .filter(|r| *r > now)
        .min()?;
    let regular_ms = config.refresh_interval_secs.clamp(30, 3600) as i64 * 1000;
    let ms = (next - now).num_milliseconds().saturating_add(20_000);
    (ms < regular_ms).then(|| ms.max(5_000) as u32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{ProviderId, ProviderSnapshot, UsageBar};
    use chrono::Duration;

    fn snap_with_reset(id: ProviderId, resets_at: Option<chrono::DateTime<Utc>>) -> ProviderSnapshot {
        ProviderSnapshot {
            id,
            account_id: None,
            account_label: None,
            nickname: None,
            profile_aliases: None,
            name: id.display_name().into(),
            status: ProviderStatus::Connected,
            plan: None,
            badge: None,
            bars: resets_at
                .map(|r| {
                    vec![UsageBar {
                        window_seconds: None,
                        label: "5h".into(),
                        used_percent: 50.0,
                        resets_at: Some(r),
                        detail: None,
                    }]
                })
                .unwrap_or_default(),
            daily_tokens: Vec::new(),
            local_tokens: None,
            note: None,
            fetched_at: Utc::now(),
        }
    }

    #[test]
    fn tab_from_search_prefers_the_first_visible_card() {
        let first = UiAction::ToggleCollapseCard(AccountKey(1));
        let zones = [
            UiAction::OpenSearch,
            UiAction::ToggleHotOnly,
            first,
            UiAction::ToggleFavorite(AccountKey(2)),
        ].map(|action| HitZone { action, rect: D2D_RECT_F::default() });
        assert_eq!(search_focus(&zones, false), Some(first));
        assert_eq!(search_focus(&zones, true), Some(UiAction::OpenSearch));
        assert_eq!(search_focus(&zones[..2], false), Some(UiAction::OpenSearch));
        assert_eq!(search_focus(&[], false), None);
    }

    #[test]
    fn card_hits_are_scoped_to_visible_dashboard_rectangles() {
        let a = AccountKey::from_key("claude:home");
        let b = AccountKey::from_key("claude:work");
        let r = D2D_RECT_F {
            left: 16.,
            top: 53.,
            right: 400.,
            bottom: 115.,
        };
        let bounds = [
            (r, a),
            (
                D2D_RECT_F {
                    top: 125.,
                    bottom: 200.,
                    ..r
                },
                b,
            ),
        ];
        let hit = |pt| card_at(ViewMode::Dashboard, &bounds, pt);
        assert_eq!(hit((16., 53.)), Some(a));
        assert_eq!(hit((250., 187.)), Some(b));
        for pt in [
            (0., 80.),
            (40., 52.),
            (230., 120.),
            (405., 190.),
            (25., 200.),
        ] {
            assert_eq!(hit(pt), None);
        }
        for view in [ViewMode::Settings, ViewMode::History, ViewMode::Shortcuts] {
            assert_eq!(card_at(view, &bounds, (90., 90.)), None);
        }
    }

    #[test]
    fn snooze_blocks_until_the_deadline_and_expires_without_a_timer() {
        use std::time::Duration;
        let now = Instant::now();
        let mut until = None;
        assert_eq!(snooze_minutes_left(&mut until, now), None);
        until = Some(now + ALERT_SNOOZE);
        assert_eq!(snooze_minutes_left(&mut until, now), Some(60));
        assert_eq!(
            snooze_minutes_left(&mut until, now + Duration::from_secs(60)),
            Some(59)
        );
        let deadline = now + Duration::from_secs(3600);
        assert_eq!(
            snooze_minutes_left(&mut until, deadline - Duration::from_nanos(1)),
            Some(1)
        );
        assert_eq!(snooze_minutes_left(&mut until, deadline), None);
        assert_eq!(until, None);
        until = Some(now);
        assert_eq!(snooze_minutes_left(&mut until, deadline), None);
        assert_eq!(until, None);
    }

    #[test]
    fn rename_prefills_replaces_and_backspaces_unicode_by_character() {
        let mut p = snap_with_reset(ProviderId::Claude, None);
        assert_eq!(RenameEdit::new(&p, 0.).text, "Claude Code");
        p.account_id = Some("studio".into());
        p.nickname = Some("Studio".into());
        let mut edit = RenameEdit::new(&p, 120.);
        assert_eq!(
            (edit.key.as_str(), edit.text.as_str()),
            ("claude:studio", "Studio")
        );
        assert!(!edit.type_unit(13));
        assert!(edit.selected);
        for unit in "Lab 🌙".encode_utf16() {
            edit.type_unit(unit);
        }
        assert_eq!(edit.text, "Lab 🌙");
        edit.backspace(false);
        assert_eq!(edit.text, "Lab ");
        edit.backspace(true);
        assert!(edit.text.is_empty());
        for unit in "é".repeat(50).encode_utf16() {
            edit.type_unit(unit);
        }
        assert_eq!(edit.text, "é".repeat(40));
        edit.selected = true;
        edit.backspace(false);
        assert!(edit.text.is_empty());
        assert_eq!(p.display_name(), "Studio");
    }

    #[test]
    fn native_card_menu_commands_keep_account_and_ignore_disabled_or_cancelled_items() {
        use windows::Win32::UI::WindowsAndMessaging::{
            GetMenuItemCount, GetMenuItemID, GetMenuState, IsMenu, MF_BYCOMMAND, MF_BYPOSITION,
        };
        let mut cfg = AppConfig::default();
        let mut account = snap_with_reset(ProviderId::Claude, None);
        account.account_id = Some("work".into());
        let key = account.account_key();
        // Header-only card (no bars or footer) disables Collapse Card.
        let header_only = card_menu(&account, &cfg);
        assert_eq!(card_command(&header_only, 4), None);

        // Card with a bar enables Collapse Card.
        account.bars.push(crate::types::UsageBar {
            window_seconds: None,
            label: "5h Session".into(),
            used_percent: 25.0,
            resets_at: None,
            detail: None,
        });
        let items = card_menu(&account, &cfg);
        assert_eq!(items[0].0, "Pin to Top");
        assert_eq!(items[3].0, "Collapse Card");
        assert_eq!(card_command(&items, 0), None);
        assert_eq!(card_command(&items, 8), None);
        for (i, action) in [
            UiAction::ToggleFavorite(key),
            UiAction::CopyProvider(key),
            UiAction::OpenUsagePage(key),
            UiAction::ToggleCollapseCard(key),
            UiAction::RenameAccount(key),
            UiAction::ToggleAccountVisibility(key),
            UiAction::Refresh,
        ]
        .into_iter()
        .enumerate()
        {
            assert_eq!(card_command(&items, i + 1), Some(action));
        }
        cfg.toggle_pinned_account(&account.key());
        cfg.collapsed_providers.insert(account.key());
        let items = card_menu(&account, &cfg);
        assert_eq!(items[0].0, "Unpin from Top");
        assert_eq!(items[3].0, "Expand Card");
        account.account_id = Some("home".into());
        assert_ne!(
            card_command(&card_menu(&account, &cfg), 1),
            card_command(&items, 1)
        );
        account.id = ProviderId::Kiro;
        let items = card_menu(&account, &cfg);
        assert_eq!(card_command(&items, 3), None);
        unsafe {
            let menu = build_card_menu(&items).unwrap();
            let handle = menu.0;
            assert_eq!(GetMenuItemCount(handle), 8);
            assert_ne!(GetMenuState(handle, 3, MF_BYCOMMAND) & MF_GRAYED.0, 0);
            assert_ne!(GetMenuState(handle, 5, MF_BYPOSITION) & MF_SEPARATOR.0, 0);
            assert_eq!(GetMenuItemID(handle, 4), 5);
            drop(menu);
            assert!(!IsMenu(handle).as_bool());
        }
    }

    #[test]
    fn win32_pending_progress_wakes_once_and_delivers_final() {
        use windows::Win32::UI::WindowsAndMessaging::{PeekMessageW, HWND_MESSAGE, PM_REMOVE};
        let shared: RefreshMailbox = Arc::default();
        // Message-only window isolates this test from the user's tray instance.
        let hwnd = unsafe {
            CreateWindowExW(
                Default::default(),
                w!("STATIC"),
                None,
                Default::default(),
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                None,
                None,
                None,
            )
            .unwrap()
        };
        let mut signal = RefreshSignal {
            hwnd_raw: hwnd.0 as isize,
            shared: shared.clone(),
            result: None,
        };
        std::thread::spawn(move || {
            signal.publish(RefreshUpdate::Progress(UsageReport::empty()));
            signal.publish(RefreshUpdate::Progress(UsageReport::empty()));
            signal.result = Some(UsageReport::empty());
            drop(signal);
        })
        .join()
        .unwrap();
        let mut msg = MSG::default();
        let mut wake = || unsafe {
            PeekMessageW(
                &mut msg,
                hwnd,
                WM_APP_DATA_READY,
                WM_APP_DATA_READY,
                PM_REMOVE,
            )
            .as_bool()
        };
        let received = (wake(), wake());
        unsafe { DestroyWindow(hwnd).unwrap() };
        assert_eq!(received, (true, false));
        let mut slot = shared.lock().unwrap();
        assert!(matches!(
            slot.take(),
            Some(RefreshUpdate::Finished(Some(_)))
        ));
        assert!(slot.is_none());
    }

    #[test]
    fn progress_keeps_queue_and_alert_baseline_until_final_even_on_failure() {
        let mut cfg = AppConfig::default();
        cfg.set_account_nickname("claude", "Desk");
        let mut refresh = RefreshState {
            is_refreshing: true,
            refresh_queued: true,
            baseline: None,
        };
        let mut shown = UsageReport::empty();
        shown
            .providers
            .push(snap_with_reset(ProviderId::Claude, Some(Utc::now())));
        let mut high = shown.clone();
        high.providers[0].bars[0].used_percent = 100.;
        for _ in 0..2 {
            assert!(refresh
                .apply(RefreshUpdate::Progress(high.clone()), &mut shown, &cfg)
                .is_none());
            assert!(refresh.is_refreshing && refresh.refresh_queued);
            assert_eq!(shown.providers[0].display_name(), "Desk");
        }
        cfg.set_account_nickname("claude", "Lab");
        let alerts = refresh
            .apply(
                RefreshUpdate::Finished(Some(high.clone())),
                &mut shown,
                &cfg,
            )
            .unwrap();
        assert_eq!(alerts.len(), 1);
        assert_eq!(alerts[0], "Lab 5h: used up");
        assert!(!refresh.is_refreshing && refresh.refresh_queued);
        refresh.is_refreshing = true;
        assert!(refresh
            .apply(
                RefreshUpdate::Progress(UsageReport::empty()),
                &mut shown,
                &cfg
            )
            .is_none());
        cfg.set_account_nickname("claude", "");
        assert!(refresh
            .apply(RefreshUpdate::Finished(None), &mut shown, &cfg)
            .is_none());
        assert_eq!(shown.providers.len(), 1);
        assert_eq!(shown.providers[0].display_name(), "Claude Code");
        refresh.is_refreshing = true;
        assert!(refresh
            .apply(RefreshUpdate::Finished(Some(high)), &mut shown, &cfg)
            .unwrap()
            .is_empty());
    }

    #[test]
    fn reset_refresh_delay_ignores_hidden_past_and_far_future_resets() {
        let now = Utc::now();
        let cfg = AppConfig {
            refresh_interval_secs: 120,
            hidden_providers: [ProviderId::Claude].into_iter().collect(),
            ..AppConfig::default()
        };

        let report = UsageReport {
            providers: vec![
                snap_with_reset(ProviderId::Claude, Some(now + Duration::seconds(15))),
                snap_with_reset(ProviderId::Codex, Some(now - Duration::seconds(10))),
                snap_with_reset(ProviderId::Kiro, Some(now + Duration::seconds(45))),
                snap_with_reset(ProviderId::Cursor, Some(now + Duration::days(3650))),
            ],
            daily_tokens: Vec::new(),
            updated_at: now,
        };
        assert_eq!(next_reset_refresh_delay_ms(&report, &cfg, now), Some(65_000));

        // Very imminent reset is clamped to at least 5 seconds.
        let imminent = UsageReport {
            providers: vec![snap_with_reset(ProviderId::Codex, Some(now + Duration::seconds(1)))],
            daily_tokens: Vec::new(),
            updated_at: now,
        };
        assert_eq!(next_reset_refresh_delay_ms(&imminent, &cfg, now), Some(21_000));

        // Reset beyond regular interval returns None.
        let later = UsageReport {
            providers: vec![snap_with_reset(ProviderId::Codex, Some(now + Duration::seconds(110)))],
            daily_tokens: Vec::new(),
            updated_at: now,
        };
        assert_eq!(next_reset_refresh_delay_ms(&later, &cfg, now), None);
    }

    fn snap_with_tokens(
        id: ProviderId,
        account_id: Option<&str>,
        tokens: Option<(u64, u64, u64)>,
    ) -> ProviderSnapshot {
        let mut s = snap_with_reset(id, None);
        s.account_id = account_id.map(str::to_string);
        s.local_tokens = tokens.map(|(today, week, month)| crate::types::TokenSummary {
            today_tokens: today,
            week_tokens: week,
            month_tokens: month,
            today_sessions: 1,
        });
        s
    }

    #[test]
    fn favorites_group_accounts_without_losing_sort_order() {
        let rows: Vec<_> = ["a", "b", "c", "d"]
            .iter()
            .enumerate()
            .map(|(i, account)| {
                snap_with_tokens(ProviderId::Codex, Some(account), Some((i as u64, 0, 0)))
            })
            .collect();
        let mut cfg = AppConfig::default();
        cfg.toggle_pinned_account(&rows[1].key());
        cfg.toggle_pinned_account(&rows[3].key());
        for (order, expected) in [
            (SortOrder::Default, ["b", "d", "a", "c"]),
            (SortOrder::MostTokens, ["d", "b", "c", "a"]),
        ] {
            cfg.sort_order = order;
            let mut list: Vec<_> = rows.iter().collect();
            sort_providers(&mut list, &cfg);
            assert_eq!(
                list.iter()
                    .map(|p| p.account_id.as_deref().unwrap())
                    .collect::<Vec<_>>(),
                expected
            );
        }
    }

    #[test]
    fn sort_providers_most_tokens_respects_period_and_stable_tie_breaker() {
        let a = snap_with_tokens(ProviderId::Claude, Some("a"), Some((100, 900, 1200)));
        let b = snap_with_tokens(ProviderId::Codex, Some("b"), Some((500, 600, 700)));
        let c = snap_with_tokens(ProviderId::Antigravity, Some("c"), Some((500, 1200, 1500)));
        let d = snap_with_tokens(ProviderId::Kiro, Some("d"), Some((0, 0, 5000)));
        let e = snap_with_tokens(ProviderId::Cursor, None, None);

        let mut cfg = AppConfig {
            sort_order: SortOrder::MostTokens,
            token_period: TokenPeriod::Today,
            ..AppConfig::default()
        };

        let mut list = vec![&a, &b, &c, &d, &e];
        sort_providers(&mut list, &cfg);
        let keys = |v: &[&ProviderSnapshot]| v.iter().map(|s| s.key()).collect::<Vec<_>>();
        // Today: b (500) ties with c (500) -> preserves incoming b before c; then a (100), d (Some(0)), e (None)
        assert_eq!(
            keys(&list),
            vec!["codex:b", "antigravity:c", "claude:a", "kiro:d", "cursor"]
        );

        // 7d (Week): c (1200) > a (900) > b (600) > d (0) > e (None)
        cfg.token_period = TokenPeriod::Week;
        let mut list = vec![&a, &b, &c, &d, &e];
        sort_providers(&mut list, &cfg);
        assert_eq!(
            keys(&list),
            vec!["antigravity:c", "claude:a", "codex:b", "kiro:d", "cursor"]
        );

        // 30d (Month): d (5000) > c (1500) > a (1200) > b (700) > e (None)
        cfg.token_period = TokenPeriod::Month;
        let mut list = vec![&a, &b, &c, &d, &e];
        sort_providers(&mut list, &cfg);
        assert_eq!(
            keys(&list),
            vec!["kiro:d", "antigravity:c", "claude:a", "codex:b", "cursor"]
        );
    }
}
