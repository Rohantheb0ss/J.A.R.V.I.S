//! Session-owned capabilities and local approval receipts.
mod daily;
#[cfg(feature = "desktop")]
pub(crate) use daily::timestamp;
mod workspace;
pub(crate) use daily::{calendar, local, ticks, wall_candidates, wall_instant};
pub(crate) use workspace::{WorkspaceAccess, WorkspaceScope};

use crate::{agent::FileGrants, task::TaskId};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{HashSet, VecDeque},
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tokio::sync::{oneshot, watch};
use windows_sys::Win32::Security::Cryptography::{
    BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom,
};

const MAX_GRANTS: usize = 16;
const MAX_AUDIT: usize = 64;
const MAX_TASK_REQUESTS: usize = 8;
pub(crate) const REQUEST_SECONDS: u64 = 120;

pub(crate) fn next_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

fn approval_code() -> Option<u64> {
    static SERIAL: AtomicU64 = AtomicU64::new(1);
    let serial = SERIAL.fetch_add(1, Ordering::Relaxed);
    if serial > 99_999 {
        return None;
    }
    let bytes = random::<4>()?;
    Some(serial * 1_000_000 + u64::from(u32::from_ne_bytes(bytes)) % 1_000_000)
}

pub(crate) fn random<const N: usize>() -> Option<[u8; N]> {
    let mut bytes = [0; N];
    let status = unsafe {
        BCryptGenRandom(
            std::ptr::null_mut(),
            bytes.as_mut_ptr(),
            bytes.len() as u32,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    (status >= 0).then_some(bytes)
}

#[derive(Clone)]
pub(crate) struct ApprovalNotice {
    pub(crate) code: u64,
    pub(crate) summary: String,
    pub(crate) permission: Option<PermissionPrompt>,
    pub(crate) valid_seconds: u64,
    pub(crate) multiline: bool,
}

pub(crate) struct ApprovalGate {
    pending: Mutex<Option<Pending>>,
    notices: watch::Sender<Option<ApprovalNotice>>,
    requests: AtomicU64,
    confirmations: AtomicU64,
    wait_ms: AtomicU64,
}

struct Pending {
    code: u64,
    expires: Instant,
    decision: oneshot::Sender<bool>,
}

pub(crate) struct Ticket {
    gate: Arc<ApprovalGate>,
    pub(crate) code: u64,
    expires: Instant,
    decision: oneshot::Receiver<bool>,
    started: Option<Instant>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Decision {
    Approved,
    Denied,
    Expired,
    Cancelled,
}

impl Default for ApprovalGate {
    fn default() -> Self {
        Self {
            pending: Mutex::default(),
            notices: watch::channel(None).0,
            requests: AtomicU64::new(0),
            confirmations: AtomicU64::new(0),
            wait_ms: AtomicU64::new(0),
        }
    }
}

impl ApprovalGate {
    pub(crate) fn metrics(&self) -> [u64; 3] {
        [&self.requests, &self.confirmations, &self.wait_ms]
            .map(|value| value.load(Ordering::Relaxed))
    }

    pub(crate) fn notices(&self) -> watch::Receiver<Option<ApprovalNotice>> {
        self.notices.subscribe()
    }

    pub(crate) fn begin(
        self: &Arc<Self>,
        summary: String,
        permission: Option<PermissionPrompt>,
        ttl: Duration,
    ) -> Option<Ticket> {
        self.begin_with_layout(summary, permission, ttl, false)
    }

    fn begin_with_layout(
        self: &Arc<Self>,
        summary: String,
        permission: Option<PermissionPrompt>,
        ttl: Duration,
        multiline: bool,
    ) -> Option<Ticket> {
        let mut pending = self.pending.lock().unwrap();
        if pending.is_some() {
            return None;
        }
        let code = approval_code()?;
        let started = Instant::now();
        let expires = started + ttl;
        let (send, decision) = oneshot::channel();
        *pending = Some(Pending {
            code,
            expires,
            decision: send,
        });
        if permission.is_some() {
            &self.requests
        } else {
            &self.confirmations
        }
        .fetch_add(1, Ordering::Relaxed);
        self.notices.send_replace(Some(ApprovalNotice {
            code,
            summary,
            permission,
            valid_seconds: ttl.as_secs(),
            multiline,
        }));
        Some(Ticket {
            gate: self.clone(),
            code,
            expires,
            decision,
            started: Some(started),
        })
    }

    pub(crate) fn decide(&self, code: u64, allow: bool) -> bool {
        let mut pending = self.pending.lock().unwrap();
        if pending
            .as_ref()
            .is_none_or(|p| p.code != code || Instant::now() >= p.expires)
        {
            return false;
        }
        let decision = pending.take().expect("matched approval").decision;
        self.notices.send_replace(None);
        decision.send(allow).is_ok()
    }

    fn invalidate(&self, code: u64) {
        let mut pending = self.pending.lock().unwrap();
        if pending.as_ref().is_some_and(|p| p.code == code) {
            *pending = None;
            self.notices.send_replace(None);
        }
    }
}

impl Ticket {
    fn stop_timer(&mut self) {
        if let Some(started) = self.started.take() {
            self.gate
                .wait_ms
                .fetch_add(started.elapsed().as_millis() as u64, Ordering::Relaxed);
        }
    }

    pub(crate) fn try_decision(&mut self) -> Option<Decision> {
        let result = match self.decision.try_recv() {
            Ok(true) => Some(Decision::Approved),
            Ok(false) => Some(Decision::Denied),
            Err(oneshot::error::TryRecvError::Closed) => Some(Decision::Cancelled),
            Err(oneshot::error::TryRecvError::Empty) if Instant::now() >= self.expires => {
                Some(Decision::Expired)
            }
            Err(oneshot::error::TryRecvError::Empty) => None,
        };
        if result.is_some() {
            self.stop_timer();
        }
        result
    }

    async fn wait(&mut self) -> Decision {
        if let Some(decision) = self.try_decision() {
            return decision;
        }
        let decision = tokio::select! {
            biased;
            answer = &mut self.decision => match answer {
                Ok(true) => Decision::Approved,
                Ok(false) => Decision::Denied,
                Err(_) => Decision::Cancelled,
            },
            _ = tokio::time::sleep_until(self.expires.into()) => Decision::Expired,
        };
        self.stop_timer();
        decision
    }
}

impl Drop for Ticket {
    fn drop(&mut self) {
        self.stop_timer();
        self.gate.invalidate(self.code);
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Capability {
    StorageAnalysis,
    StorageSearch,
    RecycleBinRead,
    FilesystemMetadata,
    FilesystemContent,
    DocumentContent,
    FileCreate,
    DirectoryCreate,
    FileModify,
    FileCopy,
    FileMove,
    FileRecycle,
    FilePermanentDelete,
    BrowserSession,
    BrowserNavigation,
    BrowserInspect,
    BrowserResearch,
    BrowserTabs,
    BrowserFixture,
    ChromeTabs,
    ChromeRead,
    ChromeNavigate,
    VisualFixture,
    VisualInspect,
    VisualReadText,
    VisualCapture,
    VisualInteract,
    ApplicationUi,
}

impl Capability {
    fn file(self) -> bool {
        !self.browser()
            && !self.visual()
            && !matches!(
                self,
                Self::DocumentContent
                    | Self::ApplicationUi
                    | Self::StorageAnalysis
                    | Self::StorageSearch
                    | Self::RecycleBinRead
            )
    }

    pub(crate) const FILE_CHANGES: [Self; 7] = [
        Self::FileCreate,
        Self::DirectoryCreate,
        Self::FileModify,
        Self::FileCopy,
        Self::FileMove,
        Self::FileRecycle,
        Self::FilePermanentDelete,
    ];
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::FilesystemMetadata => "List names and inspect filesystem metadata",
            Self::StorageAnalysis => "Analyze storage metadata once",
            Self::StorageSearch => "Search storage metadata once",
            Self::RecycleBinRead => "Read Windows Recycle Bin metadata once",
            Self::FilesystemContent => "Read bounded text file contents",
            Self::DocumentContent => "Extract and share selected document content with ChatGPT",
            Self::FileCreate => "Create new files",
            Self::DirectoryCreate => "Create new directories",
            Self::FileModify => "Append text to existing files",
            Self::FileCopy => "Copy files locally from this scope",
            Self::FileMove => "Move or rename files within explicitly approved scopes",
            Self::FileRecycle => "Move files and directories to the Recycle Bin",
            Self::FilePermanentDelete => "Allow separately confirmed permanent deletion",
            Self::BrowserSession => "Start an isolated Chrome session",
            Self::BrowserNavigation => "Open public pages from the approved origin",
            Self::BrowserInspect => "Inspect visible content from the approved origin",
            Self::BrowserResearch => {
                "Start isolated Chrome, open the approved public origin, and read visible content"
            }
            Self::BrowserTabs => "Manage tabs in the isolated Chrome session",
            Self::BrowserFixture => "Interact with fields in the disposable browser fixture",
            Self::ChromeTabs => "List ordinary HTTPS tabs in paired Chrome",
            Self::ChromeRead => "Read visible page data in this tab and origin",
            Self::ChromeNavigate => "Switch to or scroll this tab on this origin",
            Self::VisualFixture => "Open the disposable J.A.R.V.I.S. practice window",
            Self::VisualInspect => "Inspect visible controls in the owned practice window",
            Self::VisualReadText => "Read visible fixture field values and send them to ChatGPT",
            Self::VisualCapture => "Capture the practice window client area locally",
            Self::VisualInteract => "Operate supported controls in the owned practice window",
            Self::ApplicationUi => {
                "Read selected application control metadata and share it with ChatGPT"
            }
        }
    }

    pub(crate) fn mutation(self) -> bool {
        Self::FILE_CHANGES.contains(&self)
    }

    pub(crate) fn browser(self) -> bool {
        matches!(
            self,
            Self::BrowserSession
                | Self::BrowserNavigation
                | Self::BrowserInspect
                | Self::BrowserResearch
                | Self::BrowserTabs
                | Self::BrowserFixture
                | Self::ChromeTabs
                | Self::ChromeRead
                | Self::ChromeNavigate
        )
    }
}

impl Capability {
    pub(crate) fn visual(self) -> bool {
        matches!(
            self,
            Self::VisualFixture
                | Self::VisualInspect
                | Self::VisualReadText
                | Self::VisualCapture
                | Self::VisualInteract
        )
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Lifetime {
    Task,
    Temporary,
    Session,
    Today,
    Trusted,
}

#[derive(Clone)]
pub(crate) struct PermissionPrompt {
    pub(crate) task: TaskId,
    pub(crate) capability: Capability,
    pub(crate) path: PathBuf,
    pub(crate) directory: bool,
    pub(crate) lifetime: Lifetime,
    pub(crate) seconds: Option<u64>,
    pub(crate) purpose: String,
    pub(crate) related: Vec<Capability>,
    pub(crate) midnight: Option<String>,
    pub(crate) routine: bool,
}

#[derive(Clone)]
pub(crate) struct Proposal {
    pub(crate) capability: Capability,
    pub(crate) path: PathBuf,
    pub(crate) label: String,
    pub(crate) directory: bool,
    pub(crate) lifetime: Lifetime,
    pub(crate) seconds: Option<u64>,
    pub(crate) purpose: String,
}

impl Proposal {
    pub(crate) fn valid_duration(&self) -> bool {
        match self.lifetime {
            Lifetime::Temporary => self
                .seconds
                .is_some_and(|value| (5..=1800).contains(&value)),
            Lifetime::Task | Lifetime::Session => self.seconds.is_none(),
            Lifetime::Today => self.seconds.is_none() && self.capability.file(),
            Lifetime::Trusted => self.seconds.is_none() && self.directory,
        }
    }
}

#[derive(Clone)]
pub(crate) struct Lease {
    revoked: Arc<AtomicBool>,
    expires: Option<Instant>,
    daily: Option<daily::Clock>,
}

impl Lease {
    pub(crate) fn is_daily(&self) -> bool {
        self.daily.is_some()
    }
    #[cfg(test)]
    pub(crate) fn fixture() -> Self {
        Self {
            revoked: Arc::default(),
            expires: None,
            daily: None,
        }
    }

    #[cfg(test)]
    pub(crate) fn fixture_daily() -> Self {
        let now = unix_seconds();
        daily_lease(now, now + 3600)
    }

    pub(crate) fn loss(&self) -> Option<&'static str> {
        if self.revoked.load(Ordering::Acquire) {
            Some("revoked")
        } else if self.expires.is_some_and(|at| Instant::now() >= at)
            || self.daily.as_ref().is_some_and(daily::Clock::expired)
        {
            Some("expired")
        } else {
            None
        }
    }

    pub(crate) fn revoke(&self) {
        self.revoked.store(true, Ordering::Release);
    }
}

#[derive(Clone)]
pub(crate) struct Access {
    pub(crate) files: FileGrants,
    pub(crate) lease: Lease,
    pub(crate) routine: bool,
}

struct Grant {
    id: String,
    task: TaskId,
    proposal: Proposal,
    access: Access,
    created: u64,
    daily: Option<daily::Record>,
}

#[derive(Serialize)]
struct Audit {
    task: String,
    event: &'static str,
    capability: Capability,
    grant: Option<String>,
    unix_seconds: u64,
}

struct PendingRequest {
    code: u64,
    lease: Lease,
    dependencies: Vec<Lease>,
    midnight: Option<u64>,
    web: bool,
    google: bool,
    application_ui: bool,
    #[cfg(feature = "desktop")]
    ui_action: bool,
}

enum Foreground<'a> {
    Web,
    Google,
    Ui {
        window: &'a str,
        grant: &'a str,
        purpose: UiPurpose,
    },
}

#[derive(Clone, Copy)]
pub(crate) enum UiPurpose {
    Control,
    Capture,
    Transmit,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum WorkScope {
    #[default]
    Standard,
    PairedWorker,
    PairedVoice,
}

#[derive(Default)]
struct State {
    enabled: bool,
    mutations: bool,
    recycle_bin: bool,
    browser: bool,
    gui_folders: bool,
    // Set only by the serialized queue for a typed local worker, never a browser agent.
    work: WorkScope,
    chrome: Option<Arc<crate::agent::browser::live::Connection>>,
    guiding: bool,
    #[cfg(feature = "desktop")]
    gui: Option<Arc<crate::desktop::takeover::Control>>,
    visual: bool,
    application_ui: bool,
    ui_control: bool,
    window_vision: bool,
    application_ui_epoch: u64,
    web: bool,
    web_epoch: u64,
    google_writes: bool,
    google: bool,
    google_epoch: u64,
    workspace: workspace::Policies,
    closed: bool,
    active: Option<TaskId>,
    pending: Option<PendingRequest>,
    requested: HashSet<(Capability, String)>,
    grants: Vec<Grant>,
    audit: VecDeque<Audit>,
    daily: Option<daily::Store>,
    daily_error: bool,
}

#[derive(Clone, Default)]
pub(crate) struct Permissions {
    state: Arc<Mutex<State>>,
    approvals: Arc<ApprovalGate>,
    // The isolated Workspace view is valid only for this Chrome pairing.
    workspace_peer: Option<std::sync::Weak<crate::agent::browser::live::Connection>>,
    browser: Arc<Mutex<crate::agent::browser::Session>>,
    visual: Arc<Mutex<crate::agent::visual::Session>>,
}

// The read-only guide must explicitly yield to a single local action review.
// Dropping the review invalidates its ticket even on cancellation.
#[cfg(feature = "desktop")]
pub(crate) struct ControlReview<'a>(&'a Permissions);

#[cfg(feature = "desktop")]
impl Drop for ControlReview<'_> {
    fn drop(&mut self) {
        self.0.cancel_ui_turn();
        let mut state = self.0.state.lock().unwrap();
        state.ui_control = false;
        if let Some(control) = state.gui.take() {
            control.cancel();
        }
    }
}

pub(crate) struct Request {
    manager: Permissions,
    task: TaskId,
    proposal: Proposal,
    ticket: Ticket,
    validation_lease: Lease,
    related: Vec<Capability>,
    midnight: Option<u64>,
    routine: bool,
    approved: bool,
    complete: bool,
}

impl State {
    fn available(&self, capability: Capability) -> bool {
        // A main-chat turn can request UI inspection independently of file access.
        #[cfg(feature = "desktop")]
        if capability == Capability::ApplicationUi && self.gui.is_some() && !self.guiding {
            return !self.closed
                && self.application_ui
                && self.active.is_none()
                && !self.web
                && (!self.browser || self.chrome.as_ref().is_some_and(|c| c.active()))
                && !self.visual;
        }
        #[cfg(feature = "desktop")]
        if self.gui.is_some() && self.active.is_none() && capability.browser() {
            return false;
        }
        if self.work == WorkScope::PairedVoice {
            return false;
        }
        if self.work == WorkScope::PairedWorker {
            return capability == Capability::FilesystemMetadata
                && self.gui_folders
                && !self.closed
                && self.enabled
                && self.chrome.as_ref().is_some_and(|c| c.active());
        }
        // Keep the paired transport alive, but never combine its tools with a guide.
        if self.guiding {
            return self.enabled
                && !self.closed
                && self.application_ui
                && capability == Capability::ApplicationUi
                && (!self.browser || self.chrome.as_ref().is_some_and(|c| c.active()));
        }
        self.enabled
            && !self.closed
            && capability.browser() == self.browser
            && capability.visual() == self.visual
            && (capability != Capability::ApplicationUi || self.application_ui)
            && (capability != Capability::RecycleBinRead || self.recycle_bin)
            && (!capability.mutation() || self.mutations)
    }

    fn owns(&self, task: &TaskId) -> bool {
        if task == &TaskId::local_access() {
            self.active.is_none() && !self.closed
        } else {
            self.active.as_ref() == Some(task)
        }
    }

    fn persist(&mut self) -> bool {
        let Some(store) = self.daily.as_mut() else {
            return false;
        };
        let records: Vec<_> = self
            .grants
            .iter()
            .filter_map(|grant| grant.daily.clone())
            .collect();
        if store.save(&records, unix_seconds()).is_ok() {
            return true;
        }
        self.daily_error = true;
        // If we could not create the invalidation marker, deleting the snapshot is still safe.
        let _ = store.clear_snapshot();
        self.daily = None;
        self.grants.retain(|grant| {
            if grant.daily.is_some() {
                grant.access.lease.revoke();
                false
            } else {
                true
            }
        });
        false
    }

    fn matches_request(&self, code: u64) -> bool {
        self.pending
            .as_ref()
            .is_some_and(|pending| pending.code == code)
    }

    fn record(
        &mut self,
        task: &TaskId,
        event: &'static str,
        capability: Capability,
        grant: Option<String>,
    ) {
        if self.audit.len() == MAX_AUDIT {
            self.audit.pop_front();
        }
        self.audit.push_back(Audit {
            task: task.to_string(),
            event,
            capability,
            grant,
            unix_seconds: unix_seconds(),
        });
    }

    fn expire(&mut self) {
        let mut daily_changed = false;
        let mut grants = std::mem::take(&mut self.grants);
        grants.retain(|grant| {
            if grant.access.lease.loss() == Some("expired") {
                daily_changed |= grant.daily.is_some();
                self.record(
                    &grant.task,
                    "expired",
                    grant.proposal.capability,
                    Some(grant.id.clone()),
                );
                false
            } else {
                true
            }
        });
        self.grants = grants;
        if daily_changed {
            self.persist();
        }
    }
}

fn unix_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

impl Permissions {
    pub(crate) fn enable_web(&self) {
        let mut state = self.state.lock().unwrap();
        if state.enabled && !state.closed {
            state.web = true;
        }
    }

    pub(crate) fn web_enabled(&self) -> bool {
        let state = self.state.lock().unwrap();
        state.web && !state.closed
    }

    pub(crate) fn web_epoch(&self) -> Option<u64> {
        let state = self.state.lock().unwrap();
        (state.web && self.foreground_available(&state)).then_some(state.web_epoch)
    }

    pub(crate) fn enable_google(&self) {
        let mut state = self.state.lock().unwrap();
        if state.enabled && !state.closed {
            state.google = true;
        }
    }

    pub(crate) fn enable_google_writes(&self) {
        let mut state = self.state.lock().unwrap();
        if state.google && !state.closed {
            state.google_writes = true;
        }
    }
    pub(crate) fn google_writes(&self) -> bool {
        let state = self.state.lock().unwrap();
        state.google && state.google_writes && !state.closed
    }
    #[cfg(feature = "desktop")]
    pub(crate) fn for_workspace(&self) -> Self {
        Self {
            workspace_peer: self.chrome().as_ref().map(Arc::downgrade),
            ..self.clone()
        }
    }

    pub(crate) fn paired_workspace(&self) -> bool {
        self.workspace_peer.is_some()
    }

    fn google_available(&self, state: &State) -> bool {
        state.google && self.foreground_available(state)
    }

    // Isolated foreground requests stay bound to the original paired connection.
    fn foreground_available(&self, state: &State) -> bool {
        if state.closed {
            return false;
        }
        match &self.workspace_peer {
            None => !state.browser,
            Some(peer) => {
                state.browser
                    && !state.guiding
                    && state.active.is_none()
                    && state
                        .chrome
                        .as_ref()
                        .is_some_and(|pipe| peer.ptr_eq(&Arc::downgrade(pipe)) && pipe.active())
            }
        }
    }

    pub(crate) fn google_epoch(&self) -> Option<u64> {
        let state = self.state.lock().unwrap();
        self.google_available(&state).then_some(state.google_epoch)
    }

    pub(crate) fn owns_google_turn(&self, epoch: u64) -> bool {
        let state = self.state.lock().unwrap();
        self.google_available(&state)
            && state.google_epoch == epoch
            && state.owns(&TaskId::local_access())
    }

    pub(crate) fn google_pending(&self, code: u64) -> bool {
        let state = self.state.lock().unwrap();
        state.pending.as_ref().is_some_and(|pending| {
            pending.google && pending.code == code && pending.lease.loss().is_none()
        })
    }

    #[cfg(feature = "desktop")]
    pub(crate) fn desktop_web(&self, enabled: bool, keep_enabled: bool) -> bool {
        let mut state = self.state.lock().unwrap();
        if enabled
            && (state.closed
                || state.active.is_some()
                || state.pending.is_some()
                || (state.browser && !state.chrome.as_ref().is_some_and(|pipe| pipe.active()))
                || state.application_ui
                || state.visual
                || state.mutations
                || state.guiding)
        {
            return false;
        }
        if state.web != enabled {
            state.web_epoch = state.web_epoch.wrapping_add(1);
            state.web = enabled;
            state.enabled = (enabled || keep_enabled || state.browser) && !state.closed;
        }
        true
    }

    #[cfg(any(test, feature = "desktop"))]
    pub(crate) fn web_pending(&self, code: u64) -> bool {
        self.state
            .lock()
            .unwrap()
            .pending
            .as_ref()
            .is_some_and(|p| p.web && p.code == code)
            && self
                .approvals
                .notices
                .borrow()
                .as_ref()
                .is_some_and(|notice| notice.code == code)
    }

    pub(crate) fn foreground_pending(&self, code: u64) -> bool {
        let state = self.state.lock().unwrap();
        state.pending.as_ref().is_some_and(|pending| {
            pending.code == code
                && self
                    .approvals
                    .notices
                    .borrow()
                    .as_ref()
                    .is_some_and(|notice| {
                        notice.code == code
                            && (pending.web
                                || pending.google
                                || pending.application_ui
                                || notice.permission.as_ref().is_some_and(|prompt| {
                                    prompt.capability == Capability::DocumentContent
                                }))
                    })
        })
    }

    pub(crate) fn document_access(&self, id: &str) -> Option<Access> {
        let mut state = self.state.lock().unwrap();
        state.expire();
        if !state.owns(&TaskId::local_access()) || !state.available(Capability::DocumentContent) {
            return None;
        }
        state
            .grants
            .iter()
            .find(|grant| {
                grant.id == id
                    && grant.proposal.capability == Capability::DocumentContent
                    && grant.task == TaskId::local_access()
            })
            .map(|grant| grant.access.clone())
    }

    pub(crate) fn documents_enabled(&self) -> bool {
        self.state
            .lock()
            .unwrap()
            .available(Capability::DocumentContent)
    }

    #[cfg(feature = "desktop")]
    pub(crate) fn enable_gui_folders(&self) {
        self.state.lock().unwrap().gui_folders = true;
    }

    pub(crate) fn paired_folders(&self) -> bool {
        let state = self.state.lock().unwrap();
        state.gui_folders && !state.closed && state.chrome.as_ref().is_some_and(|c| c.active())
    }

    pub(crate) fn paired_worker(&self, task: &TaskId) -> bool {
        let state = self.state.lock().unwrap();
        state.work == WorkScope::PairedWorker && state.active.as_ref() == Some(task)
    }

    pub(crate) fn enable_application_ui(&self) {
        let mut state = self.state.lock().unwrap();
        state.application_ui = state.enabled && !state.closed;
    }

    #[cfg(feature = "desktop")]
    pub(crate) fn begin_gui_ui(
        &self,
        control: bool,
        vision: bool,
        notify: Arc<tokio::sync::Notify>,
    ) -> bool {
        let mut state = self.state.lock().unwrap();
        if state.closed
            || state.active.is_some()
            || state.pending.is_some()
            || state.application_ui
            || state.guiding
            || (state.browser && !state.chrome.as_ref().is_some_and(|c| c.connected()))
            || state.visual
            || state.mutations
            || state.web
        {
            return false;
        }
        state.gui = Some(Arc::new(crate::desktop::takeover::Control::new(notify)));
        state.application_ui = true;
        state.ui_control = control;
        state.window_vision = vision;
        true
    }

    #[cfg(feature = "desktop")]
    pub(crate) fn gui_ui_active(&self) -> bool {
        let state = self.state.lock().unwrap();
        state.gui.is_some() && !state.guiding
    }

    #[cfg(feature = "desktop")]
    pub(crate) fn gui_control(&self) -> Option<Arc<crate::desktop::takeover::Control>> {
        self.state.lock().unwrap().gui.clone()
    }

    #[cfg(feature = "desktop")]
    pub(crate) fn desktop_pending(&self, code: u64) -> Option<bool> {
        if !self.foreground_pending(code) {
            return None;
        }
        let state = self.state.lock().unwrap();
        let p = state.pending.as_ref()?;
        (!state.guiding
            && state.gui.is_some()
            && state.available(Capability::ApplicationUi)
            && state.owns(&TaskId::local_access())
            && p.code == code
            && p.application_ui
            && (!p.ui_action || state.ui_control)
            && p.lease.loss().is_none()
            && p.dependencies.iter().all(|l| l.loss().is_none()))
        .then_some(p.ui_action)
    }

    #[cfg(feature = "desktop")]
    pub(crate) fn guide_pending(&self, code: u64) -> bool {
        if !self.foreground_pending(code) {
            return false;
        }
        let state = self.state.lock().unwrap();
        !state.closed
            && state.application_ui
            && state.guiding
            && state
                .pending
                .as_ref()
                .is_some_and(|p| p.code == code && p.application_ui && p.lease.loss().is_none())
    }

    #[cfg(feature = "desktop")]
    #[cfg(test)]
    pub(crate) fn decide_guide(&self, code: u64, allow: bool) -> bool {
        self.decide_guide_at(code, allow, None)
    }
    #[cfg(feature = "desktop")]
    pub(crate) fn decide_guide_at(&self, code: u64, allow: bool, input: Option<u32>) -> bool {
        if !self.guide_pending(code) {
            return false;
        }
        // A review has its own detector. Ordinary questions and crops never arm one.
        if allow
            && let Some(control) = self.gui_control()
            && (!control.waiting() || !control.arm() || !control.same_review_input(input))
        {
            self.decide(code, false);
            return false;
        }
        self.decide(code, allow)
    }

    #[cfg(feature = "desktop")]
    pub(crate) fn begin_guidance(&self, vision: bool) -> bool {
        let mut state = self.state.lock().unwrap();
        if state.closed
            || state.active.is_some()
            || state.pending.is_some()
            || state.application_ui
            || state.ui_control
            || state.guiding
            || state.visual
            || state.mutations
            || state.web
            || (state.browser && !state.chrome.as_ref().is_some_and(|c| c.connected()))
        {
            return false;
        }
        state.guiding = true;
        state.enabled = true;
        state.application_ui = true;
        state.window_vision = vision;
        true
    }

    #[cfg(feature = "desktop")]
    pub(crate) fn end_guidance(&self, enabled: bool) {
        self.cancel_ui_turn();
        let mut state = self.state.lock().unwrap();
        state.guiding = false;
        state.gui = None;
        state.ui_control = false;
        state.enabled = (state.browser || enabled) && !state.closed;
        state.application_ui = false;
        state.window_vision = false;
        state.grants.retain(|g| {
            if g.proposal.capability == Capability::ApplicationUi {
                g.access.lease.revoke();
                false
            } else {
                true
            }
        });
    }

    #[cfg(feature = "desktop")]
    pub(crate) fn review_control(&self, window: &str, grant: &str) -> Option<ControlReview<'_>> {
        let mut state = self.state.lock().unwrap();
        if !state.guiding
            || state.window_vision
            || state.ui_control
            || state.pending.is_some()
            || !state.available(Capability::ApplicationUi)
            || !state.owns(&TaskId::local_access())
            || !state.grants.iter().any(|g| {
                g.id == grant
                    && g.proposal.label == window
                    && g.proposal.capability == Capability::ApplicationUi
                    && g.access.lease.loss().is_none()
            })
        {
            return None;
        }
        state.gui = Some(Arc::new(crate::desktop::takeover::Control::new(
            Default::default(),
        )));
        state.ui_control = true;
        Some(ControlReview(self))
    }

    pub(crate) fn enable_ui_control(&self) {
        let mut state = self.state.lock().unwrap();
        state.ui_control = !state.guiding && state.available(Capability::ApplicationUi);
    }

    pub(crate) fn enable_window_vision(&self) {
        let mut state = self.state.lock().unwrap();
        state.window_vision = state.available(Capability::ApplicationUi);
    }

    pub(crate) fn window_vision_enabled(&self) -> bool {
        let state = self.state.lock().unwrap();
        state.window_vision && state.available(Capability::ApplicationUi)
    }

    pub(crate) fn ui_control_enabled(&self) -> bool {
        let state = self.state.lock().unwrap();
        state.ui_control && state.available(Capability::ApplicationUi)
    }

    pub(crate) fn cancel_ui_turn(&self) {
        let mut state = self.state.lock().unwrap();
        state.application_ui_epoch = state.application_ui_epoch.wrapping_add(1);
        if state.pending.as_ref().is_some_and(|p| p.application_ui) {
            self.invalidate(&mut state);
        }
    }

    pub(crate) async fn approve_ui_action(
        &self,
        window: &str,
        grant: &str,
        preview: String,
    ) -> Result<WebGrant<'_>, Decision> {
        self.approve_window(window, grant, UiPurpose::Control, preview)
            .await
    }

    pub(crate) async fn approve_window(
        &self,
        window: &str,
        grant: &str,
        purpose: UiPurpose,
        preview: String,
    ) -> Result<WebGrant<'_>, Decision> {
        self.approve_foreground(
            preview,
            Foreground::Ui {
                window,
                grant,
                purpose,
            },
            true,
        )
        .await
    }

    pub(crate) fn application_ui_epoch(&self) -> Option<u64> {
        let state = self.state.lock().unwrap();
        (state.owns(&TaskId::local_access()) && state.available(Capability::ApplicationUi))
            .then_some(state.application_ui_epoch)
    }

    pub(crate) fn application_ui_lease(&self, scope: &str) -> Option<(String, Lease)> {
        let state = self.state.lock().unwrap();
        if !state.owns(&TaskId::local_access()) || !state.available(Capability::ApplicationUi) {
            return None;
        }
        state
            .grants
            .iter()
            .find(|grant| {
                grant.proposal.capability == Capability::ApplicationUi
                    && grant.proposal.label == scope
                    && grant.access.lease.loss().is_none()
            })
            .map(|grant| (grant.id.clone(), grant.access.lease.clone()))
    }

    pub(crate) async fn approve_web(&self, summary: String) -> Result<WebGrant<'_>, Decision> {
        self.approve_foreground(summary, Foreground::Web, false)
            .await
    }

    pub(crate) async fn approve_google(&self, summary: String) -> Result<WebGrant<'_>, Decision> {
        self.approve_foreground(summary, Foreground::Google, false)
            .await
    }

    pub(crate) async fn approve_google_preview(
        &self,
        summary: String,
    ) -> Result<WebGrant<'_>, Decision> {
        self.approve_foreground(summary, Foreground::Google, true)
            .await
    }

    async fn approve_foreground(
        &self,
        summary: String,
        scope: Foreground<'_>,
        multiline: bool,
    ) -> Result<WebGrant<'_>, Decision> {
        let google = matches!(scope, Foreground::Google);
        let mut approval = {
            let mut state = self.state.lock().unwrap();
            let mut dependencies = Vec::new();
            let enabled = match scope {
                Foreground::Web => state.web && self.foreground_available(&state),
                Foreground::Google => self.google_available(&state),
                Foreground::Ui {
                    window,
                    grant,
                    purpose,
                } => {
                    let access = state
                        .grants
                        .iter()
                        .find(|entry| {
                            entry.id == grant
                                && entry.proposal.label == window
                                && entry.proposal.capability == Capability::ApplicationUi
                                && entry.access.lease.loss().is_none()
                        })
                        .ok_or(Decision::Cancelled)?;
                    dependencies.push(access.access.lease.clone());
                    let allowed = match purpose {
                        UiPurpose::Control => state.ui_control,
                        UiPurpose::Capture | UiPurpose::Transmit => state.window_vision,
                    };
                    allowed && state.available(Capability::ApplicationUi)
                }
            };
            if !enabled || !state.owns(&TaskId::local_access()) || state.pending.is_some() {
                return Err(Decision::Cancelled);
            }
            let ticket = self
                .approvals
                .begin_with_layout(
                    summary,
                    None,
                    Duration::from_secs(REQUEST_SECONDS),
                    multiline,
                )
                .ok_or(Decision::Cancelled)?;
            state.pending = Some(PendingRequest {
                code: ticket.code,
                lease: Lease {
                    revoked: Arc::default(),
                    expires: None,
                    daily: None,
                },
                dependencies,
                midnight: None,
                web: matches!(scope, Foreground::Web),
                google,
                application_ui: matches!(scope, Foreground::Ui { .. }),
                #[cfg(feature = "desktop")]
                ui_action: matches!(
                    scope,
                    Foreground::Ui {
                        purpose: UiPurpose::Control,
                        ..
                    }
                ),
            });
            ActionConfirmation {
                manager: self,
                ticket,
            }
        };
        let decision = approval.ticket.wait().await;
        if decision != Decision::Approved {
            return Err(decision);
        }
        let mut state = self.state.lock().unwrap();
        if !state.owns(&TaskId::local_access()) || !state.matches_request(approval.ticket.code) {
            return Err(Decision::Cancelled);
        }
        let pending = state.pending.as_mut().expect("matched foreground approval");
        let seconds = match scope {
            Foreground::Ui {
                purpose: UiPurpose::Transmit,
                ..
            } => 180,
            Foreground::Google => 30,
            _ => 12,
        };
        pending.lease.expires = Some(Instant::now() + Duration::from_secs(seconds));
        Ok(WebGrant {
            lease: pending.lease.clone(),
            _approval: Some(approval),
        })
    }

    pub(crate) fn approval_metrics(&self) -> [u64; 3] {
        self.approvals.metrics()
    }

    pub(crate) fn enable_daily(&self) -> Result<(), &'static str> {
        let root = daily::Store::root().ok_or("Windows local application data is unavailable.")?;
        self.open_daily(&root)
    }

    pub(crate) fn daily_available(&self) -> bool {
        self.state.lock().unwrap().daily.is_some()
    }

    pub(crate) fn cancel_local(&self) -> bool {
        let mut state = self.state.lock().unwrap();
        state.active.is_none() && self.invalidate(&mut state)
    }

    fn open_daily(&self, root: &std::path::Path) -> Result<(), &'static str> {
        use std::io::ErrorKind;
        let mut state = self.state.lock().unwrap();
        if !state.available(Capability::FilesystemMetadata) {
            return Err("This session does not support daily filesystem grants.");
        }
        if state.daily.is_some() {
            return Ok(());
        }
        let now = unix_seconds();
        let (store, records) = daily::Store::open(root, now).map_err(|error| {
            state.daily_error = true;
            match error.kind() {
                ErrorKind::WouldBlock => "Another open session holds the permissions lock. Close other assistant sessions normally and restart this one. Do not delete session.lock.",
                ErrorKind::InvalidData => "The protected data or directory failed validation. Check the Windows profile and permissions directory.",
                ErrorKind::PermissionDenied => "Windows denied access. Check the current profile and permissions directory access.",
                _ => "Could not read or update protected data. Check local storage and profile access.",
            }
        })?;
        state.daily_error = false;
        state.daily = Some(store);
        let count = records.len();
        for record in records {
            if state.grants.iter().any(|grant| grant.id == record.id) {
                continue;
            }
            let Some(files) = FileGrants::daily(record.path.clone(), record.directory) else {
                continue;
            };
            if files.daily_identity() != Some(record.identity)
                || record.expires == 0 && !files.narrow_trusted_scope()
            {
                continue;
            }
            let label = record
                .path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("daily scope");
            state.grants.push(Grant {
                id: record.id.clone(),
                task: TaskId::local_access(),
                proposal: Proposal {
                    capability: record.capability,
                    path: record.path.clone(),
                    label: label.into(),
                    directory: record.directory,
                    lifetime: if record.expires == 0 {
                        Lifetime::Trusted
                    } else {
                        Lifetime::Today
                    },
                    seconds: None,
                    purpose: String::new(),
                },
                access: Access {
                    files,
                    routine: record.routine,
                    lease: if record.expires == 0 {
                        Lease {
                            revoked: Arc::default(),
                            expires: None,
                            daily: None,
                        }
                    } else {
                        daily_lease(now, record.expires)
                    },
                },
                created: record.approved,
                daily: Some(record),
            });
        }
        (state.grants.len() == count || state.persist())
            .then_some(())
            .ok_or("Could not save the validated grants. Check local storage and profile access.")
    }

    pub(crate) fn enable_visual(&self) {
        let mut state = self.state.lock().unwrap();
        state.visual = state.enabled && !state.closed && !state.browser && !state.mutations;
    }

    pub(crate) fn visual_enabled(&self) -> bool {
        let state = self.state.lock().unwrap();
        state.visual && !state.closed
    }

    pub(crate) fn visual_session(&self) -> Arc<Mutex<crate::agent::visual::Session>> {
        self.visual.clone()
    }

    pub(crate) fn chrome(&self) -> Option<Arc<crate::agent::browser::live::Connection>> {
        self.state.lock().unwrap().chrome.clone()
    }

    pub(crate) fn attach_chrome(
        &self,
        connection: crate::agent::browser::live::Connection,
    ) -> bool {
        let mut state = self.state.lock().unwrap();
        if state.closed
            || state.chrome.is_some()
            || state.active.is_some()
            || state.pending.is_some()
            || state.visual
            || state.mutations
            || state.web
            || state.application_ui
        {
            return false;
        }
        state.enabled = true;
        state.browser = true;
        state.chrome = Some(Arc::new(connection));
        true
    }

    #[cfg(feature = "desktop")]
    pub(crate) fn chrome_pending(&self, code: u64, exact: bool) -> bool {
        let state = self.state.lock().unwrap();
        state.browser
            && state.work == WorkScope::Standard
            && !state.guiding
            && state.chrome.as_ref().is_some_and(|c| c.active())
            && state.pending.as_ref().is_some_and(|p| {
                p.code == code
                    && !p.google
                    && !p.web
                    && !p.application_ui
                    && p.lease.loss().is_none()
                    && exact != p.dependencies.is_empty()
            })
    }

    // Never switch the executing worker to a different catalogue mid-task.
    #[cfg(feature = "desktop")]
    pub(crate) fn detach_chrome(&self, enabled: bool) -> bool {
        let mut state = self.state.lock().unwrap();
        if let Some(chrome) = &state.chrome {
            chrome.revoke();
        } else {
            return true;
        }
        self.invalidate(&mut state);
        state.grants.retain(|grant| {
            if grant.proposal.capability.browser() {
                grant.access.lease.revoke();
                false
            } else {
                true
            }
        });
        if state.active.is_some() || state.guiding {
            return false;
        }
        state.chrome = None;
        state.browser = false;
        state.web = false;
        state.web_epoch = state.web_epoch.wrapping_add(1);
        state.enabled = enabled;
        true
    }

    pub(crate) fn enable_browser(&self) {
        let mut state = self.state.lock().unwrap();
        state.browser = state.enabled && !state.closed && !state.visual;
    }

    pub(crate) fn browser_enabled(&self) -> bool {
        let state = self.state.lock().unwrap();
        state.browser && !state.closed
    }

    pub(crate) fn browser_session(&self) -> Arc<Mutex<crate::agent::browser::Session>> {
        self.browser.clone()
    }

    pub(crate) fn existing_research_grant(
        &self,
        task: &TaskId,
        proposal: &Proposal,
    ) -> Option<String> {
        if proposal.capability != Capability::BrowserResearch || proposal.lifetime != Lifetime::Task
        {
            return None;
        }
        let mut state = self.state.lock().unwrap();
        state.expire();
        if !state.available(proposal.capability) || state.active.as_ref() != Some(task) {
            return None;
        }
        state
            .grants
            .iter()
            .find(|grant| {
                grant.proposal.capability == proposal.capability
                    && grant.proposal.label == proposal.label
                    && (grant.proposal.lifetime != Lifetime::Task || &grant.task == task)
            })
            .map(|grant| grant.id.clone())
    }

    pub(crate) fn browser_lease(
        &self,
        task: &TaskId,
        id: &str,
        capability: Capability,
        scope: &str,
    ) -> Option<Lease> {
        if !capability.browser() {
            return None;
        }
        self.scoped_lease(task, id, capability, scope)
    }

    pub(crate) fn scoped_lease(
        &self,
        task: &TaskId,
        id: &str,
        capability: Capability,
        scope: &str,
    ) -> Option<Lease> {
        let mut state = self.state.lock().unwrap();
        state.expire();
        if state.guiding
            || state.work != WorkScope::Standard
            || !(state.browser && capability.browser() || state.visual && capability.visual())
            || state.active.as_ref() != Some(task)
        {
            return None;
        }
        state
            .grants
            .iter()
            .find(|grant| {
                grant.id == id
                    && grant.proposal.capability == capability
                    && grant.proposal.label == scope
                    && (grant.proposal.lifetime != Lifetime::Task || &grant.task == task)
            })
            .map(|grant| grant.access.lease.clone())
    }

    pub(crate) fn enable_mutations(&self) {
        let mut state = self.state.lock().unwrap();
        if state.enabled && !state.closed && !state.visual {
            state.mutations = true;
        }
    }

    pub(crate) fn mutations(&self) -> bool {
        let state = self.state.lock().unwrap();
        state.mutations && !state.closed
    }

    pub(crate) fn enable_recycle_bin(&self) {
        self.state.lock().unwrap().recycle_bin = true;
    }

    pub(crate) fn recycle_bin_enabled(&self) -> bool {
        self.state
            .lock()
            .unwrap()
            .available(Capability::RecycleBinRead)
    }

    pub(crate) async fn confirm_action(
        &self,
        task: &TaskId,
        summary: String,
        dependencies: Vec<Lease>,
    ) -> Decision {
        let deadline = dependencies.iter().filter_map(|lease| lease.expires).min();
        let Some(mut confirmation) = self.action_ticket(task, summary, dependencies) else {
            return Decision::Cancelled;
        };
        let decision = if let Some(deadline) = deadline {
            tokio::select! {
                decision = confirmation.ticket.wait() => decision,
                _ = tokio::time::sleep_until(deadline.into()) => Decision::Expired,
            }
        } else {
            confirmation.ticket.wait().await
        };
        let state = self.state.lock().unwrap();
        if state.active.as_ref() == Some(task)
            && state.matches_request(confirmation.ticket.code)
            && (decision != Decision::Approved
                || state
                    .pending
                    .as_ref()
                    .is_some_and(|p| p.dependencies.iter().all(|lease| lease.loss().is_none())))
        {
            decision
        } else {
            Decision::Cancelled
        }
    }

    fn action_ticket(
        &self,
        task: &TaskId,
        summary: String,
        dependencies: Vec<Lease>,
    ) -> Option<ActionConfirmation<'_>> {
        let mut state = self.state.lock().unwrap();
        if state.guiding
            || state.work != WorkScope::Standard
            || !(state.mutations || state.visual || state.browser && state.chrome.is_some())
            || state.closed
            || state.pending.is_some()
            || state.active.as_ref() != Some(task)
            || dependencies.is_empty()
            || dependencies.iter().any(|lease| lease.loss().is_some())
        {
            return None;
        }
        self.begin_confirmation(&mut state, summary, dependencies)
    }

    #[cfg(feature = "desktop")]
    pub(crate) fn voice_pending(&self, code: u64) -> bool {
        let state = self.state.lock().unwrap();
        state.work == WorkScope::PairedVoice
            && state.matches_request(code)
            && state.chrome.as_ref().is_some_and(|c| c.active())
    }

    // A single local decision for this immutable objective. Never install a grant.
    pub(crate) async fn confirm_voice(&self, task: &TaskId, instruction: &str) -> Decision {
        let mut confirmation = {
            let mut state = self.state.lock().unwrap();
            if !state.owns(task)
                || state.closed
                || state.guiding
                || state.pending.is_some()
                || state.work != WorkScope::PairedVoice
                || !state.chrome.as_ref().is_some_and(|c| c.active())
            {
                return Decision::Cancelled;
            }
            let Some(ticket) = self.begin_confirmation(&mut state, instruction.to_owned(), vec![])
            else {
                return Decision::Cancelled;
            };
            ticket
        };
        let decision = confirmation.ticket.wait().await;
        let state = self.state.lock().unwrap();
        if state.owns(task)
            && state.work == WorkScope::PairedVoice
            && state.matches_request(confirmation.ticket.code)
            && state.chrome.as_ref().is_some_and(|c| c.active())
        {
            decision
        } else {
            Decision::Cancelled
        }
    }

    fn begin_confirmation(
        &self,
        state: &mut State,
        summary: String,
        dependencies: Vec<Lease>,
    ) -> Option<ActionConfirmation<'_>> {
        let multiline = summary.contains('\n');
        let ticket = self.approvals.begin_with_layout(
            summary,
            None,
            Duration::from_secs(REQUEST_SECONDS),
            multiline,
        )?;
        state.pending = Some(PendingRequest {
            code: ticket.code,
            lease: Lease {
                revoked: Arc::default(),
                expires: None,
                daily: None,
            },
            dependencies,
            midnight: None,
            web: false,
            google: false,
            application_ui: false,
            #[cfg(feature = "desktop")]
            ui_action: false,
        });
        Some(ActionConfirmation {
            manager: self,
            ticket,
        })
    }

    pub(crate) fn record_action(
        &self,
        task: &TaskId,
        capability: Capability,
        plan_id: &str,
        outcome: &'static str,
    ) {
        self.state
            .lock()
            .unwrap()
            .record(task, outcome, capability, Some(plan_id.to_owned()));
    }

    fn invalidate(&self, state: &mut State) -> bool {
        let Some(pending) = state.pending.take() else {
            return false;
        };
        pending.lease.revoke();
        self.approvals.invalidate(pending.code);
        true
    }

    pub(crate) fn enable(&self) {
        let mut state = self.state.lock().unwrap();
        if !state.closed {
            state.enabled = true;
        }
    }

    pub(crate) fn enabled(&self) -> bool {
        let state = self.state.lock().unwrap();
        state.enabled && !state.closed
    }

    pub(crate) fn notices(&self) -> watch::Receiver<Option<ApprovalNotice>> {
        self.approvals.notices()
    }

    pub(crate) fn decide(&self, code: u64, allow: bool) -> bool {
        let state = self.state.lock().unwrap();
        state.pending.as_ref().is_some_and(|p| {
            #[cfg(feature = "desktop")]
            if allow
                && p.ui_action
                && let Some(gui) = &state.gui
                && !gui.armed()
            {
                return false;
            }
            p.code == code
                && p.dependencies.iter().all(|lease| lease.loss().is_none())
                && (!allow
                    || p.midnight
                        .is_none_or(|end| daily::midnight(unix_seconds()) == Some(end)))
        }) && self.approvals.decide(code, allow)
    }

    #[cfg(test)]
    pub(crate) fn start_task(&self, id: &TaskId) {
        self.start_work(id, WorkScope::Standard);
    }

    pub(crate) fn start_work(&self, id: &TaskId, scope: WorkScope) {
        let mut state = self.state.lock().unwrap();
        if !state.closed {
            if state.active.is_none() {
                self.invalidate(&mut state);
            }
            state.work = match scope {
                WorkScope::PairedWorker if state.chrome.is_none() => WorkScope::Standard,
                _ => scope,
            };
            state.active = Some(id.clone());
        }
    }

    pub(crate) fn end_task(&self, id: &TaskId) {
        let mut state = self.state.lock().unwrap();
        if state.active.as_ref() != Some(id) {
            return;
        }
        state.active = None;
        state.work = WorkScope::Standard;
        state.requested.clear();
        self.invalidate(&mut state);
        let mut grants = std::mem::take(&mut state.grants);
        grants.retain(|grant| {
            if grant.proposal.lifetime == Lifetime::Task {
                grant.access.lease.revoke();
                state.record(
                    id,
                    "task_ended",
                    grant.proposal.capability,
                    Some(grant.id.clone()),
                );
                false
            } else {
                true
            }
        });
        state.grants = grants;
    }

    pub(crate) fn close(&self) {
        if let Some(chrome) = self.chrome() {
            chrome.revoke();
        }
        let mut state = self.state.lock().unwrap();
        state.expire();
        if state.daily.is_some() && state.grants.iter().any(|grant| grant.daily.is_some()) {
            state.persist();
        }
        state.closed = true;
        state.active = None;
        self.invalidate(&mut state);
        state.workspace.close();
        for grant in std::mem::take(&mut state.grants) {
            grant.access.lease.revoke();
            state.record(
                &grant.task,
                "session_ended",
                grant.proposal.capability,
                Some(grant.id),
            );
        }
        state.daily = None;
    }

    pub(crate) fn request(&self, task: &TaskId, proposal: Proposal) -> Option<Request> {
        self.request_group(task, proposal, Vec::new(), false)
    }

    pub(crate) fn request_group(
        &self,
        task: &TaskId,
        proposal: Proposal,
        related: Vec<Capability>,
        routine: bool,
    ) -> Option<Request> {
        if !proposal.valid_duration() {
            return None;
        }
        let mut state = self.state.lock().unwrap();
        state.expire();
        let caps = std::iter::once(proposal.capability).chain(related.iter().copied());
        let path = path_key(&proposal);
        let keys: HashSet<_> = caps.clone().map(|cap| (cap, path.clone())).collect();
        let local = task == &TaskId::local_access();
        let midnight = if proposal.lifetime == Lifetime::Today {
            state.daily.as_ref()?;
            Some(daily::midnight(unix_seconds())?)
        } else {
            None
        };
        if !state.owns(task)
            || (state.work == WorkScope::PairedWorker
                && (!proposal.directory
                    || proposal.lifetime != Lifetime::Task
                    || !related.is_empty()
                    || routine))
            || state.pending.is_some()
            || (proposal.lifetime == Lifetime::Trusted
                && (!local
                    || !state.mutations
                    || state.daily.is_none()
                    || !proposal.directory
                    || !caps
                        .clone()
                        .all(|cap| cap.mutation() || cap == Capability::FilesystemMetadata)))
            || (matches!(
                proposal.capability,
                Capability::StorageAnalysis | Capability::StorageSearch
            ) && (local
                || !proposal.directory
                || proposal.lifetime != Lifetime::Task
                || !related.is_empty()))
            || (proposal.capability == Capability::RecycleBinRead
                && (local
                    || proposal.directory
                    || proposal.lifetime != Lifetime::Task
                    || !related.is_empty()))
            || caps.clone().any(|cap| {
                cap == Capability::DocumentContent
                    && (!local
                        || proposal.directory
                        || proposal.lifetime != Lifetime::Task
                        || !related.is_empty())
            })
            || (proposal.capability == Capability::ApplicationUi
                && (!local || proposal.directory || proposal.lifetime != Lifetime::Session))
            || (!related.is_empty() && !caps.clone().all(Capability::file))
            || (routine
                && ((!local && proposal.lifetime != Lifetime::Session)
                    || !matches!(
                        proposal.lifetime,
                        Lifetime::Today | Lifetime::Session | Lifetime::Trusted
                    )
                    || !proposal.directory
                    || !caps.clone().any(Capability::mutation)))
            || caps
                .clone()
                .any(|cap| !state.available(cap) || cap.mutation() && !proposal.directory)
            || keys.len() != 1 + related.len()
            || state.grants.len() + keys.len() > MAX_GRANTS
            || (!local
                && (state.requested.len() + keys.len() > MAX_TASK_REQUESTS
                    || !state.requested.is_disjoint(&keys)))
        {
            return None;
        }
        let prompt = PermissionPrompt {
            task: task.clone(),
            capability: proposal.capability,
            path: proposal.path.clone(),
            directory: proposal.directory,
            lifetime: proposal.lifetime,
            seconds: proposal.seconds,
            purpose: proposal.purpose.clone(),
            related: related.clone(),
            midnight: midnight.map(daily::timestamp),
            routine,
        };
        let ticket = self.approvals.begin(
            String::new(),
            Some(prompt),
            Duration::from_secs(REQUEST_SECONDS),
        )?;
        let validation_lease = Lease {
            revoked: Arc::default(),
            expires: None,
            daily: None,
        };
        state.pending = Some(PendingRequest {
            code: ticket.code,
            lease: validation_lease.clone(),
            dependencies: Vec::new(),
            midnight,
            web: false,
            google: false,
            application_ui: proposal.capability == Capability::ApplicationUi,
            #[cfg(feature = "desktop")]
            ui_action: false,
        });
        if !local {
            state.requested.extend(keys);
        }
        for capability in caps {
            state.record(task, "requested", capability, None);
        }
        Some(Request {
            manager: self.clone(),
            task: task.clone(),
            proposal,
            ticket,
            validation_lease,
            related,
            midnight,
            routine,
            approved: false,
            complete: false,
        })
    }

    pub(crate) fn matching(
        &self,
        task: &TaskId,
        proposal: &Proposal,
        capability: Capability,
    ) -> Option<String> {
        let mut state = self.state.lock().unwrap();
        state.expire();
        if !state.owns(task) || !state.available(capability) {
            return None;
        }
        let path = path_key(proposal);
        state
            .grants
            .iter()
            .find(|grant| {
                grant.proposal.capability == capability
                    && grant.proposal.directory == proposal.directory
                    && path_key(&grant.proposal) == path
                    && (proposal.lifetime != Lifetime::Today
                        || grant.proposal.lifetime == Lifetime::Today)
                    && (grant.proposal.lifetime != Lifetime::Task || &grant.task == task)
            })
            .map(|grant| grant.id.clone())
    }

    pub(crate) fn access(&self, task: &TaskId, id: &str, capability: Capability) -> Option<Access> {
        let mut state = self.state.lock().unwrap();
        state.expire();
        if state.active.as_ref() != Some(task) || !state.available(capability) {
            return None;
        }
        state
            .grants
            .iter()
            .find(|grant| {
                grant.id == id
                    && grant.proposal.capability == capability
                    && (grant.proposal.lifetime != Lifetime::Task || &grant.task == task)
            })
            .map(|grant| grant.access.clone())
    }

    pub(crate) fn permits(&self, task: &TaskId, capability: Capability, directory: bool) -> bool {
        let mut state = self.state.lock().unwrap();
        state.expire();
        state.active.as_ref() == Some(task)
            && state.available(capability)
            && state.grants.iter().any(|grant| {
                grant.proposal.capability == capability
                    && (!directory || grant.proposal.directory)
                    && (grant.proposal.lifetime != Lifetime::Task || &grant.task == task)
            })
    }

    pub(crate) fn revoke(&self, id: Option<&str>) -> (usize, bool) {
        if id.is_none()
            && let Some(chrome) = self.chrome()
        {
            chrome.revoke();
        }
        let mut state = self.state.lock().unwrap();
        state.expire();
        let workspace_revoked = if id.is_none() {
            state.web_epoch = state.web_epoch.wrapping_add(1);
            state.google_epoch = state.google_epoch.wrapping_add(1);
            state.application_ui_epoch = state.application_ui_epoch.wrapping_add(1);
            state.workspace.revoke_all()
        } else {
            0
        };
        let mut pending_cancelled = id.is_none() && self.invalidate(&mut state);
        let mut grants = std::mem::take(&mut state.grants);
        let before = grants.len();
        let mut daily_changed = false;
        grants.retain(|grant| {
            if id.is_some_and(|id| grant.id != id) {
                return true;
            }
            grant.access.lease.revoke();
            daily_changed |= grant.daily.is_some();
            state.record(
                &grant.task,
                "revoked",
                grant.proposal.capability,
                Some(grant.id.clone()),
            );
            false
        });
        let revoked = before - grants.len();
        state.grants = grants;
        if daily_changed {
            state.persist();
        }
        if state
            .pending
            .as_ref()
            .is_some_and(|p| p.dependencies.iter().any(|lease| lease.loss().is_some()))
        {
            pending_cancelled |= self.invalidate(&mut state);
        }
        (revoked + workspace_revoked, pending_cancelled)
    }

    pub(crate) fn summary(&self, local: bool) -> Value {
        let mut state = self.state.lock().unwrap();
        state.expire();
        let grants: Vec<_> = state.grants.iter().filter(|grant| local ||
            ((!state.browser || grant.proposal.capability.browser()) && state.available(grant.proposal.capability))).map(|grant| {
            let mut entry = json!({"grant_id":grant.id, "scope":grant.proposal.label,
                "target_type":if grant.proposal.capability.browser() {"browser"} else if grant.proposal.capability.visual() || grant.proposal.capability == Capability::ApplicationUi {"window"} else if grant.proposal.directory {"directory"} else {"file"},
                "capability":grant.proposal.capability, "duration":grant.proposal.lifetime,
                "expires_in_seconds":grant.access.lease.expires.map(|end| end.saturating_duration_since(Instant::now()).as_secs()),
                "task":(grant.proposal.lifetime == Lifetime::Task).then_some(grant.task.as_str()),
                "routine":grant.access.routine});
            if local {
                entry["path"] = json!(grant.proposal.path);
                entry["effective"] = json!(state.available(grant.proposal.capability));
                entry["created_unix_seconds"] = json!(grant.created);
                entry["expires_at"] = json!(grant.daily.as_ref().filter(|day| day.expires != 0).map(|day| daily::timestamp(day.expires)));
                entry["persistent_until_midnight"] = json!(grant.proposal.lifetime == Lifetime::Today);
                entry["trusted_folder"] = json!(grant.proposal.lifetime == Lifetime::Trusted);
            }
            entry
        }).collect();
        let mut result = json!({"runtime_available":state.enabled && !state.closed,
            "pending_local_approval":state.pending.is_some(), "daily_available":state.daily.is_some(), "grants":grants});
        if local {
            result["audit"] = json!(state.audit);
            result["daily_storage_error"] = json!(state.daily_error);
        }
        result
    }
}

