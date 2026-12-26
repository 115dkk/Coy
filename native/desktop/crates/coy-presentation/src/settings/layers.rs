use super::scope::Scope;
use serde_json::{Value, json};
/// A text as the core lists it.
#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    pub id: String,
    pub enabled: bool,
    /// An empty list in it, which only a hand writes, applies to no model.
    pub scope: Scope,
    pub body: String,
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
            revision: value["revision"].clone(),
            problem: value["problem"].as_str().map(str::to_owned),
        })
    }

    /// The `input` of `instructions/savePromptLayer`; `previous` is the text it replaces.
    pub fn input(&self, previous: Option<&Layer>) -> Value {
        json!({
            "id": self.id,
            "previousId": previous.map(|layer| &layer.id),
            "enabled": self.enabled,
            "families": self.scope.families,
            "models": self.scope.models,
            "providers": self.scope.providers,
            "body": self.body,
            "expectedRevision": previous.map(|layer| &layer.revision),
        })
    }
}
