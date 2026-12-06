use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
use windows::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, REG_SZ,
};

const RUN_KEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
const VALUE_NAME: PCWSTR = w!("Hoversage");

pub fn is_enabled() -> bool {
    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, RUN_KEY, 0, KEY_READ, &mut hkey).is_err() {
            return false;
        }
        let mut data_len: u32 = 0;
        let exists = RegQueryValueExW(hkey, VALUE_NAME, None, None, None, Some(&mut data_len))
            .is_ok()
            && data_len > 2;
        let _ = RegCloseKey(hkey);
        exists
    }
}

pub fn set_enabled(enable: bool) -> Result<(), String> {
    let command = if enable {
        let exe = std::env::current_exe()
            .map_err(|e| format!("Failed to resolve executable path: {e}"))?;
        Some(
            format!("\"{}\"", exe.display())
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect::<Vec<_>>(),
        )
    } else {
        None
    };
    unsafe {
        let mut hkey = HKEY::default();
        RegOpenKeyExW(HKEY_CURRENT_USER, RUN_KEY, 0, KEY_SET_VALUE, &mut hkey)
            .ok()
            .map_err(|e| format!("Failed to open Startup registry key: {}", e))?;

        let result = if let Some(wide) = command {
            let bytes = std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2);
            RegSetValueExW(hkey, VALUE_NAME, 0, REG_SZ, Some(bytes))
                .ok()
                .map_err(|e| format!("Failed to write Startup entry: {}", e))
        } else {
            let status = RegDeleteValueW(hkey, VALUE_NAME);
            if status == ERROR_FILE_NOT_FOUND {
                Ok(())
            } else {
                status
                    .ok()
                    .map_err(|e| format!("Failed to remove Startup entry: {e}"))
            }
        };

        let _ = RegCloseKey(hkey);
        result
    }
}
