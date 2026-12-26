use super::routes::{RouteLabel, RoutePick};
use super::words;
use serde_json::{Value, json};
/// Searches the project for the conversation. The core runs it only with a model of its own, and its text is a rule file.
pub const EXPLORE: &str = "explore";
/// Works in the background. The text that the core keeps for it reaches nothing that Coy shows, so the page offers none.
pub const MAINTAINER: &str = "maintainer";
/// So begin the ids of the providers that are agents themselves and bring their own tools.
pub const AGENT_PROVIDER: &str = "acp-";
/// The most characters a name may have; Mixdog's limit.
pub const LONGEST_NAME: usize = 64;

/// Reads `None`.
pub const NO_FALLBACK: &str = words::FALLBACK_MODEL_NONE;
/// What the sub-agents are, below their heading.
pub const ABOUT: &str = words::A_SUB_AGENT_IS_A_HELPER_THAT;
/// What an agent works with that has no model of its own.
pub const CONVERSATION: &str = words::THE_MODEL_OF_THE_CONVERSATION;

/// The agent that runs what it suspects. What it does is what the safeguards of some models stop.
pub const SECURITY_TESTER: &str = "security-tester";
pub const STOPPED_LESS: &str = words::SAFEGUARDS_OF_SOME_MODELS_STOP_SECURITY_WORK;

/// An agent that comes with Coy: its id, its name and what it is for. The core's own description is written for the model.
pub type Shipped = (&'static str, &'static str, &'static str);

pub const SHIPPED: [Shipped; 10] = [
    ("worker", "Worker", words::MAKES_CHANGES_FEATURES_FIXES_AND_TESTS),
    ("heavy-worker", "Heavy Worker", words::TAKES_ON_CHANGES_AND_BUGS_THAT_NEED),
    ("reviewer", "Reviewer", words::READS_CODE_AND_CHANGES_AND_REPORTS_WHAT),
    ("advisor", "Advisor", words::GIVES_ADVICE_ON_HARD_DECISIONS_AND_ON),
    ("security", "Security", words::LOOKS_FOR_SECURITY_PROBLEMS_IT_DOES_NOT),
    (SECURITY_TESTER, "Security Tester", words::RUNS_THE_PROJECT_IN_A_COPY_OF),
    ("front-worker", "Front Worker", words::BUILDS_WHAT_PEOPLE_SEE_SCREENS_STYLES_AND),
    ("writer", "Writer", words::TRANSLATES_EDITS_AND_POLISHES_TEXT),
    (EXPLORE, "Explore", words::SEARCHES_THE_PROJECT_AND_SAYS_WHERE_THINGS),
    (MAINTAINER, "Maintainer", words::WORKS_IN_THE_BACKGROUND_IT_NAMES_SESSIONS),
];

/// An agent of the core's list.
#[derive(Clone, Debug, PartialEq)]
pub struct Agent {
    pub id: String,
    pub name: String,
    /// What it is for, as the core has it.
    pub about: String,
    pub on: bool,
    /// The model of its own.
    pub route: Option<RouteLabel>,
    /// What the core goes to when that one is not available, in this order and as the core has it. The page changes the first.
    pub fallbacks: Vec<Value>,
    /// While it has no model of its own, it works with that of the conversation.
    pub follows: bool,
    /// The person changed one that comes with Coy.
    pub changed: bool,
    /// The plugin that brings it, and with which it goes: it has no switch and no text of its own to change here.
    pub plugin: Option<String>,
}

impl Agent {
    pub fn read(row: &Value) -> Option<Agent> {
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

    pub fn shipped(&self) -> Option<&'static Shipped> {
        SHIPPED.iter().find(|(id, ..)| *id == self.id)
    }

    /// Coy calls it by itself; a conversation does not hand it work.
    pub fn built_in(&self) -> bool {
        [EXPLORE, MAINTAINER].contains(&self.id.as_str())
    }

    /// It cannot be switched on before it has a model.
    pub fn wants_model(&self) -> bool {
        self.id == EXPLORE && self.route.is_none()
    }

    /// How it stands with `pick` as its model. A model is what Explore waited for, so it goes on with it. A model that was a fallback until
    /// now is none any more.
    pub fn with_model(&self, pick: &RoutePick) -> Agent {
        let route = pick.label();
        let fallbacks = in_force(&route, self.fallbacks.iter().cloned());
        Agent { route: Some(route), fallbacks, on: self.on || self.wants_model(), ..self.clone() }
    }

    /// How it stands without a model of its own. The fallbacks went with the model.
    pub fn without_model(&self) -> Agent {
        Agent { route: None, fallbacks: Vec::new(), follows: !self.built_in(), ..self.clone() }
    }

    /// The first fallback.
    pub fn fallback(&self) -> Option<RouteLabel> {
        RouteLabel::from_value(self.fallbacks.first()?)
    }

    /// How it stands with `pick` as its first fallback, or without the one it has: the next one, if there is one, is the first then.
    pub fn with_fallback(&self, pick: Option<&RoutePick>) -> Agent {
        let others = self.fallbacks.iter().skip(1).cloned();
        let fallbacks = self.route.as_ref().map(|own| in_force(own, pick.map(RoutePick::value).into_iter().chain(others)));
        Agent { fallbacks: fallbacks.unwrap_or_default(), ..self.clone() }
    }
}
/// The fallbacks that the core goes to from `own`. One that names the same model of the same provider as `own`, or as one before it, is
/// passed over there, and the core refuses to save it.
pub fn in_force(own: &RouteLabel, fallbacks: impl Iterator<Item = Value>) -> Vec<Value> {
    let mut before = vec![(own.provider.clone(), own.model.clone())];
    let mut is_new = |fallback: &Value| {
        let named = RouteLabel::from_value(fallback).map(|route| (route.provider, route.model));
        named.filter(|named| !before.contains(named)).map(|named| before.push(named)).is_some()
    };
    fallbacks.filter(|fallback| is_new(fallback)).collect()
}

/// What an agent is told, as the core keeps it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Told {
    pub id: String,
    pub name: String,
    pub about: String,
    pub text: String,
    /// It is not Coy's own text.
    pub changed: bool,
    pub revision: Value,
}

