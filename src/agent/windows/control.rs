use super::super::tools::{ToolCancellation, ToolError, ToolResult};
pub(crate) use crate::permissions::ApprovalNotice;
pub(super) use crate::permissions::next_id;
use crate::permissions::{ApprovalGate, Decision};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::sync::watch;

pub(in crate::agent) const APPROVAL_SECS: u64 = crate::permissions::REQUEST_SECONDS;
#[derive(Clone, Default)]
pub(crate) struct DesktopGrant {
    pub(crate) launch: bool,
    pub(crate) windows: bool,
    pub(crate) audio: bool,
    approvals: Option<Arc<ApprovalGate>>,
}

impl DesktopGrant {
    pub(crate) fn approval_metrics(&self) -> [u64; 3] {
        self.approvals
            .as_ref()
            .map_or([0; 3], |gate| gate.metrics())
    }

    pub(crate) fn typed(launch: bool, windows: bool, audio: bool) -> Self {
        Self {
            launch,
            windows,
            audio,
            approvals: (launch || audio).then(Arc::default),
        }
    }

    pub(crate) fn enabled(&self) -> bool {
        self.launch || self.windows || self.audio
    }

    pub(crate) fn model_permissions(&self) -> Value {
        Self::permission_state(self.flags())
    }

    pub(crate) fn flags(&self) -> [bool; 3] {
        [self.launch, self.windows, self.audio]
    }

    pub(crate) fn permission_state([launch, windows, audio]: [bool; 3]) -> Value {
        json!({
            "--allow-app-launch": launch,
            "--allow-window-management": windows,
            "--allow-audio-control": audio,
            "graceful_close": false
        })
    }

    pub(crate) fn notices(&self) -> watch::Receiver<Option<ApprovalNotice>> {
        self.approvals
            .as_ref()
            .map_or_else(|| watch::channel(None).1, |a| a.notices())
    }

    pub(crate) fn decide(&self, code: u64, allow: bool) -> bool {
        self.approvals
            .as_ref()
            .is_some_and(|gate| gate.decide(code, allow))
    }

    pub(super) fn confirm(&self, summary: String, cancel: &ToolCancellation) -> ToolResult<()> {
        cancel.check()?;
        let approvals = self.approvals.as_ref().ok_or(ToolError::Confirmation)?;
        let mut ticket = approvals
            .begin(summary, None, Duration::from_secs(APPROVAL_SECS))
            .ok_or(ToolError::Confirmation)?;
        loop {
            cancel.check()?;
            if let Some(decision) = ticket.try_decision() {
                return match decision {
                    Decision::Approved => Ok(()),
                    Decision::Denied => Err(ToolError::ConfirmationDenied),
                    Decision::Expired => Err(ToolError::ConfirmationExpired),
                    Decision::Cancelled => Err(ToolError::Cancelled),
                };
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

#[derive(Default)]
pub(in crate::agent) struct ActionLog {
    seen: Mutex<HashSet<String>>,
    outcomes: Mutex<Vec<(&'static str, &'static str)>>,
}

impl ActionLog {
    pub(in crate::agent) fn admit(
        &self,
        action: &'static str,
        request: &Value,
        cancel: &ToolCancellation,
    ) -> ToolResult<()> {
        cancel.check()?;
        if !self
            .seen
            .lock()
            .unwrap()
            .insert(format!("{action}:{request}"))
        {
            return Err(ToolError::DuplicateAction);
        }
        cancel.check()
    }

    pub(in crate::agent) fn record(&self, action: &'static str, status: &'static str) {
        self.outcomes.lock().unwrap().push((action, status));
    }

    pub(in crate::agent) fn take(&self) -> Vec<(&'static str, &'static str)> {
        std::mem::take(&mut *self.outcomes.lock().unwrap())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::agent) struct Target {
    pub window_id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::agent) struct AppTarget {
    pub application_id: String,
}

pub(super) fn outcome(
    action: &'static str,
    request: Value,
    submitted: bool,
    status: &'static str,
    observed: Value,
) -> Value {
    json!({
        "action": action, "validated_request": request, "permission": "granted",
        "attempted": true, "api_accepted": submitted, "outcome": status, "observed": observed
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn approval_is_specific_single_use_and_refusal_blocks_the_operation() {
        let grant = DesktopGrant::typed(true, false, false);
        let mut notices = grant.notices();
        for allow in [false, true] {
            let worker = grant.clone();
            let (done, outcome) = tokio::sync::oneshot::channel();
            std::thread::spawn(move || {
                let result =
                    worker.confirm("Open the fixture app".into(), &ToolCancellation::default());
                done.send(result).unwrap();
            });
            tokio::time::timeout(Duration::from_secs(2), notices.changed())
                .await
                .unwrap()
                .unwrap();
            let prompt = notices.borrow_and_update().clone().expect("pending action");
            assert_eq!(prompt.summary, "Open the fixture app");
            assert!(!grant.decide(prompt.code + 1, true));
            assert!(grant.decide(prompt.code, allow));
            assert!(!grant.decide(prompt.code, true));
            assert_eq!(outcome.await.unwrap().is_ok(), allow);
            assert!(!grant.decide(prompt.code, true));
            // Skip the final 'no pending action' notification before the next request.
            assert!(notices.borrow_and_update().is_none());
        }
    }

    #[test]
    fn same_action_is_never_reissued_after_an_uncertain_outcome() {
        let log = ActionLog::default();
        let cancel = ToolCancellation::default();
        let request = json!({"window_id":"fixture","x":-10,"width":400});
        log.admit("move_resize_window", &request, &cancel).unwrap();
        log.record("move_resize_window", "partial");
        assert!(matches!(
            log.admit("move_resize_window", &request, &cancel),
            Err(ToolError::DuplicateAction)
        ));
        let stored = log.take();
        assert_eq!(stored, [("move_resize_window", "partial")]);
        let result = outcome(
            "move_resize_window",
            request.clone(),
            true,
            "partial",
            json!({"width":395}),
        );
        assert_eq!(result["api_accepted"], true);
        assert_eq!(result["outcome"], "partial");
        assert_eq!(result["observed"]["width"], 395);
        assert!(matches!(
            log.admit("move_resize_window", &request, &cancel),
            Err(ToolError::DuplicateAction)
        ));
    }
}
