//! Bounded read-only queries through an existing voidtools ES installation.
use super::*;
use std::{
    env,
    io::Read,
    os::windows::process::CommandExt,
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
};
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

type Candidate = (PathBuf, Option<u64>);
pub(super) struct Response {
    pub status: &'static str,
    pub version: Option<String>,
    pub paths: Option<Vec<Candidate>>,
}
pub(super) trait Index {
    fn query(
        &self,
        root: &Path,
        filter: &Filter,
        cancel: &ToolCancellation,
    ) -> ToolResult<Response>;
}
pub(super) struct Local;
pub(super) struct NativeOnly;

impl Index for NativeOnly {
    fn query(&self, _: &Path, _: &Filter, cancel: &ToolCancellation) -> ToolResult<Response> {
        cancel.check()?;
        Ok(Response {
            status: "existing metadata grant covers native search only",
            version: None,
            paths: None,
        })
    }
}

const LIMIT: usize = 128;
const MAX_REPLY: u64 = 512 * 1024;
const TIMEOUT: Duration = Duration::from_secs(2);

fn executable() -> Result<PathBuf, &'static str> {
    let valid = |path: &PathBuf| {
        path.is_absolute()
            && path
                .file_name()
                .is_some_and(|n| n.eq_ignore_ascii_case("es.exe"))
            && path.is_file()
    };
    if let Some(path) = env::var_os("JARVIS_EVERYTHING_ES") {
        return Some(PathBuf::from(path))
            .filter(valid)
            .ok_or("JARVIS_EVERYTHING_ES must point to an existing absolute es.exe");
    }
    let missing = "es.exe not configured or on inherited PATH";
    let paths = env::var_os("PATH").ok_or(missing)?;
    env::split_paths(&paths)
        .filter(|p| p.is_absolute())
        .map(|p| p.join("es.exe"))
        .find(valid)
        .ok_or(missing)
}

fn query_args(root: &Path, f: &Filter) -> Option<Vec<String>> {
    let literal = |s: &str| {
        s.chars()
            .all(|c| c.is_alphanumeric() || " _.-\\".contains(c))
    };
    let mut terms = Vec::new();
    for (prefix, term) in [("nopath:", &f.name), ("path:", &f.path_contains)] {
        if let Some(s) = term {
            if !literal(s) {
                return None;
            }
            // Use literal words for candidate selection. Rust checks the
            // original substring after opening each candidate.
            terms.extend(s.split_whitespace().map(|word| format!("{prefix}{word}")));
        }
    }
    if let Some(s) = &f.extension {
        if !s.bytes().all(|c| c.is_ascii_alphanumeric()) {
            return None;
        }
        terms.push(format!("ext:{s}"));
    }
    if let Some(n) = f.min_bytes {
        terms.push(format!("size:>={n}"));
    }
    match f.kind.as_str() {
        "file" => terms.push("file:".into()),
        "folder" => terms.push("folder:".into()),
        _ => (),
    }
    let sort = match f.sort.as_str() {
        "largest" => "/o-s",
        "newest" => "/o-d",
        _ => "/on",
    };
    let mut args: Vec<String> = [
        "-path",
        root.to_str()?,
        "-n",
        "128",
        "-timeout",
        "750",
        "-no-pause",
        "-cp",
        "65001",
        sort,
        "-tsv",
        "-no-header",
        "-full-path-and-name",
        "-size",
        "-size-format",
        "1",
        "-no-digit-grouping",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    args.extend(terms);
    Some(args)
}

fn parse(bytes: &[u8]) -> Option<Vec<Candidate>> {
    let body = std::str::from_utf8(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes)).ok()?;
    let mut paths = Vec::new();
    for line in body.lines().filter(|line| !line.is_empty()) {
        let (path, size) = line.split_once('\t')?;
        if paths.len() == LIMIT || path.len() > 512 || path.chars().any(char::is_control) {
            return None;
        }
        let path = PathBuf::from(path.trim_matches('"'));
        if !path.is_absolute() || size.contains('\t') {
            return None;
        }
        let logical = match size.trim() {
            "" | "-" | "-1" => None,
            size => Some(size.parse().ok()?),
        };
        paths.push((path, logical));
    }
    Some(paths)
}

