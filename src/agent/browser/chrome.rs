use super::super::tools::{ToolCancellation, ToolError, ToolResult};
use serde_json::{Value, json};
use std::{
    fs::File,
    io::{BufRead, BufReader, BufWriter, Read, Write},
    net::TcpListener,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    path::PathBuf,
    ptr::{null, null_mut},
    sync::mpsc::{self, Receiver, SyncSender},
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{HANDLE, HANDLE_FLAG_INHERIT, SetHandleInformation},
    Security::SECURITY_ATTRIBUTES,
    System::{
        JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
            SetInformationJobObject, TerminateJobObject,
        },
        Pipes::CreatePipe,
        Threading::{
            CREATE_SUSPENDED, CreateProcessW, DeleteProcThreadAttributeList,
            EXTENDED_STARTUPINFO_PRESENT, InitializeProcThreadAttributeList,
            LPPROC_THREAD_ATTRIBUTE_LIST, PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROCESS_INFORMATION,
            ResumeThread, STARTUPINFOEXW, TerminateProcess, UpdateProcThreadAttribute,
            WaitForSingleObject,
        },
    },
};

const MAX_MESSAGE: usize = 1024 * 1024;
const POLL: Duration = Duration::from_millis(40);
const EVENT_CAPACITY: usize = 64;

pub(super) struct Chrome {
    outgoing: SyncSender<Value>,
    incoming: Receiver<Value>,
    next: u64,
    owner: Option<OwnedChrome>,
}

struct OwnedChrome {
    process: OwnedHandle,
    job: OwnedHandle,
    _blackhole: TcpListener,
    _profile: tempfile::TempDir,
}

struct Attributes {
    _memory: Vec<usize>,
    list: LPPROC_THREAD_ATTRIBUTE_LIST,
}

impl Attributes {
    fn new(handles: &mut [HANDLE; 2]) -> ToolResult<Self> {
        let mut bytes = 0;
        unsafe { InitializeProcThreadAttributeList(null_mut(), 1, 0, &mut bytes) };
        if bytes == 0 {
            return Err(ToolError::Io);
        }
        let mut memory = vec![0usize; bytes.div_ceil(size_of::<usize>())];
        let list = memory.as_mut_ptr().cast();
        if unsafe { InitializeProcThreadAttributeList(list, 1, 0, &mut bytes) } == 0 {
            return Err(ToolError::Io);
        }
        let attrs = Self {
            _memory: memory,
            list,
        };
        if unsafe {
            UpdateProcThreadAttribute(
                attrs.list,
                0,
                PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
                handles.as_mut_ptr().cast(),
                size_of_val(handles),
                null_mut(),
                null_mut(),
            )
        } == 0
        {
            return Err(ToolError::Io);
        }
        Ok(attrs)
    }
}

impl Drop for Attributes {
    fn drop(&mut self) {
        unsafe { DeleteProcThreadAttributeList(self.list) };
    }
}

fn pipe(private_reader: bool) -> ToolResult<(File, File)> {
    let security = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        bInheritHandle: 1,
        lpSecurityDescriptor: null_mut(),
    };
    let mut reader = null_mut();
    let mut writer = null_mut();
    if unsafe { CreatePipe(&mut reader, &mut writer, &security, 0) } == 0 {
        return Err(ToolError::Io);
    }
    let (reader, writer) =
        unsafe { (File::from_raw_handle(reader), File::from_raw_handle(writer)) };
    let private = if private_reader { &reader } else { &writer };
    if unsafe { SetHandleInformation(private.as_raw_handle(), HANDLE_FLAG_INHERIT, 0) } == 0 {
        return Err(ToolError::Io);
    }
    Ok((reader, writer))
}

fn chrome_path() -> ToolResult<PathBuf> {
    ["ProgramFiles", "ProgramFiles(x86)"]
        .iter()
        .filter_map(std::env::var_os)
        .map(|root| PathBuf::from(root).join(r"Google\Chrome\Application\chrome.exe"))
        .find(|path| path.is_file())
        .ok_or(ToolError::Unsupported(
            "Install Google Chrome in its normal system location.",
        ))
}

fn job() -> ToolResult<OwnedHandle> {
    let job = unsafe { CreateJobObjectW(null(), null()) };
    if job.is_null() {
        return Err(ToolError::Io);
    }
    let job = unsafe { OwnedHandle::from_raw_handle(job) };
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    if unsafe {
        SetInformationJobObject(
            job.as_raw_handle(),
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            size_of_val(&limits) as u32,
        )
    } == 0
    {
        return Err(ToolError::Io);
    }
    Ok(job)
}

