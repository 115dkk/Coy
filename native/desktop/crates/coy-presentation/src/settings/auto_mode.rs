use super::routes::{RouteLabel, RoutePick};
use super::words;
use crate::models::{Answers, ModelChoice};
use mixdog_protocol::auto_mode::{DENIAL_ANSWER, FIRST_JUDGE_CRITERIA, FIRST_JUDGE_CRITERIA_PROBABILITY, PASS_UP_TO_PERCENT};
use serde_json::{Value, json};
pub const SECTION: &str = "autoMode";

/// A text the person writes: where the section keeps it, its heading and what it does.
pub struct Field {
    pub path: [&'static str; 2],
    pub title: &'static str,
    pub help: &'static str,
    /// The core's own text, which stands while the person wrote none; `None` for a list of rules, one a line.
    pub own: Option<&'static str>,
    /// What differs while the first judge answers with a probability: what the field does, and the core's own text.
    pub probability: Option<(&'static str, &'static str)>,
}

pub const RULES: usize = 4;
pub const CRITERIA: usize = 4;
pub const DENIAL: usize = 5;

pub const FIELDS: [Field; 6] = [
    Field {
        path: ["rules", "environment"],
        title: words::WHAT_IT_SHOULD_KNOW,
        help: words::FACTS_ABOUT_YOUR_MACHINES_REPOSITORIES_AND_SERVICES,
        own: None,
        probability: None,
    },
    Field { path: ["rules", "allow"], title: words::ALLOW, help: words::IT_MAY_LET_THESE_THROUGH_AND_ANSWER, own: None, probability: None },
    Field {
        path: ["rules", "softDeny"],
        title: words::BLOCK_UNLESS_I_ASKED,
        help: words::IT_BLOCKS_THESE_UNLESS_YOUR_MESSAGES_CLEARLY,
        own: None,
        probability: None,
    },
    Field {
        path: ["rules", "hardDeny"],
        title: words::ALWAYS_BLOCK,
        help: words::IT_BLOCKS_THESE_WHATEVER_THE_CONVERSATION_SAYS,
        own: None,
        probability: None,
    },
    Field {
        path: ["firstJudge", "criteria"],
        title: words::WHAT_IT_IS_ASKED,
        help: words::A_YES_SENDS_THE_CALL_TO_THE_SECOND,
        own: Some(FIRST_JUDGE_CRITERIA),
        probability: Some((words::THE_JUDGE_GIVES_THE_PROBABILITY_THAT_THE_ANSWER, FIRST_JUDGE_CRITERIA_PROBABILITY)),
    },
    Field {
        path: ["judge", "denialAnswer"],
        title: words::HOW_IT_WORDS_A_DENIAL,
        help: words::YOU_AND_THE_AGENT_BOTH_READ_IT,
        own: Some(DENIAL_ANSWER),
        probability: None,
    },
];

impl Field {
    pub fn help(&self, probability: bool) -> &'static str {
        self.probability.filter(|_| probability).map_or(self.help, |(help, _)| help)
    }

    pub fn own(&self, probability: bool) -> Option<&'static str> {
        self.probability.filter(|_| probability).map(|(_, own)| own).or(self.own)
    }

    /// The value that `text` stands for in the section. The core's own text is none of the person's: a later version may word
    /// it better, and the one for the other way to answer is not theirs either.
    pub fn value(&self, text: &str) -> Value {
        if self.own.is_none() {
            return json!(rules_of(text));
        }
        let own = [self.own(false), self.own(true)];
        Some(text.trim()).filter(|text| !text.is_empty() && !own.contains(&Some(*text))).map_or(Value::Null, |text| json!(text))
    }
}

/// The section, as the page changes it.
#[derive(Clone, Debug, PartialEq)]
pub struct AutoMode(pub Value);

impl AutoMode {
    pub fn read(section: Option<Value>) -> Self {
        AutoMode(section.filter(Value::is_object).unwrap_or_else(|| json!({})))
    }

    /// The section with `value` at `path`; what stands in the way of it and is no object is replaced.
    pub fn with(mut self, path: &[&str], value: Value) -> Self {
        let mut at = &mut self.0;
        for key in path {
            if !at.is_object() {
                *at = json!({});
            }
            at = &mut at[*key];
        }
        *at = value;
        self
    }

    pub fn enabled(&self) -> bool {
        self.0["enabled"] == true
    }

