//! The model catalog in core order, provider cards and the filtered lines of the model picker.

use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use serde_json::Value;

/// What is chosen for a model beside its effort, by the parameter's id.
pub type Parameters = BTreeMap<String, String>;

/// A `modelParameters` value; `None` when there is none.
pub fn parameters(value: &Value) -> Option<Parameters> {
    let entries = value.as_object()?.iter();
    Some(entries.filter_map(|(key, value)| Some((key.clone(), value.as_str()?.to_owned()))).collect())
}

/// The parameter that has every request ask OpenAI for an access program. The core offers it on the models for which the
/// signed-in account has one.
pub const DAYBREAK: &str = "daybreak";

/// The access program that a value of [`DAYBREAK`] asks for, by OpenAI's name.
pub fn daybreak_name(value: &str) -> Option<&'static str> {
    match value {
        "on" => Some("Daybreak Blue"),
        "red" => Some("Daybreak Red"),
        _ => None,
    }
}

/// Claude on a subscription: the core says there which verification program of Anthropic's covers a model for the account.
const CLAUDE: &str = "anthropic-oauth";

/// A model a task can run on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelChoice {
    pub provider: String,
    /// A custom provider's name; the others' come with the provider setup.
    pub provider_name: Option<String>,
    pub id: String,
    pub name: String,
    pub efforts: Vec<String>,
    /// The effort it starts on: the one last chosen for it, else the core's own for the model.
    pub effort: Option<String>,
    /// Somebody has chosen that effort for it.
    pub effort_chosen: bool,
    /// What was last chosen for it beside the effort.
    pub parameters: Parameters,
    /// The values of [`DAYBREAK`] that turn it on.
    pub daybreak: Vec<String>,
    /// The program that covers it for the signed-in account, by Anthropic's name (`CVP: Defense Access`). It holds by itself: there is
    /// nothing to turn on.
    pub program: Option<String>,
    pub answers: Answers,
    /// The size of the context that it gets by itself, and the largest that it has, in tokens; `None` where that is not known.
    pub window: Option<(i64, i64)>,
}

/// The sizes of a context that are offered beside those that the model names.
const STEPS: [i64; 9] = [64_000, 100_000, 200_000, 300_000, 500_000, 750_000, 1_000_000, 1_500_000, 2_000_000];

/// Coy's own local models: their size is settled where they are started.
pub fn is_local(provider: &str) -> bool {
    matches!(provider, LOCAL | "local")
}

/// What a model answers with. A task runs on one that writes; auto mode's first judge may be one that only gives a probability.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Answers {
    #[default]
    Words,
    Probability,
    Either,
}

impl ModelChoice {
    /// A model of which no more is known than its names.
    pub fn plain(provider: &str, id: &str, name: Option<&str>) -> ModelChoice {
        ModelChoice {
            provider: provider.to_owned(),
            provider_name: None,
            id: id.to_owned(),
            name: name.unwrap_or(id).to_owned(),
            efforts: Vec::new(),
            effort: None,
            effort_chosen: false,
            parameters: Parameters::default(),
            daybreak: Vec::new(),
            program: None,
            answers: Answers::Words,
            window: None,
        }
    }

    /// The access program that the account has for it, as a list says it beside its name.
    pub fn mark(&self) -> Option<&str> {
        if self.daybreak.is_empty() { self.program.as_deref() } else { Some("Daybreak") }
    }

    /// The sizes that its context can have, from the smallest: its own two, `chosen`, and steps between them. The core gives no model less
    /// than a tenth of its largest. Empty where there is nothing to choose.
    pub fn sizes(&self, chosen: Option<i64>) -> Vec<i64> {
        let Some((default, largest)) = self.window.filter(|_| !is_local(&self.provider)) else { return Vec::new() };
        let mut sizes: Vec<i64> = [default, largest].into_iter().chain(chosen.map(|chosen| chosen.min(largest))).collect();
        for step in STEPS.into_iter().filter(|step| *step < largest && step * 8 >= largest) {
            // One beside a size that is there already is no choice.
            if sizes.iter().all(|size| (size - step).abs() * 10 > step.max(*size)) {
                sizes.push(step);
            }
        }
        sizes.sort_unstable();
        sizes.dedup();
        if sizes.len() > 1 { sizes } else { Vec::new() }
    }

