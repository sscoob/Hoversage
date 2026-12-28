//! Low-level Win32 utilities extracted from tray/window management.
use crate::config::ThemeMode;
use std::path::PathBuf;
use windows::core::w;
use windows::Win32::Foundation::{COLORREF, HANDLE, HWND, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, HMONITOR, MONITORINFO};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Shell::{SetCurrentProcessExplicitAppUserModelID, ShellExecuteW};
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowLongPtrW, GetWindowThreadProcessId, SetLayeredWindowAttributes, SetWindowLongPtrW,
    SetWindowPos, SystemParametersInfoW, GWL_EXSTYLE, LWA_ALPHA, SPI_GETCLIENTAREAANIMATION,
    SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SW_SHOW,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, WS_EX_LAYERED,
};

pub const APP_USER_MODEL_ID: windows::core::PCWSTR = w!("Hoversage.DesktopApp");

/// RAII guard for apartment-threaded COM initialization on the current thread.
pub struct ComGuard;

impl ComGuard {
    pub fn init_apartment() -> windows::core::Result<Self> {
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        }
        Ok(Self)
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        unsafe {
            CoUninitialize();
        }
    }
}

/// Identify this process to the Windows taskbar and Start Menu so pinning & grouping work cleanly.
pub fn set_app_user_model_id() {
    unsafe {
        let _ = SetCurrentProcessExplicitAppUserModelID(APP_USER_MODEL_ID);
    }
}

/// Windows' app theme (Settings > Personalization > Colors), dark if unknown.
pub fn system_theme() -> ThemeMode {
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
    let mut value: u32 = 0;
    let mut size = std::mem::size_of::<u32>() as u32;
    let ok = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut value as *mut u32 as *mut core::ffi::c_void),
            Some(&mut size),
        )
    }
    .is_ok();
    if ok && value == 1 {
        ThemeMode::Light
    } else {
        ThemeMode::Dark
    }
}

pub fn query_reduced_motion(force: bool) -> bool {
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

pub fn open_url(hwnd: HWND, url: &str) {
    if !url.starts_with("https://")
        || url.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return;
    }
    let url = windows::core::HSTRING::from(url);
    let result = unsafe { ShellExecuteW(hwnd, w!("open"), &url, None, None, SW_SHOW) };
    if result.0 as usize <= 32 {
        eprintln!("Could not open the browser");
    }
}

/// Fill a fixed Windows string buffer, reserving its terminator and whole surrogate pairs.
pub fn copy_wide(dst: &mut [u16], text: &str) {
    let mut end = 0;
    for ch in text.chars() {
        let next = end + ch.len_utf16();
        if next >= dst.len() || ch == '\0' {
            break;
        }
        ch.encode_utf16(&mut dst[end..next]);
        end = next;
    }
    if let Some(nul) = dst.get_mut(end) {
        *nul = 0;
    }
}

pub fn copy_text(hwnd: HWND, text: &str) -> bool {
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    const CF_UNICODETEXT: u32 = 13;
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let mut opened = false;
        for attempt in 0..5 {
            if OpenClipboard(hwnd).is_ok() {
                opened = true;
                break;
            }
            if attempt < 4 {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        }
        if !opened {
            return false;
        }
        let mut ok = false;
        if EmptyClipboard().is_ok() {
            if let Ok(mem) = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2) {
                let dst = GlobalLock(mem) as *mut u16;
                if !dst.is_null() {
                    std::ptr::copy_nonoverlapping(wide.as_ptr(), dst, wide.len());
                    let _ = GlobalUnlock(mem);
                    ok = SetClipboardData(CF_UNICODETEXT, HANDLE(mem.0)).is_ok();
                }
                if !ok {
                    let _ = windows::Win32::Foundation::GlobalFree(mem);
                }
            }
        }
        let _ = CloseClipboard();
        ok
    }
}

