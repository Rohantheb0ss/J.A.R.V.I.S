use super::{Capability, MAX_GRANTS};
use crate::chatgpt::vault::protect_local;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
    time::Instant,
};
use windows_sys::Win32::{
    Foundation::{FILETIME, SYSTEMTIME},
    System::Time::{
        DYNAMIC_TIME_ZONE_INFORMATION, FileTimeToSystemTime, GetDynamicTimeZoneInformation,
        GetTimeZoneInformationForYear, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTimeEx,
        TIME_ZONE_INFORMATION,
    },
};

const PURPOSE: &[u8] = b"JARVIS daily authorization v1";
const LIMIT: usize = 64 * 1024;
const ROLLBACK: u64 = 5 * 60;
const MAX_DAY: u64 = 26 * 3600;
const TICKS: u64 = 10_000_000;
const EPOCH: u64 = 11_644_473_600;

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Record {
    pub id: String,
    pub capability: Capability,
    pub path: PathBuf,
    pub directory: bool,
    pub identity: (u32, u64, u64),
    pub approved: u64,
    pub expires: u64,
    pub routine: bool,
}

impl Record {
    pub(super) fn valid(&self, now: u64) -> bool {
        if self.expires == 0 {
            return self.id.strip_prefix("grant-trusted-").is_some_and(|id| {
                id.len() == 24 && id.bytes().all(|byte| byte.is_ascii_hexdigit())
            }) && self.directory
                && (self.capability.mutation()
                    || self.capability == Capability::FilesystemMetadata)
                && (!self.routine || self.capability.mutation())
                && self.approved > 0
                && self.approved <= now.saturating_add(ROLLBACK);
        }
        self.id
            .strip_prefix("grant-day-")
            .is_some_and(|id| id.len() == 24 && id.bytes().all(|byte| byte.is_ascii_hexdigit()))
            && self.capability.file()
            && (!self.capability.mutation() || self.directory)
            && (!self.routine || self.capability.mutation())
            && self.approved > 0
            && self.approved <= now.saturating_add(ROLLBACK)
            && self.expires > now
            && self.expires > self.approved
            && self.expires - self.approved <= MAX_DAY
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Disk<T> {
    version: u32,
    checked: u64,
    grants: Vec<T>,
}

pub(super) struct Store {
    path: PathBuf,
    _lock: File,
    checked: u64,
    purpose: &'static [u8],
}

impl Store {
    pub(super) fn root() -> Option<PathBuf> {
        Some(dirs::data_local_dir()?.join("Jarvis").join("permissions"))
    }

    pub(super) fn open(root: &Path, now: u64) -> io::Result<(Self, Vec<Record>)> {
        Self::open_records(
            root,
            now,
            ("daily.dpapi", "session.lock"),
            PURPOSE,
            MAX_GRANTS,
            Record::valid,
        )
    }

    pub(super) fn open_records<T: DeserializeOwned + Serialize>(
        root: &Path,
        now: u64,
        names: (&str, &str),
        purpose: &'static [u8],
        limit: usize,
        valid: impl Fn(&T, u64) -> bool,
    ) -> io::Result<(Self, Vec<T>)> {
        fs::create_dir_all(root)?;
        for dir in [root, root.parent().ok_or(io::ErrorKind::InvalidInput)?] {
            if fs::symlink_metadata(dir)?.file_attributes() & 0x400 != 0 {
                return Err(io::ErrorKind::InvalidData.into());
            }
        }
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(root.join(names.1))?;
        lock.try_lock().map_err(io::Error::from)?;
        let mut store = Self {
            path: root.join(names.0),
            _lock: lock,
            checked: now,
            purpose,
        };
        // An interrupted or failed update invalidates the entire previous snapshot.
        match fs::symlink_metadata(store.pending_path()) {
            Ok(_) => {
                store.clear_snapshot()?;
                fs::remove_file(store.pending_path())?;
                return Ok((store, Vec::new()));
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        let mut grants = Vec::new();
        match File::open(&store.path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
            Ok(file) => {
                let mut bytes = Vec::new();
                file.take(LIMIT as u64 + 1).read_to_end(&mut bytes)?;
                if bytes.len() > LIMIT {
                    return Err(io::ErrorKind::InvalidData.into());
                }
                let mut clear = protect_local(&mut bytes, false, Some(purpose))
                    .map_err(|_| io::ErrorKind::InvalidData)?;
                let data = serde_json::from_slice::<Disk<T>>(&clear);
                clear.fill(0);
                let data = data.map_err(|_| io::ErrorKind::InvalidData)?;
                if data.version != 1 || data.grants.len() > limit || data.checked == 0 {
                    return Err(io::ErrorKind::InvalidData.into());
                }
                if now.saturating_add(ROLLBACK) >= data.checked {
                    grants = data.grants;
                    grants.retain(|grant| valid(grant, now));
                }
                store.checked = now.max(data.checked);
                store.save(&grants, now)?;
            }
        }
        Ok((store, grants))
    }

    fn pending_path(&self) -> PathBuf {
        self.path.with_extension("pending")
    }

    pub(super) fn clear_snapshot(&self) -> io::Result<()> {
        match fs::remove_file(&self.path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            result => result,
        }
    }

    pub(super) fn save<T: Serialize>(&mut self, grants: &[T], now: u64) -> io::Result<()> {
        let pending = self.pending_path();
        let marker = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&pending)?;
        marker.sync_all()?;
        drop(marker);
        self.save_snapshot(grants, now)?;
        fs::remove_file(pending)
    }

    fn save_snapshot<T: Serialize>(&mut self, grants: &[T], now: u64) -> io::Result<()> {
        self.checked = self.checked.max(now);
        if grants.is_empty() {
            return self.clear_snapshot();
        }
        let mut clear = serde_json::to_vec(&Disk {
            version: 1,
            checked: self.checked,
            grants: grants.iter().collect(),
        })?;
        let protected = protect_local(&mut clear, true, Some(self.purpose));
        clear.fill(0);
        let protected = protected.map_err(|_| io::ErrorKind::PermissionDenied)?;
        if protected.len() > LIMIT {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut temp = tempfile::NamedTempFile::new_in(self.path.parent().unwrap())?;
        temp.write_all(&protected)?;
        temp.as_file().sync_all()?;
        temp.persist(&self.path)?;
        Ok(())
    }
}

#[derive(Clone)]
pub(super) struct Clock {
    pub expires: u64,
    start: u64,
    monotonic: Instant,
}

impl Clock {
    pub(super) fn new(now: u64, expires: u64) -> Self {
        Self {
            expires,
            start: now,
            monotonic: Instant::now(),
        }
    }

    fn invalid(&self, now: u64, elapsed: u64) -> bool {
        now >= self.expires
            || self.start.saturating_add(elapsed) >= self.expires
            || now.saturating_add(ROLLBACK) < self.start.saturating_add(elapsed)
    }

    pub(super) fn expired(&self) -> bool {
        self.invalid(super::unix_seconds(), self.monotonic.elapsed().as_secs())
    }
}

pub(crate) fn ticks(value: SYSTEMTIME) -> Option<u64> {
    let mut output = FILETIME::default();
    (unsafe { SystemTimeToFileTime(&value, &mut output) } != 0)
        .then_some(u64::from(output.dwHighDateTime) << 32 | u64::from(output.dwLowDateTime))
}

pub(crate) fn calendar(ticks: u64) -> Option<SYSTEMTIME> {
    let input = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let mut output = SYSTEMTIME::default();
    (unsafe { FileTimeToSystemTime(&input, &mut output) } != 0).then_some(output)
}

pub(crate) fn local(zone: &DYNAMIC_TIME_ZONE_INFORMATION, utc: SYSTEMTIME) -> Option<SYSTEMTIME> {
    let mut output = SYSTEMTIME::default();
    (unsafe { SystemTimeToTzSpecificLocalTimeEx(zone, &utc, &mut output) } != 0).then_some(output)
}

pub(super) fn midnight(now: u64) -> Option<u64> {
    let mut zone = DYNAMIC_TIME_ZONE_INFORMATION::default();
    if unsafe { GetDynamicTimeZoneInformation(&mut zone) } == u32::MAX {
        return None;
    }
    midnight_in(now, &zone)
}

fn midnight_in(now: u64, zone: &DYNAMIC_TIME_ZONE_INFORMATION) -> Option<u64> {
    let today = local(zone, calendar(now.checked_add(EPOCH)?.checked_mul(TICKS)?)?)?;
    let wall = ticks(SYSTEMTIME {
        wYear: today.wYear,
        wMonth: today.wMonth,
        wDay: today.wDay,
        ..Default::default()
    })?
    .checked_add(86_400 * TICKS)?;
    wall_instant(zone, calendar(wall)?).filter(|end| *end > now && *end - now <= MAX_DAY)
}

pub(crate) fn wall_instant(zone: &DYNAMIC_TIME_ZONE_INFORMATION, time: SYSTEMTIME) -> Option<u64> {
    wall_candidates(zone, time)?.into_iter().min()
}

pub(crate) fn wall_candidates(
    zone: &DYNAMIC_TIME_ZONE_INFORMATION,
    time: SYSTEMTIME,
) -> Option<Vec<u64>> {
    let wall = ticks(time)?;
    let mut rules = TIME_ZONE_INFORMATION::default();
    if unsafe { GetTimeZoneInformationForYear(time.wYear, zone, &mut rules) } == 0 {
        return None;
    }
    // A repeated wall time uses its earlier instant. A skipped wall time has no match.
    Some(
        [rules.StandardBias, rules.DaylightBias]
            .into_iter()
            .filter_map(|bias| {
                let candidate = wall.checked_add_signed(
                    (i64::from(rules.Bias) + i64::from(bias)) * 60 * TICKS as i64,
                )?;
                (ticks(local(zone, calendar(candidate)?)?)? == wall)
                    .then_some(candidate / TICKS)?
                    .checked_sub(EPOCH)
            })
            .collect(),
    )
}

pub(super) fn id() -> Option<String> {
    let bytes = super::random::<12>()?;
    Some(format!(
        "grant-day-{}",
        bytes.map(|byte| format!("{byte:02x}")).join("")
    ))
}

pub(super) fn timestamp(seconds: u64) -> String {
    calendar(seconds.saturating_add(EPOCH).saturating_mul(TICKS)).map_or_else(
        || "unknown UTC".into(),
        |t| {
            format!(
                "{:04}-{:02}-{:02} {:02}:{:02} UTC",
                t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute
            )
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn daily_lock_distinguishes_a_live_owner_from_a_leftover_lock_file() {
        let root = tempfile::tempdir().unwrap();
        let (owner, _) = Store::open(root.path(), 1000).unwrap();
        let busy = Store::open(root.path(), 1000).err().unwrap();
        assert_eq!(busy.kind(), io::ErrorKind::WouldBlock);
        drop(owner);
        assert!(Store::open(root.path(), 1000).is_ok());
        fs::write(root.path().join("daily.dpapi"), b"invalid").unwrap();
        assert_eq!(
            Store::open(root.path(), 1000).err().unwrap().kind(),
            io::ErrorKind::InvalidData
        );
    }

    #[test]
    fn wall_deadline_and_rollback_never_extend_a_live_lease() {
        let clock = Clock::new(1_000, 2_000);
        assert!(!clock.invalid(1_200, 200));
        assert!(clock.invalid(2_000, 200));
        assert!(clock.invalid(1_650, 1_000));
        assert!(clock.invalid(900, 350));
    }

    #[test]
    fn utc_midnight_rolls_into_the_next_calendar_day() {
        // 2026-12-31 23:59 UTC, independent of the workstation clock and timezone.
        let now = 1_798_761_540;
        let mut utc = DYNAMIC_TIME_ZONE_INFORMATION::default();
        for (slot, ch) in utc.TimeZoneKeyName.iter_mut().zip("UTC".encode_utf16()) {
            *slot = ch;
        }
        assert_eq!(midnight_in(now, &utc), Some(now + 60));
        assert_eq!(timestamp(now + 60), "2027-01-01 00:00 UTC");
    }

    #[test]
    fn local_day_uses_dst_at_the_authorized_boundary() {
        let mut pacific = DYNAMIC_TIME_ZONE_INFORMATION::default();
        for (slot, ch) in pacific
            .TimeZoneKeyName
            .iter_mut()
            .zip("Pacific Standard Time".encode_utf16())
        {
            *slot = ch;
        }
        pacific.Bias = 480;
        pacific.DaylightBias = -60;
        pacific.StandardDate = SYSTEMTIME {
            wMonth: 11,
            wDay: 1,
            wHour: 2,
            ..Default::default()
        };
        pacific.DaylightDate = SYSTEMTIME {
            wMonth: 3,
            wDay: 2,
            wHour: 2,
            ..Default::default()
        };
        assert_eq!(midnight_in(1_772_956_800, &pacific), Some(1_773_039_600));
        assert_eq!(midnight_in(1_793_516_400, &pacific), Some(1_793_606_400));
    }

    #[test]
    fn corrupt_expired_and_rolled_back_files_do_not_restore_access() {
        let dir = tempfile::tempdir().unwrap();
        let now = 1_800_000_000;
        let (mut store, _) = Store::open(dir.path(), now).unwrap();
        let record = Record {
            id: id().unwrap(),
            capability: Capability::FilesystemMetadata,
            path: dir.path().join("scope"),
            directory: true,
            identity: (1, 2, 3),
            approved: now,
            expires: now + 3600,
            routine: false,
        };
        store.save(std::slice::from_ref(&record), now).unwrap();
        let ciphertext = fs::read(&store.path).unwrap();
        assert!(
            !ciphertext
                .windows(record.id.len())
                .any(|bytes| bytes == record.id.as_bytes())
        );
        drop(store);
        let (store, missing) = Store::open(dir.path(), now + 3600).unwrap();
        assert!(missing.is_empty());
        drop(store);
        fs::write(dir.path().join("daily.dpapi"), &ciphertext).unwrap();
        let (store, missing) = Store::open(dir.path(), now - 301).unwrap();
        assert!(missing.is_empty());
        drop(store);
        fs::write(dir.path().join("daily.dpapi"), b"untrusted plaintext").unwrap();
        assert!(Store::open(dir.path(), now).is_err());
    }
}