    /// The judge that decides.
    pub fn judge(&self) -> Option<RouteLabel> {
        RouteLabel::from_value(&self.0["judge"])
    }

    pub fn with_route(self, judge: &str, pick: Option<&RoutePick>) -> Self {
        let route = [
            ("provider", pick.map(|pick| pick.provider.clone())),
            ("model", pick.map(|pick| pick.model.clone())),
            ("effort", pick.and_then(|pick| pick.effort.clone())),
        ];
        route.into_iter().fold(self, |mode, (key, value)| mode.with(&[judge, key], json!(value)))
    }

    pub fn two_judges(&self) -> bool {
        self.0["stages"] == 2
    }

    /// The first judge's own model; `None` while it is the second one's.
    pub fn first(&self) -> Option<RouteLabel> {
        RouteLabel::from_value(&self.0["firstJudge"]).filter(|route| route.provider.is_some())
    }

    /// Whether the first judge answers with a probability.
    pub fn probability(&self) -> bool {
        self.0["firstJudge"]["answer"].as_str().is_some_and(|answer| answer.trim().eq_ignore_ascii_case(PROBABILITY))
    }

    /// Up to which probability, in percent, the first judge lets a call through; as the core reads it.
    pub fn pass_up_to(&self) -> u8 {
        self.0["firstJudge"]["passUpToPercent"].as_u64().and_then(|n| u8::try_from(n).ok()).filter(|n| *n <= 100).unwrap_or(PASS_UP_TO_PERCENT)
    }

    pub fn blocks_on_failure(&self) -> bool {
        self.0["onJudgeFailure"].as_str().is_some_and(|policy| policy.trim().eq_ignore_ascii_case("block"))
    }

    pub fn rules(&self, list: &str) -> Vec<&str> {
        self.0["rules"][list].as_array().into_iter().flatten().filter_map(Value::as_str).filter(|rule| !rule.trim().is_empty()).collect()
    }

    /// What the field shows for the section.
    pub fn text(&self, field: &Field) -> String {
        let [group, key] = field.path;
        match field.own(self.probability()) {
            None => self.rules(key).join("\n"),
            Some(own) => self.0[group][key].as_str().map(str::trim).filter(|text| !text.is_empty()).unwrap_or(own).to_owned(),
        }
    }
}

/// The value of `firstJudge.answer` for a model that answers with one.
pub const PROBABILITY: &str = "probability";
pub const WORDS: &str = "text";

/// Whether the person is asked how the first judge answers. A provider says of its models how they do, and then a choice could
/// only be wrong; an endpoint of the person's own may not say it. What is chosen and cannot work is shown, so that it can be
/// changed.
pub fn asks_how_it_answers(answers: Option<Answers>, own_endpoint: bool, probability: bool) -> bool {
    match answers {
        None | Some(Answers::Either) => true,
        Some(Answers::Words) => own_endpoint || probability,
        Some(Answers::Probability) => !probability,
    }
}

/// The rules of a field: one a line.
pub fn rules_of(text: &str) -> Vec<&str> {
    text.lines().map(str::trim).filter(|rule| !rule.is_empty()).collect()
}

/// The decision models of `autoMode/models` and the providers that did not list theirs.
pub fn decision_models(answer: &Value) -> (Vec<ModelChoice>, Vec<String>) {
    let models = answer["models"].as_array().into_iter().flatten().filter_map(|row| {
        let answers = if row["alsoChat"] == true { Answers::Either } else { Answers::Probability };
        Some(ModelChoice { answers, ..ModelChoice::plain(row["provider"].as_str()?, row["id"].as_str()?, row["name"].as_str()) })
    });
    let failed = answer["failed"].as_array().into_iter().flatten().filter_map(|row| Some(row["provider"].as_str()?.to_owned()));
    (models.collect(), failed.collect())
}

/// What the first judge can be: every chat model, and the decision models, which nothing else lists. One that is both is there
/// once.
pub fn first_choices(chat: &[ModelChoice], decisions: &[ModelChoice]) -> Vec<ModelChoice> {
    let same = |a: &ModelChoice, b: &ModelChoice| a.provider == b.provider && a.id == b.id;
    let mut all: Vec<ModelChoice> = chat.to_vec();
    for model in &mut all {
        if decisions.iter().any(|decision| same(decision, model)) {
            model.answers = Answers::Either;
        }
    }
    all.extend(decisions.iter().filter(|decision| !chat.iter().any(|model| same(model, decision))).cloned());
    all
}
