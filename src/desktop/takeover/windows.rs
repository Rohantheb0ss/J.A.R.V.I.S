//! A single temporary Raw Input sink. Monitor notifications only, never the
//! keyboard/mouse payload. UI Automation synthesizes no input to exempt.
use super::Latch;
use std::{
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr::{null, null_mut},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
};
use windows_sys::{
    Win32::{
        Foundation::{HWND, WAIT_OBJECT_0},
        System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects},
        UI::{
            Input::{
                GetRegisteredRawInputDevices,
                KeyboardAndMouse::{GetAsyncKeyState, GetLastInputInfo, LASTINPUTINFO},
                RAWINPUTDEVICE, RIDEV_DEVNOTIFY, RIDEV_INPUTSINK, RIDEV_REMOVE,
                RegisterRawInputDevices,
            },
            WindowsAndMessaging::{
                CreateWindowExW, DefWindowProcW, DestroyWindow, GetForegroundWindow,
                GetSystemMetrics, HWND_MESSAGE, IsWindow, MSG, MWMO_INPUTAVAILABLE,
                MsgWaitForMultipleObjectsEx, PM_REMOVE, PeekMessageW, QS_ALLINPUT,
                SM_REMOTESESSION, WM_CLOSE, WM_INPUT, WM_QUIT,
            },
        },
    },
    core::w,
};

const UNAVAILABLE: &str =
    "Desktop takeover protection unavailable. Release held keys and buttons and try again.";
const DEVICE_SIZE: u32 = size_of::<RAWINPUTDEVICE>() as u32;
const USAGES: [u16; 2] = [2, 6]; // Generic Desktop mouse and keyboard.
type Devices = [RAWINPUTDEVICE; 2];

fn devices(hwnd: HWND, flags: u32) -> Devices {
    USAGES.map(|usage| RAWINPUTDEVICE {
        usUsagePage: 1,
        usUsage: usage,
        dwFlags: flags,
        hwndTarget: hwnd,
    })
}

// Raw Input registrations are process-wide. Preserve Tao's exact device
// targets and flags. A missing registration is restored by removing ours.
fn registered() -> Option<Devices> {
    let mut entries = [RAWINPUTDEVICE::default(); 32];
    let mut capacity = entries.len() as u32;
    let count =
        unsafe { GetRegisteredRawInputDevices(entries.as_mut_ptr(), &mut capacity, DEVICE_SIZE) };
    let mut found = devices(null_mut(), RIDEV_REMOVE);
    for entry in entries.get(..count as usize)? {
        if entry.usUsagePage == 1
            && let Some(i) = USAGES.iter().position(|usage| *usage == entry.usUsage)
        {
            found[i] = *entry;
        }
    }
    Some(found)
}

fn owned(entry: &RAWINPUTDEVICE, hwnd: HWND) -> bool {
    entry.hwndTarget == hwnd && entry.dwFlags == RIDEV_INPUTSINK
}

struct Sink {
    hwnd: HWND,
    previous: Devices,
}

impl Sink {
    fn install() -> Option<Self> {
        let previous = registered()?;
        // Do not take over an unrelated background or non-legacy registration.
        if previous
            .iter()
            .any(|entry| !matches!(entry.dwFlags, 0 | RIDEV_DEVNOTIFY | RIDEV_REMOVE))
        {
            return None;
        }
        let hwnd = unsafe {
            CreateWindowExW(
                0,
                w!("STATIC"),
                null(),
                0,
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                null_mut(),
                null_mut(),
                null(),
            )
        };
        if hwnd.is_null() {
            return None;
        }
        let sink = Self { hwnd, previous };
        let inputs = devices(hwnd, RIDEV_INPUTSINK);
        if unsafe { RegisterRawInputDevices(inputs.as_ptr(), 2, DEVICE_SIZE) } == 0 {
            return None;
        }
        Some(sink)
    }

    fn live(&self) -> bool {
        unsafe {
            IsWindow(self.hwnd) != 0
                && GetSystemMetrics(SM_REMOTESESSION) == 0
                && !GetForegroundWindow().is_null()
                && registered().is_some_and(|pair| pair.iter().all(|entry| owned(entry, self.hwnd)))
        }
    }
}

impl Drop for Sink {
    fn drop(&mut self) {
        if let Some(current) = registered() {
            for (entry, previous) in current.iter().zip(self.previous) {
                // Never overwrite a new owner after losing a registration.
                if owned(entry, self.hwnd) {
                    unsafe { RegisterRawInputDevices(&previous, 1, DEVICE_SIZE) };
                }
            }
        }
        unsafe { DestroyWindow(self.hwnd) };
    }
}

struct Gate {
    check: OwnedHandle,
    ready: OwnedHandle,
    closing: AtomicBool,
    latch: Arc<Latch>,
}

fn event() -> Result<OwnedHandle, &'static str> {
    let handle = unsafe { CreateEventW(null(), 0, 0, null()) };
    if handle.is_null() {
        return Err(UNAVAILABLE);
    }
    // SAFETY: CreateEventW returned a new, exclusively owned handle.
    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}

