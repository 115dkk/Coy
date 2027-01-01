//! Speaking into the message field (docs/adr/0063). Somebody presses the button with the microphone (`control.rs`), speaks and presses again; the core
//! writes it down on this computer, and the words land at the cursor. They are never sent.
//!
//! The whole program has one [`Dictation`]: there is one microphone, and a take goes on when the person looks at another conversation. What happens in a
//! take is decided in `stage.rs`, what is here of the models in `status.rs`. Settings has the switch, the models and the words that are often misheard
//! (`section.rs`).

mod control;
mod meter;
mod microphone;
mod models;
mod section;
mod stage;
mod status;
mod words;

use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use gpui_kit::*;
use mixdog_app_server_client::{ClientError, ProtocolClient, engine::new_op_id};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::composer::Composer;
use crate::connection::Core;
use crate::drafts::Owner;
use crate::extensions::{Answer, call};
use crate::prefs::Prefs;
use meter::Meter;
use microphone::{Heard, Microphone, Trouble};
use stage::{Do, LIMIT, Shows, Takes, Told};
use status::{Status, Way, why};

pub use control::{Control, LEAST};
pub use section::Section;
pub use stage::spaced;

/// What the button, the shortcut and the section in Settings are called.
pub const NAME: &str = "Dictate";

const STATUS: &str = "voice/getVoiceStatus";
const SET_MODEL: &str = "voice/setVoiceModel";
const TOGGLE: &str = "voice/toggleVoice";
const STOP_DOWNLOAD: &str = "voice/cancelVoiceInstallation";
const REMOVE: &str = "voice/removeVoice";
const SET_VOCABULARY: &str = "voice/setVoiceVocabulary";
const WARM_UP: &str = "voice/prepareTranscription";
const WRITE: &str = "voice/transcribeAudio";
const CANCEL: &str = "voice/transcription/cancel";

/// How often the microphone is looked at, and how often the core is asked while something comes.
const FRAME: Duration = Duration::from_millis(50);
const STEP: Duration = Duration::from_millis(400);

/// The field that a take is for.
pub struct Field {
    pub composer: WeakEntity<Composer>,
    /// Whose draft stands in it. The words go there when the field is closed meanwhile.
    pub owner: Owner,
    pub project: Option<String>,
}

pub struct Dictation {
    core: Option<Core>,
    /// Counts the connections: an answer of an earlier one says nothing about this one.
    link: usize,
    microphone: Arc<dyn Microphone>,
    takes: Takes,
    field: Option<Field>,
    /// The name under which the core has the recording.
    written_as: String,
    meter: Entity<Meter>,
    /// Looks at the microphone while it is open, also where nobody draws it: a take ends by itself.
    clock: Option<Task<()>>,
    /// `None` until the core has said it.
    status: Option<Status>,
    /// The model that somebody has chosen and that is not here yet.
    picked: Option<String>,
    /// Its download was asked for.
    asked: bool,
    /// How many changes the core has not answered yet.
    changes: usize,
    /// Why the last change was not made.
    trouble: Option<&'static str>,
    following: Option<Task<()>>,
}

/// Nobody can speak into this field before there is a model. Its button shows the choice.
pub struct NeedsModel(WeakEntity<Composer>);

impl EventEmitter<NeedsModel> for Dictation {}

#[derive(Default)]
struct Shared(Option<Entity<Dictation>>);

impl Global for Shared {}

/// What a change came to.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Outcome {
    ok: Option<bool>,
    error: Option<String>,
}

/// The core's word for what went wrong; `None` when it could not say anything.
fn code(error: &ClientError) -> Option<String> {
    let ClientError::Rpc(body) = error else { return None };
    Some(body.data.as_ref().and_then(|data| data["code"].as_str()).unwrap_or_default().to_owned())
}

/// What the log says of it, with the core's own words.
fn raw(error: &ClientError) -> String {
    match error {
        ClientError::Rpc(body) => format!("{error} {}", body.data.as_ref().unwrap_or(&Value::Null)),
        _ => error.to_string(),
    }
}

impl Dictation {
    /// The one that the whole program has.
    pub fn shared(cx: &mut App) -> Entity<Dictation> {
        if let Some(dictation) = &cx.default_global::<Shared>().0 {
            return dictation.clone();
        }
        let dictation = cx.new(|cx| Dictation::with(Arc::new(microphone::System), cx));
        cx.default_global::<Shared>().0 = Some(dictation.clone());
        dictation
    }

    fn with(microphone: Arc<dyn Microphone>, cx: &mut Context<Self>) -> Self {
        Dictation {
            core: None,
            link: 0,
            microphone,
            takes: Takes::default(),
            field: None,
            written_as: String::new(),
            meter: cx.new(|_| Meter::default()),
            clock: None,
            status: None,
            picked: None,
            asked: false,
            changes: 0,
            trouble: None,
            following: None,
        }
    }