    fn read(row: &Value) -> Option<ModelChoice> {
        if row["hidden"] == true || row["available"] == false || row["disabled"] == true {
            return None;
        }
        let text = |key: &str| row[key].as_str().map(str::trim).filter(|text| !text.is_empty()).map(str::to_owned);
        let tokens = |key: &str| row[key].as_i64().filter(|tokens| *tokens > 0);
        let efforts: Vec<String> =
            row["effortOptions"].as_array().into_iter().flatten().filter_map(|option| option["value"].as_str()).map(str::to_owned).collect();
        let offered = |key: &str| text(key).filter(|effort| efforts.contains(effort));
        let chosen = offered("savedEffort");
        let effort_chosen = chosen.is_some();
        let effort = chosen.or_else(|| offered("resolvedEffort")).or_else(|| offered("defaultEffort"));
        let (provider, id) = (text("provider")?, text("id")?);
        let daybreak = row["modelParameterOptions"].as_array().into_iter().flatten().filter(|parameter| parameter["id"] == DAYBREAK);
        let daybreak = daybreak.flat_map(|parameter| parameter["options"].as_array().into_iter().flatten());
        let program = row["accessPrograms"][0].as_str().filter(|_| provider == CLAUDE).map(str::to_owned);
        Some(ModelChoice {
            provider_name: text("providerName"),
            name: text("display").or_else(|| text("name")).unwrap_or_else(|| id.clone()),
            provider,
            id,
            efforts,
            effort,
            effort_chosen,
            parameters: parameters(&row["savedModelParameters"]).unwrap_or_default(),
            daybreak: daybreak.filter_map(|option| option["value"].as_str()).filter(|value| daybreak_name(value).is_some()).map(str::to_owned).collect(),
            program,
            answers: Answers::Words,
            window: tokens("contextWindow").map(|default| (default, tokens("maxContextWindow").unwrap_or_default().max(default))),
        })
    }

    /// The models of a `model/list` answer, in its order, without those the person hid.
    pub fn list(answer: &Value) -> Vec<ModelChoice> {
        answer.as_array().or_else(|| answer["models"].as_array()).into_iter().flatten().filter_map(Self::read).collect()
    }
}

/// A line of the model list: a provider's name, or a model by its place among the known ones.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Line {
    Provider(String),
    Model(usize),
}

/// The setup section names built-in providers that the catalog knows only by id.
pub fn provider_label(id: &str, row: &Value) -> String {
    let text = |key: &str| row[key].as_str().filter(|value| !value.is_empty());
    text("name").or_else(|| text("label")).unwrap_or(id).to_owned()
}

/// The models that run on the computer itself. The core has a name for them that says nothing to a person.
pub const LOCAL: &str = "mixdog-local";

pub fn provider_names(setup: &Value) -> HashMap<String, String> {
    ["oauth", "api"]
        .into_iter()
        .flat_map(|key| setup[key].as_array().into_iter().flatten())
        .filter_map(|row| {
            let id = row["id"].as_str().filter(|s| !s.is_empty())?;
            Some((id.into(), provider_label(id, row)))
        })
        .chain([(LOCAL.into(), crate::settings::words::LOCAL_MODELS.into())])
        .collect()
}

/// The provider as a person reads it.
pub fn provider_name(model: &ModelChoice, names: &HashMap<String, String>) -> String {
    names.get(&model.provider).or(model.provider_name.as_ref()).unwrap_or(&model.provider).clone()
}

/// A provider that has models.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
    pub id: String,
    pub name: String,
    pub models: usize,
}

