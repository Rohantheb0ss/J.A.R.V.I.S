//! Small binding to the SQLite library supplied by Windows.
use std::{
    ffi::{CString, c_char, c_int, c_void},
    ptr::{NonNull, null_mut},
};

#[link(name = "winsqlite3")]
unsafe extern "C" {
    fn sqlite3_open_v2(
        name: *const c_char,
        db: *mut *mut c_void,
        flags: c_int,
        vfs: *const c_char,
    ) -> c_int;
    fn sqlite3_close(db: *mut c_void) -> c_int;
    fn sqlite3_busy_timeout(db: *mut c_void, ms: c_int) -> c_int;
    fn sqlite3_exec(
        db: *mut c_void,
        sql: *const c_char,
        callback: *const c_void,
        arg: *mut c_void,
        error: *mut *mut c_char,
    ) -> c_int;
    fn sqlite3_prepare_v2(
        db: *mut c_void,
        sql: *const c_char,
        len: c_int,
        stmt: *mut *mut c_void,
        tail: *mut *const c_char,
    ) -> c_int;
    fn sqlite3_bind_int64(stmt: *mut c_void, index: c_int, value: i64) -> c_int;
    fn sqlite3_bind_text(
        stmt: *mut c_void,
        index: c_int,
        text: *const c_char,
        size: c_int,
        destructor: Option<unsafe extern "C" fn(*mut c_void)>,
    ) -> c_int;
    fn sqlite3_step(stmt: *mut c_void) -> c_int;
    fn sqlite3_column_int64(stmt: *mut c_void, index: c_int) -> i64;
    fn sqlite3_column_text(stmt: *mut c_void, index: c_int) -> *const u8;
    fn sqlite3_column_bytes(stmt: *mut c_void, index: c_int) -> c_int;
    fn sqlite3_finalize(stmt: *mut c_void) -> c_int;
    fn sqlite3_last_insert_rowid(db: *mut c_void) -> i64;
    fn sqlite3_changes(db: *mut c_void) -> c_int;
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum Error {
    #[error("SQLite error {0}")]
    Sql(i32),
    #[error("The memory directory is unavailable")]
    Storage,
    #[error("Unsupported memory database schema")]
    Schema,
    #[error("Automatic memory is disabled. Explicit memory remains available")]
    AutomaticDisabled,
    #[error("The proposed memory is invalid or not supported by this message")]
    Invalid,
    #[error("Memory changed while this proposal was pending. Try again")]
    Stale,
    #[error("The memory store has reached its record limit")]
    Full,
}

pub(crate) type Result<T> = std::result::Result<T, Error>;

fn ok(code: i32) -> Result<()> {
    if code == 0 {
        Ok(())
    } else {
        Err(Error::Sql(code))
    }
}

pub(crate) struct Db(NonNull<c_void>);
struct Statement(NonNull<c_void>);
pub(crate) struct Row<'a>(&'a Statement);

pub(crate) enum Param<'a> {
    Number(i64),
    Text(&'a str),
}

impl Db {
    pub(crate) fn open(path: &str, create: bool) -> Result<Self> {
        let path = CString::new(path).map_err(|_| Error::Storage)?;
        let mut raw = null_mut();
        const READWRITE: i32 = 2;
        const CREATE: i32 = 4;
        const NOFOLLOW: i32 = 0x0100_0000;
        let flags = READWRITE | NOFOLLOW | if create { CREATE } else { 0 };
        let code = unsafe { sqlite3_open_v2(path.as_ptr(), &mut raw, flags, std::ptr::null()) };
        let db = NonNull::new(raw).map(Self);
        ok(code)?;
        let db = db.ok_or(Error::Storage)?;
        ok(unsafe { sqlite3_busy_timeout(db.0.as_ptr(), 250) })?;
        db.exec("PRAGMA secure_delete=ON; PRAGMA temp_store=MEMORY;")?;
        Ok(db)
    }

    pub(crate) fn exec(&self, sql: &str) -> Result<()> {
        let sql = CString::new(sql).expect("static SQL has no nul");
        ok(unsafe {
            sqlite3_exec(
                self.0.as_ptr(),
                sql.as_ptr(),
                std::ptr::null(),
                null_mut(),
                null_mut(),
            )
        })
    }

    pub(crate) fn query<T>(
        &self,
        sql: &str,
        args: &[Param<'_>],
        mut read: impl FnMut(Row<'_>) -> T,
    ) -> Result<Vec<T>> {
        let sql = CString::new(sql).expect("static SQL has no nul");
        let mut raw = null_mut();
        let status =
            unsafe { sqlite3_prepare_v2(self.0.as_ptr(), sql.as_ptr(), -1, &mut raw, null_mut()) };
        let stmt = NonNull::new(raw).map(Statement);
        ok(status)?;
        let stmt = stmt.ok_or(Error::Schema)?;
        for (index, arg) in args.iter().enumerate() {
            // SQLITE_STATIC is safe here because statement finalization precedes the end of the borrowed parameters.
            let result = unsafe {
                match arg {
                    Param::Number(number) => sqlite3_bind_int64(raw, index as i32 + 1, *number),
                    Param::Text(text) => sqlite3_bind_text(
                        raw,
                        index as i32 + 1,
                        text.as_ptr().cast(),
                        text.len() as i32,
                        None,
                    ),
                }
            };
            ok(result)?;
        }
        let mut result = Vec::new();
        loop {
            match unsafe { sqlite3_step(raw) } {
                100 => result.push(read(Row(&stmt))),
                101 => return Ok(result),
                code => return Err(Error::Sql(code)),
            }
        }
    }

    pub(crate) fn change(&self, sql: &str, args: &[Param<'_>]) -> Result<i64> {
        self.query(sql, args, |_| ())?;
        Ok(i64::from(unsafe { sqlite3_changes(self.0.as_ptr()) }))
    }

    pub(crate) fn last_id(&self) -> i64 {
        unsafe { sqlite3_last_insert_rowid(self.0.as_ptr()) }
    }

    pub(crate) fn transaction<T>(&self, work: impl FnOnce() -> Result<T>) -> Result<T> {
        self.exec("BEGIN IMMEDIATE")?;
        let result = work().and_then(|value| {
            self.exec("COMMIT")?;
            Ok(value)
        });
        if result.is_err() {
            let _ = self.exec("ROLLBACK");
        }
        result
    }

    pub(crate) fn number(&self, sql: &str) -> Result<i64> {
        self.query(sql, &[], |row| row.number(0))?
            .into_iter()
            .next()
            .ok_or(Error::Schema)
    }
}

impl Row<'_> {
    pub(crate) fn number(&self, index: i32) -> i64 {
        unsafe { sqlite3_column_int64(self.0.0.as_ptr(), index) }
    }

    pub(crate) fn text(&self, index: i32) -> String {
        let raw = self.0.0.as_ptr();
        let ptr = unsafe { sqlite3_column_text(raw, index) };
        if ptr.is_null() {
            return String::new();
        }
        let size = unsafe { sqlite3_column_bytes(raw, index) };
        String::from_utf8_lossy(unsafe { std::slice::from_raw_parts(ptr, size as usize) })
            .into_owned()
    }
}

impl Drop for Statement {
    fn drop(&mut self) {
        unsafe { sqlite3_finalize(self.0.as_ptr()) };
    }
}

impl Drop for Db {
    fn drop(&mut self) {
        unsafe { sqlite3_close(self.0.as_ptr()) };
    }
}