impl Chrome {
    pub(super) fn alive(&self) -> bool {
        self.owner.as_ref().is_none_or(|owner| {
            (unsafe { WaitForSingleObject(owner.process.as_raw_handle(), 0) }) == 258
        })
    }

    #[cfg(test)]
    pub(super) fn fixture() -> (Self, Receiver<Value>, SyncSender<Value>) {
        let (outgoing, commands) = mpsc::sync_channel(16);
        let (events, incoming) = mpsc::sync_channel(EVENT_CAPACITY);
        (
            Self {
                outgoing,
                incoming,
                next: 0,
                owner: None,
            },
            commands,
            events,
        )
    }

    #[cfg(test)]
    pub(super) fn framed_fixture() -> (Self, Receiver<Value>, File) {
        let (outgoing, commands) = mpsc::sync_channel(16);
        let (read, write) = pipe(true).unwrap();
        (
            Self {
                outgoing,
                incoming: read_events(read).unwrap(),
                next: 0,
                owner: None,
            },
            commands,
            write,
        )
    }

    pub(super) fn start(cancel: &ToolCancellation, headless: bool) -> ToolResult<Self> {
        cancel.check()?;
        let exe = chrome_path()?;
        let profile = tempfile::Builder::new()
            .prefix("jarvis-chrome-")
            .tempdir()
            .map_err(|_| ToolError::Io)?;
        let blackhole =
            TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).map_err(|_| ToolError::Io)?;
        let port = blackhole.local_addr().map_err(|_| ToolError::Io)?.port();
        let (chrome_in, write) = pipe(false)?;
        let (read, chrome_out) = pipe(true)?;
        let incoming = read_events(read)?;
        let mut handles = [chrome_in.as_raw_handle(), chrome_out.as_raw_handle()];
        let attrs = Attributes::new(&mut handles)?;
        let job = job()?;
        let command = format!(
            "\"{}\" --user-data-dir=\"{}\" --remote-debugging-pipe --remote-debugging-io-pipes={},{} --proxy-server=http://127.0.0.1:{port} --proxy-bypass-list=<-loopback> --host-resolver-rules=\"MAP * ~NOTFOUND\" --no-first-run --no-default-browser-check --disable-background-networking --disable-extensions --disable-quic --disable-sync --disable-default-apps --dns-prefetch-disable --disable-features=Prerender2,SpeculationRulesPrefetch {}about:blank",
            exe.display(),
            profile.path().display(),
            handles[0] as usize,
            handles[1] as usize,
            if headless { "--headless " } else { "" },
        );
        let mut command: Vec<u16> = command.encode_utf16().chain([0]).collect();
        let path: Vec<u16> = exe.to_string_lossy().encode_utf16().chain([0]).collect();
        let mut startup = STARTUPINFOEXW::default();
        startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        startup.lpAttributeList = attrs.list;
        let mut info = PROCESS_INFORMATION::default();
        cancel.check()?;
        let created = unsafe {
            CreateProcessW(
                path.as_ptr(),
                command.as_mut_ptr(),
                null(),
                null(),
                1,
                EXTENDED_STARTUPINFO_PRESENT | CREATE_SUSPENDED,
                null(),
                null(),
                &startup.StartupInfo,
                &mut info,
            )
        };
        if created == 0 {
            return Err(ToolError::WindowsApi(
                "Could not create the isolated Chrome process.",
            ));
        }
        let process = unsafe { OwnedHandle::from_raw_handle(info.hProcess) };
        let thread = unsafe { OwnedHandle::from_raw_handle(info.hThread) };
        if unsafe { AssignProcessToJobObject(job.as_raw_handle(), process.as_raw_handle()) } == 0
            || unsafe { ResumeThread(thread.as_raw_handle()) } == u32::MAX
        {
            unsafe {
                TerminateProcess(process.as_raw_handle(), 1);
                WaitForSingleObject(process.as_raw_handle(), 1000);
            }
            return Err(ToolError::WindowsApi(
                "Could not contain the isolated Chrome process.",
            ));
        }
        drop((chrome_in, chrome_out));
        let (outgoing, commands) = mpsc::sync_channel::<Value>(16);
        let chrome = Self {
            outgoing,
            incoming,
            next: 0,
            owner: Some(OwnedChrome {
                process,
                job,
                _blackhole: blackhole,
                _profile: profile,
            }),
        };
        std::thread::Builder::new()
            .name("jarvis-chrome-write".into())
            .spawn(move || {
                let mut writer = BufWriter::new(write);
                while let Ok(command) = commands.recv() {
                    if serde_json::to_writer(&mut writer, &command).is_err()
                        || writer.write_all(&[0]).is_err()
                        || writer.flush().is_err()
                    {
                        break;
                    }
                }
            })
            .map_err(|_| ToolError::Io)?;
        Ok(chrome)
    }

    pub(super) fn send(
        &mut self,
        session: Option<&str>,
        method: &str,
        params: Value,
    ) -> ToolResult<u64> {
        self.next += 1;
        let mut command = json!({"id":self.next,"method":method,"params":params});
        if let Some(session) = session {
            command["sessionId"] = json!(session);
        }
        self.outgoing
            .try_send(command)
            .map_err(|error| match error {
                mpsc::TrySendError::Full(_) => ToolError::BrowserBackpressure,
                mpsc::TrySendError::Disconnected(_) => ToolError::BrowserDisconnected,
            })?;
        Ok(self.next)
    }

    pub(super) fn receive(&self, cancel: &ToolCancellation, until: Instant) -> ToolResult<Value> {
        loop {
            cancel.check()?;
            let remaining = until.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(ToolError::Timeout);
            }
            match self.incoming.recv_timeout(remaining.min(POLL)) {
                Ok(value) => return Ok(value),
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    #[cfg(test)]
                    if let Some(owner) = &self.owner {
                        let mut code = 0;
                        unsafe {
                            windows_sys::Win32::System::Threading::GetExitCodeProcess(
                                owner.process.as_raw_handle(),
                                &mut code,
                            )
                        };
                        eprintln!("Chrome pipe closed with process status 0x{code:X}");
                    }
                    return Err(ToolError::BrowserDisconnected);
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
        }
    }

    pub(super) fn fail_paused(&mut self, event: &Value) -> ToolResult<()> {
        if event["method"] == "Fetch.requestPaused" {
            let session = event["sessionId"]
                .as_str()
                .ok_or(ToolError::BrowserDisconnected)?;
            let id = event["params"]["requestId"]
                .as_str()
                .ok_or(ToolError::BrowserDisconnected)?;
            self.send(
                Some(session),
                "Fetch.failRequest",
                json!({"requestId":id,"errorReason":"BlockedByClient"}),
            )?;
        }
        Ok(())
    }

    pub(super) fn call(
        &mut self,
        session: Option<&str>,
        method: &str,
        params: Value,
        cancel: &ToolCancellation,
        until: Instant,
    ) -> ToolResult<Value> {
        cancel.check()?;
        let id = self.send(session, method, params)?;
        loop {
            let event = self.receive(cancel, until)?;
            if event["id"] == id {
                return reply(event);
            }
            self.fail_paused(&event)?;
        }
    }
}

