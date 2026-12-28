//! A single local connection. The Chrome native host only relays bounded frames.
use super::*;
use crate::agent::windows::processes;
use std::{
    fs::{File, OpenOptions},
    io::{self, Read, Write},
    os::windows::{
        fs::OpenOptionsExt,
        io::{AsRawHandle, FromRawHandle},
    },
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
};
use windows_sys::Win32::{
    Foundation::{ERROR_NO_DATA, ERROR_PIPE_CONNECTED, INVALID_HANDLE_VALUE},
    Storage::FileSystem::{
        FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX, SECURITY_IDENTIFICATION,
        SECURITY_SQOS_PRESENT,
    },
    System::Pipes::*,
};

const MAX: usize = 64 * 1024;
pub(crate) const EXTENSION: &str = "chrome-extension://gpioompgcdpmkcomlfemglmlcggpcacg/";
fn name(key: &str) -> io::Result<String> {
    // Windows pipe names can be enumerated. Keep the private pairing code out of them.
    let digest =
        crate::chatgpt::crypto::sha256(key.as_bytes()).map_err(|_| io::ErrorKind::Other)?;
    let suffix: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    Ok(format!(r"\\.\pipe\jarvis.chrome.{suffix}"))
}
fn frame(bytes: &[u8]) -> io::Result<Vec<u8>> {
    if bytes.is_empty() || bytes.len() > MAX {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut buf = (bytes.len() as u32).to_le_bytes().to_vec();
    buf.extend(bytes);
    Ok(buf)
}
fn receive(mut input: impl Read) -> io::Result<Vec<u8>> {
    let mut len = [0; 4];
    input.read_exact(&mut len)?;
    let n = u32::from_le_bytes(len) as usize;
    if !(1..=MAX).contains(&n) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut buf = vec![0; n];
    input.read_exact(&mut buf)?;
    Ok(buf)
}
fn peer_pid(file: &File, client: bool) -> Option<u32> {
    let mut pid = 0;
    let ok = unsafe {
        if client {
            GetNamedPipeClientProcessId(file.as_raw_handle(), &mut pid)
        } else {
            GetNamedPipeServerProcessId(file.as_raw_handle(), &mut pid)
        }
    };
    (ok != 0 && pid != 0).then_some(pid)
}
fn same_image(file: &File, client: bool) -> bool {
    peer_pid(file, client)
        .and_then(processes::open)
        .and_then(|h| processes::image_path(&h))
        .zip(std::env::current_exe().ok())
        .is_some_and(|(path, exe)| exe.to_string_lossy().eq_ignore_ascii_case(&path))
}

pub(crate) fn native_host() -> Option<std::process::ExitCode> {
    if std::env::args_os().nth(1)?.to_str()? != EXTENSION {
        return None;
    }
    #[cfg(feature = "desktop")]
    let path = resume::path();
    #[cfg(not(feature = "desktop"))]
    let path: Option<std::path::PathBuf> = None;
    Some(
        if relay(io::stdin(), io::stdout().lock(), path.as_deref()).is_ok() {
            std::process::ExitCode::SUCCESS
        } else {
            std::process::ExitCode::FAILURE
        },
    )
}

// Only the already paired native host receives this separate, random key.
// The profile keeps it in memory. A different profile must pair explicitly.
#[cfg(feature = "desktop")]
pub(crate) mod resume {
    use super::*;
    use crate::chatgpt::vault::protect_local;
    use std::path::{Path, PathBuf};

    const PURPOSE: &[u8] = b"Jarvis desktop Chrome reconnect v1";

    pub(crate) fn path() -> Option<PathBuf> {
        Some(
            dirs::data_local_dir()?
                .join("Jarvis")
                .join("ChromeHost")
                .join("resume.dpapi"),
        )
    }

    #[derive(serde::Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub(super) struct Relay {
        executable: PathBuf,
        pid: u32,
        created: u64,
    }

    impl Relay {
        fn pin(pipe: &File) -> Option<Self> {
            let pid = peer_pid(pipe, true)?;
            let process = processes::open(pid)?;
            let executable = std::env::current_exe().ok()?;
            if !executable
                .to_str()?
                .eq_ignore_ascii_case(&processes::image_path(&process)?)
            {
                return None;
            }
            Some(Self {
                executable,
                pid,
                created: crate::agent::windows::desktop::actions::creation_time(&process)?,
            })
        }

        pub(super) fn matches(&self, pipe: &File) -> bool {
            peer_pid(pipe, true) == Some(self.pid) && self.live()
        }

        fn live(&self) -> bool {
            let Some(process) = processes::open(self.pid) else {
                return false;
            };
            if crate::agent::windows::desktop::actions::creation_time(&process)
                != Some(self.created)
            {
                return false;
            }
            // A staged update can rename only this already-authenticated process.
            // A new process with the same file name is never a remembered host.
            let Some(image) = processes::image_path(&process) else {
                return false;
            };
            [
                &self.executable,
                &self.executable.with_file_name("jarvis.relay.exe"),
            ]
            .iter()
            .any(|path| {
                path.to_str()
                    .is_some_and(|p| p.eq_ignore_ascii_case(&image))
            })
        }
    }

    #[derive(serde::Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Saved {
        key: String,
        relay: Relay,
    }

    pub(super) fn save(path: &Path, key: &str, pipe: &File) -> io::Result<()> {
        let relay = Relay::pin(pipe).ok_or(io::ErrorKind::PermissionDenied)?;
        let mut data = serde_json::to_vec(&Saved {
            key: key.to_owned(),
            relay,
        })?;
        if data.len() > 3072 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let protected =
            protect_local(&mut data, true, Some(PURPOSE)).map_err(|_| io::ErrorKind::Other)?;
        let mut temp =
            tempfile::NamedTempFile::new_in(path.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
        temp.write_all(&protected)?;
        temp.persist(path)?;
        Ok(())
    }

    pub(super) fn load(path: &Path) -> Option<(String, Option<Relay>)> {
        let mut encrypted = Vec::new();
        File::open(path)
            .ok()?
            .take(4097)
            .read_to_end(&mut encrypted)
            .ok()?;
        if encrypted.len() > 4096 {
            return None;
        }
        let data = protect_local(&mut encrypted, false, Some(PURPOSE)).ok()?;
        // A legacy key can only use the original strict same-image path.
        if data.len() == 32 && data.iter().all(u8::is_ascii_hexdigit) {
            return Some((String::from_utf8(data).ok()?, None));
        }
        let saved: Saved = serde_json::from_slice(&data).ok()?;
        if saved.key.len() != 32
            || !saved.key.bytes().all(|b| b.is_ascii_hexdigit())
            || saved.relay.executable != std::env::current_exe().ok()?
        {
            return None;
        }
        Some((saved.key, Some(saved.relay)))
    }

    pub(crate) fn listener(path: &Path) -> Option<Connection> {
        let (key, relay) = load(path)?;
        if relay.as_ref().is_some_and(|host| !host.live()) {
            return None;
        }
        let mut connection = Connection::listen(&key)?;
        connection.relay = relay;
        Some(connection)
    }

    #[cfg(test)]
    #[test]
    fn chrome_reconnect_rejects_wrong_process_changed_path_and_corruption() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("resume.dpapi");
        let (server, code) = Connection::new().unwrap();
        let client = Connection::fixture_pipe(&code);
        assert!(server.connected());
        server.remember(&path).unwrap();
        let (key, relay) = load(&path).unwrap();
        let mut relay = relay.unwrap();
        let slot = server.file.lock().unwrap();
        let pipe = slot.as_ref().unwrap();
        assert!(relay.matches(pipe));
        relay.created ^= 1;
        assert!(!relay.matches(pipe));
        relay.created ^= 1;
        relay.pid ^= 1;
        assert!(!relay.matches(pipe));
        relay.pid ^= 1;
        relay.executable = root.path().join("other").join("jarvis.exe");
        assert!(!relay.matches(pipe));
        let mut invalid = serde_json::to_vec(&Saved { key, relay }).unwrap();
        std::fs::write(
            &path,
            protect_local(&mut invalid, true, Some(PURPOSE)).unwrap(),
        )
        .unwrap();
        assert!(listener(&path).is_none());
        std::fs::write(&path, b"not a protected binding").unwrap();
        assert!(listener(&path).is_none());
        drop(client);
    }

    pub(crate) fn forget(path: &Path) -> io::Result<()> {
        match std::fs::remove_file(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            result => result,
        }
    }

    pub(super) fn reconnect(
        path: &Path,
        key: &str,
        replies: &std::sync::mpsc::Receiver<Vec<u8>>,
    ) -> io::Result<File> {
        loop {
            if !load(path).is_some_and(|(saved, _)| saved == key) {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            match open_peer(key) {
                Ok(pipe) if same_image(&pipe, false) => return Ok(pipe),
                Err(e) if e.kind() == io::ErrorKind::NotFound => (),
                _ => return Err(io::ErrorKind::PermissionDenied.into()),
            }
            if !matches!(
                replies.recv_timeout(Duration::from_secs(2)),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout)
            ) {
                return Err(io::ErrorKind::BrokenPipe.into());
            }
        }
    }
}

