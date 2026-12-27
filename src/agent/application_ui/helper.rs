//! Read-only accessibility probes may outlive COM's advisory timeout. Keep
//! UIA and COM teardown in a disposable, same-image child. The parent owns
//! the only lease, captures and actions. No fallback to in-process UIA.
use super::*;
use crate::agent::windows::{desktop::actions::PhysicalCoordinates, processes};
use std::{
    io::{self, Read, Write},
    os::windows::{
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
        process::CommandExt,
    },
    process::{Command, ExitCode, Stdio},
};
use windows_sys::Win32::System::{
    JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        SetInformationJobObject,
    },
    Pipes::GetNamedPipeServerProcessId,
    Threading::{CREATE_NO_WINDOW, WaitForSingleObject},
};

const ARG: &str = "--internal-ui-reader";
const PIPE_LIMIT: u64 = 256 * 1024;
const UNAVAILABLE: ToolError =
    ToolError::WindowsApi("The isolated Windows accessibility reader failed.");

#[derive(Serialize, Deserialize)]
enum Query {
    Tree {
        args: Args,
        grant: String,
        refs: Box<References>,
        guide: bool,
    },
    Screen(Vec<i32>),
    Preflight(control::Preflight),
}

#[derive(Serialize, Deserialize)]
enum Observation {
    Tree(Value, References),
    Screen,
    Review(control::Review),
}

pub(super) fn tree(
    target: &InspectionTarget,
    args: Args,
    grant: String,
    refs: &mut References,
    guide: bool,
    cancel: &ToolCancellation,
    deadline: Instant,
) -> ToolResult<Value> {
    // Never pass another window's observation or a broker ticket to a child.
    let mut scoped = refs.clone();
    scoped
        .roots
        .retain(|k, v| k == &args.window_id && v.0 == grant);
    scoped
        .elements
        .retain(|(_, e)| e.window == args.window_id && e.grant == grant);
    let Observation::Tree(value, updated) = request(
        target,
        Query::Tree {
            args,
            grant,
            refs: Box::new(scoped),
            guide,
        },
        cancel,
        deadline,
    )?
    else {
        return Err(UNAVAILABLE);
    };
    let count = updated
        .next
        .checked_sub(refs.next)
        .filter(|n| *n <= MAX_NODES as u64)
        .ok_or(UNAVAILABLE)? as usize;
    let start = updated
        .elements
        .len()
        .checked_sub(count)
        .ok_or(UNAVAILABLE)?;
    refs.roots.extend(updated.roots);
    for (id, entry) in updated.elements.into_iter().skip(start) {
        refs.remember(id, entry);
    }
    Ok(value)
}

pub(super) fn screen(
    target: &InspectionTarget,
    runtime: &[i32],
    cancel: &ToolCancellation,
    deadline: Instant,
) -> ToolResult<()> {
    match request(target, Query::Screen(runtime.to_vec()), cancel, deadline)? {
        Observation::Screen => Ok(()),
        _ => Err(UNAVAILABLE),
    }
}

pub(super) fn review(
    target: &InspectionTarget,
    check: &control::Preflight,
    cancel: &ToolCancellation,
    deadline: Instant,
) -> ToolResult<control::Review> {
    match request(target, Query::Preflight(check.clone()), cancel, deadline)? {
        Observation::Review(review) => Ok(review),
        _ => Err(UNAVAILABLE),
    }
}

fn request(
    target: &InspectionTarget,
    query: Query,
    cancel: &ToolCancellation,
    deadline: Instant,
) -> ToolResult<Observation> {
    checkpoint(cancel, deadline)?;
    target.capture_frame(cancel)?;
    // Elevated CI can pin an owned test fixture only in its creator process.
    #[cfg(test)]
    if target.frame().process_id() == std::process::id() {
        return read(target, query, cancel, deadline);
    }
    let payload = serde_json::to_vec(&(target, query)).map_err(|_| UNAVAILABLE)?;
    let bytes = exchange(&payload, cancel, deadline)?;
    checkpoint(cancel, deadline)?;
    target.capture_frame(cancel)?;
    let reply: Result<Observation, String> =
        serde_json::from_slice(&bytes).map_err(|_| UNAVAILABLE)?;
    reply.map_err(|code| match code.as_str() {
        "stale_target" => ToolError::StaleTarget,
        "private" => vision::PRIVATE,
        "incomplete" => ToolError::Unsupported(vision::INCOMPLETE),
        "nonempty_edit" => ToolError::Unsupported(control::NONEMPTY),
        "unavailable" => ToolError::Unsupported("No accessible control tree is available. Check the application is responsive and restored."),
        "tool_timeout" => ToolError::Timeout,
        "tool_limit" => ToolError::Limit("The local output budget is too small for UI inspection."),
        _ => UNAVAILABLE,
    })
}

