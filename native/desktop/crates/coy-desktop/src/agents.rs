//! Settings, Agents (WorkflowsView.tsx, workflow-dialogs.tsx): the sub-agents that a conversation can hand work to, which of them
//! are on, the model each works with and what it is told. The core lists them in its `agents` section. A switch or a model counts
//! at once; a text is saved by hand. An agent without a model of its own works with that of the conversation that starts it. Beside its
//! own it may have a fallback, to which the core goes when that one is not available; the list does not say so, because it is no part of
//! how the agent works on a usual day. Above them stands the head, for its plugins alone: its model is chosen where one writes.

use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use coy_i18n::{Arg, Strings};
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants};
use gpui_kit::component::input::{InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Disableable, Icon, IconName, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use mixdog_app_server_client::{CallOptions, ClientError, ProtocolClient, StoreChange, engine::Client};
use mixdog_protocol::SectionName;
use serde_json::{Value, json};
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

use crate::account::error_text;
use crate::allotment::{ASKING, Fold, HEAD, HEAD_ABOUT, HEAD_NAME, Line, Members, Who, change_button, first_of, short_words, sign};
use crate::composer::RouteLabel;
use crate::confirm::{Question, ask};
use crate::connection::Core;
use crate::extensions::Extensions;
use crate::fonts;
use crate::model_picker::{ModelChoice, ModelPicker, Models, Names, PickerEvent, RoutePick, effort_key, matches_route};
use crate::plugins::{Plugin, ask_key};
use crate::provider_model::Tone;
use crate::settings::Place;
use crate::strings::{I18n, t, t_with};
use crate::theme::AppTheme;
use crate::when_stopped::{self, StoppedGroup};
use crate::widgets::{self, Look, fact};

/// Searches the project for the conversation. The core runs it only with a model of its own, and its text is a rule file.
const EXPLORE: &str = "explore";
/// Works in the background. The text that the core keeps for it reaches nothing that Coy shows, so the page offers none.
const MAINTAINER: &str = "maintainer";
/// So begin the ids of the providers that are agents themselves and bring their own tools.
pub const AGENT_PROVIDER: &str = "acp-";
/// The most characters a name may have; Mixdog's limit.
const LONGEST_NAME: usize = 64;
/// The ids that the core keeps for itself: its head's, and those of its own jobs (`src/defaults/agents.json`). It writes a new agent
/// under one of them and never lists it, so what the person typed would be out of reach.
const KEPT: [&str; 4] = ["lead", "explore-agent", "cycle1-agent", "title-agent"];
const TAKEN: &str = "That name is already in use. Choose another name.";
/// Reads `None`.
const NO_FALLBACK: &str = "Fallback model: None";
/// What the sub-agents are, below their heading.
const ABOUT: &str = "A sub-agent is a helper that takes on part of a task, works on it separately and reports back. Coy uses only those that are on.";
/// What an agent works with that has no model of its own.
const CONVERSATION: &str = "The model of the conversation";
/// To take a plugin from one agent that everybody has makes a list of the others, which a new agent is not on.
const ALL_BUT_ONE: &str = "If you turn off a plugin that all agents have, the others there are now keep it. Agents that you add later do not get it.";
/// The core lists an agent that was just made within moments, or never.
const LISTED_WITHIN: Duration = Duration::from_secs(3);

/// The agent that runs what it suspects. What it does is what the safeguards of some models stop.
const SECURITY_TESTER: &str = "security-tester";
const STOPPED_LESS: &str =
    "Safeguards of some models stop security work. Accounts that their provider has verified for it are blocked less often, and so are local models.";

/// An agent that comes with Coy: its id, its name and what it is for. The core's own description is written for the model.
type Shipped = (&'static str, &'static str, &'static str);

const SHIPPED: [Shipped; 10] = [
    ("worker", "Worker", "Makes changes: features, fixes and tests."),
    ("heavy-worker", "Heavy Worker", "Takes on changes and bugs that need a lot of thought."),
    ("reviewer", "Reviewer", "Reads code and changes, and reports what is wrong. It does not edit files."),
    ("advisor", "Advisor", "Gives advice on hard decisions and on bugs nobody can explain. It does not edit files."),
    ("security", "Security", "Looks for security problems. It does not edit files."),
    (SECURITY_TESTER, "Security Tester", "Runs the project in a copy of its own to find out whether a security problem is real."),
    ("front-worker", "Front Worker", "Builds what people see: screens, styles and graphics."),
    ("writer", "Writer", "Translates, edits and polishes text."),
    (EXPLORE, "Explore", "Searches the project and says where things are."),
    (MAINTAINER, "Maintainer", "Works in the background: it names sessions and keeps memory tidy."),
];

/// An agent of the core's list.
#[derive(Clone, Debug, PartialEq)]
pub struct Agent {
    pub id: String,
    pub name: String,
    /// What it is for, as the core has it.
    about: String,
    pub on: bool,
    /// The model of its own.
    route: Option<RouteLabel>,
    /// What the core goes to when that one is not available, in this order and as the core has it. The page changes the first.
    fallbacks: Vec<Value>,
    /// While it has no model of its own, it works with that of the conversation.
    follows: bool,
    /// The person changed one that comes with Coy.
    changed: bool,
    /// The plugin that brings it, and with which it goes: it has no switch and no text of its own to change here.
    pub plugin: Option<String>,
}

impl Agent {
    fn read(row: &Value) -> Option<Agent> {
        // A bot is someone to talk to: no conversation hands work to it.
        if row["kind"] == "bot" {
            return None;
        }
        let id = row["id"].as_str()?.to_owned();
        let name = row["label"].as_str().filter(|name| !name.trim().is_empty()).unwrap_or(&id).to_owned();
        // Without one of its own, the core names its main model there.
        let route = RouteLabel::from_value(&row["route"]).filter(|_| row["routeConfigured"] == true);
        let fallbacks = route.as_ref().map(|own| in_force(own, row["route"]["fallbacks"].as_array().into_iter().flatten().cloned())).unwrap_or_default();
        // Switched on without a model, Explore still does nothing.
        let on = row["disabled"] != true && (id != EXPLORE || route.is_some());
        let about = row["description"].as_str().unwrap_or_default().trim().to_owned();
        let follows = row["routeFollows"] == "conversation";
        let plugin = row["plugin"].as_str().map(str::to_owned);
        Some(Agent { name, about, on, route, fallbacks, follows, changed: row["userOverride"] == true, plugin, id })
    }

    /// The person's own come first: one that was just made shall be seen. Those of plugins come last.
    pub fn list(section: &Value) -> Option<Vec<Agent>> {
        let mut agents: Vec<Agent> = section.as_array()?.iter().filter_map(Agent::read).collect();
        agents.sort_by_key(|agent| (agent.plugin.is_some(), agent.shipped().is_some()));
        Some(agents)
    }

    fn shipped(&self) -> Option<&'static Shipped> {
        SHIPPED.iter().find(|(id, ..)| *id == self.id)
    }

    /// Coy calls it by itself; a conversation does not hand it work.
    pub fn built_in(&self) -> bool {
        [EXPLORE, MAINTAINER].contains(&self.id.as_str())
    }

    /// It cannot be switched on before it has a model.
    fn wants_model(&self) -> bool {
        self.id == EXPLORE && self.route.is_none()
    }

    /// What it is for. One that comes with Coy and has another name now does something else.
    pub fn about(&self, strings: &Strings) -> String {
        match self.shipped().filter(|(_, name, _)| *name == self.name) {
            Some((_, _, about)) => strings.t(about).into_owned(),
            None => self.about.clone(),
        }
    }

    /// The model of its own, and what stands before and behind it: its provider and how much it thinks.
    fn model(&self, strings: &Strings, models: &Models, names: &Names) -> Option<(Option<String>, String, Option<String>)> {
        let name = |route: &RouteLabel| {
            let known = models.known.iter().find(|model| model.id == route.model && Some(&model.provider) == route.provider.as_ref());
            known.map_or_else(|| route.model.clone(), |model| model.name.clone())
        };
        let route = self.route.as_ref()?;
        let provider = route.provider.as_ref().and_then(|id| names.get(id).cloned()).or_else(|| route.provider_name());
        let effort = route.effort.as_deref().map(|effort| effort_key(effort).map_or_else(|| effort.to_owned(), |key| strings.t(key).into_owned()));
        Some((provider, name(route), effort))
    }

    /// What it works with while it has none, as far as the core says.
    fn without_one(&self, strings: &Strings) -> String {
        match () {
            () if self.wants_model() => strings.t("Pick a model to turn this agent on."),
            () if self.follows => strings.t("No model set, so it works with the model of the conversation."),
            () => strings.t("No model set."),
        }
        .into_owned()
    }

    /// How it stands with `pick` as its model. A model is what Explore waited for, so it goes on with it. A model that was a fallback until
    /// now is none any more.
    fn with_model(&self, pick: &RoutePick) -> Agent {
        let route = pick.label();
        let fallbacks = in_force(&route, self.fallbacks.iter().cloned());
        Agent { route: Some(route), fallbacks, on: self.on || self.wants_model(), ..self.clone() }
    }

    /// How it stands without a model of its own. The fallbacks went with the model.
    fn without_model(&self) -> Agent {
        Agent { route: None, fallbacks: Vec::new(), follows: !self.built_in(), ..self.clone() }
    }

    /// The first fallback.
    fn fallback(&self) -> Option<RouteLabel> {
        RouteLabel::from_value(self.fallbacks.first()?)
    }

    /// How it stands with `pick` as its first fallback, or without the one it has: the next one, if there is one, is the first then.
    fn with_fallback(&self, pick: Option<&RoutePick>) -> Agent {
        let others = self.fallbacks.iter().skip(1).cloned();
        let fallbacks = self.route.as_ref().map(|own| in_force(own, pick.map(RoutePick::value).into_iter().chain(others)));
        Agent { fallbacks: fallbacks.unwrap_or_default(), ..self.clone() }
    }

    /// Whether the core takes `model` for it. Explore searches with the core's own tools, which another agent does not run.
    fn takes(&self, model: &ModelChoice) -> bool {
        self.id != EXPLORE || !model.provider.starts_with(AGENT_PROVIDER)
    }

    /// Whether `model` can stand in for its own. The same model at another provider can.
    fn takes_as_fallback(&self, model: &ModelChoice) -> bool {
        self.takes(model) && !self.route.as_ref().is_some_and(|own| matches_route(model, own))
    }
}

/// The fallbacks that the core goes to from `own`. One that names the same model of the same provider as `own`, or as one before it, is
/// passed over there, and the core refuses to save it.
fn in_force(own: &RouteLabel, fallbacks: impl Iterator<Item = Value>) -> Vec<Value> {
    let mut before = vec![(own.provider.clone(), own.model.clone())];
    let mut is_new = |fallback: &Value| {
        let named = RouteLabel::from_value(fallback).map(|route| (route.provider, route.model));
        named.filter(|named| !before.contains(named)).map(|named| before.push(named)).is_some()
    };
    fallbacks.filter(|fallback| is_new(fallback)).collect()
}

/// What an agent is told, as the core keeps it.
#[derive(Clone, Debug, Default, PartialEq)]
struct Told {
    id: String,
    name: String,
    about: String,
    text: String,
    /// It is not Coy's own text.
    changed: bool,
    revision: Value,
}

impl Told {
    /// An answer of `agent/getAgentDefinition`, or of `instructions/getInstructionFile`, which names neither itself nor its use.
    fn read(answer: &Value) -> Told {
        let word = |key: &str| answer[key].as_str().unwrap_or_default().to_owned();
        Told {
            id: word("id"),
            name: word("name"),
            about: word("description"),
            text: word("body"),
            changed: answer["userOverride"] == true,
            revision: answer["revision"].clone(),
        }
    }

    /// Whether both say the same. The core trims a text and puts a name and a use on one line, so that is no change.
    fn says(&self, other: &Told) -> bool {
        one_line(&self.name) == one_line(&other.name)
            && one_line(&self.about) == one_line(&other.about)
            && self.text.trim().lines().eq(other.text.trim().lines())
    }

    /// `agent/saveAgentDefinition` for agent `id`, or for a new one. Without the revision the last to write would win.
    fn payload(&self, id: Option<&str>) -> Value {
        let mut payload = json!({ "name": one_line(&self.name), "description": one_line(&self.about), "body": self.text.trim() });
        match id {
            Some(id) => (payload["id"], payload["expectedRevision"]) = (json!(id), self.revision.clone()),
            // Without the mark the core may take it for a bot later, and it would leave this list.
            None => payload["kind"] = json!("agent"),
        }
        payload
    }

    /// Whether it can be saved; one that comes with Coy keeps its name.
    fn complete(&self) -> bool {
        !one_line(&self.name).is_empty() && !self.name_too_long() && !self.text.trim().is_empty()
    }

    fn name_too_long(&self) -> bool {
        one_line(&self.name).chars().count() > LONGEST_NAME
    }
}

/// Whether the core would keep a new agent of this name for itself. It makes the id from the name: small letters without their accents,
/// digits and dots, and a hyphen for all that is between them (`agent_id_from_name`).
fn is_kept(name: &str) -> bool {
    let plain = name.nfkd().filter(|c| !is_combining_mark(*c)).collect::<String>().to_lowercase();
    let words = plain.split(|c: char| !(c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.')).filter(|word| !word.is_empty());
    let id = words.collect::<Vec<_>>().join("-");
    KEPT.contains(&id.trim_matches(['.', '-']))
}

/// What became of the agent `id` that was made: `Some(true)` once it is listed, `Some(false)` when it is not although it is `late`.
fn is_listed(id: &str, agents: Option<&[Agent]>, late: bool) -> Option<bool> {
    let listed = agents.is_some_and(|agents| agents.iter().any(|agent| agent.id == id));
    (listed || late).then_some(listed)
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Numbers what is asked of the text of the open agent: only the answer to the last question is taken.
#[derive(Default)]
struct Turn(usize);

impl Turn {
    fn next(&mut self) -> usize {
        self.0 += 1;
        self.0
    }

    fn is_last(&self, turn: usize) -> bool {
        self.0 == turn
    }
}

/// What the person does to the agent that is open.
enum Act {
    Save(Told),
    /// Coy's own text comes back.
    Reset(Value),
    Delete,
}

impl Core {
    async fn agent_call(client: &Client, method: &str, params: Value) -> Result<Value, ClientError> {
        client.call_raw(method, params, CallOptions::default()).await
    }

    async fn agent_text(client: Arc<Client>, id: String) -> Result<Told, ClientError> {
        let (method, params) = match id.as_str() {
            EXPLORE => ("instructions/getInstructionFile", json!({ "group": "role", "id": "explorer" })),
            _ => ("agent/getAgentDefinition", json!({ "agentId": id })),
        };
        Self::agent_call(&client, method, params).await.map(|answer| Told::read(&answer))
    }

    /// Changes agent `id`, `None` for a new one. The answer is what it is told then, `None` when it is gone.
    async fn change_agent(client: Arc<Client>, id: Option<String>, act: Act) -> Result<Option<Told>, ClientError> {
        let explore = id.as_deref() == Some(EXPLORE);
        let (method, params) = match act {
            Act::Save(told) if explore => {
                let input = json!({ "group": "role", "id": "explorer", "body": told.text.trim(), "expectedRevision": told.revision });
                ("instructions/saveInstructionFile", json!({ "input": input }))
            }
            Act::Save(told) => ("agent/saveAgentDefinition", json!({ "payload": told.payload(id.as_deref()) })),
            Act::Reset(revision) if explore => {
                ("instructions/resetInstructionFile", json!({ "group": "role", "id": "explorer", "expectedRevision": revision }))
            }
            Act::Reset(_) => ("agent/resetAgentDefinition", json!({ "agentId": id })),
            Act::Delete => {
                Self::agent_call(&client, "agent/deleteAgentDefinition", json!({ "agentId": id })).await?;
                return Ok(None);
            }
        };
        Self::agent_call(&client, method, params).await.map(|answer| Some(Told::read(&answer)))
    }
}

/// The agent that is open, or a new one.
struct Editor {
    /// `None` for a new one.
    id: Option<String>,
    /// What the core has; `None` until it was read, and for a new one.
    held: Option<Told>,
    name: Entity<InputState>,
    about: Entity<InputState>,
    text: Entity<TextareaState>,
    /// A change of its text is on its way.
    saving: bool,
    /// The new one was made under this id, and is not listed yet.
    made: Option<String>,
    _subscriptions: [Subscription; 3],
}

impl Editor {
    /// What the fields hold.
    fn draft(&self, cx: &App) -> Told {
        let held = self.held.clone().unwrap_or_default();
        let (name, about) = (self.name.read(cx).value().to_string(), self.about.read(cx).value().to_string());
        Told { name, about, text: self.text.read(cx).value().to_string(), ..held }
    }

    /// Something was typed that is not saved.
    fn typed(&self, cx: &App) -> bool {
        match &self.held {
            None if self.id.is_some() => false,
            held => !self.draft(cx).says(&held.clone().unwrap_or_default()),
        }
    }

    /// Puts what the core has into the fields.
    fn show(&mut self, told: Told, window: &mut Window, cx: &mut App) {
        self.name.update(cx, |field, cx| field.set_value(told.name.clone(), window, cx));
        self.about.update(cx, |field, cx| field.set_value(told.about.clone(), window, cx));
        self.text.update(cx, |field, cx| field.set_value(told.text.clone(), window, cx));
        self.held = Some(told);
    }
}

pub struct AgentsPanel {
    core: Option<Core>,
    /// Counts the connections: an answer of an earlier one says nothing about the agents of this one.
    link: usize,
    /// `None` until the core has listed them.
    agents: Option<Vec<Agent>>,
    /// Counts the lists that came.
    lists: usize,
    /// The agents whose switch or model is on its way to the core, as they will stand.
    changing: BTreeMap<String, Agent>,
    /// The plugins, each with those who have it.
    extensions: Entity<Extensions>,
    /// The agent whose plugins are open to be chosen.
    choosing: Option<String>,
    models: Models,
    names: Names,
    /// The model of the agent that is open.
    picker: Entity<ModelPicker>,
    /// Its first fallback.
    fallback: Entity<ModelPicker>,
    editor: Option<Editor>,
    place: Place,
    turn: Turn,
    /// The text of Explore is not Coy's own. It is a rule file, of which the core's list says nothing.
    explore_changed: bool,
    /// Numbers the questions about that file.
    explore_turn: Turn,
    /// The page was opened again since the text was read.
    shown: bool,
    /// Where Tab starts. Without it, nothing has the focus once the button that was pressed is gone, and the keys go nowhere.
    focus: FocusHandle,
    /// Another part of the page is on the screen: the focus goes back to its start.
    refocus: bool,
    /// What went wrong, and the core's words for it.
    error: Option<(SharedString, Option<SharedString>)>,
    following: Option<Task<()>>,
    /// Who goes on when a safeguard stops an answer, of the head and of every agent.
    stopped: Entity<StoppedGroup>,
    _subscriptions: [Subscription; 4],
}

/// What the page asks of the window: the models, and the way to the providers.
impl EventEmitter<PickerEvent> for AgentsPanel {}

impl AgentsPanel {
    pub fn new(core: Option<Core>, extensions: Entity<Extensions>, place: Place, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let picker = cx.new(|cx| ModelPicker::for_settings(window, cx));
        let fallback = cx.new(|cx| ModelPicker::for_settings(window, cx).while_unset(NO_FALLBACK));
        let mut follow = |picker: &Entity<ModelPicker>, picked: fn(&mut Self, &RoutePick, &mut Context<Self>)| {
            cx.subscribe(picker, move |this, _, event: &PickerEvent, cx| match event {
                PickerEvent::Picked(pick) => picked(this, pick, cx),
                PickerEvent::Unset => this.set_no_model(cx),
                PickerEvent::Opened => cx.emit(PickerEvent::Opened),
                PickerEvent::Providers => cx.emit(PickerEvent::Providers),
                PickerEvent::Default(_) => {}
            })
        };
        let pickers = [follow(&picker, Self::pick), follow(&fallback, |this, pick, cx| this.set_fallback(Some(pick), cx))];
        let [picked, fell_back] = pickers;
        let stopped = cx.new(|cx| StoppedGroup::new(None, window, cx));
        let asked = cx.subscribe(&stopped, |_, _, event: &PickerEvent, cx| match event {
            PickerEvent::Opened => cx.emit(PickerEvent::Opened),
            PickerEvent::Providers => cx.emit(PickerEvent::Providers),
            _ => {}
        });
        let subscriptions = [picked, fell_back, cx.observe(&extensions, |_, _, cx| cx.notify()), asked];
        let mut panel = AgentsPanel {
            core: None,
            link: 0,
            agents: None,
            lists: 0,
            changing: BTreeMap::new(),
            extensions,
            choosing: None,
            models: Models::default(),
            names: Names::default(),
            picker,
            fallback,
            editor: None,
            place,
            turn: Turn::default(),
            explore_changed: false,
            explore_turn: Turn::default(),
            shown: false,
            focus: cx.focus_handle(),
            refocus: true,
            error: None,
            following: None,
            stopped,
            _subscriptions: subscriptions,
        };
        panel.set_core(core, window, cx);
        panel
    }

    pub fn set_core(&mut self, core: Option<Core>, window: &mut Window, cx: &mut Context<Self>) {
        self.link += 1;
        self.turn.next();
        self.changing.clear();
        if let Some(editor) = &mut self.editor {
            (editor.saving, editor.made) = (false, None);
        }
        self.following = core.as_ref().map(|core| Self::follow(core, window, cx));
        self.stopped.update(cx, |group, cx| group.set_core(core.clone(), cx));
        self.core = core;
        self.list_changed(window, cx);
    }

    /// Reads the list again whenever the core has another one.
    fn follow(core: &Core, window: &Window, cx: &mut Context<Self>) -> Task<()> {
        use tokio::sync::broadcast::error::RecvError;
        let mut changes = core.client.store().subscribe();
        cx.spawn_in(window, async move |this, cx| {
            loop {
                let (listed, chosen) = match changes.recv().await {
                    Ok(StoreChange::Section { section: SectionName::Config, key }) => (false, key.as_deref() == Some(when_stopped::SECTION)),
                    Ok(StoreChange::Section { section, .. }) => (section == SectionName::Agents, false),
                    Ok(_) => (false, false),
                    Err(RecvError::Lagged(_)) => (true, true),
                    Err(RecvError::Closed) => break,
                };
                let told = this.update_in(cx, |panel, window, cx| {
                    if listed {
                        panel.list_changed(window, cx);
                    }
                    // Another window, or an agent that sets Coy up, may have chosen who goes on.
                    if chosen {
                        panel.stopped.update(cx, |group, cx| group.read(cx));
                    }
                });
                if told.is_err() {
                    break;
                }
            }
        })
    }

    fn list_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.lists += 1;
        self.agents = self.core.as_ref().and_then(|core| core.section(SectionName::Agents, None)).as_ref().and_then(Agent::list);
        // The open one was deleted elsewhere. What was typed for it stays until the person gives it up.
        let open = self.editor.as_ref().filter(|editor| !editor.saving && !editor.typed(cx)).and_then(|editor| editor.id.as_deref());
        if self.agents.is_some() && open.is_some_and(|id| self.agent(id).is_none()) {
            self.leave();
        }
        self.look_for_made(false, cx);
        self.read_explore(cx);
        self.show_model(cx);
        self.read_text(window, cx);
    }

    pub fn set_models(&mut self, models: Models, names: Names, cx: &mut Context<Self>) {
        self.stopped.update(cx, |group, cx| group.set_models(models.clone(), names.clone(), cx));
        (self.models, self.names) = (models, names);
        self.show_choices(cx);
        cx.notify();
    }

    /// Lists in both pickers what the open agent can have there.
    fn show_choices(&mut self, cx: &mut Context<Self>) {
        let agent = self.opened().cloned();
        type Takes = fn(&Agent, &ModelChoice) -> bool;
        for (picker, takes) in [(&self.picker, Agent::takes as Takes), (&self.fallback, Agent::takes_as_fallback)] {
            let known = self.models.known.iter().filter(|model| agent.as_ref().is_none_or(|agent| takes(agent, model)));
            let models = Models { known: Rc::new(known.cloned().collect()), ..self.models };
            picker.update(cx, |picker, cx| picker.set_models(models, self.names.clone(), cx));
        }
    }

    /// The agent as it will stand.
    fn agent(&self, id: &str) -> Option<&Agent> {
        self.changing.get(id).or_else(|| self.agents.iter().flatten().find(|agent| agent.id == id))
    }

    /// The open agent; `None` for a new one too.
    fn opened(&self) -> Option<&Agent> {
        self.agent(self.editor.as_ref()?.id.as_deref()?)
    }

    fn idle(&self, id: &str) -> bool {
        self.core.is_some() && !self.changing.contains_key(id)
    }

    fn show_model(&mut self, cx: &mut Context<Self>) {
        let (route, fallback) = self.opened().map(|agent| (agent.route.clone(), agent.fallback())).unwrap_or_default();
        let idle = self.opened().is_some_and(|agent| self.idle(&agent.id));
        let none = self.opened().filter(|agent| !agent.built_in()).map(|_| CONVERSATION);
        self.picker.update(cx, |picker, cx| picker.set_none(none, cx));
        for (picker, route) in [(&self.picker, route), (&self.fallback, fallback)] {
            picker.update(cx, |picker, cx| {
                picker.set_routes(route, None, cx);
                picker.set_enabled(idle, cx);
            });
        }
        self.show_choices(cx);
        cx.notify();
    }

    fn failed(&mut self, error: &ClientError, summary: &str, cx: &App) {
        log::warn!("the agents: {error}");
        let text = error_text(error);
        self.error = Some(if ["AGENT_DEFINITION_CONFLICT", "INSTRUCTION_FILE_CONFLICT"].iter().any(|code| text.contains(code)) {
            (t(cx, "The file changed elsewhere while this edit could not be saved. Discard the edit to load the current file."), None)
        } else if text.contains("is internal and cannot be edited") {
            (t(cx, TAKEN), None)
        } else {
            (t(cx, summary), Some(text.into()))
        });
    }

    // ── the switch and the model ──

    /// Shows `next` at once, and has it hold when `change` went well.
    fn change(&mut self, next: Agent, change: impl Future<Output = Result<Value, ClientError>> + Send + 'static, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone().filter(|_| self.idle(&next.id)) else { return };
        let (link, lists, id) = (self.link, self.lists, next.id.clone());
        self.changing.insert(id.clone(), next);
        self.error = None;
        let writing = core.spawn(change);
        cx.spawn(async move |this, cx| {
            let answer = writing.await;
            let _ = this.update(cx, |panel, cx| {
                if panel.link != link {
                    return;
                }
                let next = panel.changing.remove(&id);
                match answer {
                    // The core's own list says it better, once it is here.
                    Some(Ok(_)) if panel.lists != lists => {}
                    Some(Ok(_)) => {
                        let row = panel.agents.iter_mut().flatten().find(|agent| agent.id == id);
                        if let (Some(row), Some(next)) = (row, next) {
                            *row = next;
                        }
                    }
                    Some(Err(error)) => panel.failed(&error, "The setting could not be saved.", cx),
                    None => {}
                }
                panel.show_model(cx);
            });
        })
        .detach();
        self.show_model(cx);
    }

    fn set_route(&mut self, next: Agent, route: Value, cx: &mut Context<Self>) {
        let Some(client) = self.core.as_ref().map(|core| core.client.clone()) else { return };
        let params = json!({ "agentId": next.id, "route": route });
        self.change(next, async move { Core::agent_call(&client, "route/set", params).await }, cx);
    }

    fn switch(&mut self, id: &str, on: bool, cx: &mut Context<Self>) {
        let Some(next) = self.agent(id).map(|agent| Agent { on, ..agent.clone() }) else { return };
        self.set_route(next, json!({ "disabled": !on }), cx);
    }

    fn pick(&mut self, pick: &RoutePick, cx: &mut Context<Self>) {
        let Some(next) = self.opened().map(|agent| agent.with_model(pick)) else { return };
        let mut route = route_of(pick, next.on);
        // Without a word about them the core keeps those it has, and one of them may be the model now.
        route["fallbacks"] = json!(next.fallbacks);
        self.set_route(next, route, cx);
    }

    fn set_fallback(&mut self, pick: Option<&RoutePick>, cx: &mut Context<Self>) {
        let Some(next) = self.opened().map(|agent| agent.with_fallback(pick)) else { return };
        let Some(route) = fallbacks_of(&next) else { return };
        self.set_route(next, route, cx);
    }

    fn set_no_model(&mut self, cx: &mut Context<Self>) {
        let Some(next) = self.opened().map(Agent::without_model) else { return };
        self.set_route(next, Value::Null, cx);
    }

    // ── the text ──

    fn open(&mut self, id: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let name = cx.new(|cx| InputState::new(window, cx));
        let about = cx.new(|cx| InputState::new(window, cx));
        let text = cx.new(|cx| TextareaState::new(window, cx).auto_grow(8, 24));
        fn typing<F: EventEmitter<InputEvent>>(field: &Entity<F>, cx: &mut Context<AgentsPanel>) -> Subscription {
            cx.subscribe(field, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            })
        }
        let subscriptions = [typing(&name, cx), typing(&about, cx), typing(&text, cx)];
        self.refocus = id.is_some();
        if id.is_none() {
            name.update(cx, |name, cx| name.focus(window, cx));
        } else {
            cx.emit(PickerEvent::Opened);
        }
        self.error = None;
        self.close_choice(cx);
        self.turn.next();
        self.place.open();
        // A list that is still open was another agent's: a picker closes it when it takes no pick.
        for picker in [&self.picker, &self.fallback] {
            picker.update(cx, |picker, cx| picker.set_enabled(false, cx));
        }
        self.editor = Some(Editor { id, held: None, name, about, text, saving: false, made: None, _subscriptions: subscriptions });
        self.show_model(cx);
        self.read_text(window, cx);
    }

    /// The page is shown again. The texts are files, which another program may have changed.
    pub fn shown(&mut self, cx: &mut Context<Self>) {
        (self.shown, self.refocus) = (true, true);
        self.extensions.update(cx, |lists, cx| lists.clear_error(cx));
        self.stopped.update(cx, |group, cx| group.shown(cx));
        cx.notify();
    }

    /// Asks whether the text of Explore is Coy's own, for its row in the list.
    fn read_explore(&mut self, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else { return };
        let turn = self.explore_turn.next();
        let reading = core.spawn(Core::agent_text(core.client.clone(), EXPLORE.to_owned()));
        cx.spawn(async move |this, cx| {
            let Some(Ok(told)) = reading.await else { return };
            let _ = this.update(cx, |panel, cx| {
                if panel.explore_turn.is_last(turn) {
                    panel.explore_changed = told.changed;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Reads what the open agent is told, unless the person is writing it.
    fn read_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let editor = self.editor.as_ref().filter(|editor| !editor.saving && !editor.typed(cx));
        let id = editor.and_then(|editor| editor.id.clone()).filter(|id| id != MAINTAINER);
        let Some((core, id)) = self.core.clone().zip(id) else { return };
        let turn = self.turn.next();
        let reading = core.spawn(Core::agent_text(core.client.clone(), id));
        cx.spawn_in(window, async move |this, cx| {
            let answer = reading.await;
            let _ = this.update_in(cx, |panel, window, cx| {
                if !panel.turn.is_last(turn) {
                    return;
                }
                let Some(editor) = &mut panel.editor else { return };
                match answer {
                    // What was typed since then is based on what the fields held before.
                    Some(Ok(told)) if !editor.typed(cx) && editor.held.as_ref() != Some(&told) => editor.show(told, window, cx),
                    Some(Err(error)) if editor.held.is_none() => panel.failed(&error, "Couldn't load agent.", cx),
                    _ => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn act(&mut self, act: Act, window: &mut Window, cx: &mut Context<Self>) {
        let Some((core, editor)) = self.core.clone().zip(self.editor.as_mut()).filter(|(_, editor)| !editor.saving) else { return };
        if let (Act::Save(told), None) = (&act, &editor.id)
            && is_kept(&told.name)
        {
            self.error = Some((t(cx, TAKEN), None));
            return cx.notify();
        }
        editor.saving = true;
        self.error = None;
        let (turn, id, reset) = (self.turn.next(), editor.id.clone(), matches!(act, Act::Reset(_)));
        let new = id.is_none();
        let changing = core.spawn(Core::change_agent(core.client.clone(), id, act));
        cx.spawn_in(window, async move |this, cx| {
            let answer = changing.await;
            let _ = this.update_in(cx, |panel, window, cx| {
                let Some(editor) = panel.editor.as_mut().filter(|_| panel.turn.is_last(turn)) else { return };
                editor.saving = false;
                match answer {
                    // The form stays until the agent can be seen.
                    Some(Ok(Some(told))) if new => {
                        (editor.saving, editor.made) = (true, Some(told.id));
                        panel.look_for_made(false, cx);
                    }
                    Some(Ok(Some(told))) if reset => editor.show(told, window, cx),
                    // The person may have gone on typing.
                    Some(Ok(Some(told))) => editor.held = Some(told),
                    Some(Ok(None)) => panel.leave(),
                    Some(Err(error)) => panel.failed(&error, "The setting could not be saved.", cx),
                    None => {}
                }
                cx.notify();
            });
            if new {
                cx.background_executor().timer(LISTED_WITHIN).await;
                let _ = this.update(cx, |panel, cx| {
                    if panel.turn.is_last(turn) {
                        panel.look_for_made(true, cx);
                    }
                });
            }
        })
        .detach();
        cx.notify();
    }

    /// Leaves the form of an agent that was made once the list has it. The core answers well also for one that it never lists.
    fn look_for_made(&mut self, late: bool, cx: &mut Context<Self>) {
        let Some(id) = self.editor.as_ref().and_then(|editor| editor.made.as_deref()) else { return };
        match is_listed(id, self.agents.as_deref(), late) {
            Some(true) => self.leave(),
            Some(false) => {
                log::warn!("the agents: {id} was made and is not listed");
                if let Some(editor) = &mut self.editor {
                    (editor.saving, editor.made) = (false, None);
                }
                self.error = Some((t(cx, TAKEN), None));
            }
            None => {}
        }
        cx.notify();
    }

    /// Back to what the core has, as it is there now.
    fn discard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(editor) = &mut self.editor
            && let Some(held) = editor.held.clone()
        {
            editor.show(held, window, cx);
        }
        self.error = None;
        self.read_text(window, cx);
        cx.notify();
    }

    /// Back to the list, where it was.
    fn leave(&mut self) {
        self.turn.next();
        self.place.close();
        (self.editor, self.refocus) = (None, true);
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        self.leave();
        self.error = None;
        self.close_choice(cx);
        self.read_explore(cx);
        cx.notify();
    }

    /// Goes back to the list, and asks first when something typed would be lost.
    fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.editor.as_ref().filter(|editor| !editor.saving) else { return };
        if !editor.typed(cx) {
            return self.close(cx);
        }
        let about = t(cx, "What you typed for this agent is not saved.");
        let question = Question { title: t(cx, "Discard your changes?"), about, confirm: t(cx, "Discard"), look: ButtonVariant::Danger };
        let panel = cx.entity().downgrade();
        ask(question, window, cx, move |_, cx| {
            let _ = panel.update(cx, |panel, cx| panel.close(cx));
        });
    }

    fn ask_delete(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let about = t_with(cx, "Coy can no longer hand work to {{name}}, and you cannot bring it back here.", &[("name", Arg::Str(name))]);
        self.ask_and_act(Act::Delete, t(cx, "Delete agent?"), about, t(cx, "Delete"), window, cx);
    }

    fn ask_reset(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(held) = self.editor.as_ref().and_then(|editor| editor.held.as_ref()) else { return };
        let act = Act::Reset(held.revision.clone());
        let about = t_with(cx, "{{name}} instructions return to the built-in text. Your edits are removed.", &[("name", Arg::Str(name))]);
        self.ask_and_act(act, t(cx, "Reset to default?"), about, t(cx, "Reset"), window, cx);
    }

    fn ask_and_act(&mut self, act: Act, title: SharedString, about: SharedString, confirm: SharedString, window: &mut Window, cx: &mut Context<Self>) {
        let (panel, asked) = (cx.entity().downgrade(), self.editor.as_ref().and_then(|editor| editor.id.clone()));
        ask(Question { title, about, confirm, look: ButtonVariant::Danger }, window, cx, move |window, cx| {
            let _ = panel.update(cx, |panel, cx| {
                // The list may have closed the agent behind the question.
                if panel.editor.as_ref().is_some_and(|editor| editor.id == asked) {
                    panel.act(act, window, cx);
                }
            });
        });
    }

    // ── what is on the page ──

    /// A page button that Tab reaches and Enter presses.
    fn button(&self, id: impl Into<ElementId>, label: SharedString, look: Look, enabled: bool, app: &AppTheme) -> Stateful<Div> {
        widgets::button(id, label, look, enabled, app)
    }

    fn on_switch(&self, agent: &Agent, cx: &mut Context<Self>) -> Switch {
        let id = agent.id.clone();
        Switch::new(SharedString::from(format!("agent-on-{id}")))
            .checked(agent.on)
            .disabled(!self.idle(&id) || agent.wants_model())
            .on_click(cx.listener(move |this, on: &bool, _, cx| this.switch(&id, *on, cx)))
    }

    fn list(&self, app: &AppTheme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(agents) = &self.agents else {
            let waiting = t(cx, if self.core.is_some() { "Loading…" } else { "Not connected" });
            return vec![widgets::card(vec![div().py(px(20.)).child(widgets::muted(waiting, app)).into_any_element()], app).into_any_element()];
        };
        let connected = self.core.is_some();
        let add = self
            .button("new-agent", t(cx, "New agent"), Look::Primary, connected, app)
            .when(connected, |button| button.on_click(cx.listener(|this, _, window, cx| this.open(None, window, cx))));
        let stopped = (!self.stopped.read(cx).is_empty()).then(|| self.stopped.clone().into_any_element());
        let mut groups: Vec<AnyElement> = self.head_group(app, cx).into_iter().chain(stopped).collect();
        type Belongs = fn(&Agent) -> bool;
        let own: Belongs = |agent| !agent.built_in() && agent.plugin.is_none();
        let parts: [(&str, Option<AnyElement>, Belongs); 3] =
            [("Sub-agents", Some(add.into_any_element()), own), ("Built-in agents", None, Agent::built_in), ("Plugins", None, |agent| agent.plugin.is_some())];
        for (title, action, belongs) in parts {
            let agents: Vec<&Agent> = agents.iter().map(|agent| self.changing.get(&agent.id).unwrap_or(agent)).filter(|it| belongs(it)).collect();
            if agents.is_empty() && title == "Plugins" {
                continue;
            }
            let rows = agents.iter().enumerate().map(|(at, agent)| self.row(agent, at + 1 == agents.len(), app, cx)).collect();
            let group = match title {
                "Sub-agents" => told_group(t(cx, title), t(cx, ABOUT), action, rows, app),
                _ => widgets::group(t(cx, title), action, rows, app),
            };
            groups.push(group.into_any_element());
        }
        groups
    }

    /// The head. It is no agent of the list, and has nothing to be set here but its plugins.
    fn head_group(&self, app: &AppTheme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let plugins = self.plugins(HEAD, app, cx)?;
        Some(told_group(t(cx, HEAD_NAME), t(cx, HEAD_ABOUT), None, vec![plugins], app).into_any_element())
    }

    fn row(&self, agent: &Agent, last: bool, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let strings = cx.global::<I18n>().0;
        let name = SharedString::from(agent.name.clone());
        let changed = if agent.id == EXPLORE { self.explore_changed } else { agent.changed && agent.shipped().is_some() };
        let changed = changed.then(|| widgets::pill(t(cx, "Modified"), Tone::Neutral, app));
        let title = div()
            .id(SharedString::from(format!("agent-name-{}", agent.id)))
            .min_w_0()
            .truncate()
            .text_size(app.font_ui)
            .line_height(app.line_ui)
            .font_weight(fonts::LABEL)
            .text_color(app.text)
            .child(name.clone())
            .tooltip(move |window, cx| Tooltip::new(name.clone()).build(window, cx));
        let about = agent.about(&strings);
        let copy = v_flex()
            .flex_1()
            .min_w_0()
            .gap(px(4.))
            .child(h_flex().min_w_0().gap(px(8.)).child(title).children(changed))
            .children((!about.is_empty()).then(|| {
                let about = widgets::muted(about, app).text_color(app.text_soft);
                // The person's own can be of any length.
                if agent.shipped().is_none() { about.line_clamp(3).text_ellipsis() } else { about }
            }))
            .children(agent.plugin.is_none().then(|| match agent.model(&strings, &self.models, &self.names) {
                Some((provider, model, effort)) => {
                    let model = provider.map(fact).into_iter().chain([fact(model).ink(app.text)]).chain(effort.map(fact));
                    widgets::quiet(widgets::facts_in_lines(model), app)
                }
                None => widgets::muted(agent.without_one(&strings), app),
            }));
        let id = agent.id.clone();
        let edit = agent.plugin.is_none().then(|| {
            self.button(SharedString::from(format!("edit-agent-{id}")), t(cx, "Edit"), Look::Plain, true, app)
                .on_click(cx.listener(move |this, _, window, cx| this.open(Some(id.clone()), window, cx)))
        });
        let switch = agent.plugin.is_none().then(|| self.on_switch(agent, cx));
        h_flex()
            .w_full()
            .items_start()
            .py(px(12.))
            .gap(px(16.))
            .when(!last, |row| row.border_b_1().border_color(app.border_muted))
            .child(copy)
            .child(h_flex().flex_none().min_h(px(28.)).gap(px(12.)).children(edit).children(switch))
            .into_any_element()
    }

    /// The name over the fields, with the way back before it.
    fn head(&self, editor: &Editor, name: SharedString, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let idle = !editor.saving;
        let back = Button::new("agents-back")
            .ghost()
            .size(px(28.))
            .icon(Icon::new(IconName::ArrowLeft).size(px(16.)).text_color(app.icon_muted))
            .tooltip(t(cx, "Back"))
            .accessibility_label(t(cx, "Back"))
            .disabled(!idle)
            .on_click(cx.listener(|this, _, window, cx| this.back(window, cx)));
        let own = self.opened().filter(|agent| agent.shipped().is_none()).map(|agent| agent.name.clone());
        let delete = own.map(|name| {
            let ready = idle && self.core.is_some();
            self.button("delete-agent", t(cx, "Delete"), Look::Danger, ready, app)
                .when(ready, |button| button.on_click(cx.listener(move |this, _, window, cx| this.ask_delete(&name, window, cx))))
        });
        let create = editor.id.is_none().then(|| self.save_button("Create", "Creating…", editor, app, cx));
        let title = div().truncate().text_size(app.font_body).line_height(app.line_ui).font_weight(fonts::TITLE).text_color(app.text).child(name);
        let about = self.opened().filter(|agent| agent.shipped().is_some()).map(|agent| widgets::muted(agent.about(&cx.global::<I18n>().0), app));
        let copy = v_flex().flex_1().min_w_0().child(h_flex().min_w_0().h(px(28.)).child(title)).children(about);
        // The arrow, not the button around it, stands on the page's edge.
        h_flex().w_full().items_start().gap(px(8.)).child(div().ml(px(-6.)).child(back)).child(copy).children(delete).children(create)
    }

    fn save_button(&self, label: &str, saving: &str, editor: &Editor, app: &AppTheme, cx: &mut Context<Self>) -> Stateful<Div> {
        let draft = editor.draft(cx);
        let unchanging = editor.id.as_ref().is_none_or(|id| !self.changing.contains_key(id));
        let ready = self.core.is_some()
            && !editor.saving
            && unchanging
            && (draft.complete() || (editor.id.as_deref() == Some(EXPLORE) && !draft.text.trim().is_empty()));
        self.button("save-agent", t(cx, if editor.saving { saving } else { label }), Look::Primary, ready, app).when(ready, |button| {
            button.on_click(cx.listener(|this, _, window, cx| {
                if let Some(draft) = this.editor.as_ref().map(|editor| editor.draft(cx)) {
                    this.act(Act::Save(draft), window, cx);
                }
            }))
        })
    }

    /// Whether it is on, its model and what stands in for it: they count at once.
    fn settings(&self, agent: &Agent, editor: &Editor, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let strings = cx.global::<I18n>().0;
        let on = t_with(cx, "Turn on {{name}}", &[("name", Arg::Str(&agent.name))]);
        let on = widgets::setting(on, None, self.on_switch(agent, cx), false, app);
        let help = agent.route.is_none().then(|| match agent.id.as_str() {
            // Only the titles make do with the main model.
            MAINTAINER => t(
                cx,
                "The Maintainer runs background jobs such as memory sorting, session titles, and conversation summaries, and those jobs do not run while it \
                is off. Turn it on and pick a model.",
            ),
            _ => agent.without_one(&strings).into(),
        });
        let help = help.map(|help| widgets::muted(help, app));
        let stopped_less = (agent.id == SECURITY_TESTER).then(|| widgets::muted(t(cx, STOPPED_LESS), app));
        let ready = self.idle(&agent.id) && !editor.saving;
        // For the others that is a line of the list. Explore would stop without its model, and the switch does that.
        let none = (agent.route.is_some() && agent.id == MAINTAINER).then(|| {
            self.button("agent-no-model", t(cx, "Set no model"), Look::Plain, ready, app)
                .when(ready, |button| button.on_click(cx.listener(|this, _, _, cx| this.set_no_model(cx))))
        });
        let model = choice(t(cx, "Model"), help.into_iter().chain(stopped_less), h_flex().gap(px(6.)).children(none).child(self.picker.clone()), false, app);
        let plugins = (!agent.built_in()).then(|| self.plugins(&agent.id, app, cx)).flatten();
        let fallback = self.fallback_choice(agent, ready, plugins.is_none(), app, cx);
        widgets::card([on, model, fallback].into_iter().chain(plugins).collect(), app)
    }

    /// Which plugins `id` has, an agent or the head, and folded out the ticks to change that. `None` where there is none to give.
    fn plugins(&self, id: &str, app: &AppTheme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let strings = cx.global::<I18n>().0;
        let lists = self.extensions.read(cx);
        let plugins: Vec<&Plugin> = lists.plugins.iter().flatten().filter(|plugin| plugin.is_offered()).collect();
        let members = Members::read(self.core.as_ref()?.section(SectionName::Agents, None).as_ref(), &strings)?;
        if plugins.is_empty() {
            return None;
        }
        let has: Vec<&str> = plugins.iter().filter(|plugin| lists.who(plugin).has(id)).map(|plugin| plugin.title.as_str()).collect();
        let open = self.choosing.as_deref() == Some(id);
        let now = match has.len() {
            0 => t(cx, "None"),
            all if all == plugins.len() => t(cx, "All plugins"),
            // Above the ticks it is one line, so that they stay where they are.
            _ if open => first_of(&has, &strings).unwrap_or_default().into(),
            _ => has.join(", ").into(),
        };
        let everybodys = plugins.iter().any(|plugin| *lists.who(plugin) == Who::Everybody);
        let lines = open.then(|| {
            let lines = plugins.iter().map(|plugin| {
                let (who, busy) = (lists.who(plugin), lists.changing(&ask_key(&plugin.id)));
                let asking = plugin.allotment.asking && !lists.is_wished(&plugin.id) || busy;
                let line = Line {
                    id: format!("has-{}", plugin.id).into(),
                    name: SharedString::from(&plugin.title),
                    beside: None,
                    about: if asking { t(cx, ASKING) } else { short_words(plugin, who, &members, cx) },
                    sign: Some(sign(asking, app)),
                    on: who.has(id),
                    partly: false,
                    enabled: !busy,
                    within: false,
                };
                let (plugin, agent) = (plugin.id.clone(), id.to_owned());
                line.draw(app, cx.listener(move |this, on: &bool, _, cx| this.give(&plugin, &agent, *on, cx))).into_any_element()
            });
            lines.collect()
        });
        let agent = id.to_owned();
        let change = change_button("change-plugins", open, true, app, cx).on_click(cx.listener(move |this, _, _, cx| {
            this.choosing = (!open).then(|| agent.clone());
            cx.notify();
        }));
        let fold = Fold {
            title: t(cx, "Plugins"),
            beside: None,
            now: vec![widgets::muted(now, app).when(open, |now| now.truncate()).into_any_element()],
            buttons: vec![change.into_any_element()],
            lines,
            notes: everybodys.then(|| t(cx, ALL_BUT_ONE)).into_iter().collect(),
        };
        Some(fold.draw(true, app, cx))
    }

    /// Gives `plugin` to `agent`, or takes it away: the others keep it.
    fn give(&mut self, plugin: &str, agent: &str, on: bool, cx: &mut Context<Self>) {
        let strings = cx.global::<I18n>().0;
        let section = self.core.as_ref().and_then(|core| core.section(SectionName::Agents, None));
        let Some(members) = Members::read(section.as_ref(), &strings) else { return };
        self.extensions.update(cx, |lists, cx| {
            let who = lists.plugins.iter().flatten().find(|it| it.id == plugin).map(|it| lists.who(it).with(agent, on, &members.ids(plugin)));
            if let Some(who) = who {
                lists.clear_error(cx);
                lists.give(plugin, who, cx);
            }
        });
    }

    /// Another agent, or the list, comes on the screen.
    fn close_choice(&mut self, cx: &mut Context<Self>) {
        self.choosing = None;
        self.extensions.update(cx, |lists, cx| lists.clear_error(cx));
    }

    /// The core keeps a fallback only behind a model of the agent's own, so without one there is nothing to pick yet.
    fn fallback_choice(&self, agent: &Agent, ready: bool, last: bool, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let help = t(cx, "Used in place of the model when that one is not available.");
        // Only other ways of changing the settings make more than one.
        let more = agent.fallbacks.len().saturating_sub(1);
        let more = (more > 0).then(|| t_with(cx, "Further fallback models after it: {{total}}", &[("total", Arg::Int(more as i64))]));
        let help = [help].into_iter().chain(more).map(|help| widgets::muted(help, app));
        let control = if agent.route.is_none() {
            h_flex().min_h(px(28.)).child(widgets::muted(t(cx, "Pick a model for this agent first."), app))
        } else {
            let none = (!agent.fallbacks.is_empty()).then(|| {
                self.button("agent-no-fallback", t(cx, "Set no fallback model"), Look::Plain, ready, app)
                    .when(ready, |button| button.on_click(cx.listener(|this, _, _, cx| this.set_fallback(None, cx))))
            });
            h_flex().gap(px(6.)).children(none).child(self.fallback.clone())
        };
        choice(t(cx, "Fallback model"), help, control, last, app)
    }

    /// What it is told: for one that comes with Coy its text alone, for the person's own its name and its use too.
    fn told(&self, editor: &Editor, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        if editor.id.is_some() && editor.held.is_none() {
            if self.error.is_some() {
                return div().into_any_element();
            }
            let waiting = t(cx, if self.core.is_some() { "Loading…" } else { "Not connected" });
            return widgets::card(vec![div().py(px(20.)).child(widgets::muted(waiting, app)).into_any_element()], app).into_any_element();
        }
        let shipped = editor.id.as_ref().is_some_and(|id| SHIPPED.iter().any(|(shipped, ..)| shipped == id));
        let section = |title: &'static str, help: Option<SharedString>, last: bool, cx: &App| {
            let title = div().text_size(app.font_ui).line_height(app.line_ui).font_weight(fonts::LABEL).text_color(app.text).child(t(cx, title));
            let head = v_flex().gap(px(4.)).child(title).children(help.map(|help| widgets::muted(help, app)));
            v_flex().w_full().py(px(14.)).gap(px(8.)).when(!last, |section| section.border_b_1().border_color(app.border_muted)).child(head)
        };
        let state = editor.text.clone();
        let plate = div()
            .id("agent-text")
            .w_full()
            .py(px(6.))
            .rounded(app.radius_md)
            .bg(app.bg_base)
            .border_1()
            .border_color(app.border)
            .cursor_text()
            .on_click(move |_, window, cx| state.update(cx, |state, cx| state.focus(window, cx)))
            .child(Textarea::new(&editor.text).appearance(false).bordered(false).text_size(app.font_ui).line_height(app.line_ui));
        let about_text = t(cx, "Instructions that define how this agent works.");
        let card = if shipped {
            plate.bg(app.bg_layer_1).rounded(app.radius_lg).border_color(app.border_muted).px(px(10.)).py(px(10.)).into_any_element()
        } else {
            let long = editor.draft(cx).name_too_long().then(|| t_with(cx, "At most {{max}} characters.", &[("max", Arg::Int(LONGEST_NAME as i64))]));
            let name = section("Name", None, false, cx).child(widgets::field(&editor.name, app));
            let name = name.children(long.map(|long| widgets::muted(long, app).text_color(app.danger)));
            let about = section("When to use", Some(t(cx, "When to delegate to this agent.")), false, cx).child(widgets::field(&editor.about, app));
            let text = section("Instructions", Some(about_text.clone()), true, cx).child(plate);
            widgets::card(vec![name.into_any_element(), about.into_any_element(), text.into_any_element()], app).into_any_element()
        };
        if editor.id.is_none() {
            return card;
        }
        let title = div().text_size(app.font_body).line_height(app.line_ui).font_weight(fonts::TITLE).text_color(app.text);
        let title = title.child(t(cx, if shipped { "Instructions" } else { "Edit agent" }));
        let heading = v_flex().flex_1().min_w_0().gap(px(4.)).child(title).children(shipped.then(|| widgets::muted(about_text, app)));
        let buttons = editor.typed(cx).then(|| {
            let discard = self
                .button("discard-agent", t(cx, "Discard"), Look::Plain, !editor.saving, app)
                .when(!editor.saving, |button| button.on_click(cx.listener(|this, _, window, cx| this.discard(window, cx))));
            h_flex().flex_none().gap(px(8.)).child(discard).child(self.save_button("Save", "Saving…", editor, app, cx))
        });
        // Below the text: beside the title it would come up under the pointer that has just pressed Save.
        let name = self.opened().map(|agent| agent.name.clone()).filter(|_| shipped && editor.held.as_ref().is_some_and(|held| held.changed));
        let ready = self.core.is_some() && !editor.saving;
        let reset = name.map(|name| {
            let reset = self
                .button("reset-agent", t(cx, "Reset to defaults"), Look::Plain, ready, app)
                .when(ready, |button| button.on_click(cx.listener(move |this, _, window, cx| this.ask_reset(&name, window, cx))));
            h_flex().child(reset)
        });
        v_flex()
            .w_full()
            .pt(px(8.))
            .gap(px(12.))
            .child(h_flex().w_full().min_h(px(28.)).gap(px(24.)).child(heading).children(buttons))
            .child(card)
            .children(reset)
            .into_any_element()
    }
}

/// A [`widgets::group`] with a line under its heading that says what stands in it.
pub fn told_group(name: SharedString, about: SharedString, action: Option<AnyElement>, rows: Vec<AnyElement>, app: &AppTheme) -> Div {
    let name = div().text_size(app.font_body).line_height(app.line_ui).font_weight(fonts::TITLE).text_color(app.text).child(name);
    let words = v_flex().flex_1().min_w_0().gap(px(4.)).child(name).child(widgets::muted(about, app));
    let head = h_flex().w_full().items_start().gap(px(24.)).child(words).children(action.map(|action| div().flex_none().child(action)));
    v_flex().w_full().gap(px(12.)).child(head).child(widgets::card(rows, app))
}

/// A setting whose control goes under its title where the window is narrow. If it is too wide even there, what stands first in it goes below the
/// rest, so that a button leaves the model's name readable.
fn choice(title: SharedString, help: impl IntoIterator<Item = Div>, control: Div, last: bool, app: &AppTheme) -> AnyElement {
    let title = div().text_size(app.font_ui).line_height(app.line_ui).font_weight(fonts::LABEL).text_color(app.text).child(title);
    h_flex()
        .w_full()
        .flex_wrap()
        .py(px(14.))
        .gap_x(px(24.))
        .gap_y(px(8.))
        .when(!last, |row| row.border_b_1().border_color(app.border_muted))
        .child(v_flex().flex_1().min_w(px(180.)).gap(px(4.)).child(title).children(help))
        .child(control.max_w_full().min_w_0().flex_wrap_reverse())
        .into_any_element()
}

/// What `route/set` takes for other fallbacks: which model they stand in for, of which the core keeps the rest as it is, and all of them.
/// Without the model it would only read the word about the switch. `None` for an agent without a model of its own: the core would give it
/// the main one.
fn fallbacks_of(agent: &Agent) -> Option<Value> {
    let own = agent.route.as_ref()?;
    Some(json!({ "provider": own.provider, "model": own.model, "fallbacks": agent.fallbacks, "disabled": !agent.on }))
}

/// What `route/set` takes for a pick. A model alone would switch the agent on.
fn route_of(pick: &RoutePick, on: bool) -> Value {
    let mut route = pick.value();
    route["disabled"] = json!(!on);
    route
}

impl Render for AgentsPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if std::mem::take(&mut self.shown) {
            self.read_text(window, cx);
            self.read_explore(cx);
        }
        self.extensions.update(cx, |lists, cx| lists.follow(cx));
        self.place.drawn();
        if std::mem::take(&mut self.refocus) {
            let focus = self.focus.clone();
            window.defer(cx, move |window, cx| window.focus(&focus, cx));
        }
        let app = AppTheme::global(cx).clone();
        let page = v_flex().track_focus(&self.focus).w_full().gap(px(16.)).on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
            if this.editor.is_some() && event.keystroke.key == "escape" && !event.keystroke.modifiers.modified() {
                cx.stop_propagation();
                this.back(window, cx);
            }
        }));
        let error = self.error.clone().or_else(|| self.extensions.read(cx).error.clone());
        let error = error.map(|(summary, detail)| widgets::error_notice(summary, detail, &app));
        let Some(editor) = &self.editor else {
            return page.gap(px(24.)).children(error).children(self.list(&app, cx));
        };
        let agent = self.opened().cloned();
        let name = match (&agent, &editor.held) {
            (Some(agent), _) => agent.name.clone().into(),
            (None, Some(held)) => held.name.clone().into(),
            (None, None) => t(cx, "New agent"),
        };
        let settings = agent.as_ref().map(|agent| self.settings(agent, editor, &app, cx));
        let told = (editor.id.as_deref() != Some(MAINTAINER)).then(|| self.told(editor, &app, cx));
        page.child(self.head(editor, name, &app, cx)).children(error).children(settings).children(told)
    }
}

#[allow(clippy::disallowed_methods, reason = "a test may wait")]
#[cfg(test)]
mod tests {
    use coy_i18n::{Locale, Strings};
    use serde_json::{Value, json};

    use super::{
        Agent, CONVERSATION, EXPLORE, KEPT, LONGEST_NAME, MAINTAINER, NO_FALLBACK, SHIPPED, STOPPED_LESS, TAKEN, Told, Turn, fallbacks_of, is_kept, is_listed,
        route_of,
    };
    use crate::model_picker::{ModelChoice, Models, Names, RoutePick};
    use crate::settings::Category;

    fn row(id: &str, more: Value) -> Value {
        let mut row = json!({ "id": id, "label": id, "description": "For the model.", "custom": true, "userOverride": false, "kind": null, "disabled": true,
            "route": { "provider": "p", "model": "main", "effort": "low" }, "routeConfigured": false });
        row.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        row
    }

    fn agent(id: &str, more: Value) -> Agent {
        Agent::read(&row(id, more)).unwrap()
    }

    fn known() -> (Models, Names) {
        let models = vec![ModelChoice::plain("p", "main", Some("Main One")), ModelChoice::plain("p", "own", Some("Own One"))];
        (Models { known: std::rc::Rc::new(models), ..Models::default() }, Names::new([("p".to_owned(), "Local".to_owned())].into()))
    }

    fn pick() -> RoutePick {
        RoutePick { provider: "p".into(), model: "own".into(), effort: Some("high".into()), parameters: None }
    }

    #[test]
    fn the_list_has_every_agent_but_the_bots() {
        let rows =
            json!([row("worker", json!({ "label": "Worker" })), row("pal", json!({ "kind": "bot" })), row("docs", json!({ "kind": "agent", "label": " " }))]);
        let agents = Agent::list(&rows).unwrap();
        assert_eq!(agents.iter().map(|agent| (agent.id.as_str(), agent.name.as_str())).collect::<Vec<_>>(), [("docs", "docs"), ("worker", "Worker")]);
        assert!(agents[0].shipped().is_none() && agents[1].shipped().is_some(), "`custom` is true on both: only the id tells whose it is");
        assert_eq!(Agent::list(&json!(null)), None, "not listed yet");
        let of_plugin = row("demo:check", json!({ "plugin": "demo-1a", "locked": true, "editable": false, "disabled": false }));
        let agents = Agent::list(&json!([of_plugin, row("worker", json!({})), row("docs", json!({}))])).unwrap();
        assert_eq!(
            agents.iter().map(|agent| (agent.id.as_str(), agent.plugin.is_some())).collect::<Vec<_>>(),
            [("docs", false), ("worker", false), ("demo:check", true)]
        );
    }

    #[test]
    fn a_row_says_which_model_works() {
        let (ko, (models, names)) = (Strings::new(Locale::Ko), known());
        let says = |agent: &Agent| match agent.model(&ko, &models, &names) {
            Some((provider, model, effort)) => [provider, Some(model), effort].into_iter().flatten().collect::<Vec<_>>().join(" | "),
            None => agent.without_one(&ko),
        };
        let own = json!({ "routeConfigured": true, "route": { "provider": "p", "model": "own", "effort": "high" } });
        assert_eq!(says(&agent("worker", own.clone())), format!("Local | Own One | {}", ko.t("Effort: High")));
        let follows = agent("worker", json!({ "routeFollows": "conversation" }));
        assert_eq!(says(&follows), ko.t("No model set, so it works with the model of the conversation."), "and not the core's main one, which is in the row");
        assert_eq!(says(&agent("worker", json!({}))), ko.t("No model set."), "the core does not say what it works with");
        assert_eq!(says(&agent(MAINTAINER, json!({}))), ko.t("No model set."), "it takes the main model for some of its work only");
        assert_eq!(says(&agent(EXPLORE, json!({}))), ko.t("Pick a model to turn this agent on."), "it never takes the main model");
        assert!(says(&agent(EXPLORE, own)).contains("Own One"));
    }

    #[test]
    fn explore_is_on_only_with_a_model_and_goes_on_with_its_first() {
        let on = agent(EXPLORE, json!({ "disabled": false }));
        assert!(!on.on && on.wants_model(), "the core calls it on, and it does nothing");
        assert!(on.with_model(&pick()).on);
        let off = agent(EXPLORE, json!({ "routeConfigured": true }));
        assert!(!off.with_model(&pick()).on, "another model leaves the switch alone");
        assert!(!agent("worker", json!({})).with_model(&pick()).on);
        assert!(agent("worker", json!({ "disabled": false })).with_model(&pick()).on);
    }

    #[test]
    fn a_model_leaves_the_switch_as_it_is() {
        assert_eq!(route_of(&pick(), false), json!({ "provider": "p", "model": "own", "effort": "high", "disabled": true }));
        assert_eq!(route_of(&pick(), true)["disabled"], false);
    }

    #[test]
    fn an_agent_whose_model_is_taken_away_works_with_that_of_the_conversation() {
        let own = with_fallbacks("worker", &[("q", "main")]);
        let next = own.without_model();
        assert_eq!((&next.route, next.fallbacks.len(), next.follows, next.on), (&None, 0, true, own.on), "the switch stays as it is");
        assert!(!with_fallbacks(MAINTAINER, &[]).without_model().follows, "no conversation starts it");
    }

    /// An agent on `p/main` with these fallbacks, as provider and model.
    fn with_fallbacks(id: &str, fallbacks: &[(&str, &str)]) -> Agent {
        let fallbacks: Vec<Value> = fallbacks.iter().map(|(provider, model)| json!({ "provider": provider, "model": model, "contextPercent": 50 })).collect();
        agent(id, json!({ "routeConfigured": true, "route": { "provider": "p", "model": "main", "effort": "low", "fallbacks": fallbacks } }))
    }

    fn named(agent: &Agent) -> Vec<String> {
        agent.fallbacks.iter().map(|it| format!("{}/{}", it["provider"].as_str().unwrap(), it["model"].as_str().unwrap())).collect()
    }

    #[test]
    fn the_fallbacks_are_those_that_the_core_goes_to() {
        let several = with_fallbacks("worker", &[("p", "main"), ("q", "main"), ("p", "own"), ("q", "main")]);
        assert_eq!(named(&several), ["q/main", "p/own"], "the same model at another provider is one, the agent's own is none");
        assert_eq!(several.fallback().map(|route| (route.provider, route.model)), Some((Some("q".into()), "main".into())));
        let main = agent("worker", json!({ "route": { "provider": "p", "model": "main", "fallbacks": [{ "provider": "p", "model": "own" }] } }));
        assert!(main.fallbacks.is_empty() && main.fallback().is_none(), "those of the main model are not the agent's");
    }

    #[test]
    fn a_fallback_that_becomes_the_model_is_none_any_more() {
        let several = with_fallbacks("worker", &[("q", "main"), ("p", "own"), ("q", "own")]);
        assert_eq!(named(&several.with_model(&pick())), ["q/main", "q/own"]);
        let other = RoutePick { effort: None, model: "third".into(), ..pick() };
        assert_eq!(named(&several.with_model(&other)), ["q/main", "p/own", "q/own"], "another model changes nothing about them");
    }

    #[test]
    fn the_first_fallback_is_changed_and_the_others_stay_behind_it() {
        let several = with_fallbacks("worker", &[("q", "main"), ("p", "own"), ("q", "own")]);
        let third = RoutePick { model: "third".into(), ..pick() };
        let changed = several.with_fallback(Some(&third));
        assert_eq!(named(&changed), ["p/third", "p/own", "q/own"]);
        assert_eq!((changed.fallback(), &changed.fallbacks[1]), (Some(third.label()), &several.fallbacks[1]), "the others as the core has them");
        assert_eq!(named(&several.with_fallback(Some(&pick()))), ["p/own", "q/own"], "one of the others becomes the first, and is not there twice");
        assert_eq!(named(&several.with_fallback(None)), ["p/own", "q/own"]);
        assert!(with_fallbacks("worker", &[("q", "main")]).with_fallback(None).fallbacks.is_empty());
        assert!(agent("worker", json!({})).with_fallback(Some(&pick())).fallbacks.is_empty(), "there is no model for it to stand in for");
    }

    #[test]
    fn fallbacks_are_saved_with_the_model_and_the_switch_as_they_are() {
        let off = with_fallbacks("worker", &[]).with_fallback(Some(&pick()));
        let fallbacks = json!([{ "provider": "p", "model": "own", "effort": "high" }]);
        assert_eq!(fallbacks_of(&off), Some(json!({ "provider": "p", "model": "main", "fallbacks": fallbacks, "disabled": true })));
        let none = fallbacks_of(&Agent { on: true, ..off }.with_fallback(None)).unwrap();
        assert_eq!((&none["fallbacks"], &none["disabled"]), (&json!([]), &json!(false)), "an empty list takes them away, and none would leave them");
        assert_eq!(fallbacks_of(&agent("worker", json!({}))), None, "the core would give it the main model as its own");
    }

    #[test]
    fn a_picker_lists_what_the_core_takes_there() {
        let model = |provider: &str, id: &str| ModelChoice::plain(provider, id, None);
        let worker = with_fallbacks("worker", &[]);
        assert!(!worker.takes_as_fallback(&model("p", "main")) && worker.takes(&model("p", "main")));
        assert!(worker.takes_as_fallback(&model("q", "main")) && worker.takes_as_fallback(&model("p", "own")));
        let another = model("acp-antigravity", "x");
        assert!(worker.takes_as_fallback(&another) && with_fallbacks(MAINTAINER, &[]).takes_as_fallback(&another));
        let explore = with_fallbacks(EXPLORE, &[]);
        assert!(!explore.takes(&another) && !explore.takes_as_fallback(&another), "it searches with the core's own tools");
    }

    #[test]
    fn what_an_agent_is_for_is_said_for_a_person() {
        let ko = Strings::new(Locale::Ko);
        assert_eq!(agent("worker", json!({ "label": "Worker" })).about(&ko), ko.t(SHIPPED[0].2));
        assert_eq!(agent("worker", json!({ "label": "Designer" })).about(&ko), "For the model.", "the person made another of it");
        assert_eq!(agent("docs", json!({})).about(&ko), "For the model.");
    }

    #[test]
    fn a_save_names_the_text_it_replaces_and_a_new_agent_is_no_bot() {
        let answer = json!({ "name": "Docs", "description": "Writes  docs", "body": "One.\r\nTwo.", "userOverride": true, "revision": "r1" });
        let held = Told::read(&answer);
        assert_eq!(
            held.payload(Some("docs")),
            json!({ "id": "docs", "expectedRevision": "r1", "name": "Docs", "description": "Writes docs", "body": "One.\r\nTwo." })
        );
        let new = Told { name: " My\tagent ".into(), text: "\nDo it. ".into(), ..Told::default() };
        assert_eq!(new.payload(None), json!({ "name": "My agent", "description": "", "body": "Do it.", "kind": "agent" }));
        let same = Told { about: "Writes docs ".into(), text: "One.\nTwo.\n".into(), ..held.clone() };
        assert!(held.says(&same), "the core would save the same");
        assert!(!held.says(&Told { text: "One.\n\nTwo.".into(), ..held.clone() }));
        // The rule file of Explore has neither a name nor a use.
        assert_eq!(Told::read(&json!({ "id": "explorer", "body": "Find it.", "revision": "r2" })).name, "");
    }

    #[test]
    fn an_agent_needs_a_name_of_some_length_and_a_text() {
        let told = |name: &str, text: &str| Told { name: name.into(), text: text.into(), ..Told::default() };
        assert!(told("문서", "x").complete());
        assert!(!told(" ", "x").complete() && !told("a", " \n").complete());
        assert!(told(&"가".repeat(LONGEST_NAME), "x").complete() && !told(&"가".repeat(LONGEST_NAME + 1), "x").complete());
    }

    #[test]
    fn a_name_that_the_core_keeps_for_itself_is_refused() {
        // Each of these is written by the core under an id that it does not list, or refuses only after it was written.
        for name in ["Lead", " lead ", "L\u{eb}ad", "\u{ff2c}ead", "lead.", "Title agent", "title_agent", "Title - Agent!", "Explore agent", "cycle1-agent"] {
            assert!(is_kept(name), "{name}");
        }
        for name in ["Leader", "Lead designer", "lead-2", "Explorer", "Memory", "Titleagent", "리드", "Title 에이전트", ""] {
            assert!(!is_kept(name), "{name}");
        }
        // The list of the core's own, so that a job that upstream adds is not missed.
        let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../../src/defaults/agents.json");
        let own: Value = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
        let mut own: Vec<&str> = own["agents"].as_array().unwrap().iter().map(|agent| agent["agent"].as_str().unwrap()).chain(["lead"]).collect();
        let mut kept = KEPT.to_vec();
        own.sort();
        kept.sort();
        assert_eq!(kept, own);
    }

    #[test]
    fn the_form_of_a_new_agent_stays_until_the_list_has_it() {
        let (before, after) = ([agent("worker", json!({}))], [agent("docs", json!({})), agent("worker", json!({}))]);
        assert_eq!(is_listed("docs", Some(&before), false), None, "answered before the list came");
        assert_eq!(is_listed("docs", Some(&after), false), Some(true), "and then it comes, or was there first");
        assert_eq!(is_listed("lead", Some(&before), false), None);
        assert_eq!(is_listed("lead", Some(&before), true), Some(false), "no list ever comes for it");
        assert_eq!(is_listed("docs", None, true), Some(false));
    }

    #[test]
    fn a_late_answer_is_not_taken_for_the_agent_that_is_open_now() {
        let mut turn = Turn::default();
        let (a, b) = (turn.next(), turn.next());
        assert!(!turn.is_last(a), "the answer for A comes while B is open");
        assert!(turn.is_last(b));
        turn.next();
        assert!(!turn.is_last(b), "closed, or connected anew, before B was answered");
    }

    /// An agent that upstream adds or renames would else be taken for the person's own, and could be deleted.
    #[test]
    fn the_table_has_every_agent_that_comes_with_coy() {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../../src/agents");
        let mut there: Vec<(String, String)> = std::fs::read_dir(folder)
            .unwrap()
            .map(|entry| serde_json::from_slice::<Value>(&std::fs::read(entry.unwrap().path().join("agent.json")).unwrap()).unwrap())
            .map(|manifest| (manifest["id"].as_str().unwrap().to_owned(), manifest["name"].as_str().unwrap().to_owned()))
            .collect();
        let mut table: Vec<(String, String)> = SHIPPED.iter().map(|(id, name, _)| ((*id).to_owned(), (*name).to_owned())).collect();
        there.sort();
        table.sort();
        assert_eq!(there, table);
    }

    #[test]
    fn the_words_kept_in_tables_are_in_the_catalogs() {
        let ko = Strings::new(Locale::Ko);
        let about = SHIPPED.iter().map(|(_, _, about)| *about);
        for text in about.chain([
            TAKEN,
            STOPPED_LESS,
            Category::Agents.label(),
            "Sub-agents",
            "Built-in agents",
            "Name",
            "When to use",
            "Instructions",
            "Create",
            "Creating…",
            "Saving…",
            NO_FALLBACK,
            CONVERSATION,
            super::ABOUT,
            super::HEAD_NAME,
            super::HEAD_ABOUT,
            super::ALL_BUT_ONE,
        ]) {
            assert_ne!(ko.t(text), text);
        }
        assert_eq!(Strings::new(Locale::En).t(NO_FALLBACK), "None");
    }
}
