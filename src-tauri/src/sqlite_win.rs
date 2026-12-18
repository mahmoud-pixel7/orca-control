//! Minimal, zero-dependency FFI wrapper around Windows' built-in `winsqlite3.dll`.
//! Provides safe read-only and read-write SQLite queries without bundling or downloading libsqlite3.

use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::path::Path;
use std::ptr;
use std::sync::OnceLock;
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

const SQLITE_OK: c_int = 0;
const SQLITE_ROW: c_int = 100;
const SQLITE_DONE: c_int = 101;
const SQLITE_OPEN_READONLY: c_int = 0x0000_0001;
const SQLITE_OPEN_READWRITE: c_int = 0x0000_0002;
const SQLITE_OPEN_URI: c_int = 0x0000_0040;
const SQLITE_OPEN_NOMUTEX: c_int = 0x0000_8000;

const SQLITE_INTEGER: c_int = 1;
const SQLITE_FLOAT: c_int = 2;
const SQLITE_TEXT: c_int = 3;
const SQLITE_NULL: c_int = 5;

#[repr(C)]
struct Sqlite3 {
    _private: [u8; 0],
}

#[repr(C)]
struct Sqlite3Stmt {
    _private: [u8; 0],
}

type FnOpenV2 = unsafe extern "C" fn(*const c_char, *mut *mut Sqlite3, c_int, *const c_char) -> c_int;
type FnCloseV2 = unsafe extern "C" fn(*mut Sqlite3) -> c_int;
type FnBusyTimeout = unsafe extern "C" fn(*mut Sqlite3, c_int) -> c_int;
type FnPrepareV2 = unsafe extern "C" fn(
    *mut Sqlite3,
    *const c_char,
    c_int,
    *mut *mut Sqlite3Stmt,
    *mut *const c_char,
) -> c_int;
type FnBindText = unsafe extern "C" fn(
    *mut Sqlite3Stmt,
    c_int,
    *const c_char,
    c_int,
    isize,
) -> c_int;
type FnBindInt64 = unsafe extern "C" fn(*mut Sqlite3Stmt, c_int, i64) -> c_int;
type FnStep = unsafe extern "C" fn(*mut Sqlite3Stmt) -> c_int;
type FnFinalize = unsafe extern "C" fn(*mut Sqlite3Stmt) -> c_int;
type FnColumnCount = unsafe extern "C" fn(*mut Sqlite3Stmt) -> c_int;
type FnColumnType = unsafe extern "C" fn(*mut Sqlite3Stmt, c_int) -> c_int;
type FnColumnInt64 = unsafe extern "C" fn(*mut Sqlite3Stmt, c_int) -> i64;
type FnColumnDouble = unsafe extern "C" fn(*mut Sqlite3Stmt, c_int) -> f64;
type FnColumnText = unsafe extern "C" fn(*mut Sqlite3Stmt, c_int) -> *const u8;
type FnColumnBytes = unsafe extern "C" fn(*mut Sqlite3Stmt, c_int) -> c_int;
type FnErrmsg = unsafe extern "C" fn(*mut Sqlite3) -> *const c_char;

struct SqliteApi {
    open_v2: FnOpenV2,
    close_v2: FnCloseV2,
    busy_timeout: FnBusyTimeout,
    prepare_v2: FnPrepareV2,
    bind_text: FnBindText,
    bind_int64: FnBindInt64,
    step: FnStep,
    finalize: FnFinalize,
    column_count: FnColumnCount,
    column_type: FnColumnType,
    column_int64: FnColumnInt64,
    column_double: FnColumnDouble,
    column_text: FnColumnText,
    column_bytes: FnColumnBytes,
    errmsg: FnErrmsg,
}

unsafe impl Send for SqliteApi {}
unsafe impl Sync for SqliteApi {}

static SQLITE_API: OnceLock<Result<SqliteApi, String>> = OnceLock::new();