fn path_key(proposal: &Proposal) -> String {
    proposal
        .path
        .to_string_lossy()
        .replace('/', "\\")
        .to_lowercase()
}

fn daily_lease(now: u64, expires: u64) -> Lease {
    Lease {
        revoked: Arc::default(),
        expires: Some(Instant::now() + Duration::from_secs(expires.saturating_sub(now))),
        daily: Some(daily::Clock::new(now, expires)),
    }
}

struct ActionConfirmation<'a> {
    manager: &'a Permissions,
    ticket: Ticket,
}

pub(crate) struct WebGrant<'a> {
    pub(crate) lease: Lease,
    _approval: Option<ActionConfirmation<'a>>,
}

impl WebGrant<'_> {
    pub(crate) fn from_policy(lease: Lease) -> Self {
        Self {
            lease,
            _approval: None,
        }
    }
}

impl Drop for ActionConfirmation<'_> {
    fn drop(&mut self) {
        let mut state = self.manager.state.lock().unwrap();
        if state.matches_request(self.ticket.code) {
            self.manager.invalidate(&mut state);
        }
    }
}

impl Request {
    pub(crate) fn validation_lease(&self) -> Lease {
        self.validation_lease.clone()
    }

    pub(crate) async fn wait(&mut self) -> Decision {
        let decision = self.ticket.wait().await;
        let mut state = self.manager.state.lock().unwrap();
        let decision = if !state.owns(&self.task) || !state.matches_request(self.ticket.code) {
            Decision::Cancelled
        } else {
            decision
        };
        self.approved = decision == Decision::Approved;
        if !self.approved {
            self.complete = true;
            if state.matches_request(self.ticket.code) {
                self.manager.invalidate(&mut state);
            }
            for capability in
                std::iter::once(self.proposal.capability).chain(self.related.iter().copied())
            {
                state.record(
                    &self.task,
                    match decision {
                        Decision::Denied => "denied",
                        Decision::Expired => "approval_expired",
                        _ => "request_cancelled",
                    },
                    capability,
                    None,
                );
            }
        }
        decision
    }

