//! Read-only SQLite access through Windows' built-in winsqlite3.dll (no bundled C code).
use std::{
    ffi::{c_char, c_int, c_void, CString},
    path::Path,
    sync::OnceLock,
};
use windows::{
    core::{s, w},
    Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32},
};

type Open =
    unsafe extern "system" fn(*const c_char, *mut *mut c_void, c_int, *const c_char) -> c_int;
type Prepare = unsafe extern "system" fn(
    *mut c_void,
    *const c_char,
    c_int,
    *mut *mut c_void,
    *mut *const c_char,
) -> c_int;
type Step = unsafe extern "system" fn(*mut c_void) -> c_int;
type Text = unsafe extern "system" fn(*mut c_void, c_int) -> *const u8;
type Bytes = unsafe extern "system" fn(*mut c_void, c_int) -> c_int;
type Timeout = unsafe extern "system" fn(*mut c_void, c_int) -> c_int;
type Close = unsafe extern "system" fn(*mut c_void) -> c_int;

const SQLITE_OPEN_READONLY: c_int = 1;
const SQLITE_ROW: c_int = 100;

struct SqliteApi {
    open: Open,
    prepare: Prepare,
    step: Step,
    text: Text,
    bytes: Bytes,
    timeout: Timeout,
    finalize: Close,
    close: Close,
}

fn api() -> Option<&'static SqliteApi> {
    static API: OnceLock<Option<SqliteApi>> = OnceLock::new();
    API.get_or_init(|| unsafe {
        let lib = LoadLibraryExW(w!("winsqlite3.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
        macro_rules! f {
            ($name:expr, $t:ty) => {
                std::mem::transmute::<unsafe extern "system" fn() -> isize, $t>(GetProcAddress(
                    lib, $name,
                )?)
            };
        }
        Some(SqliteApi {
            open: f!(s!("sqlite3_open_v2"), Open),
            prepare: f!(s!("sqlite3_prepare_v2"), Prepare),
            step: f!(s!("sqlite3_step"), Step),
            text: f!(s!("sqlite3_column_text"), Text),
            bytes: f!(s!("sqlite3_column_bytes"), Bytes),
            timeout: f!(s!("sqlite3_busy_timeout"), Timeout),
            finalize: f!(s!("sqlite3_finalize"), Close),
            close: f!(s!("sqlite3_close"), Close),
        })
    })
    .as_ref()
}

/// First column of the first row of `sql` (a constant query, never user input).
pub fn query_one(db: &Path, sql: &str) -> Option<String> {
    let api = api()?;
    let path = CString::new(db.to_str()?).ok()?;
    let sql = CString::new(sql).ok()?;
    unsafe {
        let mut conn = std::ptr::null_mut();
        let rc = (api.open)(
            path.as_ptr(),
            &mut conn,
            SQLITE_OPEN_READONLY,
            std::ptr::null(),
        );
        if rc != 0 {
            if !conn.is_null() {
                (api.close)(conn);
            }
            return None;
        }
        (api.timeout)(conn, 2000);
        let mut stmt = std::ptr::null_mut();
        let mut out = None;
        if (api.prepare)(conn, sql.as_ptr(), -1, &mut stmt, std::ptr::null_mut()) == 0 {
            if (api.step)(stmt) == SQLITE_ROW {
                let p = (api.text)(stmt, 0);
                let n = (api.bytes)(stmt, 0);
                if !p.is_null() && n >= 0 {
                    let v = std::slice::from_raw_parts(p, n as usize);
                    out = String::from_utf8(v.to_vec()).ok();
                }
            }
            (api.finalize)(stmt);
        }
        (api.close)(conn);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reads_a_value_and_fails_cleanly() {
        let dir = std::env::temp_dir().join(format!("hs-sqlite-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        assert!(query_one(&dir.join("missing.db"), "select 1").is_none());
        // An in-memory query needs no file content; ":memory:" opens fine read-only.
        assert_eq!(
            query_one(Path::new(":memory:"), "select 'ok'").as_deref(),
            Some("ok")
        );
        let _ = std::fs::remove_dir_all(dir);
    }
}
