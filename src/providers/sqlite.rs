//! Read-only SQLite access through Windows' built-in winsqlite3.dll (no bundled C code).
use std::{
    ffi::{c_char, c_int, c_void, CString},
    path::Path,
    sync::OnceLock,
};
use windows::{
    core::{s, w},
    Win32::{
        Foundation::{FreeLibrary, HMODULE},
        System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32},
    },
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

const SQLITE_OK: c_int = 0;
const SQLITE_BUSY: c_int = 5;
const SQLITE_LOCKED: c_int = 6;
const SQLITE_OPEN_READONLY: c_int = 1;
const SQLITE_ROW: c_int = 100;
const BUSY_TIMEOUT_MS: c_int = 2000;
const BUSY_RETRIES: usize = 2;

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

struct LibGuard(HMODULE);

impl Drop for LibGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = FreeLibrary(self.0);
        }
    }
}

struct DbGuard {
    api: &'static SqliteApi,
    conn: *mut c_void,
}

impl Drop for DbGuard {
    fn drop(&mut self) {
        if !self.conn.is_null() {
            unsafe {
                let _ = (self.api.close)(self.conn);
            }
        }
    }
}

struct StmtGuard {
    api: &'static SqliteApi,
    stmt: *mut c_void,
}

impl Drop for StmtGuard {
    fn drop(&mut self) {
        if !self.stmt.is_null() {
            unsafe {
                let _ = (self.api.finalize)(self.stmt);
            }
        }
    }
}