impl Told {
    /// An answer of `agent/getAgentDefinition`, or of `instructions/getInstructionFile`, which names neither itself nor its use.
    pub fn read(answer: &Value) -> Told {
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
    pub fn says(&self, other: &Told) -> bool {
        one_line(&self.name) == one_line(&other.name)
            && one_line(&self.about) == one_line(&other.about)
            && self.text.trim().lines().eq(other.text.trim().lines())
    }

    /// `agent/saveAgentDefinition` for agent `id`, or for a new one. Without the revision the last to write would win.
    pub fn payload(&self, id: Option<&str>) -> Value {
        let mut payload = json!({ "name": one_line(&self.name), "description": one_line(&self.about), "body": self.text.trim() });
        match id {
            Some(id) => (payload["id"], payload["expectedRevision"]) = (json!(id), self.revision.clone()),
            // Without the mark the core may take it for a bot later, and it would leave this list.
            None => payload["kind"] = json!("agent"),
        }
        payload
    }

    /// Whether it can be saved; one that comes with Coy keeps its name.
    pub fn complete(&self) -> bool {
        !one_line(&self.name).is_empty() && !self.name_too_long() && !self.text.trim().is_empty()
    }

    pub fn name_too_long(&self) -> bool {
        one_line(&self.name).chars().count() > LONGEST_NAME
    }
}

pub fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// What `route/set` takes for other fallbacks: which model they stand in for, of which the core keeps the rest as it is, and all of them.
/// Without the model it would only read the word about the switch. `None` for an agent without a model of its own: the core would give it
/// the main one.
pub fn fallbacks_of(agent: &Agent) -> Option<Value> {
    let own = agent.route.as_ref()?;
    Some(json!({ "provider": own.provider, "model": own.model, "fallbacks": agent.fallbacks, "disabled": !agent.on }))
}

/// What `route/set` takes for a pick. A model alone would switch the agent on.
pub fn route_of(pick: &RoutePick, on: bool) -> Value {
    let mut route = pick.value();
    route["disabled"] = json!(!on);
    route
}