/// The providers, in the order the core lists them.
pub fn cards(models: &[ModelChoice], names: &HashMap<String, String>) -> Vec<Card> {
    let mut cards: Vec<Card> = Vec::new();
    for model in models {
        match cards.iter_mut().find(|card| card.id == model.provider) {
            Some(card) => card.models += 1,
            None => cards.push(Card { id: model.provider.clone(), name: provider_name(model, names), models: 1 }),
        }
    }
    cards
}

/// The models of `provider`; while something is typed, those of every provider that hold each word of it, under their
/// providers' names.
pub fn lines(models: &[ModelChoice], names: &HashMap<String, String>, provider: Option<&str>, filter: &str) -> Vec<Line> {
    let words: Vec<String> = filter.to_lowercase().split_whitespace().map(str::to_owned).collect();
    if words.is_empty() {
        return (0..models.len()).filter(|at| Some(models[*at].provider.as_str()) == provider).map(Line::Model).collect();
    }
    let mut groups: Vec<(&str, Vec<Line>)> = Vec::new();
    for (at, model) in models.iter().enumerate() {
        let provider = provider_name(model, names);
        let text = format!("{} {} {provider}", model.name, model.id).to_lowercase();
        if !words.iter().all(|word| text.contains(word)) {
            continue;
        }
        let group = match groups.iter().position(|(id, _)| *id == model.provider) {
            Some(group) => group,
            None => {
                groups.push((&model.provider, vec![Line::Provider(provider)]));
                groups.len() - 1
            }
        };
        groups[group].1.push(Line::Model(at));
    }
    groups.into_iter().flat_map(|(_, lines)| lines).collect()
}

/// The next model line from `from`, skipping provider names and stopping at either end.
pub fn step(lines: &[Line], from: Option<usize>, down: bool) -> Option<usize> {
    let is_model = |at: &usize| matches!(lines[*at], Line::Model(_));
    let next = match (from, down) {
        (None, _) => (0..lines.len()).find(is_model),
        (Some(from), true) => (from + 1..lines.len()).find(is_model),
        (Some(from), false) => (0..from.min(lines.len())).rev().find(is_model),
    };
    next.or(from).filter(|at| *at < lines.len())
}

/// The models as far as they are known.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Models {
    pub known: Rc<Vec<ModelChoice>>,
    /// They are being read, and there may be more.
    pub reading: bool,
    /// The last read brought nothing.
    pub failed: bool,
}

