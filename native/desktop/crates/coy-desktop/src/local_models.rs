//! Settings, Local models (docs/adr/0062): whether models can run on this computer, those that are here or on their way, and those to install.
//! One that is here can be measured with other settings, and runs with the fastest from then on (docs/adr/0064).
//!
//! The core has all of it and pushes it with each change ([`status`] reads it). This holds what it does not: what the person wants once the
//! runtime is there, and what a call came to. [`rows`] is how a model looks, [`find`] the search on Hugging Face.

mod find;
mod rows;
mod status;

use std::collections::BTreeSet;
use std::time::Duration;

use coy_i18n::{Arg, Strings};
use coy_presentation::settings::routes::RoutePick;
use coy_presentation::settings::words as settings_words;
use gpui_kit::component::button::ButtonVariant;
use gpui_kit::component::select::{Select, SelectEvent, SelectItem, SelectState};
use gpui_kit::component::v_flex;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use mixdog_app_server_client::{ClientError, ProtocolClient, StoreChange};
use mixdog_protocol::SectionName;
use serde_json::{Value, json};

use crate::account::{error_text, reason};
use crate::confirm::{self, Question};
use crate::connection::Core;
use crate::extensions::{call, title};
use crate::fonts;
use crate::strings::{I18n, elapsed, size, t, t_with};
use crate::theme::AppTheme;
use crate::widgets::{self, Look, fact};
use crate::windows;

use find::Find;
use rows::progress;
use status::{Card, Cards, Job, Phase, Stands, State, Status};

/// Coy's own models, as a route names their provider.
const PROVIDER: &str = "mixdog-local";
/// The program that runs the models, by its name.
const RUNTIME: &str = "llama.cpp";

const START: &str = "localProvider/startLocalProviderInstallation";
const CANCEL: &str = "localProvider/cancelLocalProviderInstallation";
const DISCARD: &str = "localProvider/discardLocalProviderInstallation";
const DETAILS: &str = "localProvider/getLocalProviderModelDetails";
const DELETE: &str = "localProvider/deleteLocalProviderModel";
const MAINTAIN: &str = "localProvider/startLocalProviderModelMaintenance";
const LOOK_FOR_UPDATE: &str = "localProvider/checkLocalProviderRuntimeUpdate";
const UPDATE: &str = "localProvider/installLocalProviderRuntimeUpdate";
const SET_REST: &str = "localProvider/setLocalProviderIdleTtl";
const SWITCH: &str = "config/setBuiltinToolEnabled";

const NOT_HERE: &str = "Local models are not available for this system.";
const NOT_INSTALLED: &str = "Installation did not complete.";
const NOT_TUNED: &str = "The speed could not be optimized.";
const NOT_DONE: &str = "The action could not be completed.";
const NOT_UPDATED: &str = "llama.cpp could not be updated.";
const NOT_CHECKED: &str = "The check for updates failed.";
const FULL: &str = "The disk is almost full ({{free}} free). Free up space, then try again.";

/// So long a call holds its place after its answer: what has come of it is pushed beside that, and may be a little later.
const SETTLES: Duration = Duration::from_millis(300);

/// After so many seconds without a request a model leaves the memory. With 0 it stays.
const RESTS: [u32; 6] = [300, 900, 1800, 3600, 14_400, 0];
const STAYS: &str = "Stays in memory";

fn rest_label(seconds: u32, strings: &Strings) -> String {
    match seconds {
        0 => strings.t(STAYS).into_owned(),
        3600 => strings.t("After 1 hour").into_owned(),
        _ if seconds.is_multiple_of(3600) => strings.t_with("After {{hours}} hours", &[("hours", Arg::Int((seconds / 3600).into()))]),
        _ if seconds.is_multiple_of(60) => strings.t_with("After {{minutes}} minutes", &[("minutes", Arg::Int((seconds / 60).into()))]),
        _ => elapsed(strings, u64::from(seconds) * 1000),
    }
}

