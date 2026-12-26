use super::words;
use serde_json::{Value, json};
pub const SECTION: &str = "contextWindow";

/// The size that models get which have none of their own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Common {
    /// A model's own default, and no more than this.
    UpTo(i64),
    /// The largest that the model has.
    Largest,
}

/// What holds without the section.
pub const DEFAULT: Common = Common::UpTo(500_000);
pub const OFFERED: [Common; 4] = [Common::UpTo(200_000), DEFAULT, Common::UpTo(1_000_000), Common::Largest];

pub const TITLE: &str = words::ALL_MODELS;
pub const COST: &str = words::THE_WHOLE_CONTEXT_GOES_WITH_EVERY_REQUEST;

impl Common {
    /// A value that is neither a size nor `max` is none, as for the core.
    pub fn read(section: &Value) -> Common {
        match &section["default"] {
            Value::String(word) if word == "max" => Common::Largest,
            size => size.as_i64().filter(|size| *size > 0).map_or(DEFAULT, Common::UpTo),
        }
    }

    /// The section with this in it; what else it has stays.
    pub fn write(self, section: Option<Value>) -> Value {
        let mut section = section.filter(Value::is_object).unwrap_or_else(|| json!({}));
        section["default"] = match self {
            Common::UpTo(size) => json!(size),
            Common::Largest => json!("max"),
        };
        section
    }

    pub fn does(self) -> &'static str {
        match self {
            Common::UpTo(_) => words::A_MODEL_GETS_ITS_OWN_DEFAULT_SIZE,
            Common::Largest => words::A_MODEL_GETS_THE_LARGEST_SIZE_THAT,
        }
    }
}

/// What can be chosen, and what holds where that is something else.
pub fn choices(held: Common) -> Vec<Common> {
    let mut choices = OFFERED.to_vec();
    if let Common::UpTo(size) = held
        && !choices.contains(&held)
    {
        let at = choices.iter().position(|choice| !matches!(choice, Common::UpTo(other) if *other < size)).unwrap_or(choices.len());
        choices.insert(at, held);
    }
    choices
}