    pub fn set_core(&mut self, core: Option<Core>, cx: &mut Context<Self>) {
        (self.core, self.link) = (core, self.link + 1);
        (self.asked, self.changes, self.following) = (false, 0, None);
        self.read(cx);
        cx.notify();
    }

    // ── a take ──

    /// The button or the shortcut. `field` is where the words of a take go that begins with it.
    pub fn press(&mut self, field: Field, cx: &mut Context<Self>) {
        if self.rests() {
            self.field = Some(field);
        }
        let to_do = self.takes.press();
        self.does(to_do, cx);
    }

    pub fn rests(&self) -> bool {
        self.takes.shows() == Shows::Rests
    }

    /// Ends the take, whichever way a press would.
    pub fn end(&mut self, cx: &mut Context<Self>) {
        if !self.rests() {
            let to_do = self.takes.press();
            self.does(to_do, cx);
        }
    }

    /// Enter in a field. True when it was for the take, and nothing is sent.
    pub fn enter(&mut self, cx: &mut Context<Self>) -> bool {
        let to_do = self.takes.enter();
        to_do.map(|to_do| self.does(to_do, cx)).is_some()
    }

    /// Escape in a field. True when it has thrown a take away.
    pub fn escape(&mut self, cx: &mut Context<Self>) -> bool {
        let to_do = self.takes.escape();
        to_do.map(|to_do| self.does(to_do, cx)).is_some()
    }

    /// The last window has closed.
    pub fn is_alone(&mut self, cx: &mut Context<Self>) {
        let to_do = self.takes.end();
        self.does(to_do, cx);
    }

    /// What the last take has told is read: the message goes.
    pub fn is_sent(&mut self, cx: &mut Context<Self>) {
        if self.takes.told().is_some() && self.rests() {
            self.takes.end();
            cx.notify();
        }
    }

    fn does(&mut self, to_do: Do, cx: &mut Context<Self>) {
        match to_do {
            Do::Nothing => {}
            Do::Open(number) => self.open(number, cx),
            Do::Write(number, heard) => self.write(number, heard, cx),
            Do::Cancel => self.cancel(),
        }
        if self.takes.shows() != Shows::Records {
            self.clock = None;
        }
        cx.notify();
    }