pub fn read_clipboard_text(hwnd: HWND) -> Option<String> {
    use windows::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
    use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
    const CF_UNICODETEXT: u32 = 13;
    const MAX_UTF16_UNITS: usize = 1024;
    unsafe {
        let mut opened = false;
        for attempt in 0..5 {
            if OpenClipboard(hwnd).is_ok() {
                opened = true;
                break;
            }
            if attempt < 4 {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        }
        if !opened {
            return None;
        }
        let result = GetClipboardData(CF_UNICODETEXT).ok().and_then(|handle| {
            let hmem = windows::Win32::Foundation::HGLOBAL(handle.0);
            let bytes = GlobalSize(hmem);
            if bytes < 2 {
                return None;
            }
            let max_units = (bytes / 2).min(MAX_UTF16_UNITS);
            let ptr = GlobalLock(hmem) as *const u16;
            if ptr.is_null() {
                return None;
            }
            let slice = std::slice::from_raw_parts(ptr, max_units);
            let len = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
            let text = String::from_utf16_lossy(&slice[..len]);
            let _ = GlobalUnlock(hmem);
            Some(text)
        });
        let _ = CloseClipboard();
        result
    }
}

/// Full path of the process that owns `hwnd`.
pub fn window_exe(hwnd: HWND) -> Option<PathBuf> {
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 {
            return None;
        }
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            windows::core::PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .is_ok();
        let _ = windows::Win32::Foundation::CloseHandle(process);
        ok.then(|| PathBuf::from(String::from_utf16_lossy(&buf[..len as usize])))
    }
}

/// Sync window opacity. Only attaches `WS_EX_LAYERED` when `want_layered` is true (i.e.
/// translucent mode `< 100%`), avoiding the Windows 11 DWM `WS_EX_LAYERED` + Direct2D swapchain
/// blank-window glitch under PowerToys Always On Top / FancyZones.
/// Returns `true` if `WS_EX_LAYERED` was added or removed (caller should discard its D2D target).
pub fn set_window_opacity(hwnd: HWND, percent: u8, want_layered: bool) -> bool {
    let alpha = ((percent.clamp(25, 100) as f32 / 100.0) * 255.0).round() as u8;
    let need_layered = want_layered || alpha < 255;
    unsafe {
        let cur_ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        let has_layered = (cur_ex & WS_EX_LAYERED.0) != 0;
        let toggled = need_layered != has_layered;
        if toggled {
            let next_ex = if need_layered {
                cur_ex | WS_EX_LAYERED.0
            } else {
                cur_ex & !WS_EX_LAYERED.0
            };
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, next_ex as isize);
        }
        if need_layered {
            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), alpha, LWA_ALPHA);
        } else if toggled {
            let _ = SetWindowPos(
                hwnd,
                None,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
        }
        toggled
    }
}

