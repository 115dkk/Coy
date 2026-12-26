use super::extensions::text;
use serde_json::{Value, json};
/// Who has a plugin.
#[derive(Clone, Debug, PartialEq)]
pub enum Who {
    /// Also an agent that is added later.
    Everybody,
    /// These, as the core keeps them: the id of an agent that is gone may be among them.
    These(Vec<String>),
}

impl Who {
    pub fn read(agents: &Value) -> Who {
        match agents.as_array() {
            Some(ids) => Who::These(ids.iter().filter_map(Value::as_str).map(str::to_owned).collect()),
            None => Who::Everybody,
        }
    }

    /// What `config/setExtensionAgents` takes.
    pub fn value(&self) -> Value {
        match self {
            Who::Everybody => Value::Null,
            Who::These(ids) => json!(ids),
        }
    }

    pub fn has(&self, id: &str) -> bool {
        match self {
            Who::Everybody => true,
            Who::These(ids) => ids.iter().any(|it| it == id),
        }
    }

    /// How it stands once `id` has the plugin or, without `on`, no longer has it. `all` are the ids of those who can have it. Everybody but
    /// one is a list of the others. With the last of `all` a list is everybody again, so that who puts back what they took away has what
    /// was there before. A list with somebody else on it stays a list: that id would be lost.
    pub fn with(&self, id: &str, on: bool, all: &[&str]) -> Who {
        let mut ids: Vec<String> = match self {
            Who::Everybody => all.iter().map(|id| (*id).to_owned()).collect(),
            Who::These(ids) => ids.clone(),
        };
        ids.retain(|it| it != id);
        if on {
            ids.push(id.to_owned());
        }
        let (every, no_other) = (all.iter().all(|id| ids.iter().any(|it| it == id)), ids.iter().all(|it| all.contains(&it.as_str())));
        if every && no_other { Who::Everybody } else { Who::These(ids) }
    }
}

/// Who decided it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    Coy,
    Person,
}

impl By {
    pub fn read(by: &Value) -> Option<By> {
        match by.as_str()? {
            "coy" => Some(By::Coy),
            _ => Some(By::Person),
        }
    }

    pub fn words(self) -> &'static str {
        match self {
            By::Coy => "Allotted automatically",
            By::Person => "Chosen by you",
        }
    }
}

/// What the core says of a plugin about it.
#[derive(Clone, Debug, PartialEq)]
pub struct Allotment {
    pub who: Who,
    /// `None` where nobody has decided anything yet.
    pub by: Option<By>,
    /// Coy is asking a model about it.
    pub asking: bool,
    /// Its last question failed, and why, in the core's words. Those who had the plugin have it still.
    pub failed: Option<String>,
}

impl Allotment {
    pub fn read(row: &Value) -> Allotment {
        Allotment {
            who: Who::read(&row["agents"]),
            by: By::read(&row["agentsBy"]),
            asking: row["agentsAsking"] == true,
            failed: Some(text(row, "agentsError")).filter(|error| !error.is_empty()),
        }
    }
}
