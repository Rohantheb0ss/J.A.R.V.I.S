//! One window-owned Gemini microphone draft. Audio and transcript never enter the event feed.
use super::*;
use crate::voice::{Control, GeminiKey};
use tokio::sync::oneshot;

const BUSY: &str = "Finish the active request or recording first.";
const STOPPED: &str = "Dictation cancelled.";
struct Owner {
    label: String,
    id: String,
    send: mpsc::Sender<Control>,
    ready: Option<oneshot::Sender<()>>,
    finished: bool,
}
#[derive(Default)]
pub(super) struct Mic(std::sync::Mutex<Option<Owner>>);
impl Mic {
    pub(super) fn busy(&self) -> bool {
        self.0.lock().unwrap().is_some()
    }
    fn ready(&self, label: &str, id: &str) -> bool {
        self.0
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|o| o.label == label && o.id == id && o.ready.is_none())
    }
    pub(super) fn cancel(&self, label: &str) {
        let mut current = self.0.lock().unwrap();
        if current.as_ref().is_some_and(|o| o.label == label) {
            current.take();
        }
    }
    fn signal(&self, label: &str, id: &str, finish: bool) -> Result<(), &'static str> {
        let mut current = self.0.lock().unwrap();
        let owner = current
            .as_mut()
            .filter(|o| o.label == label && o.id == id)
            .ok_or(STOPPED)?;
        if finish {
            if owner.ready.is_some() || owner.finished {
                return Err(STOPPED);
            }
            owner.send.try_send(Control::Talk).map_err(|_| STOPPED)?;
            owner.finished = true;
        } else {
            current.take();
        }
        Ok(())
    }
}
pub(in crate::desktop) struct Request {
    window: WebviewWindow,
    id: String,
    commands: mpsc::Receiver<Control>,
    ready: oneshot::Receiver<()>,
    reply: oneshot::Sender<Result<String, String>>,
}

impl Request {
    pub(in crate::desktop) fn allowed(&self, guiding: bool) -> bool {
        if board::is_pilot(&self.window) {
            return self.window.is_focused().unwrap_or(false)
                && self.window.state::<pilot::Pilot>().can_dictate();
        }
        self.window.label() == if guiding { "ink" } else { "quick" }
    }
    pub(in crate::desktop) fn reject(self) {
        let _ = self.reply.send(Err(BUSY.into()));
    }
    pub(in crate::desktop) async fn run(mut self, key: Option<Arc<GeminiKey>>) {
        use crate::error::Error;
        let label = self.window.label();
        // Different event names keep provisional speech out of the Quick Ask webview.
        let event = if label == "quick" {
            "quick-dictation-state"
        } else {
            "dictation-state"
        };
        if self.commands.is_closed() || !self.window.is_visible().unwrap_or(false) {
            return;
        }
        if self
            .window
            .emit_to(
                label,
                event,
                serde_json::json!({"id":self.id,"state":"connecting"}),
            )
            .is_err()
        {
            return;
        }
        if !matches!(
            tokio::time::timeout(std::time::Duration::from_secs(5), self.ready).await,
            Ok(Ok(()))
        ) || self.commands.is_closed()
            || !self.window.is_visible().unwrap_or(false)
        {
            return;
        }
        let pilot = board::is_pilot(&self.window);
        if pilot && !self.window.is_focused().unwrap_or(false) {
            return;
        }
        let result = crate::voice::dictate(
            &mut self.commands,
            key.as_deref(),
            |state, level| {
                if level.is_some() && !pilot {
                    return;
                }
                let _ = self.window.emit_to(
                    label,
                    event,
                    serde_json::json!({"id":self.id,"state":state,"level":level}),
                );
            },
            |text| {
                // The ink label is reused. Only the current Pilot host may see partial speech.
                if pilot
                    && board::is_pilot(&self.window)
                    && self.window.is_visible().unwrap_or(false)
                    && self.window.is_focused().unwrap_or(false)
                    && self.window.state::<Mic>().ready(label, &self.id)
                {
                    let _ = self.window.emit_to(
                        label,
                        event,
                        serde_json::json!({"id":self.id,"state":"partial","text":text}),
                    );
                }
            },
        )
        .await
        .map_err(|error| match error {
            Error::Setup(message) => message,
            Error::Turn(message) => message.into(),
            Error::Cancelled => STOPPED.into(),
            _ => "Gemini Live unavailable. Check Settings and microphone access.".into(),
        });
        if !self.commands.is_closed() {
            let _ = self.reply.send(result);
        }
    }
}

#[tauri::command]
pub(super) async fn dictate(window: WebviewWindow, id: String) -> Result<String, String> {
    if !matches!(window.label(), "ink" | "quick")
        || id.len() != 36
        || !id.bytes().all(|c| c.is_ascii_hexdigit() || c == b'-')
        || !window.is_visible().unwrap_or(false)
    {
        return Err(STOPPED.into());
    }
    let (send, commands) = mpsc::channel(1);
    let (reply, rx) = oneshot::channel();
    let mic = window.state::<Mic>();
    {
        let mut current = mic.0.lock().unwrap();
        if current.is_some() {
            return Err(BUSY.into());
        }
        let (confirm, ready) = oneshot::channel();
        let request = Request {
            window: window.clone(),
            id: id.clone(),
            commands,
            reply,
            ready,
        };
        window
            .state::<Link>()
            .0
            .try_send(Input::Dictate(Box::new(request)))
            .map_err(|_| BUSY)?;
        *current = Some(Owner {
            label: window.label().into(),
            id: id.clone(),
            send,
            ready: Some(confirm),
            finished: false,
        });
    }
    let result = rx.await.map_err(|_| STOPPED);
    mic.signal(window.label(), &id, false)?;
    result?
}

#[tauri::command]
pub(super) fn dictation_ready(window: WebviewWindow, id: String) -> Result<(), &'static str> {
    window
        .state::<Mic>()
        .0
        .lock()
        .unwrap()
        .as_mut()
        .filter(|o| o.label == window.label() && o.id == id)
        .and_then(|o| o.ready.take())
        .ok_or(STOPPED)?
        .send(())
        .map_err(|_| STOPPED)
}

#[tauri::command]
pub(super) fn dictation_control(
    window: WebviewWindow,
    id: String,
    finish: bool,
) -> Result<(), &'static str> {
    window.state::<Mic>().signal(window.label(), &id, finish)
}

#[test]
fn dictation_requires_matching_window_and_session_and_retires_on_hide() {
    let (send, mut rx) = mpsc::channel(1);
    let mic = Mic(std::sync::Mutex::new(Some(Owner {
        label: "quick".into(),
        id: "one".into(),
        send,
        ready: None,
        finished: false,
    })));
    assert!(!mic.ready("ink", "one"));
    assert!(!mic.ready("quick", "two"));
    assert!(mic.ready("quick", "one"));
    assert!(mic.signal("ink", "one", true).is_err());
    assert!(mic.signal("quick", "two", false).is_err());
    mic.cancel("ink");
    assert!(rx.try_recv().is_err());
    mic.signal("quick", "one", true).unwrap();
    assert!(matches!(rx.try_recv(), Ok(Control::Talk)));
    assert!(mic.signal("quick", "one", true).is_err());
    mic.cancel("quick");
    assert!(!mic.ready("quick", "one"));
    assert!(rx.is_closed());
    assert!(mic.signal("quick", "one", true).is_err());
}