fn read(
    target: &InspectionTarget,
    query: Query,
    cancel: &ToolCancellation,
    deadline: Instant,
) -> ToolResult<Observation> {
    let _dpi = PhysicalCoordinates::enter()?;
    with_reader(target, cancel, deadline, |client, reader| match query {
        Query::Tree {
            args,
            grant,
            mut refs,
            guide,
        } => {
            let limits = args.limits(MAX_BYTES)?;
            let root = reader.probe(|| client.window(reader.hwnd))?;
            if guide {
                vision::check_controls(client, &reader, &root)?;
            }
            let value = read_tree(root, reader, &args, limits, &grant, &mut refs)?;
            Ok(Observation::Tree(value, *refs))
        }
        Query::Screen(runtime) => {
            vision::safety_check(client, &reader, &runtime, true)?;
            Ok(Observation::Screen)
        }
        Query::Preflight(check) => check.read(target, client, &reader).map(Observation::Review),
    })
}

fn trusted_pipes(out: &impl AsRawHandle) -> bool {
    let mut parent = 0;
    let mut peer = 0;
    let connected = unsafe {
        GetNamedPipeServerProcessId(io::stdin().as_raw_handle(), &mut parent) != 0
            && GetNamedPipeServerProcessId(out.as_raw_handle(), &mut peer) != 0
    };
    connected
        && parent == peer
        && parent != std::process::id()
        && processes::open(parent)
            .and_then(|h| processes::image_path(&h))
            .zip(std::env::current_exe().ok())
            .is_some_and(|(path, exe)| exe.to_string_lossy().eq_ignore_ascii_case(&path))
}

pub(crate) fn inspection_helper() -> Option<ExitCode> {
    if std::env::args_os().nth(1)?.to_str()? != ARG {
        return None;
    }
    Some(serve(io::stdout()))
}

