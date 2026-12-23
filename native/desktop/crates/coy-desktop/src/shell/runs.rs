//! What the window does with the runs of ultracode: it asks for them when a session is opened, hands each session's to its message
//! field and its conversation, and stops one when the person says so.

use coy_presentation::{Run, RunFiles, RunState};

use super::*;
use crate::confirm::{Question, ask};
use crate::run_strip::{GoesOn, RunStrip, StripEvent, WorksFor};

impl Core {
    /// `ultracode/stop`: ends a run and answers when none of its agents works any more. What they found stays.
    pub async fn stop_run(client: Arc<Client>, run: String) -> Result<(), ClientError> {
        client.call_raw("ultracode/stop", serde_json::json!({ "runId": run }), Default::default()).await.map(drop)
    }

    /// `ultracode/read`: a run with its script.
    pub async fn read_run(client: Arc<Client>, run: String) -> Result<RunFiles, ClientError> {
        let answer = client.call_raw("ultracode/read", serde_json::json!({ "runId": run }), Default::default()).await?;
        serde_json::from_value(answer).map_err(|error| ClientError::ProtocolViolation(format!("ultracode/read: {error}")))
    }
}

impl Shell {
    /// Asks for the runs that a session conducts.
    pub(super) fn list_runs(&self, thread: String) {
        let Some(core) = &self.core else { return };
        let model = core.model.clone();
        // What was asked goes on without its answer being waited for here: the model tells of it.
        drop(core.spawn(async move {
            if let Err(error) = model.list_runs(&thread).await {
                log::warn!("ultracode/list: {error}");
            }
        }));
    }

    /// The link is back, and what the runs did meanwhile was not heard.
    pub(super) fn list_all_runs(&self) {
        for tab in self.tabs.iter().filter(|tab| tab.opened) {
            tab.thread_id.clone().into_iter().for_each(|thread| self.list_runs(thread));
        }
    }

    /// Hands the runs to the message fields and the conversations.
    pub(super) fn sync_runs(&mut self, cx: &mut Context<Self>) {
        // Without a core nobody can say that a run goes on.
        let model = self.core.as_ref().map(|core| core.model.clone());
        let going = |thread: &str| model.iter().flat_map(|model| model.runs(thread)).filter(|run| run.state == RunState::Running).collect::<Vec<_>>();
        let all: HashSet<String> = self.tabs.iter().filter_map(|tab| tab.thread_id.as_deref()).flat_map(going).map(|run| run.id.clone()).collect();
        self.stopping_runs.retain(|run| all.contains(run));
        let reached = self.state.status == LinkStatus::Ready;
        for tab in &mut self.tabs {
            let Some(thread) = tab.thread_id.as_deref() else { continue };
            // The core does not say it of the agent's session: the runs of an open session do, and it stays known once that is closed.
            if tab.works_for.is_none() {
                let found = model.as_ref().and_then(|model| model.run_of(thread));
                tab.works_for = found.map(|(thread, run)| WorksFor { thread, run: run.id.clone(), name: run.name.clone() });
            }
            let shown = |run: &Run| tab.transcript.as_ref().is_some_and(|transcript| transcript.read(cx).has_run(&run.id));
            let runs = going(thread).into_iter().map(|run| GoesOn { shown: shown(&run), run }).collect();
            let strip = tab.composer.read(cx).runs().clone();
            strip.update(cx, |strip, cx| strip.set(runs, &self.stopping_runs, tab.works_for.clone(), cx));
            if let Some(transcript) = &tab.transcript {
                transcript.update(cx, |transcript, cx| transcript.set_stopping(&self.stopping_runs, reached, cx));
            }
        }
    }

    pub(super) fn follow_strip(strip: &Entity<RunStrip>, window: &Window, cx: &mut Context<Self>) -> Subscription {
        cx.subscribe_in(strip, window, |this, strip, event: &StripEvent, window, cx| {
            let own = this.tabs.iter().find(|tab| tab.composer.read(cx).runs() == strip).and_then(|tab| tab.thread_id.clone());
            let Some(own) = own else { return };
            match event {
                StripEvent::Show { thread, run } => this.show_run(thread.clone().unwrap_or(own), run.clone(), window, cx),
                StripEvent::Stop(run) => this.stop_run(own, run.clone(), window, cx),
            }
        })
    }

    /// Shows the session that conducts a run, at the run's card.
    pub(super) fn show_run(&mut self, thread: String, run: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.active_thread() != Some(thread.as_str()) {
            self.show_session(thread.clone(), window, cx);
            // What was pressed stands in the other session, and the keys would go there.
            if let Some(tab) = self.tabs.get(self.active) {
                tab.composer.update(cx, |composer, cx| composer.focus(window, cx));
            }
        }
        let shown = self.tabs.get(self.active).filter(|tab| tab.thread_id.as_ref() == Some(&thread));
        if let Some(transcript) = shown.and_then(|tab| tab.transcript.clone()) {
            transcript.update(cx, |transcript, cx| transcript.show_run(run, cx));
        }
    }

    /// Stops a run. While several of its agents work, the person is asked first.
    pub(super) fn stop_run(&mut self, thread: String, run: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(core) = &self.core else { return };
        let Some(goes_on) = core.model.runs(&thread).into_iter().find(|held| held.id == run && held.state == RunState::Running) else { return };
        let working = goes_on.agents.running;
        if working < 2 {
            return self.stop_run_now(run, cx);
        }
        let about = t_with(
            cx,
            "{{count}} agents of “{{name}}” are working and stop with it. The answers that are already there are kept.",
            &[("count", Arg::Int(working.into())), ("name", Arg::Str(&goes_on.name))],
        );
        let shell = cx.entity().downgrade();
        ask(Question { title: t(cx, "Stop the run?"), about, confirm: t(cx, "Stop"), look: ButtonVariant::Danger }, window, cx, move |_, cx| {
            let _ = shell.update(cx, |shell, cx| shell.stop_run_now(run, cx));
        });
    }

    fn stop_run_now(&mut self, run: String, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else { return };
        // A second press says nothing new.
        if !self.stopping_runs.insert(run.clone()) {
            return;
        }
        let stopping = core.spawn(Core::stop_run(core.client.clone(), run.clone()));
        self.sync_runs(cx);
        cx.spawn(async move |this, cx| {
            let result = stopping.await;
            let _ = this.update(cx, |shell, cx| {
                shell.stopping_runs.remove(&run);
                shell.sync_runs(cx);
                shell.report(result, cx);
            });
        })
        .detach();
    }

    /// Reads the script of a run for the card that shows it.
    pub(super) fn read_run(&mut self, transcript: Entity<TranscriptView>, run: String, cx: &mut Context<Self>) {
        let reading = self.core.as_ref().map(|core| core.spawn(Core::read_run(core.client.clone(), run.clone())));
        cx.spawn(async move |_, cx| {
            let read = match reading {
                Some(reading) => reading.await,
                None => None,
            };
            cx.update(|cx| {
                let script = match read {
                    Some(Ok(files)) => Ok(files.script),
                    Some(Err(error)) => Err(crate::account::error_text(&error)),
                    None => Err(t(cx, "Not connected").to_string()),
                };
                transcript.update(cx, |transcript, cx| transcript.tell_script(&run, script, cx));
            });
        })
        .detach();
    }
}
