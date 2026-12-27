//! Local attention events and a best-effort Windows notification-area sink.
use crate::config::NotificationConfig;
use std::{
    collections::VecDeque,
    ptr::null_mut,
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};
use windows_sys::{
    Win32::UI::{
        Shell::{
            NIF_ICON, NIF_INFO, NIF_REALTIME, NIF_TIP, NIIF_INFO, NIIF_RESPECT_QUIET_TIME, NIM_ADD,
            NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW, QUNS_ACCEPTS_NOTIFICATIONS,
            SHQueryUserNotificationState, Shell_NotifyIconW,
        },
        WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, DispatchMessageW, IDI_APPLICATION, LoadIconW, MSG,
            PM_REMOVE, PeekMessageW, TranslateMessage,
        },
    },
    core::w,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Attention {
    Approval(u64),
    UserInput,
    #[cfg(feature = "desktop")]
    Schedule,
    Failure,
    Completion(Duration),
    Test,
}

impl Attention {
    fn text(&self) -> (&'static str, &'static str) {
        match self {
            Self::Approval(_) => (
                "J.A.R.V.I.S. — Approval Required",
                "Review the pending approval in J.A.R.V.I.S.",
            ),
            #[cfg(feature = "desktop")]
            Self::Schedule => (
                "J.A.R.V.I.S. — Scheduled update",
                "Check Tools → Automation for the result.",
            ),
            Self::UserInput => (
                "J.A.R.V.I.S. — Input Required",
                "A task needs your attention. Check the terminal.",
            ),
            Self::Failure => (
                "J.A.R.V.I.S. — Task Stopped",
                "A task stopped with an error. Check J.A.R.V.I.S.",
            ),
            Self::Completion(_) => (
                "J.A.R.V.I.S. — Task Complete",
                "A task finished. Review its result in the terminal.",
            ),
            Self::Test => (
                "J.A.R.V.I.S. — Notification Test",
                "Windows notification delivery reached this desktop.",
            ),
        }
    }
}

enum Command {
    Show(Attention),
    Resolve(u64),
    Clear,
}

struct Filter {
    config: NotificationConfig,
    approvals: VecDeque<u64>,
    last_failure: Option<Instant>,
}

impl Filter {
    fn allow(&mut self, event: &Attention, now: Instant) -> bool {
        if *event == Attention::Test {
            return true;
        }
        if !self.config.enabled {
            return false;
        }
        match event {
            Attention::Approval(id) if self.config.approval && !self.approvals.contains(id) => {
                if self.approvals.len() == 64 {
                    self.approvals.pop_front();
                }
                self.approvals.push_back(*id);
                true
            }
            Attention::Approval(_) => false,
            Attention::UserInput => self.config.attention,
            #[cfg(feature = "desktop")]
            Attention::Schedule => self.config.attention,
            Attention::Failure => {
                if !self.config.failure
                    || self
                        .last_failure
                        .is_some_and(|at| now.duration_since(at) < Duration::from_secs(10))
                {
                    return false;
                }
                self.last_failure = Some(now);
                true
            }
            Attention::Completion(elapsed) => {
                self.config.completion && elapsed.as_secs() >= self.config.completion_min_seconds
            }
            Attention::Test => true,
        }
    }
}

#[derive(Default, Clone)]
pub(crate) struct Notifier(Option<Arc<NotifierState>>);

struct NotifierState {
    queue: mpsc::SyncSender<Command>,
    filter: Mutex<Filter>,
}

impl Notifier {
    #[cfg(feature = "desktop")]
    pub(crate) fn settings(&self) -> Option<NotificationConfig> {
        self.0
            .as_ref()
            .map(|state| state.filter.lock().unwrap().config)
    }
    pub(crate) fn start(config: NotificationConfig) -> Self {
        let (queue, commands) = mpsc::sync_channel(16);
        if std::thread::Builder::new()
            .name("jarvis-windows-notifications".into())
            .spawn(move || deliver(commands, Shell::default()))
            .is_err()
        {
            eprintln!("Windows notifications unavailable. Continue using the terminal.");
            return Self::default();
        }
        Self(Some(Arc::new(NotifierState {
            queue,
            filter: Mutex::new(Filter {
                config,
                approvals: VecDeque::new(),
                last_failure: None,
            }),
        })))
    }

