use super::{Format, MAX_FILE};
use crate::{
    agent::{
        files,
        tools::{Registry, ToolCancellation, ToolError, ToolResult},
    },
    permissions::Lease,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    fs,
    io::{self, Read},
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    path::{Component, Path, PathBuf, Prefix},
    process::Stdio,
    ptr::null,
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::Command,
};
use windows_sys::Win32::{
    Storage::FileSystem::GetDriveTypeW,
    System::{JobObjects::*, SystemInformation::GetSystemDirectoryW},
};

const MAX_TEXT: usize = 2 * 1024 * 1024;
const MAX_WORKER_OUTPUT: usize = 8 * 1024 * 1024;
const WORKER_TIMEOUT: Duration = Duration::from_secs(18);
// Windows PowerShell took 27.7 seconds on a hosted Windows runner even for
// a four-byte malformed ZIP. Allow startup time without extending PDF jobs.
const OFFICE_TIMEOUT: Duration = Duration::from_secs(45);
const MAX_VENV_CONFIG: u64 = 16 * 1024;
const MAX_BLOCKS: usize = 24_000;
const CHUNK: usize = 1800;
const MALFORMED: ToolError =
    ToolError::Document("The document is malformed, protected, or uses an unsupported structure.");
const LIMIT: ToolError = ToolError::Limit("The document exceeds the extraction limits.");

#[derive(Clone, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(super) enum Location {
    Page {
        page: u32,
        part: u32,
    },
    Word {
        block: u32,
        section: Option<String>,
        element: String,
        table: Option<u32>,
        row: Option<u32>,
    },
    Cell {
        sheet: String,
        row: u32,
        column: u32,
        cell: String,
    },
    Range {
        sheet: String,
        cells: String,
    },
    Csv {
        row: u32,
        header: bool,
    },
    Lines {
        start: u32,
        end: u32,
        section: Option<String>,
    },
}

impl Location {
    pub(super) fn label(&self) -> String {
        match self {
            Self::Page { page, .. } => format!("p. {page}"),
            Self::Word {
                block,
                section,
                table,
                row,
                ..
            } => {
                let place = match (table, row) {
                    (Some(table), Some(row)) => format!("table {table}, row {row}"),
                    _ => format!("block {block}"),
                };
                section
                    .as_ref()
                    .map_or_else(|| place.clone(), |s| format!("{s}, {place}"))
            }
            Self::Cell { sheet, cell, .. } => format!("{sheet}!{cell}"),
            Self::Range { sheet, cells } => format!("{sheet}!{cells}"),
            Self::Csv { row, .. } => format!("row {row}"),
            Self::Lines { start, end, .. } if start == end => format!("line {start}"),
            Self::Lines { start, end, .. } => format!("lines {start}–{end}"),
        }
    }
}

#[derive(Deserialize, Serialize)]
pub(super) struct Block {
    pub location: Location,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fields: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub formula: Option<String>,
}

impl Block {
    fn new(location: Location, text: String) -> Self {
        Self {
            location,
            text,
            fields: None,
            value: None,
            formula: None,
        }
    }
}

