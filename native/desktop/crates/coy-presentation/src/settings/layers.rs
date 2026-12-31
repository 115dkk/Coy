use super::files::Base;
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
    /// The keys of the base instructions that these models get although they are off elsewhere, and of those that they do not get.
    pub base_on: Vec<String>,
    pub base_off: Vec<String>,
    /// The core knows of these two.
    pub can_switch: bool,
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
            base_on: list("baseOn").unwrap_or_default(),
            base_off: list("baseOff").unwrap_or_default(),
            can_switch: value.get("baseOff").is_some(),
            revision: value["revision"].clone(),
            problem: value["problem"].as_str().map(str::to_owned),
        })
    }

    /// It is for every model, and so one of the global instructions.
    pub fn is_general(&self) -> bool {
        self.scope == Scope::default()
    }

    /// Its key among the base instructions, for the texts that switch it for their own models.
    pub fn key(&self) -> String {
        format!("layer/{}", self.id)
    }

    /// It says, brings or switches something.
    pub fn has_content(&self) -> bool {
        let lists = [&self.plugins, &self.base_on, &self.base_off];
        !self.body.is_empty() || self.skill.is_some() || lists.into_iter().any(|list| !list.is_empty())
    }

    /// Whether these models get the base instruction `key`, which others get as `everywhere` says.
    pub fn stands(&self, key: &str, everywhere: bool) -> bool {
        let has = |list: &[String]| list.iter().any(|held| held == key);
        !has(&self.base_off) && (everywhere || has(&self.base_on))
    }

    /// Has these models get the base instruction or not. What is as everywhere is not noted, and follows a later change there.
    pub fn switch(&mut self, key: &str, on: bool, everywhere: bool) {
        for list in [&mut self.base_on, &mut self.base_off] {
            list.retain(|held| held != key);
        }
        if on != everywhere {
            if on { &mut self.base_on } else { &mut self.base_off }.push(key.to_owned());
        }
    }

    /// How many of `base` these models get otherwise than others do. A key of a text that is gone does not count.
    pub fn changes<'a>(&self, base: impl IntoIterator<Item = &'a Base>) -> usize {
        base.into_iter().filter(|base| self.stands(&base.key, base.on) != base.on).count()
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
        let some = |list: &Vec<String>| json!((!list.is_empty()).then_some(list));
        if self.can_bring {
            input["skill"] = json!(self.skill);
            input["plugins"] = some(&self.plugins);
        }
        // One for every model switches nothing for some.
        if self.can_switch && !self.is_general() {
            input["baseOn"] = some(&self.base_on);
            input["baseOff"] = some(&self.base_off);
        }
        input
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layer(more: Value) -> Layer {
        let mut value = json!({ "id": "claude", "enabled": true, "families": ["claude"], "body": "Be brief.", "skill": null, "plugins": null,
            "baseOn": [], "baseOff": [], "revision": "r1" });
        value.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        Layer::read(&value).unwrap()
    }

    #[test]
    fn a_switch_that_stands_as_everywhere_is_not_noted() {
        let mut layer = layer(json!({}));
        layer.switch("shared/50-skills", false, true);
        layer.switch("shared/user-mine", true, false);
        assert_eq!((layer.base_on.as_slice(), layer.base_off.as_slice()), (&["shared/user-mine".to_owned()][..], &["shared/50-skills".to_owned()][..]));
        assert!(!layer.stands("shared/50-skills", true) && layer.stands("shared/user-mine", false) && layer.stands("role/lead", true));
        layer.switch("shared/50-skills", false, true);
        assert_eq!(layer.base_off.len(), 1, "once");
        layer.switch("shared/50-skills", true, true);
        layer.switch("shared/user-mine", false, false);
        assert!(layer.base_on.is_empty() && layer.base_off.is_empty());
    }

    #[test]
    fn only_what_differs_and_is_there_counts_as_changed() {
        let layer = layer(json!({ "baseOn": ["shared/a"], "baseOff": ["shared/b", "layer/gone"] }));
        let base = |key: &str, on| Base { key: key.to_owned(), title: String::new(), about: None, on };
        assert_eq!(layer.changes(&[base("shared/a", false), base("shared/b", true), base("shared/c", false)]), 2);
        assert_eq!(layer.changes(&[base("shared/a", true), base("shared/b", false)]), 0, "it was switched the same way for everybody since");
    }

    #[test]
    fn a_text_without_a_model_is_for_every_one_and_switches_nothing_for_some() {
        let some = layer(json!({ "plugins": ["korean"], "baseOff": ["role/lead"] }));
        assert!(!some.is_general() && !layer(json!({ "families": null, "models": [] })).is_general(), "an empty list is for none");
        let sent = some.input(Some(&some));
        assert_eq!((&sent["plugins"], &sent["baseOn"], &sent["baseOff"]), (&json!(["korean"]), &Value::Null, &json!(["role/lead"])));
        let general = Layer { scope: Scope::default(), ..some };
        assert!(general.is_general());
        let sent = general.input(None);
        assert_eq!(sent["plugins"], json!(["korean"]), "a plugin that rests with it goes on doing so");
        assert!(sent.get("baseOn").is_none() && sent.get("baseOff").is_none());
    }

    #[test]
    fn switches_alone_are_content_and_an_older_core_is_not_told_of_them() {
        let bare = layer(json!({ "body": "" }));
        assert!(!bare.has_content() && Layer { base_off: vec!["role/lead".to_owned()], ..bare }.has_content());
        let older = Layer::read(&json!({ "id": "old", "families": ["gpt"], "body": "x" })).unwrap();
        assert!(!older.can_switch && older.input(None).get("baseOff").is_none());
    }
}