/// The choices, with what holds among them: an agent may have set anything.
fn rests(holds: u32) -> Vec<u32> {
    let mut rests = RESTS.to_vec();
    if !rests.contains(&holds) {
        let at = rests.iter().position(|rest| *rest == 0 || *rest > holds).unwrap_or(rests.len());
        rests.insert(at, holds);
    }
    rests
}

#[derive(Clone)]
struct Rest {
    seconds: u32,
    label: SharedString,
}

impl SelectItem for Rest {
    type Value = u32;

    fn title(&self) -> SharedString {
        self.label.clone()
    }

    fn value(&self) -> &u32 {
        &self.seconds
    }
}

/// The list of them, with the choices that it has.
struct RestChoice {
    choices: Vec<u32>,
    list: Entity<SelectState<Vec<Rest>>>,
    _subscription: Subscription,
}

/// What a call is about, and so where its failure is told.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Place {
    Runtime,
    /// Whether conversations can use the models.
    Switch,
    Model(String),
    Rest,
}

impl Place {
    fn of(job: &Job) -> Place {
        job.model().map_or(Place::Runtime, |id| Place::Model(id.to_owned()))
    }
}

/// Memory is sold and counted by 1024, and files by 1000: a card of 8 GB is to be one of 8 GB.
fn memory(bytes: u64) -> String {
    size((bytes as f64 / 1.024_f64.powi(3)) as u64)
}

/// The core's words, without the name of the part that says them and without its code for what they say.
fn core_words(words: &str) -> SharedString {
    let words = words.trim().trim_start_matches("[local-provider]").trim_start();
    let is_code = |word: &str| word.contains('_') && word.bytes().all(|letter| letter.is_ascii_lowercase() || letter == b'_');
    words.split_once(": ").filter(|(code, _)| is_code(code)).map_or(words, |(_, words)| words).to_owned().into()
}

/// What the core says of a call that it has refused, if it says something.
fn refusal(error: &ClientError) -> Option<SharedString> {
    match error {
        ClientError::Rpc(_) => reason(error).map(|words| core_words(&words)),
        _ => Some(error.to_string().into()),
    }
}

/// The models that wait for the runtime, which are to be started now that it is there.
fn granted(wishes: &mut Vec<String>, status: &Status) -> Vec<String> {
    if !status.runtime.installed {
        return Vec::new();
    }
    let is_there = |id: &str| status.installed().any(|model| model.id == id);
    std::mem::take(wishes).into_iter().filter(|id| !is_there(id)).collect()
}

pub struct LocalModelsPanel {
    core: Option<Core>,
    /// Counts the connections: an answer of an earlier one says nothing about this one.
    link: usize,
    status: Option<Status>,
    /// The models that the person wants, in the order they were asked for, while the runtime is still to come.
    wishes: Vec<String>,
    /// The calls that are on their way.
    asked: BTreeSet<Place>,
    /// What went wrong last, and the core's words for it.
    trouble: Option<(Place, SharedString, Option<SharedString>)>,
    /// What has been installed since the page was last left.
    new: Vec<String>,
    /// The person has seen that.
    new_was_seen: bool,
    find: Find,
    /// Made when the page is first drawn, and anew where another choice is among them.
    rest: Option<RestChoice>,
    following: Option<Task<()>>,
}

impl LocalModelsPanel {
    pub fn new(core: Option<Core>, cx: &mut Context<Self>) -> Self {
        let mut panel = LocalModelsPanel {
            core: None,
            link: 0,
            status: None,
            wishes: Vec::new(),
            asked: BTreeSet::new(),
            trouble: None,
            new: Vec::new(),
            new_was_seen: false,
            find: Find::default(),
            rest: None,
            following: None,
        };
        panel.set_core(core, cx);
        panel
    }

