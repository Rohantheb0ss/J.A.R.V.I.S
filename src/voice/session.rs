use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Trigger {
    Space,
    Enter,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Phase {
    Connecting,
    Ready,
    Listening(Trigger),
    Processing,
    Speaking,
    Draining,
    Interrupted,
    Reconnecting,
    Disconnected,
    Exiting,
}

pub(super) struct Conversation {
    pub(super) phase: Phase,
    generation_done: bool,
    activity_open: bool,
    pub(super) heard_audio: bool,
}

impl Conversation {
    pub(super) fn new(phase: Phase) -> Self {
        Self {
            phase,
            generation_done: false,
            activity_open: false,
            heard_audio: false,
        }
    }

    pub(super) fn connected(&mut self) {
        if matches!(self.phase, Phase::Connecting | Phase::Reconnecting) {
            self.phase = Phase::Ready;
        }
    }

    pub(super) fn listen(&mut self, trigger: Trigger) -> bool {
        if self.phase != Phase::Ready {
            return false;
        }
        self.phase = Phase::Listening(trigger);
        self.generation_done = false;
        self.heard_audio = false;
        true
    }

    pub(super) fn announce_task_result(&mut self) {
        debug_assert!(self.notification_ready());
        self.phase = Phase::Processing;
        self.generation_done = false;
        self.heard_audio = false;
    }

    pub(super) fn notification_ready(&self) -> bool {
        // Escape can leave a manual activity open for the next push-to-talk turn.
        self.phase == Phase::Ready && !self.activity_open
    }

    pub(super) fn begin_activity(&mut self) -> bool {
        !std::mem::replace(&mut self.activity_open, true)
    }

    pub(super) fn stop_listening(&mut self, has_audio: bool) {
        if has_audio {
            self.activity_open = false;
            self.phase = Phase::Processing;
        } else {
            self.phase = Phase::Ready;
        }
    }

    pub(super) fn accepts_audio(&self) -> bool {
        matches!(self.phase, Phase::Processing | Phase::Speaking) && !self.generation_done
    }

    pub(super) fn received_audio(&mut self) {
        self.heard_audio = true;
        self.phase = Phase::Speaking;
    }

    pub(super) fn generating_finished(&mut self) {
        self.generation_done = true;
    }

    pub(super) fn continue_generation(&mut self) {
        if matches!(self.phase, Phase::Processing | Phase::Speaking) {
            self.generation_done = false;
        }
    }

    pub(super) fn can_resume_generation(&self) -> bool {
        matches!(self.phase, Phase::Draining | Phase::Ready) && !self.activity_open
    }

    pub(super) fn can_finish_generation(&self) -> bool {
        matches!(self.phase, Phase::Processing | Phase::Speaking)
    }

    pub(super) fn resume_generation(&mut self) {
        debug_assert!(self.can_resume_generation());
        self.phase = Phase::Processing;
        self.generation_done = false;
    }

    /// Return whether Escape must signal new activity to interrupt server generation.
    pub(super) fn interrupt(&mut self) -> bool {
        let generating = self.accepts_audio();
        if matches!(self.phase, Phase::Processing | Phase::Speaking) {
            self.phase = Phase::Interrupted;
        }
        generating && self.begin_activity()
    }

    pub(super) fn provider_interrupted(&mut self) {
        self.phase = Phase::Interrupted;
        self.generation_done = true;
    }

    pub(super) fn turn_finished(&mut self) {
        if matches!(
            self.phase,
            Phase::Processing | Phase::Speaking | Phase::Interrupted
        ) {
            self.generation_done = true;
            self.phase = Phase::Draining;
        }
    }

    pub(super) fn playback_finished(&mut self) -> bool {
        if self.phase != Phase::Draining {
            return false;
        }
        self.phase = Phase::Ready;
        true
    }
}

#[derive(Default)]
pub(super) struct Recovery {
    pub(super) handle: Option<String>,
    pub(super) checkpoint_current: bool,
    attempts: usize,
}

impl Recovery {
    pub(super) fn checkpoint(&mut self, handle: String, turn_active: bool) {
        self.handle = Some(handle);
        self.checkpoint_current = !turn_active;
    }

    pub(super) fn fresh_session(&mut self) {
        self.handle = None;
        self.checkpoint_current = false;
    }

    pub(super) fn healthy(&mut self) {
        self.attempts = 0;
    }

    pub(super) fn next_retry(&mut self) -> Option<Duration> {
        let seconds = *[1, 2, 4].get(self.attempts)?;
        self.attempts += 1;
        Some(Duration::from_secs(seconds))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ready() -> Conversation {
        let mut session = Conversation::new(Phase::Connecting);
        assert!(!session.listen(Trigger::Space));
        session.connected();
        assert_eq!(session.phase, Phase::Ready);
        session
    }

    #[test]
    fn five_turns_share_one_connected_session() {
        let mut session = ready();
        for _ in 0..5 {
            assert!(session.listen(Trigger::Space));
            assert!(session.begin_activity());
            assert!(!session.begin_activity());
            session.stop_listening(true);
            assert_eq!(session.phase, Phase::Processing);
            assert!(!session.heard_audio);
            assert!(session.accepts_audio());
            session.received_audio();
            session.turn_finished();
            assert!(session.playback_finished());
        }
    }

    #[test]
    fn waits_for_server_turn_and_local_playback_separately() {
        let mut session = ready();
        session.listen(Trigger::Enter);
        session.stop_listening(true);
        session.received_audio();
        assert_eq!(session.phase, Phase::Speaking);
        assert!(!session.playback_finished());
        session.generating_finished();
        assert!(!session.accepts_audio());
        assert!(!session.playback_finished());
        session.turn_finished();
        assert_eq!(session.phase, Phase::Draining);
        assert!(!session.listen(Trigger::Space));
        assert!(session.playback_finished());
    }

    #[test]
    fn interrupt_rejects_stale_audio_and_reuses_open_activity() {
        let mut session = ready();
        session.listen(Trigger::Enter);
        session.begin_activity();
        session.stop_listening(true);
        session.received_audio();
        assert!(session.interrupt());
        assert!(!session.interrupt());
        assert!(!session.accepts_audio());
        assert!(!session.listen(Trigger::Enter));
        session.provider_interrupted();
        session.turn_finished();
        assert!(!session.accepts_audio());
        assert!(session.playback_finished());
        assert!(!session.accepts_audio());
        assert!(session.listen(Trigger::Enter));
        assert!(!session.accepts_audio());
        assert!(!session.begin_activity());
        session.stop_listening(true);
        assert!(session.accepts_audio());
    }

    #[test]
    fn escape_after_generation_finishes_only_mutes_playback() {
        let mut session = ready();
        session.listen(Trigger::Enter);
        session.stop_listening(true);
        session.received_audio();
        session.generating_finished();
        assert!(!session.interrupt());
        assert_eq!(session.phase, Phase::Interrupted);
        session.turn_finished();
        assert!(session.playback_finished());
        session.listen(Trigger::Enter);
        assert!(session.begin_activity());
    }

    #[test]
    fn empty_recording_can_be_retried_without_synthetic_turn() {
        let mut session = ready();
        session.listen(Trigger::Enter);
        session.stop_listening(false);
        assert_eq!(session.phase, Phase::Ready);
        assert!(session.listen(Trigger::Space));
        assert!(session.begin_activity());
    }

    #[test]
    fn retries_are_bounded_and_fresh_sessions_drop_checkpoints() {
        let mut recovery = Recovery::default();
        recovery.checkpoint("checkpoint".into(), false);
        assert!(recovery.checkpoint_current);
        assert_eq!(recovery.next_retry(), Some(Duration::from_secs(1)));
        assert_eq!(recovery.handle.as_deref(), Some("checkpoint"));
        recovery.checkpoint("later".into(), true);
        assert!(!recovery.checkpoint_current);
        recovery.fresh_session();
        assert!(recovery.handle.is_none());
        assert_eq!(recovery.next_retry(), Some(Duration::from_secs(2)));
        assert_eq!(recovery.next_retry(), Some(Duration::from_secs(4)));
        assert_eq!(recovery.next_retry(), None);
        recovery.healthy();
        assert_eq!(recovery.next_retry(), Some(Duration::from_secs(1)));
    }

    #[test]
    fn reconnect_starts_without_old_turn_audio_or_activity() {
        let mut previous = ready();
        previous.listen(Trigger::Enter);
        previous.begin_activity();
        previous.phase = Phase::Disconnected;
        assert!(!previous.accepts_audio());
        let mut resumed = Conversation::new(Phase::Reconnecting);
        assert!(!resumed.listen(Trigger::Space));
        resumed.connected();
        assert!(resumed.listen(Trigger::Space));
        assert!(resumed.begin_activity());
        resumed.phase = Phase::Exiting;
        assert!(!resumed.accepts_audio());
        assert!(!resumed.listen(Trigger::Space));
    }
}