struct Process(Child);
impl Drop for Process {
    fn drop(&mut self) {
        if !matches!(self.0.try_wait(), Ok(Some(_))) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

fn run(
    exe: &Path,
    args: &[impl AsRef<std::ffi::OsStr>],
    cancel: &ToolCancellation,
) -> ToolResult<Result<Vec<u8>, &'static str>> {
    cancel.check()?;
    let start = Instant::now();
    let child = Command::new(exe)
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .spawn();
    let child = match child {
        Ok(child) => child,
        Err(e) => {
            return Ok(Err(match e.kind() {
                std::io::ErrorKind::PermissionDenied => "ES startup denied",
                std::io::ErrorKind::NotFound => "ES executable disappeared before startup",
                _ => "Windows could not start ES",
            }));
        }
    };
    let mut process = Process(child);
    let Some(stdout) = process.0.stdout.take() else {
        return Ok(Err("ES stdout pipe unavailable"));
    };
    let (tx, rx) = mpsc::sync_channel(1);
    // Keep the pipe drained without blocking cancellation on a read.
    if thread::Builder::new()
        .name("jarvis-everything-output".into())
        .spawn(move || {
            let mut bytes = Vec::new();
            let result = stdout
                .take(MAX_REPLY + 1)
                .read_to_end(&mut bytes)
                .ok()
                .filter(|&n| n as u64 <= MAX_REPLY)
                .map(|_| bytes);
            let _ = tx.send(result);
        })
        .is_err()
    {
        return Ok(Err("ES output reader could not start"));
    }
    let mut output = None;
    while start.elapsed() < TIMEOUT {
        cancel.check()?;
        if output.is_none() {
            match rx.try_recv() {
                Ok(Some(bytes)) => output = Some(bytes),
                Ok(None) | Err(mpsc::TryRecvError::Disconnected) => {
                    return Ok(Err("ES output unreadable or over limit"));
                }
                Err(mpsc::TryRecvError::Empty) => (),
            }
        }
        match process.0.try_wait() {
            Ok(Some(status)) if !status.success() => {
                return Ok(Err(match status.code() {
                    Some(4) => "ES exit 4: invalid option value",
                    Some(6) => "ES exit 6: unsupported switch",
                    Some(7) => "ES exit 7: IPC query failed",
                    Some(8) => "ES exit 8: Everything IPC window not found",
                    Some(9) => "ES exit 9: no indexed matches",
                    _ => "ES exited unsuccessfully",
                }));
            }
            Ok(Some(_)) if output.is_some() => return Ok(Ok(output.unwrap())),
            Err(_) => return Ok(Err("ES exit status unavailable")),
            _ => thread::sleep(Duration::from_millis(10)),
        }
    }
    Ok(Err("ES exceeded the two-second deadline"))
}

impl Index for Local {
    fn query(&self, root: &Path, f: &Filter, cancel: &ToolCancellation) -> ToolResult<Response> {
        cancel.check()?;
        match executable() {
            Ok(exe) => query(&exe, root, f, cancel),
            Err(status) => Ok(Response {
                status,
                version: None,
                paths: None,
            }),
        }
    }
}

fn query(exe: &Path, root: &Path, f: &Filter, cancel: &ToolCancellation) -> ToolResult<Response> {
    let mut out = Response {
        status: "filter cannot be expressed as a literal ES query",
        version: None,
        paths: None,
    };
    let Some(args) = query_args(root, f) else {
        return Ok(out);
    };
    match run(exe, &args, cancel)? {
        Ok(bytes) => {
            out.paths = parse(&bytes);
            out.status = match out.paths.as_deref() {
                None => "ES output is not a valid UTF-8 path and size table",
                Some([]) => "ES returned no indexed matches",
                _ => "ES query completed",
            };
            if out.status == "ES query completed" {
                out.version = run(exe, &["-get-everything-version"], cancel)?
                    .ok()
                    .as_deref()
                    .and_then(version);
            }
        }
        Err(status) => out.status = status,
    }
    Ok(out)
}

fn version(bytes: &[u8]) -> Option<String> {
    let value = std::str::from_utf8(bytes)
        .ok()?
        .trim_start_matches('\u{feff}')
        .trim();
    (value.len() <= 32
        && value.split('.').count() == 4
        && value.split('.').all(|part| part.parse::<u32>().is_ok()))
    .then(|| value.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cli_builds_scoped_search_and_rejects_operators() {
        let mut f: Filter = serde_json::from_value(
            json!({"name":"game files","kind":"file","sort":"largest","extension":"zip"}),
        )
        .unwrap();
        let args = query_args(Path::new(r"C:\My Games"), &f).unwrap();
        assert_eq!(&args[..4], ["-path", r"C:\My Games", "-n", "128"]);
        assert!(args.windows(2).any(|pair| pair == ["-cp", "65001"]));
        assert!(args.contains(&"/o-s".into()));
        assert!(args.contains(&"-full-path-and-name".into()));
        assert_eq!(
            &args[args.len() - 4..],
            ["nopath:game", "nopath:files", "ext:zip", "file:"]
        );
        f.name = Some("-exit | content:secret".into());
        assert!(query_args(Path::new(r"C:\"), &f).is_none());
    }

    #[test]
    fn cli_parses_bounded_unicode_results_and_versions() {
        assert_eq!(
            parse("\u{feff}C:\\owned\\résumé.pdf\t8192\r\nC:\\owned\\folder\t\r\n".as_bytes())
                .unwrap(),
            [
                (PathBuf::from(r"C:\owned\résumé.pdf"), Some(8192)),
                (PathBuf::from(r"C:\owned\folder"), None)
            ]
        );
        assert!(parse(b"unexpected output\n").is_none());
        assert!(parse(b"C:\\owned\t99\tunexpected\n").is_none());
        assert!(parse(b"C:\\owned\t99\n".repeat(LIMIT + 1).as_slice()).is_none());
        assert_eq!(version(b"1.4.1.1026\r\n").as_deref(), Some("1.4.1.1026"));
        assert!(version(b"error: missing IPC window").is_none());
    }

    #[test]
    #[ignore = "compiles an owned mock es.exe with the development toolchain"]
    fn storage_cli_process_fixture() {
        let temp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
        let exe = temp.path().join("es.exe");
        assert!(
            Command::new("rustc")
                .args(["--edition=2024", "tests/fixtures/mock_es.rs", "-o"])
                .arg(&exe)
                .status()
                .unwrap()
                .success()
        );
        let root = temp.path().join("owned fixture");
        fs::create_dir(&root).unwrap();
        fs::write(root.join("owned résumé.txt"), b"fixture").unwrap();
        let mut filter: Filter =
            serde_json::from_value(json!({"name":"owned","kind":"file","sort":"largest"})).unwrap();
        let cancel = ToolCancellation::default();
        let result = query(&exe, &root, &filter, &cancel).unwrap();
        assert_eq!(result.status, "ES query completed");
        assert_eq!(
            result.paths.unwrap(),
            [(root.join("owned résumé.txt"), Some(7))]
        );
        filter.name = Some("unavailable".into());
        let response = query(&exe, &root, &filter, &cancel).unwrap();
        assert_eq!(
            response.status,
            "ES exit 8: Everything IPC window not found"
        );
        assert!(response.paths.is_none());
    }
}