impl Models {
    /// Takes the answer of a read, `None` when it failed. Answers whether that was the last one: a quick read is followed by a
    /// full one unless the core said that its rows are the whole catalog.
    pub fn read(&mut self, answer: Option<&Value>, quick: bool) -> bool {
        let rows = answer.and_then(Value::as_array);
        let complete = !quick || rows.is_some_and(|rows| !rows.is_empty() && rows.iter().all(|row| row["catalogComplete"] == true));
        if let Some(answer) = answer {
            let models = ModelChoice::list(answer);
            // The quick answer before any load names only the models already routed to: more may be known from before.
            if complete || models.len() >= self.known.len() {
                self.known = Rc::new(models);
            }
        }
        self.reading = !complete;
        self.failed = complete && answer.is_none();
        complete
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use serde_json::json;

    use super::{Line, ModelChoice, Models, Parameters, cards, lines, step};

    fn models() -> Vec<ModelChoice> {
        let efforts = json!([{ "value": "low" }, { "value": "high" }, { "value": "max" }]);
        ModelChoice::list(&json!({ "models": [
            { "provider": "anthropic", "providerName": "Anthropic", "id": "claude-opus", "display": "Claude Opus", "effortOptions": efforts, "resolvedEffort": "high" },
            { "provider": "openai", "providerName": "OpenAI", "id": "gpt-6", "display": "GPT-6", "effortOptions": efforts, "savedEffort": "max", "resolvedEffort": "high" },
            { "provider": "anthropic", "providerName": "Anthropic", "id": "claude-haiku", "display": "", "effortOptions": [], "defaultEffort": "high" },
            { "provider": "openai", "id": "old", "hidden": true },
            { "provider": "custom-1", "id": "local" },
            { "id": "no provider" },
            { "provider": "no id" },
            { "provider": "  ", "id": "blank provider" },
            { "provider": "custom-2", "id": "  " },
        ] }))
    }

    fn words(models: &[ModelChoice], filter: &str) -> Vec<String> {
        let names = HashMap::from([("openai".to_owned(), "OpenAI API".to_owned())]);
        let word = |line| match line {
            Line::Provider(name) => format!("[{name}]"),
            Line::Model(at) => models[at].name.clone(),
        };
        lines(models, &names, Some("anthropic"), filter).into_iter().map(word).collect()
    }

    #[test]
    fn the_list_is_read_as_the_core_gives_it_without_the_hidden_models() {
        let models = models();
        assert_eq!(models.iter().map(|model| model.id.as_str()).collect::<Vec<_>>(), ["claude-opus", "gpt-6", "claude-haiku", "local"]);
        assert_eq!((models[0].effort.as_deref(), models[1].effort.as_deref()), (Some("high"), Some("max")), "the one last chosen wins");
        assert_eq!((models[2].name.as_str(), models[2].effort.as_deref()), ("claude-haiku", None), "an effort the model does not offer is none");
        assert_eq!((models[0].provider_name.as_deref(), &models[3].provider_name), (Some("Anthropic"), &None));
        assert_eq!(ModelChoice::list(&json!([{ "provider": "p", "id": "m" }])).len(), 1, "a bare list");
        assert!(ModelChoice::list(&json!(null)).is_empty());
    }

    #[test]
    fn a_provider_has_its_models_and_the_filter_takes_every_word_of_all_of_them() {
        let models = models();
        let names = HashMap::from([("openai".to_owned(), "OpenAI API".to_owned())]);
        let providers = cards(&models, &names);
        assert_eq!(
            providers.iter().map(|card| (card.id.as_str(), card.name.as_str(), card.models)).collect::<Vec<_>>(),
            [("anthropic", "Anthropic", 2), ("openai", "OpenAI API", 1), ("custom-1", "custom-1", 1)]
        );
        assert_eq!(words(&models, " "), ["Claude Opus", "claude-haiku"]);
        assert!(lines(&models, &names, None, "").is_empty(), "a provider is chosen first");
        assert_eq!(words(&models, "a"), ["[Anthropic]", "Claude Opus", "claude-haiku", "[OpenAI API]", "GPT-6", "[custom-1]", "local"]);
        assert_eq!(words(&models, "anthropic OPUS"), ["[Anthropic]", "Claude Opus"]);
        assert_eq!(words(&models, "api"), ["[OpenAI API]", "GPT-6"]);
        assert!(words(&models, "opus gpt").is_empty());
    }

    #[test]
    fn the_arrows_move_over_the_models_alone() {
        let lines = lines(&models(), &HashMap::new(), None, "a");
        assert_eq!(step(&lines, None, true), Some(1));
        assert_eq!(step(&lines, Some(2), true), Some(4), "past the next provider's name");
        assert_eq!(step(&lines, Some(4), false), Some(2));
        assert_eq!((step(&lines, Some(1), false), step(&lines, Some(6), true)), (Some(1), Some(6)), "not past either end");
        assert_eq!((step(&[], None, true), step(&[], Some(3), true)), (None, None));
    }

    #[test]
    fn daybreak_is_offered_as_the_core_lists_it_and_saved_parameters_keep_only_strings() {
        let row = |values: &[&str], saved: serde_json::Value| {
            let options: Vec<_> = values.iter().map(|value| json!({ "value": value, "label": value })).collect();
            json!([{ "provider": "openai-oauth", "id": "gpt-6", "savedModelParameters": saved,
                "modelParameterOptions": [{ "id": "verbosity", "options": [{ "value": "on" }] }, { "id": "daybreak", "options": options }] }])
        };
        let read = |values: &[&str], saved| ModelChoice::list(&row(values, saved)).remove(0);
        assert_eq!(read(&["off", "on"], json!({})).daybreak, ["on"]);
        assert_eq!(read(&["off", "on", "red", "later"], json!({})).daybreak, ["on", "red"], "a program without a name is left out");
        assert!(models().iter().all(|model| model.daybreak.is_empty()));

        let model = read(&["off", "on"], json!({ "daybreak": "on", "verbosity": "low", "odd": 1 }));
        assert_eq!(model.parameters, Parameters::from([("daybreak".into(), "on".into()), ("verbosity".into(), "low".into())]));
    }

    #[test]
    fn a_claude_model_names_the_program_that_covers_it() {
        let program = |provider: &str, programs: serde_json::Value| {
            ModelChoice::list(&json!([{ "provider": provider, "id": "m", "accessPrograms": programs }])).remove(0).program
        };
        assert_eq!(program("anthropic-oauth", json!(["CVP: Defense Access"])).as_deref(), Some("CVP: Defense Access"));
        assert_eq!([program("anthropic-oauth", json!([])), program("anthropic-oauth", json!(null))], [None, None]);
        assert_eq!(program("openai-oauth", json!(["standard", "daybreak_blue"])), None, "OpenAI's are asked for with Daybreak");
    }

    #[test]
    fn the_sizes_of_a_context_are_the_models_own_and_steps_between_them() {
        let sizes = |provider: &str, default: serde_json::Value, largest: serde_json::Value, chosen: Option<i64>| {
            ModelChoice::list(&json!([{ "provider": provider, "id": "m", "contextWindow": default, "maxContextWindow": largest }])).remove(0).sizes(chosen)
        };
        let k = |sizes: &[i64]| sizes.iter().map(|size| size * 1_000).collect::<Vec<_>>();
        assert_eq!(sizes("p", json!(500_000), json!(1_000_000), None), k(&[200, 300, 500, 750, 1_000]));
        assert_eq!(sizes("p", json!(272_000), json!(1_000_000), None), k(&[200, 272, 500, 750, 1_000]), "300k is as good as its own 272k");
        assert_eq!(sizes("p", json!(200_000), json!(null), None), k(&[64, 100, 200]), "its default is its largest");
        assert_eq!(sizes("p", json!(500_000), json!(1_048_576), Some(700_000)), [200_000, 300_000, 500_000, 700_000, 1_048_576]);
        assert_eq!(sizes("p", json!(500_000), json!(1_000_000), Some(5_000_000)), k(&[200, 300, 500, 750, 1_000]), "chosen when it had more");
        for nothing in [
            sizes("p", json!(null), json!(null), None),
            sizes("p", json!(8_000), json!(8_000), Some(8_000)),
            sizes("mixdog-local", json!(8_000), json!(131_072), None),
        ] {
            assert_eq!(nothing, [] as [i64; 0]);
        }
    }

    #[test]
    fn a_quick_read_is_followed_by_a_full_one_unless_it_was_all() {
        let rows = |ids: &[&str], all: bool| json!(ids.iter().map(|id| json!({ "provider": "p", "id": id, "catalogComplete": all })).collect::<Vec<_>>());
        let state = |models: &Models| (models.known.len(), models.reading, models.failed);
        let mut models = Models { reading: true, ..Models::default() };
        assert!(!models.read(Some(&rows(&[], true)), true), "an empty quick answer says nothing");
        assert!(!models.read(Some(&rows(&["a"], false)), true));
        assert_eq!(state(&models), (1, true, false));
        assert!(models.read(Some(&rows(&["a", "b"], false)), false));
        assert_eq!(state(&models), (2, false, false));

        models.reading = true;
        assert!(!models.read(Some(&rows(&["a"], false)), true));
        assert_eq!(state(&models), (2, true, false), "a quick answer with less takes nothing away");
        assert!(models.read(None, false));
        assert_eq!(state(&models), (2, false, true), "nor does a failed read");
        assert!(models.read(Some(&rows(&["a"], true)), true));
        assert_eq!(state(&models), (1, false, false));
    }
}
