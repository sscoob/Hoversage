use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, REG_BINARY, REG_OPTION_NON_VOLATILE, REG_SZ,
    REG_VALUE_TYPE,
};

const RUN_KEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
/// Task Manager's Startup tab records "disabled" here without touching the Run key.
const APPROVED_KEY: PCWSTR =
    w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run");
const VALUE_NAME: PCWSTR = w!("Hoversage");

const MAX_REG_VALUE_BYTES: u32 = 64 * 1024;

fn read_value(key: PCWSTR, expected_type: REG_VALUE_TYPE) -> Option<Vec<u8>> {
    unsafe {
        let mut hkey = HKEY::default();
        RegOpenKeyExW(HKEY_CURRENT_USER, key, 0, KEY_READ, &mut hkey)
            .ok()
            .ok()?;
        let mut kind = REG_VALUE_TYPE(0);
        let mut len: u32 = 0;
        let mut out = None;
        if RegQueryValueExW(
            hkey,
            VALUE_NAME,
            None,
            Some(&mut kind),
            None,
            Some(&mut len),
        )
        .is_ok()
            && kind == expected_type
            && len > 0
            && len <= MAX_REG_VALUE_BYTES
        {
            let mut buf = vec![0u8; len as usize];
            if RegQueryValueExW(
                hkey,
                VALUE_NAME,
                None,
                Some(&mut kind),
                Some(buf.as_mut_ptr()),
                Some(&mut len),
            )
            .is_ok()
                && kind == expected_type
            {
                buf.truncate(len as usize);
                out = Some(buf);
            }
        }
        let _ = RegCloseKey(hkey);
        out
    }
}

fn decode_utf16_le_z(raw: &[u8]) -> Option<String> {
    let wide: Vec<u16> = raw
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| u16::from_le_bytes(*b))
        .take_while(|c| *c != 0)
        .collect();
    Some(String::from_utf16_lossy(&wide)).filter(|s| !s.trim().is_empty())
}

fn command() -> Option<String> {
    let raw = read_value(RUN_KEY, REG_SZ)?;
    decode_utf16_le_z(&raw)
}

/// Odd first byte (e.g. 0x03) means the user switched it off in Task Manager.
fn approved(data: Option<&[u8]>) -> bool {
    data.and_then(|d| d.first()).is_none_or(|b| b % 2 == 0)
}

pub fn is_enabled() -> bool {
    command().is_some() && approved(read_value(APPROVED_KEY, REG_BINARY).as_deref())
}

/// Autostart launches quietly in the system tray (`--tray`) so Windows boot stays clean.
fn startup_command() -> Result<String, String> {
    let exe =
        std::env::current_exe().map_err(|e| format!("Failed to resolve executable path: {e}"))?;
    Ok(format!("\"{}\" --tray", exe.display()))
}

/// Startup still points at an older copy (the user moved or replaced the exe): follow this one.
/// Skips `cargo` target build paths so local dev runs do not clobber the installed Startup entry.
/// Returns whether autostart is currently enabled (avoiding duplicate registry queries on boot).
pub fn sync_path() -> bool {
    let current = command();
    let enabled = current.is_some() && approved(read_value(APPROVED_KEY, REG_BINARY).as_deref());
    if !enabled {
        return false;
    }
    let Ok(exe) = std::env::current_exe() else {
        return enabled;
    };
    if crate::shortcut::is_cargo_target_exe(&exe) {
        return enabled;
    }
    if let Some(current) = current {
        let this = format!("\"{}\" --tray", exe.display());
        if !current.eq_ignore_ascii_case(&this) {
            let _ = set_enabled(true);
        }
    }
    true
}

fn delete_value(key: PCWSTR) -> Result<(), String> {
    unsafe {
        let mut hkey = HKEY::default();
        let open_status = RegOpenKeyExW(HKEY_CURRENT_USER, key, 0, KEY_SET_VALUE, &mut hkey);
        if open_status == ERROR_FILE_NOT_FOUND {
            return Ok(());
        }
        open_status
            .ok()
            .map_err(|e| format!("Failed to open Startup registry key: {e}"))?;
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
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            RUN_KEY,
            0,
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut hkey,
            None,
        )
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

    #[test]
    fn decodes_utf16_registry_strings_safely() {
        let mut bytes: Vec<u8> = "C:\\App\\hs.exe --tray\0ignored"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        bytes.push(0xAA); // odd trailing byte
        assert_eq!(decode_utf16_le_z(&bytes).as_deref(), Some("C:\\App\\hs.exe --tray"));

        let blank: Vec<u8> = "   \0"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        assert_eq!(decode_utf16_le_z(&blank), None);
        assert_eq!(decode_utf16_le_z(&[0x41]), None);
    }
}