/// Clamp any programmatic resize (e.g. PowerToys FancyZones / Workspaces `SetWindowPos`)
/// to Hoversage's fixed DPI-scaled width and valid vertical bounds.
pub fn clamp_window_size(
    work: RECT,
    dpi: f32,
    width_dip: f32,
    min_h_dip: f32,
    max_h_dip: f32,
    proposed_h: i32,
) -> (i32, i32) {
    let scale = if dpi.is_finite() && dpi > 0.0 {
        dpi / 96.0
    } else {
        1.0
    };
    let work_w = (work.right - work.left).max(1);
    let work_h = (work.bottom - work.top).max(1);
    let fixed_w = ((width_dip * scale).round() as i32).min(work_w).max(1);
    let min_h = ((min_h_dip * scale).round() as i32).min(work_h).max(1);
    let max_h = (work_h - 16)
        .min((max_h_dip * scale).round() as i32)
        .max(min_h);
    (fixed_w, proposed_h.clamp(min_h, max_h))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnapPreset {
    BottomRight,
    TopRight,
    TopLeft,
    BottomLeft,
    Center,
}

pub fn dock_margin(dpi: f32) -> i32 {
    (12.0 * dpi / 96.0).round() as i32
}

pub fn dock_position(
    work: RECT,
    width: i32,
    height: i32,
    dpi: f32,
    preset: SnapPreset,
) -> (i32, i32) {
    let margin = dock_margin(dpi);
    let axis = |start: i32, end: i32, size: i32| {
        let free = end.saturating_sub(start).saturating_sub(size).max(0);
        let pad = margin.min(free / 2);
        (start + pad, start + (free - pad), start + free / 2)
    };
    let (left, right, cx) = axis(work.left, work.right, width);
    let (top, bottom, cy) = axis(work.top, work.bottom, height);
    match preset {
        SnapPreset::BottomRight => (right, bottom),
        SnapPreset::TopRight => (right, top),
        SnapPreset::TopLeft => (left, top),
        SnapPreset::BottomLeft => (left, bottom),
        SnapPreset::Center => (cx, cy),
    }
}

/// Test the proposed outer edges, before applying the inset. Each axis
/// moves independently, including when approaching from another monitor.
pub fn snap_edges(mut r: RECT, work: RECT, dpi: f32) -> RECT {
    let threshold = (14.0 * dpi / 96.0).round() as u32;
    let width = r.right.saturating_sub(r.left);
    let height = r.bottom.saturating_sub(r.top);
    if width <= 0 || height <= 0 {
        return r;
    }
    let (left, top) = dock_position(work, width, height, dpi, SnapPreset::TopLeft);
    let (right, bottom) = dock_position(work, width, height, dpi, SnapPreset::BottomRight);
    if r.left.abs_diff(work.left) <= threshold {
        r.left = left;
    } else if r.right.abs_diff(work.right) <= threshold {
        r.left = right;
    }
    if r.top.abs_diff(work.top) <= threshold {
        r.top = top;
    } else if r.bottom.abs_diff(work.bottom) <= threshold {
        r.top = bottom;
    }
    r.right = r.left.saturating_add(width);
    r.bottom = r.top.saturating_add(height);
    r
}

pub fn fit_popup(work: RECT, width: i32, height: i32, margin: i32) -> (i32, i32) {
    let pad = margin.max(0).saturating_mul(2);
    let max_w = (work.right.saturating_sub(work.left)).saturating_sub(pad).max(1);
    let max_h = (work.bottom.saturating_sub(work.top)).saturating_sub(pad).max(1);
    (width.max(1).min(max_w), height.max(1).min(max_h))
}

pub fn work_area(mon: HMONITOR) -> RECT {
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

pub fn dpi_for_window(hwnd: HWND) -> f32 {
    unsafe {
        let d = GetDpiForWindow(hwnd);
        if d == 0 {
            96.0
        } else {
            d as f32
        }
    }
}

pub fn dpi_for_monitor(mon: HMONITOR, fallback: f32) -> f32 {
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    let mut x = 0u32;
    let mut y = 0u32;
    if unsafe { GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut x, &mut y) }.is_ok() && x > 0 {
        x as f32
    } else if fallback.is_finite() && fallback > 0.0 {
        fallback
    } else {
        96.0
    }
}

pub fn dip_point(hwnd: HWND, lparam: LPARAM) -> (f32, f32) {
    let px = (lparam.0 & 0xFFFF) as i16 as f32;
    let py = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
    let dpi = dpi_for_window(hwnd);
    (px * 96.0 / dpi, py * 96.0 / dpi)
}

/// Cached Windows Known Folder paths (replaces `dirs` crate + avoids repeated COM/shell calls).
fn known_folder(id: &windows::core::GUID) -> Option<PathBuf> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{SHGetKnownFolderPath, KF_FLAG_DEFAULT};
    unsafe {
        let raw = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let path = raw.to_string().ok().map(PathBuf::from);
        CoTaskMemFree(Some(raw.0 as *const core::ffi::c_void));
        path
    }
}

pub fn home_dir() -> Option<PathBuf> {
    use std::sync::OnceLock;
    use windows::Win32::UI::Shell::FOLDERID_Profile;
    static CACHE: OnceLock<Option<PathBuf>> = OnceLock::new();
    CACHE.get_or_init(|| known_folder(&FOLDERID_Profile)).clone()
}

pub fn config_dir() -> Option<PathBuf> {
    use std::sync::OnceLock;
    use windows::Win32::UI::Shell::FOLDERID_RoamingAppData;
    static CACHE: OnceLock<Option<PathBuf>> = OnceLock::new();
    CACHE
        .get_or_init(|| known_folder(&FOLDERID_RoamingAppData))
        .clone()
}

pub fn data_dir() -> Option<PathBuf> {
    config_dir()
}