fn serve(output: impl Write + AsRawHandle) -> ExitCode {
    if !trusted_pipes(&output) {
        return ExitCode::FAILURE;
    }
    let mut bytes = Vec::new();
    if io::stdin()
        .take(PIPE_LIMIT + 1)
        .read_to_end(&mut bytes)
        .is_err()
        || bytes.len() as u64 > PIPE_LIMIT
    {
        return ExitCode::FAILURE;
    }
    #[cfg(test)]
    match bytes.as_slice() {
        b"stall" => {
            std::thread::park_timeout(Duration::from_secs(15));
            return ExitCode::FAILURE;
        }
        b"ready" => {
            let mut output = output;
            output.write_all(&bytes).unwrap();
            return ExitCode::SUCCESS;
        }
        b"owned-tree" => {
            let cancel = ToolCancellation::default();
            let fixture = crate::agent::visual::TestFixture::start(&cancel).unwrap();
            let session = Session::new(WindowsAccess::Detailed);
            let window = session.registry.windows.fixture_alias(&fixture);
            let target = session.registry.windows.ui_window(&window).unwrap();
            let query = Query::Tree {
                args: arguments(r#"{"window_id":"window-1","max_nodes":64,"max_bytes":16384}"#)
                    .unwrap(),
                grant: "fixture".into(),
                refs: Box::default(),
                guide: false,
            };
            return respond(output, &target, query);
        }
        _ => {}
    }
    let Ok((target, query)) = serde_json::from_slice::<(InspectionTarget, Query)>(&bytes) else {
        return ExitCode::FAILURE;
    };
    respond(output, &target, query)
}

fn respond(mut output: impl Write, target: &InspectionTarget, query: Query) -> ExitCode {
    let result = read(
        target,
        query,
        &ToolCancellation::default(),
        Instant::now() + Duration::from_secs(6),
    )
    .map_err(|err| match err {
        ToolError::Unsupported(vision::PRIVATE_REASON) => "private",
        ToolError::Unsupported(vision::INCOMPLETE) => "incomplete",
        ToolError::Unsupported(control::NONEMPTY) => "nonempty_edit",
        _ => err.code(),
    });
    if serde_json::to_writer(&mut output, &result).is_ok() && output.flush().is_ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn exchange(payload: &[u8], cancel: &ToolCancellation, deadline: Instant) -> ToolResult<Vec<u8>> {
    checkpoint(cancel, deadline)?;
    if payload.len() as u64 > PIPE_LIMIT {
        return Err(UNAVAILABLE);
    }
    let mut command = Command::new(std::env::current_exe().map_err(|_| UNAVAILABLE)?);
    command
        .stdin(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW)
        .env_clear();
    if let Some(root) = std::env::var_os("SystemRoot") {
        command.env("SystemRoot", &root).env("WINDIR", &root);
    }
    #[cfg(not(test))]
    command
        .arg(ARG)
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(test)]
    command
        .args([
            "--exact",
            "agent::application_ui::helper::tests::subprocess",
            "--nocapture",
        ])
        .env("JARVIS_TEST_INSPECTOR", "1")
        .stdout(Stdio::null())
        .stderr(Stdio::piped());

    // The child blocks on stdin until containment succeeds. Closing the job
    // also retires a stalled child if this process shuts down unexpectedly.
    let job = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
    if job.is_null() {
        return Err(UNAVAILABLE);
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
        return Err(UNAVAILABLE);
    }
    let mut child = command.spawn().map_err(|_| UNAVAILABLE)?;
    if unsafe { AssignProcessToJobObject(job.as_raw_handle(), child.as_raw_handle()) } == 0 {
        let _ = child.kill();
        let _ = child.wait();
        return Err(UNAVAILABLE);
    }
    let mut input = child.stdin.take().ok_or(UNAVAILABLE)?;
    #[cfg(not(test))]
    let output = child.stdout.take().ok_or(UNAVAILABLE)?;
    #[cfg(test)]
    let output = child.stderr.take().ok_or(UNAVAILABLE)?;
    std::thread::scope(|scope| {
        // Drain stdout concurrently. Killing the helper also closes both
        // child pipe ends so a blocked read or write cannot retain the gate.
        checkpoint(cancel, deadline)?;
        let io = std::thread::Builder::new()
            .spawn_scoped(scope, move || {
                input.write_all(payload)?;
                drop(input);
                let mut reply = Vec::new();
                output.take(PIPE_LIMIT + 1).read_to_end(&mut reply)?;
                io::Result::Ok(reply)
            })
            .map_err(|_| UNAVAILABLE)?;
        loop {
            if let Err(error) = checkpoint(cancel, deadline) {
                drop(job);
                let _ = child.wait();
                return Err(error);
            }
            // Wake on process exit while keeping the existing cancellation interval.
            use windows_sys::Win32::Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT};
            let ms = deadline
                .saturating_duration_since(Instant::now())
                .as_millis()
                .clamp(1, 12) as u32;
            // SAFETY: the parent owns the child handle throughout this bounded wait.
            match unsafe { WaitForSingleObject(child.as_raw_handle(), ms) } {
                WAIT_OBJECT_0 if child.wait().is_ok_and(|status| status.success()) => break,
                WAIT_TIMEOUT => continue,
                _ => return Err(UNAVAILABLE),
            }
        }
        let reply = io
            .join()
            .map_err(|_| UNAVAILABLE)?
            .map_err(|_| UNAVAILABLE)?;
        checkpoint(cancel, deadline)?;
        if reply.len() as u64 > PIPE_LIMIT {
            return Err(UNAVAILABLE);
        }
        Ok(reply)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    // Libtest owns stdout, so the test child uses a separate pipe.
    #[test]
    fn subprocess() {
        if std::env::var_os("JARVIS_TEST_INSPECTOR").is_some()
            && serve(io::stderr()) != ExitCode::SUCCESS
        {
            std::process::exit(1);
        }
    }

    #[test]
    fn reader_rejects_invalid_requests_and_does_not_accept_console_io() {
        let cancel = ToolCancellation::default();
        let deadline = Instant::now() + Duration::from_secs(5);
        assert!(!trusted_pipes(
            &std::fs::File::open(std::env::current_exe().unwrap()).unwrap()
        ));
        assert!(exchange(br#"{"operation":"invoke"}"#, &cancel, deadline).is_err());
        assert!(exchange(&vec![0; PIPE_LIMIT as usize + 1], &cancel, deadline).is_err());
    }

    #[test]
    fn helper_returns_structured_owned_tree_and_scoped_references() {
        let _guard = crate::agent::visual::TEST_DESKTOP.lock().unwrap();
        let bytes = exchange(
            b"owned-tree",
            &ToolCancellation::default(),
            Instant::now() + Duration::from_secs(12),
        )
        .unwrap();
        let Observation::Tree(tree, refs) =
            serde_json::from_slice::<Result<Observation, String>>(&bytes)
                .unwrap()
                .unwrap()
        else {
            panic!("expected a tree")
        };
        let button = tree["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|n| n["automation_id"] == "100")
            .unwrap();
        let id = button["element_id"].as_str().unwrap();
        assert_eq!(button["name"], "Count a practice action");
        assert!(refs.resolve("window-1", "fixture", id).is_ok());
        assert!(refs.resolve("window-1", "other", id).is_err());
    }

    #[tokio::test]
    async fn stuck_reader_is_reaped_on_timeout_and_cancellation_before_reuse() {
        let registry = Registry::new(Grants::default(), WindowsAccess::Detailed);
        let work = |cancel: ToolCancellation, timeout| {
            exchange(b"stall", &cancel, Instant::now() + timeout)
        };
        let result = registry
            .blocking(None, move |cancel| work(cancel, Duration::from_millis(200)))
            .await;
        assert!(matches!(result, Err(ToolError::Timeout)));
        {
            let pending =
                registry.blocking(None, move |cancel| work(cancel, Duration::from_secs(6)));
            assert!(
                tokio::time::timeout(Duration::from_millis(150), pending)
                    .await
                    .is_err()
            );
        }
        tokio::time::timeout(Duration::from_secs(3), registry.wait_for_idle())
            .await
            .unwrap();
        let response = registry
            .blocking(None, |cancel| {
                exchange(b"ready", &cancel, Instant::now() + Duration::from_secs(4))
            })
            .await
            .unwrap();
        assert_eq!(response, b"ready");
    }
}
