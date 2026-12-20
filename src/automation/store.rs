use super::{MAX_GOALS, MAX_INBOX, MAX_SCHEDULES, MAX_WORKFLOWS, State, fail};
use crate::{
    config::Config,
    error::Result,
    memory::sqlite::{Db, Error as SqlError, Param::Text},
};
use std::{
    fs::{self, File, OpenOptions},
    io,
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
};
use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;

const MAX_BYTES: usize = 1024 * 1024;
const APPLICATION: i64 = 0x4a415236;

#[derive(Clone)]
pub(super) struct Store(PathBuf);

impl Store {
    pub(super) fn new(config: &Config) -> Result<Self> {
        let dir = config
            .automation
            .directory
            .clone()
            .or_else(|| dirs::data_local_dir().map(|dir| dir.join("Jarvis").join("automation")))
            .ok_or_else(|| fail("Automation storage directory is unavailable."))?;
        if !dir.is_absolute() {
            return Err(fail("Select an absolute automation directory."));
        }
        Ok(Self(dir))
    }

    fn check_dir(&self, create: bool) -> Result<bool> {
        // Check existing ancestors before making missing ones.
        for dir in self.0.ancestors() {
            match fs::symlink_metadata(dir) {
                Ok(info)
                    if info.is_dir()
                        && info.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0 => {}
                Err(err) if err.kind() == io::ErrorKind::NotFound => {}
                _ => {
                    return Err(fail(
                        "Automation requires a regular local directory without reparse points.",
                    ));
                }
            }
        }
        if create {
            fs::create_dir_all(&self.0)?;
        }
        Ok(self.0.is_dir())
    }

    fn open(&self, create: bool) -> Result<Option<Db>> {
        if !self.check_dir(create)? {
            return Ok(None);
        }
        let path = self.0.join("jarvis-automation.sqlite3");
        if !regular_or_absent(&path)? && !create {
            return Ok(None);
        }
        let db = Db::open(
            path.to_str()
                .ok_or_else(|| fail("Invalid automation storage path."))?,
            create,
        )
        .map_err(sql)?;
        let version = db.number("PRAGMA user_version").map_err(sql)?;
        if version == 0 && create {
            db.transaction(|| {
                if db.number("PRAGMA user_version")? == 1 { return Ok(()); }
                if db.number("SELECT count(*) FROM sqlite_schema WHERE name NOT LIKE 'sqlite_%'")? != 0
                    || db.number("PRAGMA application_id")? != 0 {
                    return Err(SqlError::Schema);
                }
                db.exec("CREATE TABLE automation (id INTEGER PRIMARY KEY CHECK(id=1), data TEXT NOT NULL);
                    INSERT INTO automation VALUES(1, '{}');
                    PRAGMA application_id=1245794870; PRAGMA user_version=1")
            }).map_err(sql)?;
        }
        if db.number("PRAGMA user_version").map_err(sql)? != 1
            || db.number("PRAGMA application_id").map_err(sql)? != APPLICATION
        {
            return Err(fail(
                "Unsupported automation database. The stored data was left intact.",
            ));
        }
        Ok(Some(db))
    }

    fn read(db: &Db) -> Result<State> {
        if db
            .number("SELECT length(CAST(data AS BLOB)) FROM automation WHERE id=1")
            .map_err(sql)?
            > MAX_BYTES as i64
        {
            return Err(fail("Automation database exceeds its size limit."));
        }
        let data = db
            .query("SELECT data FROM automation WHERE id=1", &[], |row| {
                row.text(0)
            })
            .map_err(sql)?
            .pop()
            .ok_or_else(|| fail("Automation state is missing."))?;
        if data == "{}" {
            return Ok(State::default());
        }
        let state: State =
            serde_json::from_str(&data).map_err(|_| fail("Automation state is invalid."))?;
        if state.goals.len() > MAX_GOALS
            || state.workflows.len() > MAX_WORKFLOWS
            || state.schedules.len() > MAX_SCHEDULES
            || state.inbox.len() > MAX_INBOX
            || state
                .goals
                .iter()
                .any(|g| !g.plan.valid() || g.receipts.len() != g.plan.steps.len())
            || state
                .workflows
                .iter()
                .any(|w| !super::name(&w.name) || !w.plan.valid())
            || state.schedules.iter().any(|s| !s.valid())
        {
            return Err(fail("Automation state contains invalid definitions."));
        }
        Ok(state)
    }

    pub(super) fn snapshot(&self) -> Result<State> {
        self.open(false)?
            .map_or_else(|| Ok(State::default()), |db| Self::read(&db))
    }

    pub(super) fn edit<T>(&self, update: impl FnOnce(&mut State) -> Result<T>) -> Result<T> {
        let db = self
            .open(true)?
            .ok_or_else(|| fail("Automation store is unavailable."))?;
        db.exec("BEGIN IMMEDIATE").map_err(sql)?;
        let result = (|| {
            let mut state = Self::read(&db)?;
            let value = update(&mut state)?;
            let data = serde_json::to_string(&state)
                .map_err(|_| fail("Could not encode automation state."))?;
            if data.len() > MAX_BYTES {
                return Err(fail("Automation state is at its size limit."));
            }
            db.change("UPDATE automation SET data=?1 WHERE id=1", &[Text(&data)])
                .map_err(sql)?;
            db.exec("COMMIT").map_err(sql)?;
            Ok(value)
        })();
        if result.is_err() {
            let _ = db.exec("ROLLBACK");
        }
        result
    }

    pub(super) fn lock(&self, purpose: &str) -> Result<File> {
        self.check_dir(true)?;
        let path = self.0.join(format!("jarvis-automation.{purpose}.lock"));
        regular_or_absent(&path)?;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)?;
        file.try_lock()
            .map_err(|_| fail(format!("Automation {purpose} is busy in another process.")))?;
        Ok(file)
    }
}

fn regular_or_absent(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(meta)
            if meta.is_file() && meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0 =>
        {
            Ok(true)
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(false),
        _ => Err(fail(
            "Automation storage cannot use a link or special file.",
        )),
    }
}

fn sql(error: SqlError) -> crate::error::Error {
    fail(format!("Automation storage error ({error})."))
}
