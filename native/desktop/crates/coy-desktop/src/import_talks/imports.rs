//! The import that runs, or the last one until somebody has seen its end. The whole program has one of these: an import goes on without the dialog
//! that has started it, and any window can show it.

use gpui_kit::*;
use mixdog_app_server_client::RpcNotification;
use serde::Deserialize;
use serde_json::json;

use super::job::{Job, State};
use crate::connection::Core;
use crate::extensions::call;

/// Carries each change of an import.
pub const PROGRESS: &str = "import/progress/updated";
const READ: &str = "import/getConversationImportJobs";
const STOP: &str = "import/cancelConversationImport";

#[derive(Default)]
pub struct Imports {
    core: Option<Core>,
    /// Counts the connections: an answer of an earlier one says nothing about this one.
    link: usize,
    job: Option<Job>,
    /// How many dialogs are open.
    dialogs: usize,
}

#[derive(Default)]
struct Shared(Option<Entity<Imports>>);

impl Global for Shared {}

#[derive(Deserialize)]
struct Told {
    job: Job,
}

#[derive(Deserialize)]
struct Jobs {
    jobs: Vec<Job>,
}

impl Imports {
    /// The one that the whole program has.
    pub fn shared(cx: &mut App) -> Entity<Imports> {
        if let Some(imports) = &cx.default_global::<Shared>().0 {
            return imports.clone();
        }
        let imports = cx.new(|_| Imports::default());
        cx.default_global::<Shared>().0 = Some(imports.clone());
        imports
    }

    pub fn set_core(&mut self, core: Option<Core>, cx: &mut Context<Self>) {
        (self.core, self.link) = (core, self.link + 1);
        self.read_again(cx);
    }

    pub fn is_told(&mut self, notification: &RpcNotification, cx: &mut Context<Self>) {
        match notification.params.clone().map(serde_json::from_value::<Told>) {
            Some(Ok(told)) => self.hears(told.job, cx),
            Some(Err(error)) => log::warn!("{PROGRESS} does not read: {error}"),
            None => {}
        }
    }

    fn hears(&mut self, told: Job, cx: &mut Context<Self>) {
        if Job::follows(&told, self.job.as_ref()) {
            self.job = Some(told);
            cx.notify();
        }
    }

    /// An import has been started here. It takes the place of one that has ended.
    pub fn begins(&mut self, job: Job, cx: &mut Context<Self>) {
        // The first news of it may have been faster than the answer.
        if self.job.as_ref().is_none_or(|held| held.job_id != job.job_id || held.seq < job.seq) {
            self.job = Some(job);
        }
        cx.notify();
    }

    /// Asks the core how it stands, where news may have been missed.
    pub fn read_again(&mut self, cx: &mut Context<Self>) {
        let Some(core) = &self.core else { return };
        let (asked, link) = (core.spawn(call(core.client.clone(), READ, json!({}))), self.link);
        let followed = self.job.as_ref().map(|job| job.job_id.clone());
        cx.spawn(async move |this, cx| {
            let answer = match asked.await {
                Some(Ok(answer)) => answer,
                Some(Err(error)) => return log::debug!("{READ}: {error}"),
                None => return,
            };
            let Ok(Jobs { jobs }) = serde_json::from_value(answer).inspect_err(|error| log::warn!("{READ} does not read: {error}")) else { return };
            let _ = this.update(cx, |imports, cx| {
                if imports.link != link {
                    return;
                }
                // One that was asked about, and not one that has been started since.
                let forgotten = |job: &&mut Job| Some(&job.job_id) == followed.as_ref() && jobs.iter().all(|known| known.job_id != job.job_id);
                if let Some(job) = imports.job.as_mut().filter(forgotten) {
                    job.interrupt();
                    cx.notify();
                }
                jobs.into_iter().for_each(|job| imports.hears(job, cx));
            });
        })
        .detach();
    }

    pub fn job(&self) -> Option<&Job> {
        self.job.as_ref()
    }

    /// Ends it after the conversation that it is at.
    pub fn stop(&mut self, cx: &mut Context<Self>) {
        let (Some(core), Some(job)) = (&self.core, self.job.as_mut().filter(|job| job.state == State::Running)) else { return };
        let (asked, id) = (core.spawn(call(core.client.clone(), STOP, json!({ "params": { "jobId": job.job_id } }))), job.job_id.clone());
        job.state = State::Stopping;
        cx.spawn(async move |this, cx| {
            let answer = asked.await;
            let _ = this.update(cx, |imports, cx| match answer {
                Some(Ok(job)) => {
                    if let Ok(job) = serde_json::from_value(job) {
                        imports.hears(job, cx);
                    }
                }
                Some(Err(error)) => {
                    log::warn!("{STOP}: {error}");
                    // It goes on, and can be told once more.
                    if let Some(job) = imports.job.as_mut().filter(|job| job.job_id == id && job.state == State::Stopping) {
                        job.state = State::Running;
                        cx.notify();
                    }
                }
                None => {}
            });
        })
        .detach();
        cx.notify();
    }

    /// Somebody has seen how it ended.
    pub fn is_seen(&mut self, cx: &mut Context<Self>) {
        if self.job.take_if(|job| !job.goes_on()).is_some() {
            cx.notify();
        }
    }

    pub fn dialog_opens(&mut self, cx: &mut Context<Self>) {
        self.dialogs += 1;
        cx.notify();
    }

    pub fn dialog_closes(&mut self, cx: &mut Context<Self>) {
        self.dialogs = self.dialogs.saturating_sub(1);
        cx.notify();
    }

    /// The one that has ended while no dialog was there to show it.
    pub fn to_tell(&self) -> Option<&Job> {
        self.job.as_ref().filter(|job| self.dialogs == 0 && !job.goes_on())
    }
}
