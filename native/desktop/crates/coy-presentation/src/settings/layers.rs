use super::scope::Scope;
use serde_json::{Value, json};
/// A text as the core lists it.
#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    pub id: String,
    pub enabled: bool,
    /// An empty list in it, which only a hand writes, applies to no model.
    pub scope: Scope,
    /// The text that was typed there. It is not sent while a skill stands in its place.
    pub body: String,
    /// The key of the skill whose text the model gets.
    pub skill: Option<String>,
    /// The ids of the plugins that are for these models alone.
    pub plugins: Vec<String>,
    /// The core knows of the two. An older one refuses a text that names them.
    pub can_bring: bool,
    pub revision: Value,
    /// Why the file cannot serve.
    pub problem: Option<String>,
}

impl Layer {
    pub fn read(value: &Value) -> Option<Layer> {
        let list = |key: &str| Some(value[key].as_array()?.iter().filter_map(Value::as_str).map(str::to_owned).collect());
        Some(Layer {
            id: value["id"].as_str()?.to_owned(),
            enabled: value["enabled"] != false,
            scope: Scope { families: list("families"), models: list("models"), providers: list("providers") },
            body: value["body"].as_str().unwrap_or_default().to_owned(),
            skill: value["skill"].as_str().map(str::to_owned),
            plugins: list("plugins").unwrap_or_default(),
            can_bring: value.get("skill").is_some(),
            revision: value["revision"].clone(),
            problem: value["problem"].as_str().map(str::to_owned),
        })
    }

    /// It says or brings something.
    pub fn has_content(&self) -> bool {
        !self.body.is_empty() || self.skill.is_some() || !self.plugins.is_empty()
    }

    /// The `input` of `instructions/savePromptLayer`; `previous` is the text it replaces.
    pub fn input(&self, previous: Option<&Layer>) -> Value {
        let mut input = json!({
            "id": self.id,
            "previousId": previous.map(|layer| &layer.id),
            "enabled": self.enabled,
            "families": self.scope.families,
            "models": self.scope.models,
            "providers": self.scope.providers,
            "body": self.body,
            "expectedRevision": previous.map(|layer| &layer.revision),
        });
        if self.can_bring {
            input["skill"] = json!(self.skill);
            input["plugins"] = json!((!self.plugins.is_empty()).then_some(&self.plugins));
        }
        input
    }
}
