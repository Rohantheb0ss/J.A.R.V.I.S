//! One foreground GUI turn. Only the local approval handler can arm the
//! detector. The native thread wins or loses dispatch against the same word.
#[cfg(test)]
mod tests;
mod windows;

use super::{Event, View};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
};
use tokio::sync::Notify;

const TAKEN: usize = 1;
const LOST: usize = 2;
const CANCELLED: usize = 3;
const MASK: usize = 3;
const STEP: usize = 4;

#[derive(Default)]
struct Latch {
    word: AtomicUsize,
    notify: Arc<Notify>,
}

impl Latch {
    fn stop(&self, reason: usize) {
        if self
            .word
            .try_update(Ordering::AcqRel, Ordering::Acquire, |v| {
                (v & MASK == 0).then_some(v | reason)
            })
            .is_ok()
        {
            self.notify.notify_one();
        }
    }
    fn trip(&self) {
        self.stop(TAKEN);
    }
    fn fail(&self) {
        self.stop(LOST);
    }
    fn stopped(&self) -> bool {
        self.word.load(Ordering::Acquire) & MASK != 0
    }
    fn count(&self) -> usize {
        self.word.load(Ordering::Acquire) / STEP
    }

    fn dispatch(&self) -> bool {
        self.word
            .try_update(Ordering::AcqRel, Ordering::Acquire, |v| {
                (v & MASK == 0).then_some(v + STEP)
            })
            .is_ok()
    }
}

#[derive(Default)]
struct Progress {
    requested: bool,
    denied: bool,
    verified: usize,
    last: Option<&'static str>,
    outstanding: String,
}

pub(crate) struct Control {
    latch: Arc<Latch>,
    guard: Mutex<Option<windows::Guard>>,
    progress: Mutex<Progress>,
    #[cfg(test)]
    simulated: std::sync::atomic::AtomicBool,
}

pub(super) fn status(view: &View, state: &'static str, message: impl Into<String>) {
    view(Event::DesktopStatus {
        state,
        message: message.into(),
    });
}

impl Control {
    pub(crate) fn new(notify: Arc<Notify>) -> Self {
        Self {
            latch: Arc::new(Latch {
                notify,
                ..Default::default()
            }),
            guard: Mutex::default(),
            progress: Mutex::default(),
            #[cfg(test)]
            simulated: Default::default(),
        }
    }

    #[cfg(test)]
    pub(crate) fn simulate_input(&self) {
        self.simulated.store(true, Ordering::Release);
    }

    pub(super) async fn wait_for_stop(&self) {
        self.latch.notify.notified().await;
    }

    pub(crate) fn waiting(&self) -> bool {
        // A new broker ticket means no commands from the previous ticket
        // are still allowed. Let the owner use the next approval normally.
        if let Some(previous) = self.guard.lock().unwrap().take() {
            // Drain any input already queued before switching to the next dialog.
            previous.healthy();
        }
        self.progress.lock().unwrap().requested = true;
        !self.latch.stopped()
    }

    pub(crate) fn arm(&self) -> bool {
        if self.latch.stopped() {
            return false;
        }
        let arm = windows::Guard::arm;
        #[cfg(test)]
        let arm = if self.simulated.load(Ordering::Acquire) {
            windows::Guard::simulated
        } else {
            arm
        };
        let Ok(guard) = arm(self.latch.clone()) else {
            self.latch.fail();
            return false;
        };
        *self.guard.lock().unwrap() = Some(guard);
        !self.latch.stopped()
    }

    pub(crate) fn armed(&self) -> bool {
        !self.latch.stopped()
            && self
                .guard
                .lock()
                .unwrap()
                .as_ref()
                .is_some_and(windows::Guard::healthy)
            && !self.latch.stopped()
    }

    pub(crate) fn dispatch(&self, valid: impl FnOnce() -> bool) -> bool {
        if !self.armed() {
            self.latch.fail();
            return false;
        }
        valid() && self.latch.dispatch()
    }

    pub(crate) fn verified(&self, op: &'static str) {
        let mut progress = self.progress.lock().unwrap();
        progress.verified = self.latch.count();
        progress.last = Some(op);
        progress.outstanding.clear();
    }

    pub(crate) fn progress(&self, detail: &str) {
        self.progress.lock().unwrap().outstanding = detail.to_owned();
    }

    pub(super) fn interrupted(&self) -> bool {
        self.latch.stopped() && self.progress.lock().unwrap().requested
    }

    pub(crate) fn cancel(&self) {
        self.latch.stop(CANCELLED);
    }

    pub(super) fn denied(&self) {
        self.progress.lock().unwrap().denied = true;
    }

    pub(super) fn report(&self, view: &View, retiring: bool) {
        let progress = self.progress.lock().unwrap();
        if !progress.requested {
            return;
        }
        let count = self.latch.count();
        let (state, reason) = match self.latch.word.load(Ordering::Acquire) & MASK {
            TAKEN => ("paused", "No automatic resume."),
            LOST => (
                "blocked",
                "Takeover protection unavailable. Release held keys and buttons before a fresh request.",
            ),
            CANCELLED => ("cancelled", "Stopped."),
            _ if progress.denied => ("denied", "Permission denied or expired."),
            _ if count > progress.verified => ("uncertain", "Check the app before trying again."),
            _ if count > 0 && !progress.outstanding.is_empty() => (
                "uncertain",
                "Only the steps covered by readback are confirmed.",
            ),
            _ if count > 0 => ("verified", "Readback confirmed."),
            _ => ("available", "No changes dispatched."),
        };
        let mut detail = reason.to_owned();
        if let Some(last) = progress.last {
            detail.push_str(&format!(
                " {} commands covered by readback (last: {last}).",
                progress.verified
            ));
        }
        if count > progress.verified {
            detail.push_str(&format!(
                " {} dispatched without confirmed effect. No replay.",
                count - progress.verified
            ));
        } else if count == 0 && state != "available" {
            detail.push_str(" No actions dispatched.");
        }
        if !progress.outstanding.is_empty() {
            detail.push(' ');
            detail.push_str(&progress.outstanding);
        }
        if retiring {
            detail.push_str(" Waiting for the current operation to retire.");
        }
        status(view, state, detail);
    }

    pub(super) fn finish(&self, view: &View) {
        self.guard.lock().unwrap().take();
        self.report(view, false);
    }
}