    pub(crate) fn emit(&self, event: Attention) {
        if let Some(state) = &self.0
            && state.filter.lock().unwrap().allow(&event, Instant::now())
        {
            let _ = state.queue.try_send(Command::Show(event));
        }
    }

    pub(crate) fn resolve(&self, id: u64) {
        if let Some(state) = &self.0 {
            let _ = state.queue.try_send(Command::Resolve(id));
        }
    }

    pub(crate) fn configure(&self, input: &str) {
        let Some(state) = &self.0 else {
            eprintln!("Windows notifications are unavailable in this console.");
            return;
        };
        if input == "test" {
            self.emit(Attention::Test);
            println!(
                "Windows notification test requested. Look for the J.A.R.V.I.S. Notification Test banner."
            );
            return;
        }
        let mut filter = state.filter.lock().unwrap();
        match input {
            "on" => filter.config.enabled = true,
            "off" => {
                filter.config.enabled = false;
                let _ = state.queue.try_send(Command::Clear);
            }
            "" => {}
            _ => {
                let Some((category, value)) = input.split_once(' ') else {
                    return usage();
                };
                let value = match value {
                    "on" => true,
                    "off" => false,
                    _ => return usage(),
                };
                match category {
                    "approval" => filter.config.approval = value,
                    "attention" => filter.config.attention = value,
                    "failure" => filter.config.failure = value,
                    "completion" => filter.config.completion = value,
                    _ => return usage(),
                }
            }
        }
        let config = filter.config;
        println!(
            "Notifications {} | approval {} | attention {} | failure {} | completion {} ({} s minimum)",
            config.enabled,
            config.approval,
            config.attention,
            config.failure,
            config.completion,
            config.completion_min_seconds
        );
    }
}

fn usage() {
    eprintln!(
        "Use /notifications [on|off|test|approval on|attention on|failure on|completion on]. Categories also accept off."
    );
}

trait Sink {
    fn show(&mut self, text: (&str, &str)) -> bool;
    fn clear(&mut self);
    fn poll(&mut self) {}
}

fn deliver(commands: mpsc::Receiver<Command>, mut sink: impl Sink) {
    let mut approval = None;
    let mut failure = None;
    let mut shown_at: Option<Instant> = None;
    loop {
        sink.poll();
        if shown_at.is_some_and(|at| at.elapsed() >= Duration::from_secs(15)) {
            sink.clear();
            shown_at = None;
            approval = None;
        }
        match commands.recv_timeout(Duration::from_millis(250)) {
            Ok(Command::Show(event)) => {
                let test = event == Attention::Test;
                if !test
                    && failure.is_some_and(|at: Instant| at.elapsed() < Duration::from_secs(30))
                {
                    continue;
                }
                let delivered = sink.show(event.text());
                if delivered {
                    shown_at = Some(Instant::now());
                }
                approval = match event {
                    Attention::Approval(id) if delivered => Some(id),
                    _ => None,
                };
                if !delivered {
                    if test
                        || failure.is_none_or(|at: Instant| at.elapsed() >= Duration::from_secs(30))
                    {
                        eprintln!(
                            "Windows notification could not be shown. Check Windows settings or continue in the terminal."
                        );
                    }
                    failure = Some(Instant::now());
                } else {
                    failure = None;
                }
            }
            Ok(Command::Resolve(id)) if approval == Some(id) => {
                sink.clear();
                approval = None;
                shown_at = None;
            }
            Ok(Command::Clear) => {
                sink.clear();
                approval = None;
                shown_at = None;
            }
            Ok(Command::Resolve(_)) | Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        }
    }
}

#[derive(Default)]
struct Shell {
    icon: NOTIFYICONDATAW,
    registered: bool,
}

fn wide(text: &str, buffer: &mut [u16]) {
    buffer.fill(0);
    let cap = buffer.len().saturating_sub(1);
    for (out, unit) in buffer.iter_mut().take(cap).zip(text.encode_utf16()) {
        *out = unit;
    }
}