fn api() -> Result<&'static SqliteApi, String> {
    let res = SQLITE_API.get_or_init(|| unsafe {
        let wide: Vec<u16> = "winsqlite3.dll\0".encode_utf16().collect();
        let module = LoadLibraryW(wide.as_ptr());
        if module.is_null() {
            return Err("Could not load system winsqlite3.dll".to_string());
        }
        macro_rules! load_sym {
            ($name:literal, $ty:ty) => {{
                let cname = concat!($name, "\0");
                let sym = GetProcAddress(module, cname.as_ptr());
                match sym {
                    Some(f) => std::mem::transmute::<_, $ty>(f),
                    None => return Err(format!("Missing symbol {} in winsqlite3.dll", $name)),
                }
            }};
        }
        Ok(SqliteApi {
            open_v2: load_sym!("sqlite3_open_v2", FnOpenV2),
            close_v2: load_sym!("sqlite3_close_v2", FnCloseV2),
            busy_timeout: load_sym!("sqlite3_busy_timeout", FnBusyTimeout),
            prepare_v2: load_sym!("sqlite3_prepare_v2", FnPrepareV2),
            bind_text: load_sym!("sqlite3_bind_text", FnBindText),
            bind_int64: load_sym!("sqlite3_bind_int64", FnBindInt64),
            step: load_sym!("sqlite3_step", FnStep),
            finalize: load_sym!("sqlite3_finalize", FnFinalize),
            column_count: load_sym!("sqlite3_column_count", FnColumnCount),
            column_type: load_sym!("sqlite3_column_type", FnColumnType),
            column_int64: load_sym!("sqlite3_column_int64", FnColumnInt64),
            column_double: load_sym!("sqlite3_column_double", FnColumnDouble),
            column_text: load_sym!("sqlite3_column_text", FnColumnText),
            column_bytes: load_sym!("sqlite3_column_bytes", FnColumnBytes),
            errmsg: load_sym!("sqlite3_errmsg", FnErrmsg),
        })
    });
    res.as_ref().map_err(|e| e.clone())
}

#[derive(Debug, Clone)]
pub enum SqlVal {
    Null,
    Int(i64),
    Float(f64),
    Text(String),
}

impl SqlVal {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            SqlVal::Text(s) => Some(s.as_str()),
            _ => None,
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        match self {
            SqlVal::Int(v) => Some(*v),
            SqlVal::Float(v) => Some(*v as i64),
            SqlVal::Text(s) => s.parse::<i64>().ok(),
            SqlVal::Null => None,
        }
    }
}

pub enum SqlParam<'a> {
    Text(&'a str),
    Int(i64),
}

pub struct SqliteConn {
    db: *mut Sqlite3,
    api: &'static SqliteApi,
}

impl SqliteConn {
    pub fn open_readonly(path: &Path) -> Result<Self, String> {
        if !path.is_file() {
            return Err("Database file does not exist".to_string());
        }
        let api = api()?;
        let abs = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        let mut norm = abs.to_string_lossy().replace('\\', "/");
        if let Some(stripped) = norm.strip_prefix("//?/") {
            norm = stripped.to_string();
        }
        let encoded = norm.replace('#', "%23").replace('?', "%3F");
        let uri = format!("file:///{}?mode=ro", encoded.trim_start_matches('/'));
        let c_uri = CString::new(uri).map_err(|_| "Invalid DB path".to_string())?;
        let mut db: *mut Sqlite3 = ptr::null_mut();
        let rc = unsafe {
            (api.open_v2)(
                c_uri.as_ptr(),
                &mut db,
                SQLITE_OPEN_READONLY | SQLITE_OPEN_URI | SQLITE_OPEN_NOMUTEX,
                ptr::null(),
            )
        };
        if rc != SQLITE_OK || db.is_null() {
            let msg = if !db.is_null() {
                let err = unsafe { CStr::from_ptr((api.errmsg)(db)) }
                    .to_string_lossy()
                    .to_string();
                unsafe { (api.close_v2)(db) };
                err
            } else {
                format!("SQLite open failed ({rc})")
            };
            return Err(msg);
        }
        unsafe {
            (api.busy_timeout)(db, 2500);
        }
        Ok(Self { db, api })
    }

    pub fn open_readwrite(path: &Path) -> Result<Self, String> {
        if !path.is_file() {
            return Err("Database file does not exist".to_string());
        }
        let api = api()?;
        let c_path = CString::new(path.to_string_lossy().as_ref())
            .map_err(|_| "Invalid DB path".to_string())?;
        let mut db: *mut Sqlite3 = ptr::null_mut();
        let rc = unsafe {
            (api.open_v2)(
                c_path.as_ptr(),
                &mut db,
                SQLITE_OPEN_READWRITE | SQLITE_OPEN_NOMUTEX,
                ptr::null(),
            )
        };
        if rc != SQLITE_OK || db.is_null() {
            let msg = if !db.is_null() {
                let err = unsafe { CStr::from_ptr((api.errmsg)(db)) }
                    .to_string_lossy()
                    .to_string();
                unsafe { (api.close_v2)(db) };
                err
            } else {
                format!("SQLite open failed ({rc})")
            };
            return Err(msg);
        }
        unsafe {
            (api.busy_timeout)(db, 5000);
        }
        Ok(Self { db, api })
    }

