//! Start Menu shortcut registration so Hoversage appears natively in Windows Search.
use std::path::{Path, PathBuf};
use windows::core::{Interface, HSTRING};
use windows::Win32::System::Com::{
    CoCreateInstance, IPersistFile, CLSCTX_INPROC_SERVER, STGM_READ,
};
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink, SLGP_RAWPATH};

pub fn shortcut_path() -> Option<PathBuf> {
    let appdata = std::env::var_os("APPDATA").filter(|s| !s.is_empty())?;
    Some(
        PathBuf::from(appdata)
            .join("Microsoft")
            .join("Windows")
            .join("Start Menu")
            .join("Programs")
            .join("Hoversage.lnk"),
    )
}

pub fn is_installed() -> bool {
    shortcut_path().is_some_and(|p| p.is_file())
}

fn read_target(lnk: &Path) -> Option<PathBuf> {
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        let persist: IPersistFile = link.cast().ok()?;
        let wide = HSTRING::from(lnk.as_os_str());
        persist.Load(&wide, STGM_READ).ok()?;
        let mut buf = [0u16; 1024];
        link.GetPath(&mut buf, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32)
            .ok()?;
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let s = String::from_utf16_lossy(&buf[..len]);
        (!s.trim().is_empty()).then(|| PathBuf::from(s))
    }
}

pub fn create_for_exe(exe: &Path) -> Result<(), String> {
    let lnk = shortcut_path().ok_or_else(|| "Could not resolve Start Menu folder".to_string())?;
    if let Some(parent) = lnk.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create Start Menu directory: {e}"))?;
    }
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)
            .map_err(|e| format!("IShellLinkW error: {e}"))?;
        let exe_h = HSTRING::from(exe.as_os_str());
        link.SetPath(&exe_h)
            .map_err(|e| format!("SetPath error: {e}"))?;
        if let Some(dir) = exe.parent() {
            let dir_h = HSTRING::from(dir.as_os_str());
            let _ = link.SetWorkingDirectory(&dir_h);
        }
        let desc = HSTRING::from("Live AI subscription usage monitor");
        let _ = link.SetDescription(&desc);
        let _ = link.SetIconLocation(&exe_h, 0);

        let persist: IPersistFile = link
            .cast()
            .map_err(|e| format!("IPersistFile error: {e}"))?;
        let lnk_h = HSTRING::from(lnk.as_os_str());
        persist
            .Save(&lnk_h, true)
            .map_err(|e| format!("Failed to save Start Menu shortcut: {e}"))?;
    }
    Ok(())
}

pub fn install() -> Result<(), String> {
    let exe =
        std::env::current_exe().map_err(|e| format!("Failed to resolve executable path: {e}"))?;
    create_for_exe(&exe)
}

pub fn remove() -> Result<(), String> {
    let Some(lnk) = shortcut_path() else {
        return Ok(());
    };
    match std::fs::remove_file(&lnk) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("Failed to remove Start Menu shortcut: {e}")),
    }
}

pub fn set_enabled(enable: bool) -> Result<(), String> {
    if enable {
        install()
    } else {
        remove()
    }
}

/// Returns true if `exe` looks like a local `cargo` dev build (`...\target\debug\...` or `release`).
pub fn is_cargo_target_exe(exe: &Path) -> bool {
    let lower = exe.to_string_lossy().to_ascii_lowercase();
    lower.contains(r"\target\debug\") || lower.contains(r"\target\release\")
}

/// If a Start Menu shortcut already exists and points at an older location, keep it following
/// the running exe (unless running from a cargo build directory).
pub fn sync_if_installed() {
    let Some(lnk) = shortcut_path() else {
        return;
    };
    if !lnk.is_file() {
        return;
    }
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    if is_cargo_target_exe(&exe) {
        return;
    }
    let stale = match read_target(&lnk) {
        Some(target) => !target
            .to_string_lossy()
            .eq_ignore_ascii_case(&exe.to_string_lossy()),
        None => true,
    };
    if stale {
        let _ = create_for_exe(&exe);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cargo_target_detection() {
        assert!(is_cargo_target_exe(Path::new(
            r"C:\Projects\Hoversage\target\release\hoversage.exe"
        )));
        assert!(is_cargo_target_exe(Path::new(
            r"C:\Projects\Hoversage\target\debug\hoversage.exe"
        )));
        assert!(!is_cargo_target_exe(Path::new(
            r"C:\Users\me\AppData\Local\Programs\Hoversage\hoversage.exe"
        )));
    }
}