#[derive(Default, Deserialize, Serialize)]
pub(super) struct Details {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pages: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paragraphs: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tables: Option<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sheets: Vec<Sheet>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub headers: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

#[derive(Deserialize, Serialize)]
pub(super) struct Sheet {
    pub name: String,
    pub rows: u32,
    pub columns: u32,
    pub first_populated_row: Option<u32>,
    pub tables: Vec<Value>,
}

#[derive(Default, Deserialize)]
pub(super) struct Extracted {
    pub details: Details,
    pub blocks: Vec<Block>,
    #[serde(skip)]
    pub text_bytes: usize,
}

impl Extracted {
    fn validate(mut self, stop: &ToolCancellation) -> ToolResult<Self> {
        if self.blocks.len() > MAX_BLOCKS {
            return Err(LIMIT);
        }
        let metadata = serde_json::to_string(&self.details).map_err(|_| MALFORMED)?;
        if files::looks_sensitive(&metadata) {
            return Err(ToolError::Denied);
        }
        let mut size = metadata.len();
        for item in &self.blocks {
            stop.check()?;
            let details = serde_json::to_string(item).map_err(|_| MALFORMED)?;
            if files::looks_sensitive(&item.text)
                || files::looks_sensitive(&details)
                || item.text.contains('\0')
            {
                return Err(ToolError::Denied);
            }
            size += details.len();
            if size > MAX_TEXT {
                return Err(LIMIT);
            }
        }
        self.text_bytes = size;
        if self.blocks.is_empty() && self.details.warnings.is_empty() {
            self.details
                .warnings
                .push("The document contains no text or populated cells.".into());
        }
        Ok(self)
    }
}

pub(super) async fn run(
    format: Format,
    bytes: Vec<u8>,
    registry: &Registry,
    lease: Option<Lease>,
) -> ToolResult<Extracted> {
    let stop = lease
        .clone()
        .map_or_else(ToolCancellation::default, |lease| {
            ToolCancellation::default().with_lease(lease)
        });
    let bytes = match format {
        Format::Txt | Format::Markdown | Format::Csv => bytes,
        Format::Pdf => {
            if !bytes.starts_with(b"%PDF-") {
                return Err(MALFORMED);
            }
            let configured = std::env::var_os("JARVIS_PDF_PYTHON")
                .map(PathBuf::from)
                .ok_or(PDF_SETUP)?;
            let command = PdfPython::resolve(&configured)?.command(&system_dir()?);
            let result = worker(command, &bytes, &stop, WORKER_TIMEOUT).await?;
            match result.as_slice() {
                b"L" => return Err(LIMIT),
                b"E" => {
                    return Err(ToolError::Document(
                        "The PDF parser could not read the document structure.",
                    ));
                }
                b"T" => {
                    return Err(ToolError::Document(
                        "The PDF parser could not extract text from a page.",
                    ));
                }
                b"P" => {
                    return Err(ToolError::Unsupported(
                        "This PDF is encrypted. Supply a user-authorized local copy with an accessible text layer.",
                    ));
                }
                b"U" => {
                    return Err(ToolError::Unsupported(
                        "The configured Python environment cannot import pypdf. Install pypdf into that environment.",
                    ));
                }
                _ => result,
            }
        }
        Format::Docx | Format::Xlsx => {
            if !bytes.starts_with(b"PK\x03\x04") {
                return Err(MALFORMED);
            }
            let system = system_dir()?;
            let program = system.join(r"WindowsPowerShell\v1.0\powershell.exe");
            let mut command = command(&program, &system);
            command
                .args([
                    "-NoLogo",
                    "-NoProfile",
                    "-NonInteractive",
                    "-EncodedCommand",
                ])
                .arg(encode(include_str!("office.ps1")))
                .env("JARVIS_DOCUMENT_FORMAT", format.name());
            let result = worker(command, &bytes, &stop, OFFICE_TIMEOUT).await?;
            match result.first() {
                Some(b'L') => return Err(LIMIT),
                Some(b'E') => return Err(MALFORMED),
                _ => result,
            }
        }
    };
    registry
        .blocking(lease, move |stop| {
            let data = match format {
                Format::Txt | Format::Markdown => text(
                    &files::decode_text(bytes)?,
                    format == Format::Markdown,
                    &stop,
                )?,
                Format::Csv => csv(&files::decode_text(bytes)?, &stop)?,
                Format::Pdf => pdf(
                    serde_json::from_slice(&bytes).map_err(|_| {
                        ToolError::Document("The PDF parser returned an invalid response.")
                    })?,
                    &stop,
                )?,
                Format::Docx | Format::Xlsx => {
                    serde_json::from_slice(&bytes).map_err(|_| MALFORMED)?
                }
            };
            data.validate(&stop)
        })
        .await
}

const PDF_SETUP: ToolError = ToolError::Unsupported(
    "Set JARVIS_PDF_PYTHON to the absolute path of a trusted local python.exe with pypdf installed.",
);

struct PdfPython {
    executable: PathBuf,
    packages: Option<PathBuf>,
}

impl PdfPython {
    fn resolve(configured: &Path) -> ToolResult<Self> {
        if !local_python(configured) {
            return Err(PDF_SETUP);
        }
        if !fs::metadata(configured)
            .map_err(|error| document_io("Could not open the configured Python executable", error))?
            .is_file()
        {
            return Err(PDF_SETUP);
        }
        let directory = configured.parent().ok_or(PDF_SETUP)?;
        for root in std::iter::once(directory).chain(directory.parent()) {
            let file = match fs::File::open(root.join("pyvenv.cfg")) {
                Ok(file) => file,
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => {
                    return Err(document_io(
                        "Could not read the configured Python virtual environment",
                        error,
                    ));
                }
            };
            let invalid = ToolError::Document(
                "The configured Python virtual environment has no valid base interpreter. Check pyvenv.cfg or recreate the environment.",
            );
            let mut config = String::new();
            file.take(MAX_VENV_CONFIG + 1)
                .read_to_string(&mut config)
                .map_err(|error| {
                    document_io(
                        "Could not read the configured Python virtual environment",
                        error,
                    )
                })?;
            if config.len() as u64 > MAX_VENV_CONFIG {
                return Err(invalid);
            }
            let home = config
                .trim_start_matches('\u{feff}')
                .lines()
                .find_map(|line| {
                    let (name, path) = line.split_once('=')?;
                    name.trim()
                        .eq_ignore_ascii_case("home")
                        .then_some(path.trim())
                })
                .ok_or(invalid)?;
            let executable = Path::new(home).join("python.exe");
            if !local_python(&executable) || executable == configured || !executable.is_file() {
                return Err(invalid);
            }
            // The Windows venv entry point is a redirector. Start its base
            // interpreter inside the one-process job and load only the venv's packages.
            return Ok(Self {
                executable,
                packages: Some(root.join(r"Lib\site-packages")),
            });
        }
        Ok(Self {
            executable: configured.to_path_buf(),
            packages: None,
        })
    }