fn neutral(state: impl Fn(i32) -> i16) -> bool {
    // The high bit alone means currently held. Never save the key or state.
    (1..=254).all(|vk| state(vk) >= 0)
}

fn monitor(gate: &Gate) -> Option<()> {
    static ACTIVE: Mutex<()> = Mutex::new(());
    let _exclusive = ACTIVE.try_lock().ok()?;
    let sink = Sink::install()?;
    pump(gate, || {
        sink.live()
            .then(|| neutral(|vk| unsafe { GetAsyncKeyState(vk) }))
    })
}

// The message thread must explicitly acknowledge every pre-dispatch check.
// None is a lost guard, false means an input is already held.
fn pump(gate: &Gate, check: impl Fn() -> Option<bool>) -> Option<()> {
    let wake = gate.check.as_raw_handle();
    loop {
        let result = unsafe {
            MsgWaitForMultipleObjectsEx(1, &wake, INFINITE, QS_ALLINPUT, MWMO_INPUTAVAILABLE)
        };
        if gate.closing.load(Ordering::Acquire) {
            return Some(());
        }
        let checking = result == WAIT_OBJECT_0;
        if !checking && result != WAIT_OBJECT_0 + 1 {
            return None;
        }
        if checking && !check()? {
            gate.latch.trip();
            return Some(());
        }
        // Prioritize queued input over a dispatch check. A check must not
        // succeed just because its wake event preceded input in the queue.
        let filter = if checking { WM_INPUT } else { 0 };
        let mut message = MSG::default();
        if unsafe { PeekMessageW(&mut message, null_mut(), filter, filter, PM_REMOVE) } != 0 {
            match message.message {
                WM_INPUT => {
                    // No motion threshold, source filtering or injected exemption.
                    gate.latch.trip();
                    // Foreground Raw Input requires default cleanup.
                    if !message.hwnd.is_null() {
                        unsafe {
                            DefWindowProcW(message.hwnd, WM_INPUT, message.wParam, message.lParam)
                        };
                    }
                    return Some(());
                }
                WM_CLOSE | WM_QUIT => return None,
                _ => (),
            }
        }
        if checking && unsafe { SetEvent(gate.ready.as_raw_handle()) } == 0 {
            return None;
        }
    }
}

pub(super) struct Guard {
    gate: Arc<Gate>,
    worker: Option<JoinHandle<()>>,
}

