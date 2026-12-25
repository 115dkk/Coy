//! Coy: the session's way back from a turn that another model finished for a stopped one (ADR 0037). The actor takes it by itself, from what
//! the header says and without asking anybody: when the run has ended, however it ended, and when a session is opened whose core died in the
//! middle of such a turn. No turn starts in between, so the next prompt goes to the session's own model.

use super::*;

impl SessionActor {
    pub(super) fn give_back_lent_turn(&mut self) {
        let Some(change) = mixdog_agent::lent_turn::header::give_back(&self.projected.header, self.deps.clock.now_ms()) else { return };
        let meta = Record::Meta(MetaRecord { op: None, change: Slot::Inline(change) });
        // The window that waits to be shown at the turn's end is the picked model's too.
        self.held_display = None;
        let (ack, stored) = oneshot::channel();
        self.accept_record(meta, Class::Control, Display::None, Vec::new(), vec![Effect::MarkAck(ack)]);
        // How full the window is gets read from the stored header, which is the picked model's until the record is in.
        self.status_applied = self.next_status_pass();
        let jobs = self.jobs_tx.clone();
        tokio::spawn(async move {
            if matches!(stored.await, Ok(Ok(()))) {
                let _ = jobs.send(JobDone::OwnModelAgain);
            }
        });
        // What is held of the last request is the picked model's: a question asked beside the conversation starts from the session's own.
        self.deps.side.forget(&self.id, crate::session::turn_ops::SideEnd::Route);
    }

    /// A notice of the run says why the turn ends without an answer, with the reasons of both models: the turn's end does not say one of them
    /// again.
    pub(super) fn note_told_end(&mut self, notice: Option<&mixdog_agent::env::NoticePayload>) {
        if notice.is_some_and(|notice| mixdog_agent::lent_turn::tell::says_the_end(&notice.code))
            && let Some(run) = self.run.as_mut()
        {
            run.told_end = true;
        }
    }
}