    fn command(&self, system: &Path) -> Command {
        let mut command = command(&self.executable, system);
        command.args(["-I", "-B"]);
        if self.packages.is_some() {
            command.arg("-S");
        }
        command.args(["-c", include_str!("pdf.py")]);
        if let Some(packages) = &self.packages {
            command.arg(packages);
        }
        command
    }
}

fn local_python(path: &Path) -> bool {
    path.is_absolute()
        && matches!(path.components().next(), Some(Component::Prefix(prefix)) if matches!(prefix.kind(), Prefix::Disk(_)))
        && path
            .file_name()
            .is_some_and(|name| name.eq_ignore_ascii_case("python.exe"))
        && path.ancestors().last().is_some_and(|root| {
            let root: Vec<_> = root.to_string_lossy().encode_utf16().chain([0]).collect();
            // DRIVE_FIXED
            unsafe { GetDriveTypeW(root.as_ptr()) == 3 }
        })
}

fn document_io(stage: &'static str, error: io::Error) -> ToolError {
    error
        .raw_os_error()
        .map_or(ToolError::Document(stage), |code| {
            ToolError::DocumentIo(stage, code)
        })
}

fn system_dir() -> ToolResult<PathBuf> {
    let mut path = [0u16; 260];
    let size = unsafe { GetSystemDirectoryW(path.as_mut_ptr(), path.len() as u32) } as usize;
    if size == 0 || size >= path.len() {
        return Err(ToolError::Io);
    }
    Ok(PathBuf::from(
        String::from_utf16(&path[..size]).map_err(|_| ToolError::Io)?,
    ))
}

fn command(program: &std::path::Path, system: &std::path::Path) -> Command {
    let mut command = Command::new(program);
    command
        .env_clear()
        .env("SystemRoot", system.parent().unwrap_or(system))
        .env("WINDIR", system.parent().unwrap_or(system))
        .env("PATH", system)
        .current_dir(system)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW)
        .kill_on_drop(true);
    command
}