    pub(crate) fn install(self, files: FileGrants) -> Option<String> {
        self.install_all(files)?
            .into_iter()
            .next()
            .map(|(_, id)| id)
    }

    pub(crate) fn install_all(mut self, files: FileGrants) -> Option<Vec<(Capability, String)>> {
        let mut state = self.manager.state.lock().unwrap();
        if !self.approved || !state.owns(&self.task) || !state.matches_request(self.ticket.code) {
            return None;
        }
        if self.routine
            && matches!(
                self.proposal.lifetime,
                Lifetime::Session | Lifetime::Trusted
            )
            && !files.narrow_trusted_scope()
        {
            return None;
        }
        let now = unix_seconds();
        let day = match self.midnight {
            Some(end) if end > now && state.daily.is_some() => Some((end, files.daily_identity()?)),
            Some(_) => return None,
            None if self.proposal.lifetime == Lifetime::Trusted
                && state.daily.is_some()
                && files.narrow_trusted_scope() =>
            {
                Some((0, files.daily_identity()?))
            }
            None if self.proposal.lifetime == Lifetime::Trusted => return None,
            None => None,
        };
        let expires = self
            .proposal
            .seconds
            .map(|seconds| Instant::now() + Duration::from_secs(seconds));
        let mut grants = Vec::new();
        let mut installed = Vec::new();
        for capability in
            std::iter::once(self.proposal.capability).chain(self.related.iter().copied())
        {
            let mut proposal = self.proposal.clone();
            proposal.capability = capability;
            let id = if let Some((end, _)) = day {
                let id = daily::id()?;
                if end == 0 {
                    id.replacen("grant-day-", "grant-trusted-", 1)
                } else {
                    id
                }
            } else {
                format!("grant-{}", next_id())
            };
            let routine = self.routine && capability.mutation();
            let record = day.map(|(end, identity)| daily::Record {
                id: id.clone(),
                capability,
                path: proposal.path.clone(),
                directory: proposal.directory,
                identity,
                approved: now,
                expires: end,
                routine,
            });
            let lease = day.filter(|(end, _)| *end != 0).map_or_else(
                || Lease {
                    revoked: Arc::default(),
                    expires,
                    daily: None,
                },
                |(end, _)| daily_lease(now, end),
            );
            installed.push((capability, id.clone()));
            grants.push(Grant {
                id,
                task: self.task.clone(),
                proposal,
                access: Access {
                    files: files.clone(),
                    lease,
                    routine,
                },
                created: now,
                daily: record,
            });
        }
        state.grants.extend(grants);
        if day.is_some() && !state.persist() {
            return None;
        }
        state.pending = None;
        for (capability, id) in &installed {
            state.record(&self.task, "approved", *capability, Some(id.clone()));
        }
        self.complete = true;
        Some(installed)
    }
}