impl Sink for Shell {
    fn show(&mut self, (title, body): (&str, &str)) -> bool {
        let mut state = 0;
        if unsafe { SHQueryUserNotificationState(&mut state) } < 0
            || state != QUNS_ACCEPTS_NOTIFICATIONS
        {
            return false;
        }
        if self.icon.hWnd.is_null() {
            self.icon.hWnd = unsafe {
                CreateWindowExW(
                    0,
                    w!("STATIC"),
                    w!("J.A.R.V.I.S."),
                    0,
                    0,
                    0,
                    0,
                    0,
                    null_mut(),
                    null_mut(),
                    null_mut(),
                    null_mut(),
                )
            };
            if self.icon.hWnd.is_null() {
                return false;
            }
            self.icon.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
            self.icon.uID = 1;
            self.icon.hIcon = unsafe { LoadIconW(null_mut(), IDI_APPLICATION) };
            wide("J.A.R.V.I.S.", &mut self.icon.szTip);
        }
        self.icon.uFlags = NIF_ICON | NIF_TIP | NIF_INFO | NIF_REALTIME;
        self.icon.dwInfoFlags = NIIF_INFO | NIIF_RESPECT_QUIET_TIME;
        wide(title, &mut self.icon.szInfoTitle);
        wide(body, &mut self.icon.szInfo);
        let operation = if self.registered { NIM_MODIFY } else { NIM_ADD };
        self.registered = unsafe { Shell_NotifyIconW(operation, &self.icon) } != 0;
        self.registered
    }

    fn clear(&mut self) {
        if self.registered {
            unsafe {
                Shell_NotifyIconW(NIM_DELETE, &self.icon);
            }
            self.registered = false;
        }
    }

    fn poll(&mut self) {
        let mut message = MSG::default();
        for _ in 0..32 {
            if unsafe { PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE) } == 0 {
                break;
            }
            unsafe {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }
}

impl Drop for Shell {
    fn drop(&mut self) {
        self.clear();
        if !self.icon.hWnd.is_null() {
            unsafe {
                DestroyWindow(self.icon.hWnd);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notification_test_enqueues_a_local_notice_even_when_categories_are_off() {
        let (queue, events) = mpsc::sync_channel(1);
        let notifier = Notifier(Some(Arc::new(NotifierState {
            queue,
            filter: Mutex::new(Filter {
                config: NotificationConfig {
                    enabled: false,
                    ..Default::default()
                },
                approvals: VecDeque::new(),
                last_failure: None,
            }),
        })));
        notifier.configure("test");
        assert!(matches!(
            events.try_recv(),
            Ok(Command::Show(Attention::Test))
        ));
    }

    #[test]
    fn attention_deduplicates_and_filters_without_leaking_codes() {
        let mut filter = Filter {
            config: NotificationConfig::default(),
            approvals: VecDeque::new(),
            last_failure: None,
        };
        let now = Instant::now();
        let approval = Attention::Approval(773355);
        assert!(filter.allow(&approval, now));
        assert!(!filter.allow(&approval, now));
        assert!(!approval.text().1.contains("773355"));
        assert!(filter.allow(&Attention::Failure, now));
        assert!(!filter.allow(&Attention::Failure, now));
        assert!(!filter.allow(&Attention::Completion(Duration::from_secs(120)), now));
        filter.config.completion = true;
        assert!(!filter.allow(&Attention::Completion(Duration::from_secs(10)), now));
        assert!(filter.allow(&Attention::Completion(Duration::from_secs(120)), now));
    }

    #[test]
    fn attention_resolves_exact_request_and_survives_notification_failure() {
        struct Mock(Vec<&'static str>);
        impl Sink for &mut Mock {
            fn show(&mut self, (title, _): (&str, &str)) -> bool {
                self.0.push("show");
                !title.contains("Stopped")
            }
            fn clear(&mut self) {
                self.0.push("clear");
            }
        }
        let mut sink = Mock(Vec::new());
        let (tx, rx) = mpsc::channel();
        for command in [
            Command::Show(Attention::Approval(7)),
            Command::Resolve(6),
            Command::Resolve(7),
            Command::Show(Attention::Failure),
            Command::Show(Attention::UserInput),
            Command::Show(Attention::Test),
        ] {
            tx.send(command).unwrap();
        }
        drop(tx);
        deliver(rx, &mut sink);
        assert_eq!(sink.0, ["show", "clear", "show", "show"]);
    }
}
