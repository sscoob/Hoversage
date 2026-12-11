use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
use windows::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, REG_SZ,
};

const RUN_KEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
/// Task Manager's Startup tab records "disabled" here without touching the Run key.
const APPROVED_KEY: PCWSTR =
    w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run");
const VALUE_NAME: PCWSTR = w!("Hoversage");

fn read_value(key: PCWSTR) -> Option<Vec<u8>> {
    unsafe {
        let mut hkey = HKEY::default();
        RegOpenKeyExW(HKEY_CURRENT_USER, key, 0, KEY_READ, &mut hkey)
            .ok()
            .ok()?;
        let mut len: u32 = 0;
        let mut out = None;
        if RegQueryValueExW(hkey, VALUE_NAME, None, None, None, Some(&mut len)).is_ok() && len > 0 {
            let mut buf = vec![0u8; len as usize];
            if RegQueryValueExW(
                hkey,
                VALUE_NAME,
                None,
                None,
                Some(buf.as_mut_ptr()),
                Some(&mut len),
            )
            .is_ok()
            {
                buf.truncate(len as usize);
                out = Some(buf);
            }
        }
        let _ = RegCloseKey(hkey);
        out
    }
}

fn command() -> Option<String> {
    let raw = read_value(RUN_KEY)?;
    let wide: Vec<u16> = raw
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| u16::from_le_bytes(*b))
        .take_while(|c| *c != 0)
        .collect();
    Some(String::from_utf16_lossy(&wide)).filter(|s| !s.trim().is_empty())
}

/// Odd first byte (e.g. 0x03) means the user switched it off in Task Manager.
fn approved(data: Option<&[u8]>) -> bool {
    data.and_then(|d| d.first()).is_none_or(|b| b % 2 == 0)
}

pub fn is_enabled() -> bool {
    command().is_some() && approved(read_value(APPROVED_KEY).as_deref())
}

/// Autostart launches quietly in the system tray (`--tray`) so Windows boot stays clean.
fn startup_command() -> Result<String, String> {
    let exe =
        std::env::current_exe().map_err(|e| format!("Failed to resolve executable path: {e}"))?;
    Ok(format!("\"{}\" --tray", exe.display()))
}

/// Startup still points at an older copy (the user moved or replaced the exe): follow this one.
/// Skips `cargo` target build paths so local dev runs do not clobber the installed Startup entry.
pub fn sync_path() {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    if crate::shortcut::is_cargo_target_exe(&exe) {
        return;
    }
    if let (true, Some(current), Ok(this)) = (is_enabled(), command(), startup_command()) {
        if !current.eq_ignore_ascii_case(&this) {
            let _ = set_enabled(true);
        }
    }
}

fn delete_value(key: PCWSTR) -> Result<(), String> {
    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, key, 0, KEY_SET_VALUE, &mut hkey).is_err() {
            return Ok(());
        }
        let status = RegDeleteValueW(hkey, VALUE_NAME);
        let _ = RegCloseKey(hkey);
        if status == ERROR_FILE_NOT_FOUND {
            Ok(())
        } else {
            status
                .ok()
                .map_err(|e| format!("Failed to remove Startup entry: {e}"))
        }
    }
}

pub fn set_enabled(enable: bool) -> Result<(), String> {
    if !enable {
        return delete_value(RUN_KEY);
    }
    let wide: Vec<u16> = startup_command()?
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        let mut hkey = HKEY::default();
        RegOpenKeyExW(HKEY_CURRENT_USER, RUN_KEY, 0, KEY_SET_VALUE, &mut hkey)
            .ok()
            .map_err(|e| format!("Failed to open Startup registry key: {}", e))?;
        let bytes = std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2);
        let result = RegSetValueExW(hkey, VALUE_NAME, 0, REG_SZ, Some(bytes))
            .ok()
            .map_err(|e| format!("Failed to write Startup entry: {}", e));
        let _ = RegCloseKey(hkey);
        result?;
    }
    // Turning it on in Hoversage also clears an earlier "Disabled" from Task Manager.
    delete_value(APPROVED_KEY)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn task_manager_disabled_flag() {
        assert!(approved(None));
        assert!(approved(Some(&[2, 0, 0, 0])));
        assert!(!approved(Some(&[3, 0, 0, 0])));
    }
}
