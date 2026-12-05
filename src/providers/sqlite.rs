//! Read-only SQLite access through Windows' built-in winsqlite3.dll (no bundled C code).
use std::{
    ffi::{c_char, c_int, c_void, CString},
    path::Path,
};
use windows::{
    core::{s, w},
    Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW},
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

/// First column of the first row of `sql` (a constant query, never user input).
pub fn query_one(db: &Path, sql: &str) -> Option<String> {
    let path = CString::new(db.to_str()?).ok()?;
    let sql = CString::new(sql).ok()?;
    unsafe {
        let lib = LoadLibraryW(w!("winsqlite3.dll")).ok()?;
        macro_rules! f {
            ($name:expr, $t:ty) => {
                std::mem::transmute::<_, $t>(GetProcAddress(lib, $name)?)
            };
        }
        let open: Open = f!(s!("sqlite3_open_v2"), Open);
        let prepare: Prepare = f!(s!("sqlite3_prepare_v2"), Prepare);
        let step: Step = f!(s!("sqlite3_step"), Step);
        let text: Text = f!(s!("sqlite3_column_text"), Text);
        let bytes: Bytes = f!(s!("sqlite3_column_bytes"), Bytes);
        let timeout: Timeout = f!(s!("sqlite3_busy_timeout"), Timeout);
        let finalize: Close = f!(s!("sqlite3_finalize"), Close);
        let close: Close = f!(s!("sqlite3_close"), Close);

        let mut conn = std::ptr::null_mut();
        let rc = open(
            path.as_ptr(),
            &mut conn,
            SQLITE_OPEN_READONLY,
            std::ptr::null(),
        );
        if rc != 0 {
            if !conn.is_null() {
                close(conn);
            }
            return None;
        }
        timeout(conn, 2000);
        let mut stmt = std::ptr::null_mut();
        let mut out = None;
        if prepare(conn, sql.as_ptr(), -1, &mut stmt, std::ptr::null_mut()) == 0 {
            if step(stmt) == SQLITE_ROW {
                let p = text(stmt, 0);
                let n = bytes(stmt, 0);
                if !p.is_null() && n >= 0 {
                    let v = std::slice::from_raw_parts(p, n as usize);
                    out = String::from_utf8(v.to_vec()).ok();
                }
            }
            finalize(stmt);
        }
        close(conn);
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
