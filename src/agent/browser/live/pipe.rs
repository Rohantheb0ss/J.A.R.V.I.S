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
fn same_image(file: &File, client: bool) -> bool {
    let mut pid = 0;
    let ok = unsafe {
        if client {
            GetNamedPipeClientProcessId(file.as_raw_handle(), &mut pid)
        } else {
            GetNamedPipeServerProcessId(file.as_raw_handle(), &mut pid)
        }
    };
    ok != 0
        && processes::open(pid)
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

    pub(crate) fn save(path: &Path, key: &str) -> io::Result<()> {
        let mut data = key.as_bytes().to_vec();
        let protected =
            protect_local(&mut data, true, Some(PURPOSE)).map_err(|_| io::ErrorKind::Other)?;
        let mut temp =
            tempfile::NamedTempFile::new_in(path.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
        temp.write_all(&protected)?;
        temp.persist(path)?;
        Ok(())
    }

    pub(crate) fn load(path: &Path) -> Option<String> {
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
        String::from_utf8(data)
            .ok()
            .filter(|s| s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit()))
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
            if load(path).as_deref() != Some(key) {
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
        })
    }

    #[cfg(feature = "desktop")]
    pub(crate) fn remember(&self, path: &std::path::Path) -> io::Result<()> {
        let mut slot = self.file.lock().unwrap();
        let pipe = slot.as_mut().ok_or(io::ErrorKind::BrokenPipe)?;
        let key = format!(
            "{:032x}",
            u128::from_le_bytes(crate::permissions::random().ok_or(io::ErrorKind::Other)?)
        );
        resume::save(path, &key)?;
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
        connected && same_image(pipe, true)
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
        if !same_image(pipe, true) {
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
        let key = resume::load(&path).unwrap();
        assert_ne!(key, code);
        assert!(
            !std::fs::read(&path)
                .unwrap()
                .windows(key.len())
                .any(|s| s == key.as_bytes())
        );
        first.revoke();
        let second = Connection::listen(&key).unwrap();
        let deadline = Instant::now() + Duration::from_secs(6);
        while !second.connected() {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(20));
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