fn read_events(read: File) -> ToolResult<Receiver<Value>> {
    let (events, incoming) = mpsc::sync_channel(EVENT_CAPACITY);
    std::thread::Builder::new()
        .name("jarvis-chrome-read".into())
        .spawn(move || {
            let mut reader = BufReader::new(read);
            let mut frame = Vec::new();
            loop {
                frame.clear();
                if reader
                    .by_ref()
                    .take(MAX_MESSAGE as u64 + 1)
                    .read_until(0, &mut frame)
                    .is_err()
                    || frame.len() > MAX_MESSAGE
                    || frame.pop() != Some(0)
                {
                    break;
                }
                let Ok(message) = serde_json::from_slice(&frame) else {
                    break;
                };
                // Slow asset fetches pause the consumer. Backpressure the pipe without
                // dropping events or replies. Dropping the receiver releases this wait.
                if events.send(message).is_err() {
                    break;
                }
            }
        })
        .map_err(|_| ToolError::Io)?;
    Ok(incoming)
}

pub(super) fn reply(mut event: Value) -> ToolResult<Value> {
    if event.get("error").is_some() {
        Err(ToolError::BrowserOperation)
    } else {
        Ok(event.get_mut("result").map_or(Value::Null, Value::take))
    }
}

impl Drop for OwnedChrome {
    fn drop(&mut self) {
        unsafe {
            TerminateJobObject(self.job.as_raw_handle(), 1);
            WaitForSingleObject(self.process.as_raw_handle(), 1000);
        }
    }
}