async fn worker(
    mut command: Command,
    bytes: &[u8],
    stop: &ToolCancellation,
    deadline: Duration,
) -> ToolResult<Vec<u8>> {
    stop.check()?;
    let job = unsafe { CreateJobObjectW(null(), null()) };
    if job.is_null() {
        return Err(document_io(
            "Could not create the parser's Windows job",
            io::Error::last_os_error(),
        ));
    }
    let job = unsafe { OwnedHandle::from_raw_handle(job) };
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
        | JOB_OBJECT_LIMIT_PROCESS_MEMORY
        | JOB_OBJECT_LIMIT_ACTIVE_PROCESS;
    limits.ProcessMemoryLimit = 384 * 1024 * 1024;
    limits.BasicLimitInformation.ActiveProcessLimit = 1;
    if unsafe {
        SetInformationJobObject(
            job.as_raw_handle(),
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            size_of_val(&limits) as u32,
        )
    } == 0
    {
        return Err(document_io(
            "Could not set the parser's Windows job limits",
            io::Error::last_os_error(),
        ));
    }
    let mut child = command
        .spawn()
        .map_err(|error| document_io("The local document parser could not start", error))?;
    let handle = child.raw_handle().ok_or(ToolError::Document(
        "The document parser process handle is unavailable.",
    ))?;
    if unsafe { AssignProcessToJobObject(job.as_raw_handle(), handle) } == 0 {
        return Err(document_io(
            "The parser could not enter its bounded Windows job",
            io::Error::last_os_error(),
        ));
    }
    let mut input = child.stdin.take().ok_or(ToolError::Document(
        "The document parser input pipe is unavailable.",
    ))?;
    let mut output = child
        .stdout
        .take()
        .ok_or(ToolError::Document(
            "The document parser output pipe is unavailable.",
        ))?
        .take((MAX_WORKER_OUTPUT + 1) as u64);
    let exchange = async {
        let feed = async move {
            let result = input.write_all(bytes).await;
            drop(input);
            match result {
                Ok(()) => Ok(()),
                Err(error) if error.kind() == io::ErrorKind::BrokenPipe => Ok(()),
                Err(error) => Err(document_io("Could not write to the document parser", error)),
            }
        };
        let receive = async {
            let mut result = Vec::new();
            output
                .read_to_end(&mut result)
                .await
                .map_err(|error| document_io("Could not read the document parser output", error))?;
            if result.len() > MAX_WORKER_OUTPUT {
                return Err(LIMIT);
            }
            Ok(result)
        };
        let (_, output) = tokio::try_join!(feed, receive)?;
        let status = child.wait().await.map_err(|error| {
            document_io("Could not check the document parser exit status", error)
        })?;
        if !status.success() {
            return Err(status.code().map_or(
                ToolError::Document("The local document parser stopped without an exit code."),
                ToolError::DocumentExit,
            ));
        }
        Ok(output)
    };
    let cancelled = async {
        loop {
            if let Err(error) = stop.check() {
                break error;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    };
    let result = tokio::select! {
        biased;
        error = cancelled => Err(error),
        result = tokio::time::timeout(deadline, exchange) => result.map_err(|_| ToolError::DocumentTimeout)?,
    };
    stop.check()?;
    result
}

fn encode(script: &str) -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let bytes: Vec<_> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let mut output = String::new();
    for chunk in bytes.chunks(3) {
        let a = chunk[0] as usize;
        let b = chunk.get(1).copied().unwrap_or(0) as usize;
        let c = chunk.get(2).copied().unwrap_or(0) as usize;
        for (index, mark) in [
            a >> 2,
            (a & 3) << 4 | b >> 4,
            (b & 15) << 2 | c >> 6,
            c & 63,
        ]
        .into_iter()
        .enumerate()
        {
            output.push(if index > chunk.len() {
                '='
            } else {
                ALPHABET[mark] as char
            });
        }
    }
    output
}

pub(super) fn pdf(pages: Vec<String>, stop: &ToolCancellation) -> ToolResult<Extracted> {
    let mut result = Extracted::default();
    let count = pages.len();
    if count > 1000 {
        return Err(LIMIT);
    }
    if count == 0 {
        return Err(MALFORMED);
    }
    result.details.pages = Some(count as u32);
    let mut empty_pages = 0;
    for (index, body) in pages.into_iter().enumerate() {
        stop.check()?;
        if body.trim().is_empty() {
            empty_pages += 1;
            continue;
        }
        let mut rest = body.trim();
        let mut part = 0;
        while !rest.is_empty() {
            let boundary = rest.floor_char_boundary(rest.len().min(CHUNK));
            let end = if boundary < rest.len() {
                rest[..boundary]
                    .rfind('\n')
                    .filter(|&i| i >= boundary / 2)
                    .map_or(boundary, |i| i + 1)
            } else {
                boundary
            };
            part += 1;
            result.blocks.push(Block::new(
                Location::Page {
                    page: index as u32 + 1,
                    part,
                },
                rest[..end].to_owned(),
            ));
            if result.blocks.len() > MAX_BLOCKS {
                return Err(LIMIT);
            }
            rest = &rest[end..];
        }
    }
    if empty_pages != 0 {
        result.details.warnings.push(if empty_pages == count {
            "No extractable text layer was found. The PDF may be scanned or image-only. OCR is unavailable.".into()
        } else {
            format!("{empty_pages} page(s) have no extractable text. These may be scanned, image-only or blank.")
        });
    }
    Ok(result)
}

fn text(text: &str, markdown: bool, stop: &ToolCancellation) -> ToolResult<Extracted> {
    let mut data = Extracted::default();
    let mut content = String::new();
    let mut section = None;
    let mut first = 1;
    let mut last = 0;
    let mut fence: Option<(char, usize)> = None;
    for (index, line) in text.lines().enumerate() {
        stop.check()?;
        if line.len() > 12 * 1024 {
            return Err(LIMIT);
        }
        let number = index as u32 + 1;
        let trimmed = line.trim_start();
        let heading = if markdown && fence.is_none() {
            let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
            (1..=6)
                .contains(&hashes)
                .then(|| trimmed[hashes..].strip_prefix(' '))
                .flatten()
        } else {
            None
        };
        if let Some(marker @ ('~' | '\x60')) = trimmed.chars().next() {
            let length = trimmed.chars().take_while(|&ch| ch == marker).count();
            if let Some((active, width)) = fence {
                if marker == active && length >= width && trimmed[length..].trim().is_empty() {
                    fence = None;
                }
            } else if length >= 3 {
                fence = Some((marker, length));
            }
        }
        if !content.is_empty() && (heading.is_some() || content.len() + line.len() + 1 > CHUNK) {
            data.blocks.push(Block::new(
                Location::Lines {
                    start: first,
                    end: last,
                    section: section.clone(),
                },
                std::mem::take(&mut content),
            ));
        }
        if let Some(heading) = heading {
            let heading = heading.trim().trim_end_matches('#').trim_end();
            section = Some(heading[..heading.floor_char_boundary(160)].to_owned());
        }
        if content.is_empty() {
            first = number;
        }
        if !content.is_empty() {
            content.push('\n');
        }
        content.push_str(line);
        last = number;
        if data.blocks.len() > MAX_BLOCKS {
            return Err(LIMIT);
        }
    }
    if !content.is_empty() {
        data.blocks.push(Block::new(
            Location::Lines {
                start: first,
                end: last,
                section,
            },
            content,
        ));
    }
    Ok(data)
}

fn csv(text: &str, stop: &ToolCancellation) -> ToolResult<Extracted> {
    #[derive(PartialEq, Eq)]
    enum Field {
        Start,
        Text,
        Quoted,
        Closed,
    }
    let mut data = Extracted::default();
    let mut state = Field::Start;
    let mut chars = text.chars().peekable();
    let mut field = String::new();
    let mut fields = Vec::new();
    let mut record_bytes = 0;
    loop {
        let next = chars.next();
        if state == Field::Quoted {
            match next {
                Some('"') if chars.peek() == Some(&'"') => {
                    chars.next();
                    field.push('"');
                }
                Some('"') => state = Field::Closed,
                Some(ch) => field.push(ch),
                None => return Err(MALFORMED),
            }
        } else {
            match next {
                Some('"') if state == Field::Start => state = Field::Quoted,
                Some(',') => {
                    record_bytes += field.len();
                    fields.push(std::mem::take(&mut field));
                    state = Field::Start;
                }
                None | Some('\r' | '\n') => {
                    if next.is_none()
                        && state == Field::Start
                        && field.is_empty()
                        && fields.is_empty()
                    {
                        break;
                    }
                    if next == Some('\r') && chars.peek() == Some(&'\n') {
                        chars.next();
                    }
                    stop.check()?;
                    fields.push(std::mem::take(&mut field));
                    if record_bytes > 12 * 1024 {
                        return Err(LIMIT);
                    }
                    if data.blocks.len() >= MAX_BLOCKS {
                        return Err(LIMIT);
                    }
                    let row = data.blocks.len() as u32 + 1;
                    if row == 1 {
                        data.details.headers.clone_from(&fields);
                    }
                    let mut block = Block::new(
                        Location::Csv {
                            row,
                            header: row == 1,
                        },
                        fields.join(" | "),
                    );
                    block.fields = Some(std::mem::take(&mut fields));
                    data.blocks.push(block);
                    state = Field::Start;
                    record_bytes = 0;
                }
                Some('"') => return Err(MALFORMED),
                Some(_) if state == Field::Closed => return Err(MALFORMED),
                Some(ch) => {
                    field.push(ch);
                    state = Field::Text;
                }
            }
        }
        if field.len() + record_bytes > 12 * 1024 || fields.len() > 512 || text.len() > MAX_FILE {
            return Err(LIMIT);
        }
    }
    Ok(data)
}

#[cfg(test)]
mod worker_tests {
    use super::*;

    #[test]
    fn windows_venv_resolves_base_interpreter_and_its_own_packages() {
        let temp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
        let base = temp.path().join("base");
        let venv = temp.path().join("test venv");
        let scripts = venv.join("Scripts");
        fs::create_dir(&base).unwrap();
        fs::create_dir_all(&scripts).unwrap();
        fs::File::create(base.join("python.exe")).unwrap();
        let redirector = scripts.join("python.exe");
        fs::File::create(&redirector).unwrap();
        let cfg = venv.join("pyvenv.cfg");
        fs::write(
            &cfg,
            format!(
                "home = {}\r\ninclude-system-site-packages = false\r\n",
                base.display()
            ),
        )
        .unwrap();

        let launch = PdfPython::resolve(&redirector).unwrap();
        assert_eq!(launch.executable, base.join("python.exe"));
        let packages = venv.join(r"Lib\site-packages");
        assert_eq!(launch.packages.as_ref(), Some(&packages));
        let command = launch.command(&system_dir().unwrap());
        let args: Vec<_> = command.as_std().get_args().collect();
        assert_eq!(&args[..4], &["-I", "-B", "-S", "-c"]);
        assert_eq!(args.last().copied(), Some(packages.as_os_str()));
        assert_eq!(
            PdfPython::resolve(&base.join("python.exe"))
                .unwrap()
                .packages,
            None
        );

        fs::write(&cfg, "home = relative-directory").unwrap();
        assert!(matches!(
            PdfPython::resolve(&redirector),
            Err(ToolError::Document(_))
        ));
    }

    #[tokio::test]
    async fn document_worker_reports_start_and_exit_failures_without_process_output() {
        let system = system_dir().unwrap();
        let temp = tempfile::tempdir().unwrap();
        let stop = ToolCancellation::default();
        let missing = command(&temp.path().join("missing-parser.exe"), &system);
        let error = worker(missing, b"", &stop, WORKER_TIMEOUT)
            .await
            .unwrap_err();
        assert!(matches!(
            error,
            ToolError::DocumentIo("The local document parser could not start", 2)
        ));

        let mut powershell = command(
            &system.join(r"WindowsPowerShell\v1.0\powershell.exe"),
            &system,
        );
        powershell.args(["-NoProfile", "-NonInteractive", "-Command",
            "[Console]::Error.Write('private-stderr'); [Console]::Out.Write('private-stdout'); exit 101"]);
        let error = worker(powershell, b"", &stop, WORKER_TIMEOUT)
            .await
            .unwrap_err();
        assert!(matches!(error, ToolError::DocumentExit(101)), "{error}");
        assert_eq!(error.code(), "document_extraction_failed");
        assert!(!error.to_string().contains("private-"));
    }

    #[tokio::test]
    async fn document_worker_reports_timeout() {
        let system = system_dir().unwrap();
        let mut powershell = command(
            &system.join(r"WindowsPowerShell\v1.0\powershell.exe"),
            &system,
        );
        powershell.args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "Start-Sleep -Seconds 15",
        ]);
        let error = worker(
            powershell,
            b"",
            &ToolCancellation::default(),
            Duration::from_millis(200),
        )
        .await
        .unwrap_err();
        assert!(matches!(error, ToolError::DocumentTimeout), "{error}");
        assert_eq!(error.code(), "tool_timeout");
    }
}