fn api() -> Option<&'static SqliteApi> {
    static API: OnceLock<Option<SqliteApi>> = OnceLock::new();
    API.get_or_init(|| unsafe {
        let lib = LoadLibraryExW(w!("winsqlite3.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
        let guard = LibGuard(lib);
        macro_rules! f {
            ($name:expr, $t:ty) => {
                std::mem::transmute::<unsafe extern "system" fn() -> isize, $t>(GetProcAddress(
                    lib, $name,
                )?)
            };
        }
        let loaded = SqliteApi {
            open: f!(s!("sqlite3_open_v2"), Open),
            prepare: f!(s!("sqlite3_prepare_v2"), Prepare),
            step: f!(s!("sqlite3_step"), Step),
            text: f!(s!("sqlite3_column_text"), Text),
            bytes: f!(s!("sqlite3_column_bytes"), Bytes),
            timeout: f!(s!("sqlite3_busy_timeout"), Timeout),
            finalize: f!(s!("sqlite3_finalize"), Close),
            close: f!(s!("sqlite3_close"), Close),
        };
        // Keep the system DLL loaded for the lifetime of the static function pointers.
        std::mem::forget(guard);
        Some(loaded)
    })
    .as_ref()
}

fn is_busy(rc: c_int) -> bool {
    // SQLite extended result codes embed the base code in the lower 8 bits.
    let base = rc & 0xff;
    base == SQLITE_BUSY || base == SQLITE_LOCKED
}

/// First column of the first row of `sql` (a constant query, never user input).
pub fn query_one(db: &Path, sql: &str) -> Option<String> {
    let api = api()?;
    let path = CString::new(db.to_str()?).ok()?;
    let sql = CString::new(sql).ok()?;
    for attempt in 0..=BUSY_RETRIES {
        if attempt > 0 {
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        unsafe {
            let mut conn = std::ptr::null_mut();
            let rc = (api.open)(
                path.as_ptr(),
                &mut conn,
                SQLITE_OPEN_READONLY,
                std::ptr::null(),
            );
            // sqlite3_open_v2 may allocate `conn` even on error; DbGuard guarantees close.
            let _db = DbGuard { api, conn };
            if rc != SQLITE_OK || conn.is_null() {
                if is_busy(rc) && attempt < BUSY_RETRIES {
                    continue;
                }
                return None;
            }
            (api.timeout)(conn, BUSY_TIMEOUT_MS);
            let mut stmt = std::ptr::null_mut();
            let rc = (api.prepare)(conn, sql.as_ptr(), -1, &mut stmt, std::ptr::null_mut());
            // Declared after `_db` so `sqlite3_finalize` runs before `sqlite3_close`.
            let _stmt = StmtGuard { api, stmt };
            if rc != SQLITE_OK || stmt.is_null() {
                if is_busy(rc) && attempt < BUSY_RETRIES {
                    continue;
                }
                return None;
            }
            let rc = (api.step)(stmt);
            if rc != SQLITE_ROW {
                if is_busy(rc) && attempt < BUSY_RETRIES {
                    continue;
                }
                return None;
            }
            // Call `column_text` before `column_bytes` per SQLite's conversion/lifetime rules.
            const MAX_COL_BYTES: c_int = 4 * 1024 * 1024;
            let p = (api.text)(stmt, 0);
            let n = (api.bytes)(stmt, 0);
            if p.is_null() || !(0..=MAX_COL_BYTES).contains(&n) {
                return None;
            }
            if n == 0 {
                return Some(String::new());
            }
            let v = std::slice::from_raw_parts(p, n as usize);
            return String::from_utf8(v.to_vec()).ok();
        }
    }
    None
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

    #[test]
    fn handles_nulls_empty_strings_invalid_sql_and_non_utf8() {
        let mem = Path::new(":memory:");
        assert_eq!(query_one(mem, "select ''").as_deref(), Some(""));
        assert_eq!(query_one(mem, "select 42").as_deref(), Some("42"));
        assert!(query_one(mem, "select null").is_none());
        assert!(query_one(mem, "").is_none());
        assert!(query_one(mem, "-- comment only").is_none());
        assert!(query_one(mem, "select * from no_such_table").is_none());
        assert!(query_one(mem, "select X'ff'").is_none());
        assert!(query_one(mem, "select 'a\0b'").is_none());
        assert!(query_one(Path::new("bad\0path"), "select 1").is_none());
    }

    #[test]
    fn reads_wal_file_database_and_handles_busy_status_codes() {
        assert!(is_busy(SQLITE_BUSY));
        assert!(is_busy(SQLITE_LOCKED));
        assert!(is_busy(SQLITE_BUSY | (1 << 8)));
        assert!(!is_busy(SQLITE_OK));

        type Exec = unsafe extern "system" fn(
            *mut c_void,
            *const c_char,
            *const c_void,
            *mut c_void,
            *mut *mut c_char,
        ) -> c_int;

        let api = api().unwrap();
        let lib = unsafe {
            LoadLibraryExW(w!("winsqlite3.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).unwrap()
        };
        let _lib_guard = LibGuard(lib);
        let exec: Exec = unsafe {
            std::mem::transmute::<unsafe extern "system" fn() -> isize, Exec>(
                GetProcAddress(lib, s!("sqlite3_exec")).unwrap(),
            )
        };

        let dir = std::env::temp_dir().join(format!(
            "hs-sqlite-wal-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("test.db");
        let db_c = CString::new(db.to_str().unwrap()).unwrap();
        let setup_c = CString::new(
            "PRAGMA journal_mode=WAL; CREATE TABLE kv(k TEXT PRIMARY KEY, v TEXT); INSERT INTO kv VALUES('a','hello');",
        )
        .unwrap();

        let mut rw_conn = std::ptr::null_mut();
        let rc = unsafe { (api.open)(db_c.as_ptr(), &mut rw_conn, 6, std::ptr::null()) };
        assert_eq!(rc, SQLITE_OK);
        let _rw_guard = DbGuard { api, conn: rw_conn };
        let rc = unsafe {
            exec(
                rw_conn,
                setup_c.as_ptr(),
                std::ptr::null(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        assert_eq!(rc, SQLITE_OK);

        // Read while the WAL writer connection is still open.
        assert_eq!(
            query_one(&db, "SELECT v FROM kv WHERE k='a'").as_deref(),
            Some("hello")
        );
        drop(_rw_guard);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