pub fn data_local_dir() -> Option<PathBuf> {
    use std::sync::OnceLock;
    use windows::Win32::UI::Shell::FOLDERID_LocalAppData;
    static CACHE: OnceLock<Option<PathBuf>> = OnceLock::new();
    CACHE
        .get_or_init(|| known_folder(&FOLDERID_LocalAppData))
        .clone()
}

pub fn download_dir() -> Option<PathBuf> {
    use std::sync::OnceLock;
    use windows::Win32::UI::Shell::FOLDERID_Downloads;
    static CACHE: OnceLock<Option<PathBuf>> = OnceLock::new();
    CACHE
        .get_or_init(|| known_folder(&FOLDERID_Downloads))
        .clone()
}

pub fn desktop_dir() -> Option<PathBuf> {
    use std::sync::OnceLock;
    use windows::Win32::UI::Shell::FOLDERID_Desktop;
    static CACHE: OnceLock<Option<PathBuf>> = OnceLock::new();
    CACHE
        .get_or_init(|| known_folder(&FOLDERID_Desktop))
        .clone()
}

/// Native Win32 query of listening IPv4 loopback/wildcard TCP sockets as `(pid, port)`.
/// Replaces spawning `netstat.exe -ano -p TCP` (~0.15ms vs ~50-150ms).
pub fn loopback_tcp_listeners() -> Option<Vec<(u32, u16)>> {
    use windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, NO_ERROR};
    use windows::Win32::NetworkManagement::IpHelper::{
        GetExtendedTcpTable, MIB_TCPROW_OWNER_PID, MIB_TCPTABLE_OWNER_PID,
        TCP_TABLE_OWNER_PID_LISTENER,
    };
    const AF_INET: u32 = 2;
    // IPv4 addresses in MIB_TCPROW_OWNER_PID are in network byte order (u32 LE on x86_64):
    // 127.0.0.1 = 0x0100_007F, 0.0.0.0 = 0x0000_0000.
    const LOOPBACK_BE: u32 = u32::from_ne_bytes([127, 0, 0, 1]);
    const ANY_BE: u32 = 0;

    let mut size: u32 = 0;
    unsafe {
        let rc = GetExtendedTcpTable(None, &mut size, false, AF_INET, TCP_TABLE_OWNER_PID_LISTENER, 0);
        if rc != ERROR_INSUFFICIENT_BUFFER.0 && rc != NO_ERROR.0 {
            return None;
        }
        let min_bytes = (size as usize).max(std::mem::size_of::<MIB_TCPTABLE_OWNER_PID>());
        let mut buf: Vec<u32> = vec![0u32; min_bytes.div_ceil(4)];
        for _ in 0..3 {
            let buf_bytes = buf.len() * 4;
            size = u32::try_from(buf_bytes).ok()?;
            let rc = GetExtendedTcpTable(
                Some(buf.as_mut_ptr() as *mut core::ffi::c_void),
                &mut size,
                false,
                AF_INET,
                TCP_TABLE_OWNER_PID_LISTENER,
                0,
            );
            if rc == NO_ERROR.0 {
                let table = &*(buf.as_ptr() as *const MIB_TCPTABLE_OWNER_PID);
                let count = table.dwNumEntries as usize;
                let header_bytes = std::mem::offset_of!(MIB_TCPTABLE_OWNER_PID, table);
                let max_fit = buf_bytes.saturating_sub(header_bytes)
                    / std::mem::size_of::<MIB_TCPROW_OWNER_PID>();
                let n = count.min(max_fit);
                let rows = std::slice::from_raw_parts(
                    (buf.as_ptr() as *const u8).add(header_bytes) as *const MIB_TCPROW_OWNER_PID,
                    n,
                );
                let mut out = Vec::with_capacity(n);
                for row in rows {
                    if row.dwLocalAddr == LOOPBACK_BE || row.dwLocalAddr == ANY_BE {
                        let port = u16::from_be((row.dwLocalPort & 0xFFFF) as u16);
                        if port > 0 && row.dwOwningPid > 0 {
                            out.push((row.dwOwningPid, port));
                        }
                    }
                }
                return Some(out);
            }
            if rc == ERROR_INSUFFICIENT_BUFFER.0 {
                let next_bytes = (size as usize).saturating_add(4096);
                buf.resize(next_bytes.div_ceil(4), 0);
            } else {
                return None;
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tray_text_preserves_whole_surrogate_pairs_and_terminator() {
        let mut buf = [1u16; 4];
        copy_wide(&mut buf, "ab🙂");
        assert_eq!(&buf[..3], &[97, 98, 0]);
        copy_wide(&mut buf, "a🙂x");
        assert_eq!(String::from_utf16(&buf[..3]).unwrap(), "a🙂");
        assert_eq!(buf[3], 0);

        let mut tiny = [99u16; 1];
        copy_wide(&mut tiny, "hello");
        assert_eq!(tiny, [0]);

        let mut nul_mid = [99u16; 6];
        copy_wide(&mut nul_mid, "hi\0there");
        assert_eq!(&nul_mid[..3], &[b'h' as u16, b'i' as u16, 0]);

        copy_wide(&mut [0u16; 0], "ignored");
    }

    #[test]
    fn corner_docks_use_work_area_origin_and_scaled_insets() {
        use SnapPreset::*;
        let work = RECT {
            left: -1920,
            top: -160,
            right: 0,
            bottom: 880,
        };
        for (preset, normal, high) in [
            (BottomRight, (-412, 268), (-418, 262)),
            (TopRight, (-412, -148), (-418, -142)),
            (TopLeft, (-1908, -148), (-1902, -142)),
            (BottomLeft, (-1908, 268), (-1902, 262)),
            (Center, (-1160, 60), (-1160, 60)),
        ] {
            assert_eq!(dock_position(work, 400, 600, 96., preset), normal);
            assert_eq!(dock_position(work, 400, 600, 144., preset), high);
        }
        assert_eq!(
            dock_position(work, 1920, 1040, 192., TopLeft),
            (-1920, -160)
        );
    }

    #[test]
    fn magnetic_edges_are_inclusive_independent_and_keep_dimensions() {
        for (dpi, radius, pad) in [(96., 14, 12), (144., 21, 18), (192., 28, 24)] {
            for (x, y) in [(0, 40), (-1920, -1080), (2560, 240)] {
                let work = RECT {
                    left: x,
                    top: y,
                    right: x + 1920,
                    bottom: y + 1040,
                };
                let at = |a, b| RECT {
                    left: x + a,
                    top: y + b,
                    right: x + a + 400,
                    bottom: y + b + 600,
                };
                let snap = |a, b| snap_edges(at(a, b), work, dpi);
                assert_eq!(snap(radius, -radius), at(pad, pad));
                assert_eq!(snap(1520 + radius, 440 - radius), at(1520 - pad, 440 - pad));
                assert_eq!(snap(radius + 1, 440), at(radius + 1, 440 - pad));
                assert_eq!(snap(0, 200), at(pad, 200));
                assert_eq!(
                    snap(1520 - radius - 1, radius + 1),
                    at(1520 - radius - 1, radius + 1)
                );
                assert_eq!(
                    snap(-radius - 1, 440 + radius + 1),
                    at(-radius - 1, 440 + radius + 1)
                );
            }
        }
    }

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
        assert_eq!(fit_popup(work, 0, -5, 10_000), (1, 1));
    }

    #[test]
    fn clamp_window_size_locks_width_and_bounds_external_resizes() {
        let work = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
        };
        // External SetWindowPos (e.g. PowerToys FancyZones) cannot stretch width or exceed max height
        assert_eq!(clamp_window_size(work, 96.0, 416.0, 240.0, 720.0, 950), (416, 720));
        assert_eq!(clamp_window_size(work, 96.0, 416.0, 240.0, 720.0, 80), (416, 240));
        assert_eq!(clamp_window_size(work, 144.0, 416.0, 240.0, 720.0, 800), (624, 800));
        assert_eq!(clamp_window_size(work, 144.0, 416.0, 240.0, 720.0, 1500), (624, 1024));
    }

    #[test]
    fn loopback_tcp_listeners_finds_bound_port_for_current_pid() {
        let sock = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = sock.local_addr().unwrap().port();
        let pid = std::process::id();
        let list = loopback_tcp_listeners().expect("GetExtendedTcpTable");
        assert!(
            list.contains(&(pid, port)),
            "expected ({pid}, {port}) in {list:?}"
        );
    }
}