    pub fn set_core(&mut self, core: Option<Core>, cx: &mut Context<Self>) {
        self.link += 1;
        self.following = core.as_ref().map(|core| Self::follow(core, cx));
        (self.core, self.status, self.trouble) = (core, None, None);
        self.wishes.clear();
        self.asked.clear();
        self.new.clear();
        self.find.relink();
        self.read(cx);
        cx.notify();
    }

    /// Also while another page is shown: what was wanted goes on.
    fn follow(core: &Core, cx: &mut Context<Self>) -> Task<()> {
        use tokio::sync::broadcast::error::RecvError;
        let mut changes = core.client.store().subscribe();
        cx.spawn(async move |this, cx| {
            loop {
                match changes.recv().await {
                    Ok(StoreChange::Section { section: SectionName::ToolModules, .. }) | Err(RecvError::Lagged(_)) => {}
                    Err(RecvError::Closed) => break,
                    Ok(_) => continue,
                }
                if this.update(cx, |panel, cx| panel.read(cx)).is_err() {
                    break;
                }
            }
        })
    }

    fn read(&mut self, cx: &mut Context<Self>) {
        let section = self.core.as_ref().and_then(|core| core.section(SectionName::ToolModules, None));
        let Some(status) = section.as_ref().and_then(Status::read).filter(|status| self.status.as_ref() != Some(status)) else { return };
        if let Some(before) = &self.status {
            self.new.extend(status.new_since(before));
        }
        self.new.retain(|id| status.installed().any(|model| model.id == *id));
        for id in granted(&mut self.wishes, &status) {
            self.start(Some(id), cx);
        }
        self.status = Some(status);
        cx.notify();
    }

    /// The page goes off the screen: what is new has been told.
    pub fn left(&mut self) {
        if std::mem::take(&mut self.new_was_seen) {
            self.new.clear();
        }
    }

    /// Asks the core for something. What comes of it is seen in the status that it pushes, and a failure is told at `place`.
    fn ask(&mut self, place: Place, method: &'static str, params: Value, failed: &'static str, cx: &mut Context<Self>) {
        let Some(core) = &self.core else { return };
        let work = call(core.client.clone(), method, params);
        self.wait(place, work, failed, cx);
    }