fn open_peer(key: &str) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .security_qos_flags(SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION)
        .open(name(key)?)
}

fn relay(
    mut input: impl Read + Send + 'static,
    mut output: impl Write,
    _record: Option<&std::path::Path>,
) -> io::Result<()> {
    let first: Value = serde_json::from_slice(&receive(&mut input)?)?;
    let key = first["pair"]
        .as_str()
        .filter(|key| key.len() == 32 && key.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or(io::ErrorKind::InvalidData)?;
    let mut pipe = match open_peer(key) {
        Ok(pipe) => pipe,
        Err(error) => {
            output.write_all(&frame(br#"{"pairError":"Pairing unavailable. Get a fresh code in Settings or the assistant console."}"#)?)?;
            output.flush()?;
            return Err(error);
        }
    };
    if !same_image(&pipe, false) {
        output.write_all(&frame(br#"{"pairError":"Chrome host and assistant paths differ. Reconnect in Settings or register the executable you launch."}"#)?)?;
        output.flush()?;
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    output.write_all(&frame(br#"{"paired":true}"#)?)?;
    output.flush()?;
    // A revoked server must also disconnect Chrome while an extension operation
    // is awaiting a slow page or the owner's Save As dialog.
    let (tx, replies) = std::sync::mpsc::sync_channel(1);
    std::thread::Builder::new()
        .name("chrome-native-input".into())
        .spawn(move || {
            while let Ok(bytes) = receive(&mut input) {
                if tx.send(bytes).is_err() {
                    break;
                }
            }
        })?;
    #[cfg(feature = "desktop")]
    let mut reconnect_key: Option<String> = None;
    loop {
        let command = match receive(&mut pipe) {
            Ok(command) => command,
            #[cfg(feature = "desktop")]
            Err(_) if reconnect_key.is_some() => {
                drop(pipe);
                let path = _record.ok_or(io::ErrorKind::NotFound)?;
                pipe = resume::reconnect(path, reconnect_key.as_deref().unwrap(), &replies)?;
                continue;
            }
            Err(e) => return Err(e),
        };
        #[cfg(feature = "desktop")]
        if let Some(key) = serde_json::from_slice::<Value>(&command)?["resume"].as_str() {
            if key.len() != 32 || !key.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(io::ErrorKind::InvalidData.into());
            }
            reconnect_key = Some(key.to_owned());
            continue;
        }
        output.write_all(&frame(&command)?)?;
        output.flush()?;
        loop {
            let reply = match replies.recv_timeout(Duration::from_millis(40)) {
                Ok(reply) => reply,
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                    if unsafe {
                        PeekNamedPipe(
                            pipe.as_raw_handle(),
                            std::ptr::null_mut(),
                            0,
                            std::ptr::null_mut(),
                            std::ptr::null_mut(),
                            std::ptr::null_mut(),
                        )
                    } == 0
                    {
                        return Ok(());
                    }
                    continue;
                }
            };
            let message: Value = serde_json::from_slice(&reply)?;
            pipe.write_all(&frame(&reply)?)?;
            if message.get("progress").is_none() {
                break;
            }
        }
    }
}

pub(crate) struct Connection {
    file: Mutex<Option<File>>,
    revoked: AtomicBool,
    #[cfg(feature = "desktop")]
    relay: Option<resume::Relay>,
}
impl Connection {
    #[cfg(test)]
    pub(crate) fn fixture_pipe(key: &str) -> File {
        OpenOptions::new()
            .read(true)
            .write(true)
            .open(name(key).unwrap())
            .unwrap()
    }

    pub(crate) fn new() -> Option<(Self, String)> {
        let key = format!(
            "{:032x}",
            u128::from_le_bytes(crate::permissions::random()?)
        );
        Some((Self::listen(&key)?, key))
    }

    pub(crate) fn listen(key: &str) -> Option<Self> {
        let wide: Vec<_> = name(key).ok()?.encode_utf16().chain([0]).collect();
        let handle = unsafe {
            CreateNamedPipeW(
                wide.as_ptr(),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_NOWAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                131072,
                131072,
                0,
                std::ptr::null(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return None;
        }
        let file = unsafe { File::from_raw_handle(handle) };
        Some(Self {
            file: Mutex::new(Some(file)),
            revoked: AtomicBool::new(false),
            #[cfg(feature = "desktop")]
            relay: None,
        })
    }

    fn authenticated_client(&self, pipe: &File) -> bool {
        #[cfg(feature = "desktop")]
        if let Some(relay) = &self.relay {
            return relay.matches(pipe);
        }
        same_image(pipe, true)
    }

    #[cfg(feature = "desktop")]
    pub(crate) fn remember(&self, path: &std::path::Path) -> io::Result<()> {
        let mut slot = self.file.lock().unwrap();
        let pipe = slot.as_mut().ok_or(io::ErrorKind::BrokenPipe)?;
        let key = format!(
            "{:032x}",
            u128::from_le_bytes(crate::permissions::random().ok_or(io::ErrorKind::Other)?)
        );
        resume::save(path, &key, pipe)?;
        if let Err(e) = pipe.write_all(&frame(json!({"resume":key}).to_string().as_bytes())?) {
            resume::forget(path)?;
            return Err(e);
        }
        Ok(())
    }
    pub(crate) fn revoke(&self) {
        self.revoked.store(true, Ordering::Release);
        if let Ok(mut file) = self.file.try_lock() {
            file.take();
        }
    }
    #[cfg(feature = "desktop")]
    pub(crate) fn connected(&self) -> bool {
        if !self.active() {
            return false;
        }
        // A checked exchange owns the file lock while waiting for the extension.
        let Ok(slot) = self.file.try_lock() else {
            return self.active();
        };
        let Some(pipe) = slot.as_ref() else {
            return false;
        };
        let handle = pipe.as_raw_handle();
        let connected = unsafe { ConnectNamedPipe(handle, std::ptr::null_mut()) } != 0
            || io::Error::last_os_error().raw_os_error() == Some(ERROR_PIPE_CONNECTED as i32);
        connected && self.authenticated_client(pipe)
    }
    pub(crate) fn active(&self) -> bool {
        !self.revoked.load(Ordering::Acquire)
    }

    pub(super) fn exchange(
        &self,
        request: &Value,
        guard: &impl Fn() -> ToolResult<()>,
        progress: impl Fn(u64),
    ) -> ToolResult<Value> {
        let mut slot = self.file.lock().unwrap();
        let pipe = slot.as_mut().ok_or(disconnected())?;
        let check = || {
            guard()?;
            if !self.active() {
                return Err(ToolError::Revoked);
            }
            Ok(())
        };
        check()?;
        let handle = pipe.as_raw_handle();
        if unsafe { ConnectNamedPipe(handle, std::ptr::null_mut()) } == 0 {
            match io::Error::last_os_error()
                .raw_os_error()
                .map(|code| code as u32)
            {
                Some(ERROR_PIPE_CONNECTED) => {}
                Some(ERROR_NO_DATA) => {
                    self.revoked.store(true, Ordering::Release);
                    slot.take();
                    return Err(disconnected());
                }
                _ => return Err(disconnected()),
            }
        }
        if !self.authenticated_client(pipe) {
            return Err(disconnected());
        }
        let result = (|| {
            let mut packet = request.clone();
            let id = crate::permissions::next_id().to_string();
            packet["id"] = json!(id);
            let bytes =
                frame(packet.to_string().as_bytes()).map_err(|_| ToolError::BrowserOperation)?;
            check()?;
            pipe.write_all(&bytes).map_err(|_| disconnected())?;
            let deadline = Instant::now()
                + Duration::from_secs(if request["action"] == "download" {
                    75
                } else {
                    12
                });
            let mut pending = Vec::new();
            let mut delay = 1;
            loop {
                check()?;
                if Instant::now() >= deadline {
                    return Err(ToolError::Timeout);
                }
                if pending.len() >= 4 {
                    let len = u32::from_le_bytes(pending[..4].try_into().unwrap()) as usize;
                    if !(1..=MAX).contains(&len) {
                        return Err(disconnected());
                    }
                    if pending.len() >= len + 4 {
                        let reply: Value = serde_json::from_slice(&pending[4..len + 4])
                            .map_err(|_| disconnected())?;
                        pending.drain(..len + 4);
                        if reply["id"] != id {
                            return Err(disconnected());
                        }
                        if let Some(bytes) = reply["progress"].as_u64() {
                            progress(bytes);
                            continue;
                        }
                        check()?;
                        return Ok(reply);
                    }
                }
                let mut available = 0;
                if unsafe {
                    PeekNamedPipe(
                        handle,
                        std::ptr::null_mut(),
                        0,
                        std::ptr::null_mut(),
                        &mut available,
                        std::ptr::null_mut(),
                    )
                } == 0
                {
                    return Err(disconnected());
                }
                if available == 0 {
                    // Fast local replies should not pay the slow-page polling interval.
                    std::thread::sleep(Duration::from_millis(delay));
                    delay = (delay * 2).min(15);
                    continue;
                }
                let mut chunk = [0; 8192];
                let n = pipe.read(&mut chunk).map_err(|_| disconnected())?;
                if n == 0 {
                    return Err(disconnected());
                }
                pending.extend_from_slice(&chunk[..n]);
            }
        })();
        if result.is_err() {
            slot.take();
            self.revoked.store(true, Ordering::Release);
        }
        result
    }
}

fn disconnected() -> ToolError {
    ToolError::Invalid(
        "Chrome disconnected. Reconnect in Settings or pair with a fresh console code.",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn frames_and_pairing_are_bounded() {
        assert!(receive(&[0xff; 4][..]).is_err());
        assert!(receive(&[5, 0, 0, 0, 1][..]).is_err());
        assert_eq!(receive(frame(b"ok").unwrap().as_slice()).unwrap(), b"ok");
        let (pipe, key) = Connection::new().unwrap();
        assert_eq!(key.len(), 32);
        assert!(!name(&key).unwrap().contains(&key));
        assert!(pipe.exchange(&json!({}), &|| Ok(()), |_| {}).is_err());
        pipe.revoke();
        assert!(!pipe.active());
    }
    #[test]
    fn chrome_closed_extension_pipe_requires_fresh_console() {
        let (server, key) = Connection::new().unwrap();
        drop(Connection::fixture_pipe(&key));
        assert!(
            server
                .exchange(&json!({"action":"list"}), &|| Ok(()), |_| {})
                .is_err()
        );
        assert!(!server.active());
    }

    #[cfg(feature = "desktop")]
    #[test]
    fn chrome_reconnect_across_rebuilt_executable() {
        use std::{fs, process::Command, thread};
        const ROLE: &str = "JARVIS_TEST_REBUILT_RELAY";
        const SWITCHES: usize = 3;
        let current = std::env::current_exe().unwrap();
        let path = current.with_file_name("fixture.dpapi");
        let wait = Duration::from_secs(12);
        if current.file_name().unwrap() == "jarvis.exe" {
            match std::env::var(ROLE).as_deref() {
                Ok("host") => {
                    // Stand in for the paired host before and after the app quits.
                    let (first, code) = Connection::new().unwrap();
                    let mut peer = Connection::fixture_pipe(&code);
                    assert!(first.connected());
                    first.remember(&path).unwrap();
                    let command: Value =
                        serde_json::from_slice(&receive(&mut peer).unwrap()).unwrap();
                    let key = command["resume"].as_str().unwrap();
                    drop((first, peer));
                    let (tx, rx) = std::sync::mpsc::channel();
                    let (keep_alive, replies) = std::sync::mpsc::channel();
                    let key = key.to_owned();
                    thread::spawn(move || {
                        for _ in 0..SWITCHES {
                            let mut pipe = resume::reconnect(&path, &key, &replies).unwrap();
                            let msg: Value =
                                serde_json::from_slice(&receive(&mut pipe).unwrap()).unwrap();
                            let response = json!({"id":msg["id"],"status":"verified"});
                            pipe.write_all(&frame(response.to_string().as_bytes()).unwrap())
                                .unwrap();
                            // Wait for the previous desktop to close its end, as the real host does.
                            assert!(receive(&mut pipe).is_err());
                            tx.send(()).unwrap();
                        }
                    });
                    for _ in 0..SWITCHES {
                        rx.recv_timeout(wait).unwrap();
                    }
                    drop(keep_alive);
                    return;
                }
                Ok("server") => {
                    let server = resume::listener(&path).unwrap();
                    let limit = Instant::now() + wait;
                    while !server.connected() {
                        assert!(Instant::now() < limit, "rebuild lost the paired relay");
                        thread::sleep(Duration::from_millis(10));
                    }
                    assert_eq!(
                        server
                            .exchange(&json!({"action":"list"}), &|| Ok(()), |_| {})
                            .unwrap()["status"],
                        "verified"
                    );
                    return;
                }
                _ => panic!("unknown test role"),
            }
        }
        let root = tempfile::tempdir().unwrap();
        let live = root.path().join("jarvis.exe");
        let record = root.path().join("fixture.dpapi");
        let launch = |role: &str| {
            Command::new(&live)
                .args([
                    "--exact",
                    "agent::browser::live::pipe::tests::chrome_reconnect_across_rebuilt_executable",
                ])
                .env(ROLE, role)
                .spawn()
                .unwrap()
        };
        let builds = ["pilot", "combined"].map(|name| {
            let folder = root.path().join(name);
            fs::create_dir(&folder).unwrap();
            let file = folder.join("jarvis.exe");
            fs::copy(&current, &file).unwrap();
            file
        });
        fs::copy(&current, &live).unwrap();
        let mut host = launch("host");
        let limit = Instant::now() + wait;
        while !record.exists() {
            assert!(host.try_wait().unwrap().is_none() && Instant::now() < limit);
            thread::sleep(Duration::from_millis(10));
        }
        fs::rename(&live, root.path().join("jarvis.relay.exe")).unwrap();
        for i in 0..SWITCHES {
            let next = root.path().join("next.exe");
            fs::copy(&builds[i % 2], &next).unwrap();
            fs::rename(&next, &live).unwrap();
            assert!(launch("server").wait().unwrap().success());
        }
        assert!(host.wait().unwrap().success());
    }

    #[cfg(feature = "desktop")]
    #[test]
    fn chrome_reconnect_uses_a_separate_protected_key_and_stops_after_forget() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("resume.dpapi");
        let (first, code) = Connection::new().unwrap();
        let (input, mut sender) = io::pipe().unwrap();
        let (mut receiver, output) = io::pipe().unwrap();
        let record = path.clone();
        let host = std::thread::spawn(move || relay(input, output, Some(&record)));
        sender
            .write_all(&frame(json!({"pair":code}).to_string().as_bytes()).unwrap())
            .unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&receive(&mut receiver).unwrap()).unwrap(),
            json!({"paired":true})
        );
        assert!(first.connected());
        first.remember(&path).unwrap();
        let (key, _) = resume::load(&path).unwrap();
        assert_ne!(key, code);
        assert!(
            !std::fs::read(&path)
                .unwrap()
                .windows(key.len())
                .any(|s| s == key.as_bytes())
        );
        first.revoke();
        let mut second = resume::listener(&path).unwrap();
        let deadline = Instant::now() + Duration::from_secs(6);
        while !second.connected() {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(20));
        }
        // The prior relay was already using the resume pipe. Exercise more than
        // one restart without waiting for the Windows pipe name to disappear.
        for _ in 0..2 {
            second.revoke();
            second = resume::listener(&path).expect("previous resume pipe was not released");
            let deadline = Instant::now() + Duration::from_secs(6);
            while !second.connected() {
                assert!(Instant::now() < deadline, "host did not reconnect twice");
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        let extension = std::thread::spawn(move || {
            let message: Value = serde_json::from_slice(&receive(&mut receiver).unwrap()).unwrap();
            assert_eq!(message["action"], "list");
            sender
                .write_all(
                    &frame(
                        json!({"id":message["id"],"status":"verified"})
                            .to_string()
                            .as_bytes(),
                    )
                    .unwrap(),
                )
                .unwrap();
            assert!(receive(&mut receiver).is_err());
        });
        assert_eq!(
            second
                .exchange(&json!({"action":"list"}), &|| Ok(()), |_| {})
                .unwrap()["status"],
            "verified"
        );
        resume::forget(&path).unwrap();
        second.revoke();
        assert!(host.join().unwrap().is_err());
        extension.join().unwrap();
        assert!(resume::load(&path).is_none());
    }

    #[test]
    fn chrome_host_pairs_relays_and_disconnects_without_a_browser() {
        let (server, key) = Connection::new().unwrap();
        let (input, mut to_host) = io::pipe().unwrap();
        let (mut from_host, output) = io::pipe().unwrap();
        let host = std::thread::spawn(move || relay(input, output, None));
        to_host
            .write_all(&frame(json!({"pair":key}).to_string().as_bytes()).unwrap())
            .unwrap();
        let paired: Value = serde_json::from_slice(&receive(&mut from_host).unwrap()).unwrap();
        assert_eq!(paired, json!({"paired":true}));
        let extension = std::thread::spawn(move || {
            let request: Value = serde_json::from_slice(&receive(&mut from_host).unwrap()).unwrap();
            assert_eq!(request["action"], "list");
            let reply = json!({"id":request["id"],"status":"verified"});
            to_host
                .write_all(&frame(reply.to_string().as_bytes()).unwrap())
                .unwrap();
            assert!(receive(&mut from_host).is_err());
        });
        let result = server
            .exchange(&json!({"action":"list"}), &|| Ok(()), |_| {})
            .unwrap();
        assert_eq!(result["status"], "verified");
        server.revoke();
        extension.join().unwrap();
        assert!(host.join().unwrap().is_err());
    }
    #[test]
    fn chrome_cancellation_and_revocation_withhold_inflight_replies() {
        for reason in [ToolError::Cancelled, ToolError::Revoked] {
            let (server, key) = Connection::new().unwrap();
            let mut client = Connection::fixture_pipe(&key);
            let received = std::sync::Arc::new(AtomicBool::new(false));
            let marker = received.clone();
            let handle = std::thread::spawn(move || {
                receive(&mut client).unwrap();
                marker.store(true, Ordering::Release);
                assert!(receive(&mut client).is_err());
            });
            let result = server.exchange(
                &json!({"action":"read"}),
                &|| {
                    if received.load(Ordering::Acquire) {
                        Err(reason)
                    } else {
                        Ok(())
                    }
                },
                |_| {},
            );
            assert_eq!(result.unwrap_err().code(), reason.code());
            assert!(!server.active());
            handle.join().unwrap();
        }
    }
    #[test]
    fn repeated_local_pipe_exchanges_reuse_the_paired_session() {
        let (server, key) = Connection::new().unwrap();
        let mut client = Connection::fixture_pipe(&key);
        let peer = std::thread::spawn(move || {
            for n in 0..32 {
                let request: Value =
                    serde_json::from_slice(&receive(&mut client).unwrap()).unwrap();
                let reply = json!({"id":request["id"],"sequence":n});
                client
                    .write_all(&frame(reply.to_string().as_bytes()).unwrap())
                    .unwrap();
            }
            let _ = receive(client);
        });
        let start = Instant::now();
        for n in 0..32 {
            let reply = server
                .exchange(&json!({"action":"list"}), &|| Ok(()), |_| {})
                .unwrap();
            assert_eq!(reply["sequence"], n);
        }
        eprintln!("32 pipe exchanges {} us", start.elapsed().as_micros());
        server.revoke();
        peer.join().unwrap();
    }

    #[test]
    fn local_pipe_correlates_frames_and_progress() {
        let (server, key) = Connection::new().unwrap();
        let mut client = Connection::fixture_pipe(&key);
        let t = std::thread::spawn(move || {
            let req: Value = serde_json::from_slice(&receive(&mut client).unwrap()).unwrap();
            for result in [
                json!({"id":req["id"],"progress":4}),
                json!({"id":req["id"],"ok":true}),
            ] {
                client
                    .write_all(&frame(result.to_string().as_bytes()).unwrap())
                    .unwrap();
            }
            let _ = receive(client);
        });
        let bytes = std::cell::Cell::new(0);
        assert_eq!(
            server
                .exchange(&json!({"action":"list"}), &|| Ok(()), |n| bytes.set(n))
                .unwrap()["ok"],
            true
        );
        assert_eq!(bytes.get(), 4);
        server.revoke();
        t.join().unwrap();
    }
}