impl Drop for Request {
    fn drop(&mut self) {
        if self.complete {
            return;
        }
        let mut state = self.manager.state.lock().unwrap();
        if state.matches_request(self.ticket.code) {
            self.manager.invalidate(&mut state);
        }
        state.record(
            &self.task,
            if self.approved {
                "grant_not_installed"
            } else {
                "request_cancelled"
            },
            self.proposal.capability,
            None,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::task::{SubmitTask, TaskManager};

    fn task() -> TaskId {
        let (manager, _worker) = TaskManager::new();
        manager
            .submit_task(SubmitTask {
                instruction: "Permission fixture".into(),
                ..Default::default()
            })
            .unwrap()
    }

    fn proposal(lifetime: Lifetime) -> Proposal {
        Proposal {
            capability: Capability::FilesystemMetadata,
            path: PathBuf::from(r"C:\example\private-fixture"),
            label: "fixture".into(),
            directory: true,
            lifetime,
            seconds: (lifetime == Lifetime::Temporary).then_some(5),
            purpose: "synthetic private purpose".into(),
        }
    }

    async fn grant(manager: &Permissions, id: &TaskId, lifetime: Lifetime) -> String {
        let mut request = manager.request(id, proposal(lifetime)).unwrap();
        let code = request.ticket.code;
        assert!(!manager.decide(code + 1, true));
        assert!(manager.decide(code, true));
        assert!(!manager.decide(code, true));
        assert_eq!(request.wait().await, Decision::Approved);
        request.install(FileGrants::default()).unwrap()
    }

    #[tokio::test]
    async fn recycle_bin_read_requires_a_separate_revocable_task_grant() {
        let broker = Permissions::default();
        broker.enable();
        broker.enable_mutations();
        let active = task();
        broker.start_task(&active);
        let query = Proposal {
            capability: Capability::RecycleBinRead,
            directory: false,
            ..proposal(Lifetime::Task)
        };
        assert!(broker.request(&active, query.clone()).is_none());
        broker.enable_recycle_bin();
        assert!(
            broker
                .request(
                    &active,
                    Proposal {
                        lifetime: Lifetime::Session,
                        ..query.clone()
                    }
                )
                .is_none()
        );
        let mut pending = broker.request(&active, query).unwrap();
        assert!(broker.decide(pending.ticket.code, true));
        assert_eq!(pending.wait().await, Decision::Approved);
        let id = pending.install(FileGrants::default()).unwrap();
        let lease = broker
            .access(&active, &id, Capability::RecycleBinRead)
            .unwrap()
            .lease;
        assert!(
            broker
                .access(&active, &id, Capability::FileRecycle)
                .is_none()
        );
        broker.revoke(Some(&id));
        assert_eq!(lease.loss(), Some("revoked"));
    }

    #[tokio::test]
    async fn file_management_session_and_trusted_groups_are_local_pinned_and_revocable() {
        let temp = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
        let scope = temp.path().join("batch");
        std::fs::create_dir(&scope).unwrap();
        let store = temp.path().join("permissions");
        let launch = || {
            let broker = Permissions::default();
            broker.enable();
            broker.enable_mutations();
            broker.open_daily(&store).unwrap();
            broker
        };
        let broker = launch();
        let current = task();
        let proposal_for = |duration| Proposal {
            path: scope.clone(),
            ..proposal(duration)
        };
        broker.start_task(&current);
        assert!(
            broker
                .request(&current, proposal_for(Lifetime::Trusted))
                .is_none()
        );
        broker.end_task(&current);
        let mut ids = Vec::new();
        for lifetime in [Lifetime::Session, Lifetime::Trusted] {
            let mut request = broker
                .request_group(
                    &TaskId::local_access(),
                    proposal_for(lifetime),
                    vec![Capability::FileMove, Capability::FileRecycle],
                    true,
                )
                .unwrap();
            let notice = broker
                .notices()
                .borrow()
                .clone()
                .unwrap()
                .permission
                .unwrap();
            assert_eq!(notice.related.len(), 2);
            assert!(broker.decide(request.ticket.code, true));
            assert_eq!(request.wait().await, Decision::Approved);
            let entries = request
                .install_all(FileGrants::daily(scope.clone(), true).unwrap())
                .unwrap();
            ids.push(entries[2].1.clone());
        }
        broker.start_task(&current);
        let live = broker
            .access(&current, &ids[0], Capability::FileRecycle)
            .unwrap();
        assert!(live.routine);
        assert!(
            broker
                .access(&current, &ids[0], Capability::FilePermanentDelete)
                .is_none()
        );
        broker.close();
        assert!(live.lease.loss().is_some());
        let broker = launch();
        broker.start_task(&current);
        assert!(
            broker
                .access(&current, &ids[0], Capability::FileRecycle)
                .is_none()
        );
        assert!(
            broker
                .access(&current, &ids[1], Capability::FileRecycle)
                .unwrap()
                .routine
        );
        broker.revoke(None);
        broker.close();
        let broker = launch();
        broker.start_task(&current);
        assert!(
            broker
                .access(&current, &ids[1], Capability::FileRecycle)
                .is_none()
        );
    }

    #[tokio::test]
    async fn grouped_daily_approval_restores_only_eligible_grants_and_persists_revocation() {
        let workspace = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
        let scope = workspace.path().join("scope");
        std::fs::create_dir(&scope).unwrap();
        let root = workspace.path().join("grants");
        let manager = Permissions::default();
        manager.enable();
        manager.enable_mutations();
        manager.open_daily(&root).unwrap();
        let second_instance = Permissions::default();
        second_instance.enable();
        assert!(
            second_instance
                .open_daily(&root)
                .unwrap_err()
                .contains("session.lock")
        );
        let task = TaskId::local_access();
        let proposal = Proposal {
            path: scope.clone(),
            ..proposal(Lifetime::Today)
        };
        let mut request = manager
            .request_group(&task, proposal.clone(), vec![Capability::FileMove], true)
            .unwrap();
        let notice = manager
            .notices()
            .borrow()
            .clone()
            .unwrap()
            .permission
            .unwrap();
        assert_eq!(notice.lifetime, Lifetime::Today);
        assert!(notice.midnight.is_some() && notice.routine);
        assert!(!manager.decide(request.ticket.code + 1, true));
        assert!(manager.decide(request.ticket.code, true));
        assert_eq!(request.wait().await, Decision::Approved);
        let grants = request
            .install_all(FileGrants::daily(scope.clone(), true).unwrap())
            .unwrap();
        let metadata = &grants[0].1;
        let movement = &grants[1].1;
        let native = super::tests::task();
        manager.start_task(&native);
        assert!(
            manager
                .access(&native, movement, Capability::FileMove)
                .unwrap()
                .routine
        );
        manager.end_task(&native);
        manager.close();
        // Closed brokers can still be referenced by retiring workers.
        assert!(!manager.daily_available());
        second_instance.open_daily(&root).unwrap();
        second_instance.start_task(&native);
        assert_eq!(
            second_instance.matching(&native, &proposal, Capability::FilesystemMetadata),
            Some(metadata.clone())
        );
        assert!(
            second_instance
                .access(&native, movement, Capability::FileMove)
                .is_none()
        );
        assert!(
            second_instance
                .access(&native, metadata, Capability::FilesystemContent)
                .is_none()
        );
        assert_eq!(
            second_instance.summary(false)["grants"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        assert_eq!(second_instance.revoke(Some(metadata)), (1, false));
        assert_eq!(second_instance.revoke(Some(movement)), (1, false));
        drop(second_instance);
        let reopened = Permissions::default();
        reopened.enable();
        reopened.open_daily(&root).unwrap();
        assert_eq!(reopened.summary(true)["grants"], json!([]));
    }

    #[tokio::test]
    async fn failed_daily_revocation_cannot_restore_snapshot_after_restart() {
        use std::{fs::OpenOptions, os::windows::fs::OpenOptionsExt};
        use windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ;

        let workspace = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
        let scope = workspace.path().join("scope");
        std::fs::create_dir(&scope).unwrap();
        let root = workspace.path().join("grants");
        let manager = Permissions::default();
        manager.enable();
        manager.open_daily(&root).unwrap();
        let task = TaskId::local_access();
        let mut request = manager
            .request_group(
                &task,
                Proposal {
                    path: scope.clone(),
                    ..proposal(Lifetime::Today)
                },
                vec![Capability::FilesystemContent],
                false,
            )
            .unwrap();
        assert!(manager.decide(request.ticket.code, true));
        assert_eq!(request.wait().await, Decision::Approved);
        let grants = request
            .install_all(FileGrants::daily(scope, true).unwrap())
            .unwrap();

        let snapshot = root.join("daily.dpapi");
        let original = std::fs::read(&snapshot).unwrap();
        // Windows allows readers here but denies replacing or deleting this open file.
        let blocked = OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(&snapshot)
            .unwrap();
        assert_eq!(manager.revoke(Some(&grants[0].1)), (1, false));
        let summary = manager.summary(true);
        assert_eq!(summary["grants"], json!([]));
        assert_eq!(summary["daily_storage_error"], true);
        assert_eq!(std::fs::read(&snapshot).unwrap(), original);
        drop(manager);

        let reopened = Permissions::default();
        reopened.enable();
        assert!(reopened.open_daily(&root).is_err());
        assert_eq!(reopened.summary(true)["grants"], json!([]));
        drop(blocked);
        let recovered = Permissions::default();
        recovered.enable();
        recovered.open_daily(&root).unwrap();
        assert_eq!(recovered.summary(true)["grants"], json!([]));
        assert!(!snapshot.exists());
        assert!(!root.join("daily.pending").exists());
    }

    #[tokio::test]
    async fn local_group_denial_and_task_start_cannot_install_grants() {
        let manager = Permissions::default();
        manager.enable();
        let local = TaskId::local_access();
        let proposal = proposal(Lifetime::Session);
        let mut request = manager
            .request_group(
                &local,
                proposal.clone(),
                vec![Capability::FilesystemContent],
                false,
            )
            .unwrap();
        assert!(manager.decide(request.ticket.code, false));
        assert_eq!(request.wait().await, Decision::Denied);
        assert!(request.install_all(FileGrants::default()).is_none());
        let mut request = manager
            .request_group(&local, proposal, vec![Capability::FilesystemContent], false)
            .unwrap();
        manager.start_task(&task());
        assert!(!manager.decide(request.ticket.code, true));
        assert_eq!(request.wait().await, Decision::Cancelled);
    }

    #[tokio::test]
    async fn storage_approval_is_scoped_revocable_and_cannot_authorize_writes() {
        let p = Permissions::default();
        let t = task();
        p.enable();
        p.start_task(&t);
        let cap = Capability::StorageAnalysis;
        let scope = |life| Proposal {
            capability: cap,
            ..proposal(life)
        };
        assert!(p.request(&t, scope(Lifetime::Session)).is_none());
        let mut request = p.request(&t, scope(Lifetime::Task)).unwrap();
        assert!(p.decide(request.ticket.code, true));
        assert_eq!(request.wait().await, Decision::Approved);
        let id = request.install(FileGrants::default()).unwrap();
        let lease = p.access(&t, &id, cap).unwrap().lease;
        for denied in [
            Capability::StorageSearch,
            Capability::FilesystemContent,
            Capability::FileCreate,
            Capability::FileModify,
            Capability::FileMove,
        ] {
            assert!(p.access(&t, &id, denied).is_none());
        }
        assert!(p.request(&t, scope(Lifetime::Task)).is_none());
        p.revoke(None);
        assert_eq!(lease.loss(), Some("revoked"));
    }
    #[tokio::test]
    async fn task_approval_is_single_use_and_limited_to_its_capability_and_task() {
        let manager = Permissions::default();
        let first = task();
        let replacement = task();
        manager.start_task(&first);
        assert!(manager.request(&first, proposal(Lifetime::Task)).is_none());
        manager.enable();
        let id = grant(&manager, &first, Lifetime::Task).await;
        assert!(
            manager
                .access(&first, &id, Capability::FilesystemContent)
                .is_none()
        );
        assert!(
            manager
                .access(&replacement, &id, Capability::FilesystemMetadata)
                .is_none()
        );
        let access = manager
            .access(&first, &id, Capability::FilesystemMetadata)
            .unwrap();
        assert_eq!(access.lease.loss(), None);
        manager.end_task(&first);
        manager.start_task(&replacement);
        assert_eq!(access.lease.loss(), Some("revoked"));
        assert!(
            manager
                .access(&replacement, &id, Capability::FilesystemMetadata)
                .is_none()
        );
        assert!(manager.summary(true).to_string().contains("task_ended"));
    }

    #[tokio::test]
    async fn denied_scope_cannot_be_installed_or_requested_again_by_the_same_task() {
        let manager = Permissions::default();
        let task = task();
        manager.enable();
        manager.start_task(&task);
        let requested = proposal(Lifetime::Task);
        let mut request = manager.request(&task, requested.clone()).unwrap();
        let code = request.ticket.code;
        assert!(manager.decide(code, false));
        assert_eq!(request.wait().await, Decision::Denied);
        assert!(request.install(FileGrants::default()).is_none());
        assert!(!manager.decide(code, true));
        assert!(manager.request(&task, requested).is_none());
        let audit = manager.summary(true)["audit"].to_string();
        assert!(audit.contains("denied"));
        assert!(!audit.contains("private-fixture"));
        assert!(!audit.contains("synthetic private purpose"));
    }

    #[tokio::test]
    async fn expired_approval_cannot_grant_access_and_unapproved_receipts_cannot_install() {
        let gate = Arc::new(ApprovalGate::default());
        let mut expired = gate.begin("fixture".into(), None, Duration::ZERO).unwrap();
        assert!(!gate.decide(expired.code, true));
        assert_eq!(expired.wait().await, Decision::Expired);
        drop(expired);
        assert!(gate.notices().borrow().is_none());
        let manager = Permissions::default();
        let task = task();
        manager.enable();
        manager.start_task(&task);
        let request = manager.request(&task, proposal(Lifetime::Task)).unwrap();
        assert!(request.install(FileGrants::default()).is_none());
        assert_eq!(manager.summary(false)["grants"], json!([]));
    }

    #[tokio::test]
    async fn temporary_expiration_and_session_shutdown_invalidate_live_leases() {
        let manager = Permissions::default();
        let first = task();
        let second = task();
        manager.enable();
        manager.start_task(&first);
        let temporary = grant(&manager, &first, Lifetime::Temporary).await;
        manager.state.lock().unwrap().grants[0].access.lease.expires = Some(Instant::now());
        assert!(
            manager
                .access(&first, &temporary, Capability::FilesystemMetadata)
                .is_none()
        );
        assert!(
            manager
                .summary(true)
                .to_string()
                .contains("\"event\":\"expired\"")
        );
        manager.end_task(&first);
        manager.start_task(&second);
        let session = grant(&manager, &second, Lifetime::Session).await;
        manager.end_task(&second);
        manager.start_task(&first);
        let access = manager
            .access(&first, &session, Capability::FilesystemMetadata)
            .unwrap();
        manager.close();
        assert_eq!(access.lease.loss(), Some("revoked"));
        assert!(!manager.enabled());
        assert_eq!(manager.summary(false)["grants"], json!([]));
    }

    #[tokio::test]
    async fn revocation_reaches_existing_operations_and_invalidates_an_accepted_request() {
        let manager = Permissions::default();
        let task = task();
        manager.enable();
        manager.start_task(&task);
        let id = grant(&manager, &task, Lifetime::Task).await;
        let access = manager
            .access(&task, &id, Capability::FilesystemMetadata)
            .unwrap();
        assert_eq!(manager.revoke(Some(&id)), (1, false));
        assert_eq!(access.lease.loss(), Some("revoked"));
        let mut another = proposal(Lifetime::Task);
        another.capability = Capability::FilesystemContent;
        let mut request = manager.request(&task, another).unwrap();
        assert!(manager.decide(request.ticket.code, true));
        assert_eq!(request.wait().await, Decision::Approved);
        let validation = request.validation_lease();
        assert_eq!(manager.revoke(None), (0, true));
        assert_eq!(validation.loss(), Some("revoked"));
        assert!(request.install(FileGrants::default()).is_none());
    }

    #[tokio::test]
    async fn file_plan_confirmation_is_withdrawn_on_revocation_or_task_replacement() {
        for replace in [false, true] {
            let manager = Permissions::default();
            let first = task();
            let second = task();
            manager.enable();
            manager.start_task(&first);
            let mut scope = proposal(Lifetime::Task);
            scope.capability = Capability::FileCreate;
            assert!(manager.request(&first, scope.clone()).is_none());
            manager.enable_mutations();
            let mut request = manager.request(&first, scope).unwrap();
            assert!(manager.decide(request.ticket.code, true));
            assert_eq!(request.wait().await, Decision::Approved);
            let grant_id = request.install(FileGrants::default()).unwrap();
            let lease = manager
                .access(&first, &grant_id, Capability::FileCreate)
                .unwrap()
                .lease;
            let mut notices = manager.notices();
            let (decision, ()) = tokio::join!(
                manager.confirm_action(&first, "fixture plan".into(), vec![lease.clone()]),
                async {
                    notices.changed().await.unwrap();
                    let code = notices.borrow_and_update().as_ref().unwrap().code;
                    if replace {
                        manager.end_task(&first);
                        manager.start_task(&second);
                        assert!(
                            manager
                                .access(&second, &grant_id, Capability::FileCreate)
                                .is_none()
                        );
                    } else {
                        assert_eq!(manager.revoke(Some(&grant_id)), (1, true));
                    }
                    assert!(!manager.decide(code, true));
                }
            );
            assert_eq!(decision, Decision::Cancelled);
            assert_eq!(lease.loss(), Some("revoked"));
        }
    }

    #[tokio::test]
    async fn browser_approvals_enforce_decline_expiry_and_revocation() {
        let manager = Permissions::default();
        let task = task();
        manager.enable();
        manager.start_task(&task);
        let mut scope = proposal(Lifetime::Task);
        scope.capability = Capability::BrowserNavigation;
        scope.path = PathBuf::from("https://example.com");
        scope.label = "https://example.com".into();
        scope.directory = false;
        assert!(manager.request(&task, scope.clone()).is_none());
        manager.enable_browser();
        assert!(manager.request(&task, proposal(Lifetime::Task)).is_none());
        let mut denied = manager.request(&task, scope.clone()).unwrap();
        assert!(manager.decide(denied.ticket.code, false));
        assert_eq!(denied.wait().await, Decision::Denied);
        assert!(denied.install(FileGrants::default()).is_none());

        scope.capability = Capability::BrowserInspect;
        let mut approval = manager.request(&task, scope.clone()).unwrap();
        assert!(manager.decide(approval.ticket.code, true));
        assert_eq!(approval.wait().await, Decision::Approved);
        let id = approval.install(FileGrants::default()).unwrap();
        let lease = manager
            .browser_lease(&task, &id, scope.capability, &scope.label)
            .unwrap();
        assert!(
            manager
                .browser_lease(&task, &id, scope.capability, "https://docs.rs")
                .is_none()
        );
        assert_eq!(manager.revoke(Some(&id)), (1, false));
        assert_eq!(lease.loss(), Some("revoked"));

        scope.capability = Capability::BrowserTabs;
        scope.label = "isolated Chrome".into();
        scope.path = PathBuf::from(&scope.label);
        scope.lifetime = Lifetime::Temporary;
        scope.seconds = Some(5);
        let mut approval = manager.request(&task, scope.clone()).unwrap();
        assert!(manager.decide(approval.ticket.code, true));
        assert_eq!(approval.wait().await, Decision::Approved);
        let id = approval.install(FileGrants::default()).unwrap();
        manager.state.lock().unwrap().grants[0].access.lease.expires = Some(Instant::now());
        assert!(
            manager
                .browser_lease(&task, &id, scope.capability, &scope.label)
                .is_none()
        );
    }

    #[tokio::test]
    async fn visual_action_confirmation_is_cancelled_when_its_local_grant_is_revoked() {
        let permissions = Permissions::default();
        let task = task();
        permissions.enable();
        permissions.enable_visual();
        permissions.start_task(&task);
        let mut source = proposal(Lifetime::Task);
        source.capability = Capability::VisualInteract;
        source.label = "visual-fixture".to_owned();
        source.directory = false;
        let mut request = permissions.request(&task, source.clone()).unwrap();
        assert!(permissions.decide(request.ticket.code, true));
        assert_eq!(request.wait().await, Decision::Approved);
        let id = request.install(FileGrants::default()).unwrap();
        let lease = permissions
            .scoped_lease(&task, &id, source.capability, &source.label)
            .unwrap();
        let mut notices = permissions.notices();
        let (decision, ()) = tokio::join!(
            permissions.confirm_action(&task, "one temporary practice action".into(), vec![lease]),
            async {
                notices.changed().await.unwrap();
                let code = notices.borrow_and_update().as_ref().unwrap().code;
                assert_eq!(permissions.revoke(Some(&id)), (1, true));
                assert!(!permissions.decide(code, true));
            }
        );
        assert_eq!(decision, Decision::Cancelled);
        assert!(
            permissions
                .scoped_lease(&task, &id, source.capability, &source.label)
                .is_none()
        );
    }
}
