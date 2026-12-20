use std::io::{self, BufRead};
use tokio::sync::mpsc;

pub(super) enum Console {
    Stream(mpsc::Receiver<io::Result<String>>),
    #[cfg(windows)]
    Windows(windows::Console),
}

impl Console {
    #[cfg(windows)]
    pub(super) fn is_local(&self) -> bool {
        matches!(self, Self::Windows(_))
    }

    pub(super) fn new() -> Self {
        #[cfg(windows)]
        if let Some(console) = windows::Console::open() {
            return Self::Windows(console);
        }
        let (tx, rx) = mpsc::channel(8);
        std::thread::spawn(move || {
            for line in io::stdin().lock().lines() {
                if tx.blocking_send(line).is_err() {
                    break;
                }
            }
        });
        Self::Stream(rx)
    }

    pub(super) async fn line(&mut self) -> Option<io::Result<String>> {
        match self {
            Self::Stream(rx) => rx.recv().await,
            #[cfg(windows)]
            Self::Windows(console) => console.line().await,
        }
    }

    pub(super) fn hide_prompt(&self) -> io::Result<()> {
        match self {
            Self::Stream(_) => Ok(()),
            #[cfg(windows)]
            Self::Windows(console) => console.hide(),
        }
    }

    pub(super) fn prompt(&self) -> io::Result<()> {
        match self {
            Self::Stream(_) => Ok(()),
            #[cfg(windows)]
            Self::Windows(console) => console.draw(),
        }
    }

    #[cfg(windows)]
    pub(super) fn set_approval(&mut self, code: Option<u64>) {
        if let Self::Windows(console) = self {
            console.set_approval(code);
        }
    }

    #[cfg(windows)]
    pub(super) fn line_approval(&self) -> Option<u64> {
        match self {
            Self::Windows(console) => console.line_approval(),
            Self::Stream(_) => None,
        }
    }
}

#[cfg(windows)]
mod windows {
    use std::{
        io::{self, IsTerminal, Write},
        time::Duration,
    };
    use tokio::time::{Interval, MissedTickBehavior, interval};
    use windows_sys::Win32::{
        Foundation::{HANDLE, INVALID_HANDLE_VALUE},
        System::Console::{
            CONSOLE_SCREEN_BUFFER_INFO, ENABLE_VIRTUAL_TERMINAL_PROCESSING, GetConsoleMode,
            GetConsoleScreenBufferInfo, GetNumberOfConsoleInputEvents, GetStdHandle, INPUT_RECORD,
            KEY_EVENT, ReadConsoleInputW, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, SetConsoleMode,
        },
    };

    const MAX_UNITS: usize = 64 * 1024;

    pub(in crate::task_cli) struct Console {
        input: HANDLE,
        output: HANDLE,
        output_mode: u32,
        timer: Interval,
        edit: Vec<u16>,
        overflow: bool,
        approval: ApprovalBinding,
    }

    #[derive(Default)]
    struct ApprovalBinding {
        displayed: Option<u64>,
        typing: Option<u64>,
        line: Option<u64>,
        earlier_records: u32,
    }

    impl ApprovalBinding {
        fn display(&mut self, code: Option<u64>, queued: u32) {
            if self.displayed != code {
                self.displayed = code;
                self.earlier_records = queued;
            }
        }

        fn input_record(&mut self) -> bool {
            let current = self.earlier_records == 0;
            self.earlier_records = self.earlier_records.saturating_sub(1);
            current
        }

        fn begin_line(&mut self, current: bool) {
            self.typing = if current { self.displayed } else { None };
        }

        fn submit(&mut self, current: bool) {
            self.line = self.typing.take().filter(|_| current);
        }
    }

    impl Console {
        pub(super) fn open() -> Option<Self> {
            if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
                return None;
            }
            let input = unsafe { GetStdHandle(STD_INPUT_HANDLE) };
            let output = unsafe { GetStdHandle(STD_OUTPUT_HANDLE) };
            let mut output_mode = 0;
            if [input, output]
                .into_iter()
                .any(|handle| handle.is_null() || handle == INVALID_HANDLE_VALUE)
                || unsafe { GetConsoleMode(output, &mut output_mode) } == 0
                || unsafe {
                    SetConsoleMode(output, output_mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING)
                } == 0
            {
                return None;
            }
            let mut timer = interval(Duration::from_millis(20));
            timer.set_missed_tick_behavior(MissedTickBehavior::Skip);
            Some(Self {
                input,
                output,
                output_mode,
                timer,
                edit: Vec::new(),
                overflow: false,
                approval: ApprovalBinding::default(),
            })
        }

        pub(super) fn set_approval(&mut self, code: Option<u64>) {
            let mut queued = 0;
            let available = unsafe { GetNumberOfConsoleInputEvents(self.input, &mut queued) } != 0;
            self.approval.display(code.filter(|_| available), queued);
        }