    fn last_error(&self) -> String {
        unsafe { CStr::from_ptr((self.api.errmsg)(self.db)) }
            .to_string_lossy()
            .to_string()
    }

    pub fn query(&self, sql: &str, params: &[SqlParam<'_>]) -> Result<Vec<Vec<SqlVal>>, String> {
        let c_sql = CString::new(sql).map_err(|_| "Invalid SQL".to_string())?;
        let mut stmt: *mut Sqlite3Stmt = ptr::null_mut();
        let rc = unsafe {
            (self.api.prepare_v2)(self.db, c_sql.as_ptr(), -1, &mut stmt, ptr::null_mut())
        };
        if rc != SQLITE_OK || stmt.is_null() {
            return Err(self.last_error());
        }
        let _guard = StmtGuard { stmt, api: self.api };

        // SQLITE_TRANSIENT == -1isize
        const SQLITE_TRANSIENT: isize = -1;
        for (idx, p) in params.iter().enumerate() {
            let slot = (idx + 1) as c_int;
            let brc = match p {
                SqlParam::Text(s) => unsafe {
                    (self.api.bind_text)(
                        stmt,
                        slot,
                        s.as_ptr() as *const c_char,
                        s.len() as c_int,
                        SQLITE_TRANSIENT,
                    )
                },
                SqlParam::Int(v) => unsafe { (self.api.bind_int64)(stmt, slot, *v) },
            };
            if brc != SQLITE_OK {
                return Err(self.last_error());
            }
        }

        let col_count = unsafe { (self.api.column_count)(stmt) };
        let mut rows = Vec::new();
        loop {
            let step_rc = unsafe { (self.api.step)(stmt) };
            if step_rc == SQLITE_ROW {
                let mut row = Vec::with_capacity(col_count.max(0) as usize);
                for c in 0..col_count {
                    let ctype = unsafe { (self.api.column_type)(stmt, c) };
                    let val = match ctype {
                        SQLITE_NULL => SqlVal::Null,
                        SQLITE_INTEGER => SqlVal::Int(unsafe { (self.api.column_int64)(stmt, c) }),
                        SQLITE_FLOAT => SqlVal::Float(unsafe { (self.api.column_double)(stmt, c) }),
                        SQLITE_TEXT | _ => {
                            let ptr = unsafe { (self.api.column_text)(stmt, c) };
                            let len = unsafe { (self.api.column_bytes)(stmt, c) };
                            if ptr.is_null() || len <= 0 {
                                SqlVal::Text(String::new())
                            } else {
                                let slice = unsafe { std::slice::from_raw_parts(ptr, len as usize) };
                                SqlVal::Text(String::from_utf8_lossy(slice).to_string())
                            }
                        }
                    };
                    row.push(val);
                }
                rows.push(row);
            } else if step_rc == SQLITE_DONE {
                break;
            } else {
                return Err(self.last_error());
            }
        }
        Ok(rows)
    }

    pub fn execute(&self, sql: &str, params: &[SqlParam<'_>]) -> Result<(), String> {
        let _ = self.query(sql, params)?;
        Ok(())
    }
}

impl Drop for SqliteConn {
    fn drop(&mut self) {
        if !self.db.is_null() {
            unsafe {
                (self.api.close_v2)(self.db);
            }
            self.db = ptr::null_mut();
        }
    }
}

struct StmtGuard {
    stmt: *mut Sqlite3Stmt,
    api: &'static SqliteApi,
}

impl Drop for StmtGuard {
    fn drop(&mut self) {
        if !self.stmt.is_null() {
            unsafe {
                (self.api.finalize)(self.stmt);
            }
            self.stmt = ptr::null_mut();
        }
    }
}

// Keep unused import lint quiet if c_void isn't referenced directly
#[allow(dead_code)]
fn _keep_void(_: *const c_void) {}