    fn wait(&mut self, place: Place, work: impl Future<Output = Result<Value, ClientError>> + Send + 'static, failed: &'static str, cx: &mut Context<Self>) {
        let Some(core) = &self.core else { return };
        let (asked, link) = (core.spawn(work), self.link);
        self.trouble = None;
        self.asked.insert(place.clone());
        cx.spawn(async move |this, cx| {
            let answer = asked.await;
            if let Some(Ok(_)) = answer {
                cx.background_executor().timer(SETTLES).await;
            }
            let _ = this.update(cx, |panel, cx| {
                if panel.link != link {
                    return;
                }
                panel.asked.remove(&place);
                if let Some(Err(error)) = answer {
                    panel.fail(place, failed, &error, cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn fail(&mut self, place: Place, failed: &'static str, error: &ClientError, cx: &mut Context<Self>) {
        log::warn!("{failed} {error}: {}", error_text(error));
        // What cannot begin with the runtime does not wait for it either, and the person hears it where they have pressed.
        let place = match place {
            Place::Runtime if !self.wishes.is_empty() => Place::Model(std::mem::take(&mut self.wishes).swap_remove(0)),
            place => place,
        };
        self.trouble = Some((place, t(cx, failed), refusal(error)));
        cx.notify();
    }

    // ── what a person can do ──

    /// Installs a model, or goes on with it. Without the runtime that comes first, and the model by itself after it.
    fn install(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(status) = &self.status else { return };
        if status.runtime.installed {
            return self.start(Some(id), cx);
        }
        let comes = matches!(status.runtime_stands(), Some(Stands::Comes(_)));
        if !self.wishes.contains(&id) {
            self.wishes.push(id);
        }
        if !comes && !self.asked.contains(&Place::Runtime) {
            self.start(None, cx);
        }
        cx.notify();
    }

    /// `None` is the runtime.
    fn start(&mut self, model: Option<String>, cx: &mut Context<Self>) {
        match model {
            Some(id) => self.ask(Place::Model(id.clone()), START, json!({ "phase": "model", "modelId": id }), NOT_INSTALLED, cx),
            None => self.ask(Place::Runtime, START, json!({ "phase": "runtime" }), NOT_INSTALLED, cx),
        }
    }

    /// Has the core look for the fastest settings of an installed model.
    fn tune(&mut self, id: String, cx: &mut Context<Self>) {
        self.ask(Place::Model(id.clone()), MAINTAIN, json!({ "modelId": id, "operation": Phase::Tune }), NOT_TUNED, cx);
    }

    /// Stops a job. What has come of a download stays, and the settings of a model are those from before.
    fn cancel(&mut self, job: &Job, cx: &mut Context<Self>) {
        let Some(id) = &job.job_id else { return };
        self.ask(Place::of(job), CANCEL, json!({ "jobId": id }), NOT_DONE, cx);
    }

    /// Gives up what waits for the runtime.
    fn unwish(&mut self, id: &str, cx: &mut Context<Self>) {
        self.wishes.retain(|wish| wish != id);
        cx.notify();
    }

    /// Throws away what has come. Without the runtime nothing that waits for it can come.
    fn discard(&mut self, job: &Job, cx: &mut Context<Self>) {
        let place = Place::of(job);
        if place == Place::Runtime {
            self.wishes.clear();
        }
        self.ask(place, DISCARD, job.discards(), NOT_DONE, cx);
    }

    /// Asks the person, and deletes an installed model. The core names what goes, and deletes that and nothing else.
    fn delete(&mut self, id: String, name: SharedString, window: &mut Window, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else { return };
        let (place, link) = (Place::Model(id.clone()), self.link);
        let looking = core.spawn(call(core.client.clone(), DETAILS, json!({ "modelId": id })));
        self.trouble = None;
        self.asked.insert(place.clone());
        cx.spawn_in(window, async move |this, cx| {
            let answer = looking.await;
            let _ = this.update_in(cx, |panel, window, cx| {
                if panel.link != link {
                    return;
                }
                panel.asked.remove(&place);
                cx.notify();
                let details = match answer {
                    Some(Ok(details)) => details,
                    Some(Err(error)) => return panel.fail(place, NOT_DONE, &error, cx),
                    None => return,
                };
                let bytes = size(details["sizeBytes"].as_u64().unwrap_or_default());
                let about = "This frees {{size}} and cannot be undone. To use the model again, it has to be downloaded again.";
                let question = Question {
                    title: t_with(cx, "Delete {{name}}", &[("name", Arg::Str(&name))]),
                    about: t_with(cx, about, &[("size", Arg::Str(&bytes))]),
                    confirm: t(cx, "Delete"),
                    look: ButtonVariant::Danger,
                };
                let this = cx.weak_entity();
                confirm::ask(question, window, cx, move |_, cx| {
                    let _ = this.update(cx, |panel, cx| panel.ask(place, DELETE, json!({ "confirmationToken": details["confirmationToken"] }), NOT_DONE, cx));
                });
            });
        })
        .detach();
        cx.notify();
    }

    /// Takes a model from Hugging Face out of the list of which there is nothing on the disk.
    fn forget(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(core) = &self.core else { return };
        let (client, params) = (core.client.clone(), json!({ "modelId": id }));
        let work = async move {
            let details = call(client.clone(), DETAILS, params).await?;
            call(client, DELETE, json!({ "confirmationToken": details["confirmationToken"] })).await
        };
        self.wait(Place::Model(id), work, NOT_DONE, cx);
    }

    fn begin_with(&mut self, id: &str, cx: &mut Context<Self>) {
        self.new.retain(|new| new != id);
        let route = RoutePick { provider: PROVIDER.into(), model: id.to_owned(), effort: None, parameters: None };
        windows::begin_a_task_on(route, cx);
        cx.notify();
    }

    // ── how it looks ──

    fn trouble_at(&self, place: &Place, app: &AppTheme) -> Option<Div> {
        let (_, what, detail) = self.trouble.as_ref().filter(|(at, ..)| at == place)?;
        Some(widgets::error_notice(what.clone(), detail.clone(), app))
    }

    fn this_computer(&self, status: &Status, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let value = |words: String| widgets::quiet(widgets::facts([fact(words)]), app).text_color(app.text_soft);
        let mut rows = Vec::new();
        let card = |help: Option<SharedString>, control: Div, cx: &App| widgets::setting(t(cx, "Graphics card"), help, control, false, app);
        match status.cards() {
            _ if !status.platform_supported => {}
            Cards::There(cards) => {
                rows.extend(cards.iter().map(|Card { name, memory_bytes }| card(Some(name.clone().into()), value(memory(*memory_bytes)), cx)));
            }
            Cards::None => {
                // One of the other runtimes can do nothing without a card, and the models say that they are too large.
                let help = status.shares().then(|| t(cx, "The processor runs the models."));
                rows.push(widgets::setting(t(cx, "No graphics card"), help, div(), false, app));
            }
            Cards::NotYet => rows.push(card(Some(t(cx, "Detected as soon as llama.cpp is installed")), div(), cx)),
            Cards::Checking => rows.push(card(None, widgets::muted(t(cx, "Checking…"), app), cx)),
            Cards::Unread(why) => rows.push(card(Some(core_words(why)), widgets::muted(t(cx, "Could not be checked"), app), cx)),
        }
        let has = status.hardware.memory.and_then(|memory| memory.total_bytes);
        rows.extend(has.map(|bytes| widgets::setting(t(cx, "Memory (RAM)"), None, value(memory(bytes)), !status.platform_supported, app)));
        if status.platform_supported {
            let is_off = status.runtime.installed && !status.enabled;
            rows.push(self.runtime(status, !is_off, app, cx));
            rows.extend(is_off.then(|| {
                let idle = !self.asked.contains(&Place::Switch);
                let on = widgets::button("local-models-on", t(cx, "Turn on"), Look::Plain, idle, app).when(idle, |button| {
                    button.on_click(cx.listener(|this, _, _, cx| {
                        let on = json!({ "name": "localProvider", "enabled": true });
                        this.ask(Place::Switch, SWITCH, on, settings_words::THE_SETTING_COULD_NOT_BE_SAVED, cx)
                    }))
                });
                let parts = rows::Parts { buttons: vec![on.into_any_element()], notice: self.trouble_at(&Place::Switch, app), ..Default::default() };
                parts.row(div().child(title(t(cx, "Local models are switched off"), app)), true, app)
            }));
        }
        widgets::group(t(cx, "This computer"), None, rows, app).gap(px(10.))
    }

    /// The program that runs the models: whether it is there, how far its download is, and whether there is a newer one.
    fn runtime(&self, status: &Status, last: bool, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let runtime = &status.runtime;
        let idle = !self.asked.contains(&Place::Runtime);
        let stands = status.runtime_stands();
        // Its download is shown with the model that the person has pressed, and here only how far it is.
        let elsewhere = !self.wishes.is_empty();
        let mut parts = rows::Parts::default();
        let help = match &stands {
            Some(Stands::Comes(job)) if elsewhere => {
                let percent = job.percent().map(|percent| fact(format!("{percent:.0}%")));
                parts.says = Some(widgets::quiet(widgets::facts(percent), app));
                Some(t(cx, "Downloading…"))
            }
            Some(stands) if !elsewhere => {
                parts = self.job_parts(stands, None, app, cx);
                None
            }
            _ if runtime.installed => {
                let update = runtime.update.clone().unwrap_or_default();
                parts.says = Some(widgets::quiet(widgets::facts([fact(runtime.version.clone())]), app).text_color(app.text_soft));
                let newer = update.latest_version.filter(|_| update.available);
                let checks = update.state == "checking" || !idle;
                let button = match (&newer, checks) {
                    (Some(_), _) => {
                        let bytes = size(update.download_bytes.unwrap_or_default());
                        let label = t_with(cx, "Update ({{size}})", &[("size", Arg::Str(&bytes))]);
                        widgets::button("runtime-act", label, Look::Plain, idle, app)
                            .when(idle, |button| button.on_click(cx.listener(|this, _, _, cx| this.ask(Place::Runtime, UPDATE, json!({}), NOT_UPDATED, cx))))
                    }
                    (None, true) => widgets::button("runtime-act", t(cx, "Checking…"), Look::Plain, false, app),
                    (None, false) => widgets::button("runtime-act", t(cx, "Check for updates"), Look::Plain, true, app)
                        .on_click(cx.listener(|this, _, _, cx| this.ask(Place::Runtime, LOOK_FOR_UPDATE, json!({}), NOT_CHECKED, cx))),
                };
                parts.buttons.push(button.into_any_element());
                let failed = update.last_error.filter(|_| update.state == "failed" && self.trouble.is_none());
                parts.notice = failed.map(|error| {
                    let what = if error.operation == "check" { NOT_CHECKED } else { NOT_UPDATED };
                    widgets::error_notice(t(cx, what), Some(core_words(&error.detail)), app)
                });
                match &newer {
                    Some(version) => Some(t_with(cx, "Version {{version}} is available", &[("version", Arg::Str(version))])),
                    None => (update.state == "up_to_date").then(|| t(cx, "Up to date")),
                }
            }
            _ => {
                parts.says = Some(widgets::quiet(widgets::facts([fact(size(runtime.download_bytes))]), app).text_color(app.text_soft));
                Some(t(cx, "Downloaded with the first model"))
            }
        };
        parts.notice = self.trouble_at(&Place::Runtime, app).or(parts.notice);
        let head = v_flex().gap(px(4.)).child(title(RUNTIME, app)).children(help.map(|help| widgets::muted(help, app)));
        parts.row(head, last, app)
    }

    /// The bar and the buttons that go with a job, or with one that has stopped. `waits`: the model that waits for that of the runtime.
    fn job_parts(&self, stands: &Stands<'_>, waits: Option<&str>, app: &AppTheme, cx: &mut Context<Self>) -> rows::Parts {
        let mut parts = rows::Parts::default();
        let (Stands::Comes(job) | Stands::Paused(job) | Stands::Failed(job)) = stands else { return parts };
        let idle = !self.asked.contains(&Place::of(job));
        // Each has its place in the name: two of them may be on the page.
        let id = |what: &str| SharedString::from(format!("{what}-{}", waits.or(job.model_id.as_deref()).unwrap_or(RUNTIME)));
        if let Stands::Comes(_) = stands {
            parts.below = Some(progress(job, waits.is_some(), app, cx));
            let can = idle && job.state == State::Running && job.job_id.is_some();
            let stopped = (*job).clone();
            let cancel = widgets::button(id("cancel"), t(cx, "Cancel"), Look::Plain, can, app)
                .when(can, |button| button.on_click(cx.listener(move |this, _, _, cx| this.cancel(&stopped, cx))));
            parts.buttons.push(cancel.into_any_element());
            return parts;
        }
        let again = if let Stands::Failed(_) = stands {
            let failed = if job.phase == Phase::Tune { NOT_TUNED } else { NOT_INSTALLED };
            let (what, why) = match job.free_bytes {
                Some(free) => (t_with(cx, FULL, &[("free", Arg::Str(&size(free)))]), None),
                None => (t(cx, failed), job.error.as_deref().map(core_words).filter(|why| !why.is_empty())),
            };
            parts.notice = Some(widgets::error_notice(what, why, app));
            "Try again"
        } else {
            parts.below = Some(progress(job, waits.is_some(), app, cx));
            "Continue"
        };
        let (model, tunes) = (waits.or(job.model()).map(str::to_owned), job.phase == Phase::Tune);
        let given_up = (*job).clone();
        let discard = widgets::button(id("discard"), t(cx, "Discard"), Look::Danger, idle, app)
            .when(idle, |button| button.on_click(cx.listener(move |this, _, _, cx| this.discard(&given_up, cx))));
        let again = widgets::button(id("cancel"), t(cx, again), Look::Plain, idle, app).when(idle, |button| {
            button.on_click(cx.listener(move |this, _, _, cx| match model.clone() {
                Some(id) if tunes => this.tune(id, cx),
                Some(id) => this.install(id, cx),
                None => this.start(None, cx),
            }))
        });
        parts.buttons.extend([discard.into_any_element(), again.into_any_element()]);
        parts
    }

    fn installed(&self, status: &Status, app: &AppTheme, cx: &mut Context<Self>) -> Option<Div> {
        let models: Vec<_> = status.installed().collect();
        let last = models.len();
        let rows: Vec<_> = models.into_iter().enumerate().map(|(at, model)| self.installed_row(status, model, at + 1 == last, app, cx)).collect();
        (!rows.is_empty()).then(|| widgets::group(t(cx, "Installed models"), None, rows, app).gap(px(10.)))
    }

    fn proposed(&self, status: &Status, app: &AppTheme, cx: &mut Context<Self>) -> Option<Div> {
        let models = status.proposed(self.find.shows(status));
        let begins = self.asked.iter().any(|place| matches!(place, Place::Model(_)));
        let (last, leads) = (models.len(), status.leads(&self.wishes).filter(|_| !begins));
        let rows = models.into_iter().enumerate().map(|(at, model)| self.offered_row(status, model, leads == Some(&model.id), at + 1 == last, app, cx));
        let rows: Vec<_> = rows.collect();
        (!rows.is_empty()).then(|| widgets::group(t(cx, "Models to install"), None, rows, app).gap(px(10.)))
    }

    /// How long a model that is not used stays in the memory.
    fn rest(&mut self, holds: u32, app: &AppTheme, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let choices = rests(holds);
        let known = self.rest.take().filter(|rest| rest.choices == choices);
        let rest = known.unwrap_or_else(|| {
            let strings = cx.global::<I18n>().0;
            let items = choices.iter().map(|seconds| Rest { seconds: *seconds, label: rest_label(*seconds, &strings).into() }).collect();
            let list = cx.new(|cx| SelectState::new(items, None, window, cx));
            let _subscription = cx.subscribe(&list, |this, _, event: &SelectEvent<Vec<Rest>>, cx| {
                if let SelectEvent::Confirm(Some(seconds)) = event {
                    this.ask(Place::Rest, SET_REST, json!({ "seconds": seconds }), settings_words::THE_SETTING_COULD_NOT_BE_SAVED, cx);
                }
            });
            RestChoice { choices, list, _subscription }
        });
        // While a choice is on its way it is shown, and not what still holds.
        if !self.asked.contains(&Place::Rest) && rest.list.read(cx).selected_value() != Some(&holds) {
            rest.list.update(cx, |list, cx| list.set_selected_value(&holds, window, cx));
        }
        let label = t(cx, "Free the memory of an unused model");
        let select = Select::new(&rest.list).id("local-model-rest").accessibility_label(label.clone());
        self.rest = Some(rest);
        let row = widgets::wrapping_setting(label, None, div().w(px(180.)).child(select), true, app);
        v_flex().w_full().gap(px(8.)).child(widgets::card(vec![row], app)).children(self.trouble_at(&Place::Rest, app))
    }
}

impl Render for LocalModelsPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let page = v_flex().w_full().gap(px(24.)).font_features(fonts::figures());
        let Some(status) = self.status.clone() else {
            let waits = t(cx, if self.core.is_some() { "Loading…" } else { settings_words::NOT_CONNECTED });
            return page.child(widgets::muted(waits, &app).px(px(4.)));
        };
        let page = page.when(!status.platform_supported, |page| page.child(widgets::warning_notice(t(cx, NOT_HERE), &app)));
        // Without a line in it the card is not there.
        let computer = status.platform_supported || status.hardware.memory.is_some_and(|memory| memory.total_bytes.is_some());
        let page = page.children(computer.then(|| self.this_computer(&status, &app, cx)));
        if !status.platform_supported {
            return page;
        }
        self.new_was_seen |= !self.new.is_empty();
        // It is told at its download. This is for one that ended before there was any.
        let told = status.installations.iter().any(|job| job.state == State::Failed && job.phase != Phase::Tune) || self.trouble.is_some();
        let failure = status.installation_command_error.as_deref().filter(|_| !told).map(core_words);
        let failure = failure.map(|why| widgets::error_notice(t(cx, NOT_INSTALLED), Some(why), &app));
        page.children(failure)
            .children(self.installed(&status, &app, cx))
            .children(self.proposed(&status, &app, cx))
            .child(self.find(&status, &app, window, cx))
            .child(self.rest(status.idle_ttl_seconds, &app, window, cx))
    }
}

#[cfg(test)]
mod tests {
    use coy_i18n::{Locale, Strings};
    use serde_json::json;

    use super::status::tests::{model, status};
    use super::{FULL, NOT_CHECKED, NOT_DONE, NOT_HERE, NOT_INSTALLED, NOT_TUNED, NOT_UPDATED, STAYS, core_words, granted, memory, rest_label, rests};
    use crate::strings::tests::untranslated;

    #[test]
    fn a_wish_waits_for_the_runtime_and_is_granted_once() {
        let mut wishes = vec!["small".to_owned(), "there".to_owned(), "hf-new".to_owned()];
        let mut there = model("there", 1);
        there["installed"] = json!(true);
        let models = json!({ "models": [model("small", 1), there] });
        let mut now = status(None, 16, models);
        now.runtime.installed = false;
        assert!(granted(&mut wishes, &now).is_empty());
        assert_eq!(wishes.len(), 3, "it goes on waiting");
        now.runtime.installed = true;
        assert_eq!(granted(&mut wishes, &now), ["small", "hf-new"], "one that the list does not have yet is the core's to refuse");
        assert!(wishes.is_empty() && granted(&mut wishes, &now).is_empty(), "the next push starts nothing twice");
    }

    #[test]
    fn a_time_that_an_agent_has_set_is_among_the_choices() {
        assert_eq!(rests(3600), [300, 900, 1800, 3600, 14_400, 0]);
        assert_eq!(rests(600), [300, 600, 900, 1800, 3600, 14_400, 0]);
        assert_eq!(rests(86_400), [300, 900, 1800, 3600, 14_400, 86_400, 0]);
        let said = |seconds| rest_label(seconds, &Strings::new(Locale::En));
        let says = ["After 5 minutes", "After 1 hour", "After 4 hours", "Stays in memory", "1m 30s"];
        assert_eq!([300, 3600, 14_400, 0, 90].map(said), says);
    }

    #[test]
    fn a_card_of_8_gb_is_one_of_8_gb() {
        assert_eq!([8188 << 20, 16 << 30, 25_350_000_000].map(memory), ["8.0 GB", "16 GB", "24 GB"]);
    }

    #[test]
    fn the_core_is_quoted_without_its_brackets() {
        assert_eq!(core_words("[local-provider] unknown model"), "unknown model");
        assert_eq!(core_words("[local-provider] download_failed: timed out: 30 s"), "timed out: 30 s");
        assert_eq!(core_words(" error: no route to host "), "error: no route to host");
    }

    #[test]
    fn the_words_kept_in_tables_are_in_the_catalogs() {
        let words = [NOT_HERE, NOT_INSTALLED, NOT_TUNED, NOT_DONE, NOT_UPDATED, NOT_CHECKED, FULL, STAYS, "Try again", "Continue"];
        assert_eq!(untranslated(words), [""; 0]);
    }
}