        pub(super) fn line_approval(&self) -> Option<u64> {
            self.approval.line
        }

        pub(super) fn hide(&self) -> io::Result<()> {
            let mut out = io::stdout().lock();
            write!(out, "\r\x1b[2K")?;
            out.flush()
        }

        pub(super) fn draw(&self) -> io::Result<()> {
            let mut screen = CONSOLE_SCREEN_BUFFER_INFO::default();
            let width = if unsafe { GetConsoleScreenBufferInfo(self.output, &mut screen) } != 0 {
                i32::from(screen.srWindow.Right) - i32::from(screen.srWindow.Left) + 1
            } else {
                80
            };
            // Keep the editable preview on one row even when wide Unicode text is pasted.
            let visible = (width.max(8) as usize - 6) / 2;
            let value = String::from_utf16_lossy(&self.edit);
            let count = value.chars().count();
            let start = count.saturating_sub(visible);
            let tail: String = value.chars().skip(start).collect();
            let mut out = io::stdout().lock();
            write!(out, "\r\x1b[2K> {}{tail}", if start > 0 { "…" } else { "" })?;
            out.flush()
        }

        pub(super) async fn line(&mut self) -> Option<io::Result<String>> {
            loop {
                self.timer.tick().await;
                let mut pending = 0;
                if unsafe { GetNumberOfConsoleInputEvents(self.input, &mut pending) } == 0 {
                    return Some(Err(io::Error::last_os_error()));
                }
                let mut changed = false;
                for _ in 0..pending.min(256) {
                    let mut record = INPUT_RECORD::default();
                    let mut read = 0;
                    if unsafe { ReadConsoleInputW(self.input, &mut record, 1, &mut read) } == 0 {
                        return Some(Err(io::Error::last_os_error()));
                    }
                    if read == 0 {
                        continue;
                    }
                    let current_approval = self.approval.input_record();
                    if record.EventType as u32 != KEY_EVENT {
                        continue;
                    }
                    let key = unsafe { record.Event.KeyEvent };
                    if key.bKeyDown == 0 {
                        continue;
                    }
                    let unit = unsafe { key.uChar.UnicodeChar };
                    match unit {
                        13 | 10 => {
                            self.approval.submit(current_approval);
                            if let Err(error) = self.hide() {
                                return Some(Err(error));
                            }
                            let value = String::from_utf16_lossy(&std::mem::take(&mut self.edit));
                            if std::mem::take(&mut self.overflow) {
                                return Some(Err(io::Error::new(
                                    io::ErrorKind::InvalidInput,
                                    "The input line was too long.",
                                )));
                            }
                            println!("> {}", value);
                            return Some(Ok(value));
                        }
                        26 if self.edit.is_empty() => return None,
                        27 => {
                            self.edit.clear();
                            self.overflow = false;
                            changed = true;
                        }
                        8 => {
                            for _ in 0..key.wRepeatCount {
                                if self
                                    .edit
                                    .pop()
                                    .is_some_and(|unit| (0xdc00..=0xdfff).contains(&unit))
                                    && self
                                        .edit
                                        .last()
                                        .is_some_and(|unit| (0xd800..=0xdbff).contains(unit))
                                {
                                    self.edit.pop();
                                }
                            }
                            changed = true;
                        }
                        32..=65535 if !(127..=159).contains(&unit) => {
                            if self.edit.is_empty() {
                                self.approval.begin_line(current_approval);
                            }
                            let count = key.wRepeatCount as usize;
                            if self.edit.len() + count > MAX_UNITS {
                                self.overflow = true;
                            } else if !self.overflow {
                                self.edit.extend(std::iter::repeat_n(unit, count));
                            }
                            changed = true;
                        }
                        _ => {}
                    }
                }
                if changed && let Err(error) = self.draw() {
                    return Some(Err(error));
                }
            }
        }
    }

    #[cfg(test)]
    #[test]
    fn shorthand_never_binds_buffered_input_to_a_new_notice() {
        let mut binding = ApprovalBinding::default();
        binding.display(Some(10), 0);
        let fresh = binding.input_record();
        binding.begin_line(fresh);
        binding.display(Some(11), 1);
        let queued = binding.input_record();
        binding.submit(queued);
        assert_eq!(binding.line, None);
        let fresh = binding.input_record();
        binding.begin_line(fresh);
        binding.display(Some(12), 0);
        binding.submit(true);
        assert_eq!(binding.line, Some(11));
    }

    impl Drop for Console {
        fn drop(&mut self) {
            let _ = self.hide();
            unsafe { SetConsoleMode(self.output, self.output_mode) };
        }
    }
}