impl Guard {
    pub(super) fn arm(latch: Arc<Latch>) -> Result<Self, &'static str> {
        // Conservatively reject input that arrived during thread creation,
        // before registration. Never use the clock to whitelist an event.
        let marker = || {
            let mut info = LASTINPUTINFO {
                cbSize: size_of::<LASTINPUTINFO>() as u32,
                dwTime: 0,
            };
            (unsafe { GetLastInputInfo(&mut info) } != 0).then_some(info.dwTime)
        };
        let before = marker().ok_or(UNAVAILABLE)?;
        let guard = Self::start(latch.clone(), monitor)?;
        if marker() != Some(before) {
            latch.trip();
            return Err(UNAVAILABLE);
        }
        Ok(guard)
    }

    #[cfg(test)]
    pub(super) fn simulated(latch: Arc<Latch>) -> Result<Self, &'static str> {
        Self::start(latch, |gate| pump(gate, || Some(true)))
    }

    fn start(
        latch: Arc<Latch>,
        run: impl FnOnce(&Gate) -> Option<()> + Send + 'static,
    ) -> Result<Self, &'static str> {
        let gate = Arc::new(Gate {
            check: event()?,
            ready: event()?,
            closing: AtomicBool::new(false),
            latch,
        });
        let observer = gate.clone();
        let worker = thread::Builder::new()
            .name("desktop-takeover".into())
            .spawn(move || {
                if run(&observer).is_none() {
                    observer.latch.fail();
                }
            })
            .map_err(|_| UNAVAILABLE)?;
        let guard = Self {
            gate,
            worker: Some(worker),
        };
        guard.healthy().then_some(guard).ok_or(UNAVAILABLE)
    }

    // The owner serializes checks. Require a fresh response from the actual
    // pump, including device ownership and pending input, before dispatch.
    pub(super) fn healthy(&self) -> bool {
        let Some(worker) = &self.worker else {
            return false;
        };
        let handles = [worker.as_raw_handle(), self.gate.ready.as_raw_handle()];
        let ready = unsafe {
            SetEvent(self.gate.check.as_raw_handle()) != 0
                && WaitForMultipleObjects(2, handles.as_ptr(), 0, 1000) == WAIT_OBJECT_0 + 1
        };
        if !ready {
            self.gate.latch.fail();
        }
        ready
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        self.gate.closing.store(true, Ordering::Release);
        unsafe { SetEvent(self.gate.check.as_raw_handle()) };
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{sync::atomic::AtomicUsize, time::Instant};
    use windows_sys::Win32::{
        System::Threading::{
            GetCurrentProcess, GetProcessHandleCount, GetThreadId, WaitForSingleObject,
        },
        UI::WindowsAndMessaging::{PM_NOREMOVE, PostThreadMessageW},
    };

    #[test]
    fn held_keys_and_buttons_block_but_past_clicks_do_not() {
        assert!(neutral(|_| 1));
        for held in [1, 2, 5, 6, 13, 32, 160, 254] {
            assert!(!neutral(|vk| if vk == held { i16::MIN } else { 0 }));
        }
    }

    #[test]
    fn native_registration_returns_to_prior_process_targets_without_reading_input() {
        let snapshot = || registered().unwrap().map(|e| (e.hwndTarget, e.dwFlags));
        let before = snapshot();
        let sink = Sink::install().expect("owned message-only window");
        assert!(registered().unwrap().iter().all(|e| owned(e, sink.hwnd)));
        assert!(!owned(&sink.previous[0], sink.hwnd));
        drop(sink);
        assert_eq!(snapshot(), before);
    }

    #[test]
    fn missing_or_lost_registration_refuses_dispatch_and_retires() {
        let latch = Arc::new(Latch::default());
        assert!(Guard::start(latch.clone(), |_| None).is_err());
        assert!(!latch.dispatch());

        let latch = Arc::new(Latch::default());
        let guard = Guard::start(latch.clone(), |gate| {
            let valid = AtomicBool::new(true);
            pump(gate, || {
                valid.swap(false, Ordering::Relaxed).then_some(true)
            })
        })
        .unwrap();
        assert!(!guard.healthy());
        assert!(!latch.dispatch());
        assert_eq!(latch.word.load(Ordering::Acquire), super::super::LOST);
    }

    fn handle_count() -> u32 {
        let mut count = 0;
        assert_ne!(
            unsafe { GetProcessHandleCount(GetCurrentProcess(), &mut count) },
            0
        );
        count
    }

    fn idle_sample() -> (u64, usize, u32) {
        use windows_sys::Win32::{
            Foundation::FILETIME,
            System::{
                ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS},
                Threading::GetProcessTimes,
            },
        };
        let cpu = || {
            let mut times = [FILETIME::default(); 4];
            let [created, exited, kernel, user] = &mut times;
            assert_ne!(
                unsafe { GetProcessTimes(GetCurrentProcess(), created, exited, kernel, user) },
                0
            );
            [*kernel, *user]
                .into_iter()
                .map(|t| (u64::from(t.dwHighDateTime) << 32) + u64::from(t.dwLowDateTime))
                .sum::<u64>()
        };
        let start = cpu();
        // Fixed measurement interval only, never used for synchronization.
        std::thread::sleep(std::time::Duration::from_millis(500));
        let used = cpu() - start;
        let mut stats = PROCESS_MEMORY_COUNTERS::default();
        assert_ne!(
            unsafe {
                K32GetProcessMemoryInfo(
                    GetCurrentProcess(),
                    &mut stats,
                    size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
                )
            },
            0
        );
        (used, stats.WorkingSetSize, handle_count())
    }

    #[test]
    fn synthetic_notifications_and_retirement_use_the_native_pump() {
        // Only a private thread queue. No device registration or OS input injection.
        let active = Arc::new(AtomicUsize::new(0));
        let start = || {
            let count = active.clone();
            Guard::start(Arc::new(Latch::default()), move |gate| {
                unsafe { PeekMessageW(&mut MSG::default(), null_mut(), 0, 0, PM_NOREMOVE) };
                count.fetch_add(1, Ordering::Relaxed);
                let result = pump(gate, || Some(true));
                count.fetch_sub(1, Ordering::Relaxed);
                result
            })
            .unwrap()
        };
        drop(start());
        if crate::agent::benchmark_enabled() {
            for _ in 0..3 {
                let idle = idle_sample();
                let guard = start();
                let armed = idle_sample();
                drop(guard);
                eprintln!(
                    "Idle/armed process (100ns CPU over 500ms, RSS bytes, handles): {idle:?} / {armed:?}"
                );
            }
        }
        let before = handle_count();
        let mut armed = Vec::new();
        let mut us = Vec::new();
        for _ in 0..12 {
            let guard = start();
            assert_eq!(active.load(Ordering::Relaxed), 1);
            assert!(guard.healthy());
            assert!(!guard.gate.latch.stopped());
            armed.push(handle_count());
            let worker = guard.worker.as_ref().unwrap().as_raw_handle();
            let id = unsafe { GetThreadId(worker) };
            let now = Instant::now();
            assert_ne!(unsafe { PostThreadMessageW(id, WM_INPUT, 0, 0) }, 0);
            assert_eq!(unsafe { WaitForSingleObject(worker, 2_000) }, WAIT_OBJECT_0);
            us.push(now.elapsed().as_micros());
            assert!(!guard.gate.latch.dispatch());
            assert!(!guard.healthy());
            assert_eq!(
                guard.gate.latch.word.load(Ordering::Acquire),
                super::super::TAKEN
            );
            drop(guard);
            assert_eq!(active.load(Ordering::Relaxed), 0);
        }
        eprintln!(
            "Synthetic queue post to pump exit (us) {us:?}; process handles {before} -> {armed:?} -> {}",
            handle_count()
        );
    }
}