    fn open(&mut self, number: u64, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else { return self.takes.gives_up(number, Some(Told::Core(None))) };
        let microphone = self.microphone.clone();
        cx.spawn(async move |this, cx| {
            let asked = |method, params| core.spawn(call(core.client.clone(), method, params));
            // An agent or another program may have changed it since it was read last.
            let mut answer = asked(STATUS, json!({})).await;
            let is_off = |said: &Value| said["installed"] == true && said["enabled"] == false;
            if let Some(Ok(said)) = &answer
                && is_off(said)
            {
                answer = asked(TOGGLE, json!({ "enabled": true })).await;
            }
            if !this.update(cx, |dictation, cx| dictation.may_open(number, answer, cx)).unwrap_or(false) {
                return;
            }
            // The core gets ready while the person speaks. Nobody waits for its answer.
            drop(asked(WARM_UP, json!({})));
            let opened = cx.background_spawn(async move { microphone.open(LIMIT) }).await;
            let _ = this.update(cx, |dictation, cx| {
                if let Err(Trouble::Other(raw)) = &opened {
                    log::warn!("the microphone: {raw}");
                }
                dictation.takes.opened(number, opened);
                dictation.run_clock(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Whether the microphone may be opened now. Without a model the button shows the choice.
    fn may_open(&mut self, number: u64, answer: Answer, cx: &mut Context<Self>) -> bool {
        if !self.takes.waits_for(number) {
            return false;
        }
        let told = match answer {
            Some(Ok(said)) => {
                self.hears(&said, cx);
                match &self.status {
                    Some(status) if status.installed && status.enabled => return true,
                    Some(status) if status.installed => Some(Told::NotReady),
                    _ => {
                        let field = self.field.take();
                        field.into_iter().for_each(|field| cx.emit(NeedsModel(field.composer)));
                        None
                    }
                }
            }
            Some(Err(error)) => {
                log::warn!("dictation cannot begin: {}", raw(&error));
                Some(code(&error).map_or(Told::Core(None), |_| Told::NotReady))
            }
            None => Some(Told::Core(None)),
        };
        self.takes.gives_up(number, told);
        cx.notify();
        false
    }

    fn run_clock(&mut self, cx: &mut Context<Self>) {
        if self.takes.shows() != Shows::Records {
            return;
        }
        self.meter.update(cx, |meter, _| *meter = Meter::default());
        self.clock = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(FRAME).await;
                if !this.update(cx, Self::look).unwrap_or(false) {
                    break;
                }
            }
        }));
    }

    /// Shows how loud it is. False once the take is over.
    fn look(&mut self, cx: &mut Context<Self>) -> bool {
        let (now, to_do) = self.takes.look();
        if let Some((level, length)) = now {
            self.meter.update(cx, |meter, cx| meter.hears(level, length, cx));
        }
        let goes_on = self.takes.shows() == Shows::Records;
        if !goes_on {
            self.does(to_do, cx);
        }
        goes_on
    }

    fn write(&mut self, number: u64, heard: Heard, cx: &mut Context<Self>) {
        self.written_as = new_op_id();
        let name = self.written_as.clone();
        let (core, file) = (self.core.clone(), cx.background_spawn(async move { base64::engine::general_purpose::STANDARD.encode((heard.file)()) }));
        cx.spawn(async move |this, cx| {
            let data = file.await;
            // Somebody who was quick has thrown it away meanwhile, and the core would not know which take that was.
            let params = this.update(cx, |dictation, _| dictation.takes.waits_for(number).then(|| dictation.request(&name, data)));
            let Ok(Some(params)) = params else { return };
            let answer = match core {
                Some(core) => core.spawn(call(core.client.clone(), WRITE, params)).await,
                None => None,
            };
            let _ = this.update(cx, |dictation, cx| {
                let answer = match answer {
                    Some(Ok(words)) => Ok(words.as_str().unwrap_or_default().to_owned()),
                    Some(Err(error)) => {
                        // One that nobody waits for any more has been stopped by the person.
                        if dictation.takes.waits_for(number) {
                            log::warn!("{WRITE}: {}", raw(&error));
                        }
                        Err(code(&error))
                    }
                    None => Err(None),
                };
                if let (Some(words), Some(field)) = (dictation.takes.written(number, answer), dictation.field.take()) {
                    cx.defer(move |cx| crate::shell::take_spoken(field, words, cx));
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn request(&self, name: &str, data: String) -> Value {
        let mut params = json!({ "input": { "takeId": name, "mimeType": "audio/wav", "data": data } });
        let field = self.field.as_ref();
        // The core looks there for names that may have been said.
        if let Some(Owner::Session(thread)) = field.map(|field| &field.owner) {
            params["threadId"] = json!(thread);
        }
        if let Some(project) = field.and_then(|field| field.project.as_ref()) {
            params["input"]["projectPath"] = json!(project);
        }
        params
    }

    fn cancel(&self) {
        let Some(core) = &self.core else { return };
        let (client, params) = (core.client.clone(), json!({ "takeId": self.written_as }));
        drop(core.spawn(async move {
            if let Err(error) = client.notify(CANCEL, params).await {
                log::debug!("{CANCEL}: {error}");
            }
        }));
    }

    // ── the models ──

    pub fn is_on(cx: &App) -> bool {
        !Prefs::get(cx).no_dictation
    }

    /// The switch in Settings: whether there is a button.
    pub fn switch(&mut self, on: bool, cx: &mut Context<Self>) {
        Prefs::update(cx, |prefs| prefs.no_dictation = !on);
        if !on {
            let to_do = self.takes.end();
            self.does(to_do, cx);
        }
        // Without a model there is nothing to switch on, and nothing is fetched unasked.
        if !on || self.status.as_ref().is_some_and(|status| status.installed) {
            self.change(vec![(TOGGLE, json!({ "enabled": on }))], cx);
        }
        cx.notify();
    }

    /// Asks the core how it stands.
    pub fn read(&mut self, cx: &mut Context<Self>) {
        let Some(asked) = self.asks() else { return };
        cx.spawn(async move |this, cx| {
            let answer = asked.await;
            let _ = this.update(cx, |dictation, cx| dictation.is_told(answer, cx));
        })
        .detach();
    }

    /// The question, and with its answer the connection that it was asked on.
    fn asks(&self) -> Option<impl Future<Output = (usize, Answer)> + use<>> {
        let (core, link) = (self.core.as_ref()?, self.link);
        let asked = core.spawn(call(core.client.clone(), STATUS, json!({})));
        Some(async move { (link, asked.await) })
    }

    fn is_told(&mut self, (link, answer): (usize, Answer), cx: &mut Context<Self>) {
        match answer {
            Some(Ok(said)) if link == self.link => self.hears(&said, cx),
            Some(Err(error)) => log::warn!("{STATUS}: {}", raw(&error)),
            _ => {}
        }
    }

    fn hears(&mut self, said: &Value, cx: &mut Context<Self>) {
        let status = match Status::deserialize(said) {
            Ok(status) => status,
            Err(error) => return log::warn!("{STATUS} does not read: {error}"),
        };
        if status.installed && self.picked.as_ref() == Some(&status.model_id) {
            self.picked = None;
        }
        if self.status.as_ref() != Some(&status) {
            self.status = Some(status);
            cx.notify();
        }
        self.follow(cx);
    }

    /// Asks again for as long as something comes.
    fn follow(&mut self, cx: &mut Context<Self>) {
        if self.following.is_some() || !self.goes_on() {
            return;
        }
        self.following = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(STEP).await;
                let Ok(Some(asked)) = this.update(cx, |dictation, _| dictation.asks()) else { break };
                let answer = asked.await;
                let goes_on = this.update(cx, |dictation, cx| {
                    dictation.is_told(answer, cx);
                    dictation.goes_on()
                });
                if !goes_on.unwrap_or(false) {
                    break;
                }
            }
            let _ = this.update(cx, |dictation, _| dictation.following = None);
        }));
    }

    fn goes_on(&self) -> bool {
        self.asked || self.status.as_ref().is_some_and(Status::goes_on)
    }

    /// The model that the choice stands on, and how it stands with it.
    fn choice(&self) -> Option<(&Status, &str, Way)> {
        let status = self.status.as_ref()?;
        let model = status.stands_on(self.picked.as_deref());
        Some((status, model, status.way(model, self.asked)))
    }

    /// Nothing can be chosen while the core is at something.
    fn is_busy(&self) -> bool {
        self.core.is_none() || self.changes > 0 || self.status.as_ref().is_none_or(|status| status.busy)
    }

    /// One that is here is used from now on. Another one is only chosen: nothing is fetched and nothing is written before the person says so.
    fn choose(&mut self, model: &str, cx: &mut Context<Self>) {
        let Some(status) = self.status.as_ref().filter(|_| !self.is_busy()) else { return };
        self.trouble = None;
        match status.way(model, false) {
            Way::Ready => self.picked = None,
            Way::Unused => {
                self.picked = Some(model.to_owned());
                self.change(vec![(SET_MODEL, json!({ "modelId": model })), (TOGGLE, json!({ "enabled": true }))], cx);
            }
            _ => self.picked = Some(model.to_owned()),
        }
        cx.notify();
    }

    /// Fetches the chosen model and what it runs with, and has the core take recordings then.
    fn download(&mut self, cx: &mut Context<Self>) {
        let Some((status, model, _)) = self.choice().filter(|_| !self.is_busy()) else { return };
        let model = model.to_owned();
        let other = (status.model_id != model).then(|| (SET_MODEL, json!({ "modelId": model })));
        (self.picked, self.asked) = (Some(model), true);
        self.change(other.into_iter().chain([(TOGGLE, json!({ "enabled": true }))]).collect(), cx);
        self.follow(cx);
    }

    fn stop_download(&mut self, cx: &mut Context<Self>) {
        self.change(vec![(STOP_DOWNLOAD, json!({}))], cx);
    }

    /// `what`: a model, or `all`.
    fn remove(&mut self, what: &str, cx: &mut Context<Self>) {
        self.change(vec![(REMOVE, json!({ "target": what }))], cx);
    }

    fn set_terms(&mut self, terms: Vec<String>, cx: &mut Context<Self>) {
        let call = (SET_VOCABULARY, json!({ "terms": terms }));
        if let Some(status) = &mut self.status {
            // The next one is added to these, also before the core has answered.
            status.vocabulary.terms = terms;
        }
        self.change(vec![call], cx);
    }

    /// Has the core change something, one after the other for as long as it does so.
    fn change(&mut self, calls: Vec<(&'static str, Value)>, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else { return };
        let link = self.link;
        self.changes += 1;
        self.trouble = None;
        cx.spawn(async move |this, cx| {
            for (method, params) in calls {
                let answer = core.spawn(call(core.client.clone(), method, params)).await;
                if !this.update(cx, |dictation, cx| dictation.link == link && dictation.has_changed(method, answer, cx)).unwrap_or(false) {
                    break;
                }
            }
            let _ = this.update(cx, |dictation, cx| {
                if dictation.link == link {
                    (dictation.changes, dictation.asked) = (dictation.changes - 1, dictation.asked && dictation.changes > 1);
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn has_changed(&mut self, method: &str, answer: Answer, cx: &mut Context<Self>) -> bool {
        let error = match answer {
            Some(Ok(said)) => {
                let outcome = Outcome::deserialize(&said["result"]).unwrap_or_default();
                self.hears(&said, cx);
                if outcome.ok != Some(false) {
                    return true;
                }
                outcome.error.unwrap_or_default()
            }
            Some(Err(error)) => raw(&error),
            None => return false,
        };
        log::warn!("{method}: {error}");
        // Why a download has failed stands in the status, and is told there.
        let is_told = self.status.as_ref().is_some_and(|status| status.error.as_deref() == Some(&error));
        self.trouble = why(&error).filter(|_| !is_told);
        cx.notify();
        false
    }
}
