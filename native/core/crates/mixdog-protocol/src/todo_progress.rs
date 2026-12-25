//! Coy: how far a session is with its steps, in the few words that stand beside its name (ADR 0036): in its row of the list, and in the row of an
//! agent.

use serde::Deserialize;
use serde::Serialize;
use serde_json::Value;

/// How long `current` gets, in characters. A row shows one line of it, and its title is no longer than this either. A step may have 200, and a row
/// goes whole to every client that follows the list each time something of it changes.
const CURRENT_CHARS: usize = 100;

/// Counted over the steps of a session's list. A step that was dropped is neither done nor to be done, so `total` is without it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "codegen", ts(optional_fields))]
pub struct TodoProgress {
    pub completed: u32,
    pub total: u32,
    /// The step in hand, on one line and cut where it is long.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current: Option<String>,
}

impl TodoProgress {
    /// Of the `todo` record in a session's header, which is untrusted: a step needs an object with wording. `None` where there is nothing to
    /// count, which is also a list whose every step was dropped.
    pub fn of(todo: Option<&Value>) -> Option<Self> {
        let phases = todo?.get("phases")?.as_array()?;
        let steps = phases.iter().filter_map(|phase| phase.get("tasks")?.as_array()).flatten().filter(|step| step.is_object());
        let (mut completed, mut total, mut current) = (0, 0, None);
        for step in steps {
            let words = step.get("content").map(|content| if content.is_null() { String::new() } else { mixdog_js::value_to_string(content) });
            let Some(words) = words.map(|words| on_one_line(&words)).filter(|words| !words.is_empty()) else { continue };
            match step.get("status").and_then(Value::as_str) {
                Some("abandoned") => continue,
                Some("completed") => completed += 1,
                Some("in_progress") if current.is_none() => current = Some(words),
                _ => {}
            }
            total += 1;
        }
        (total > 0).then_some(Self { completed, total, current })
    }
}

fn on_one_line(text: &str) -> String {
    let line = mixdog_js::js_words(text).collect::<Vec<_>>().join(" ");
    if line.chars().count() <= CURRENT_CHARS {
        return line;
    }
    let head: String = line.chars().take(CURRENT_CHARS - 1).collect();
    format!("{}…", head.trim_end())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn of(tasks: Value) -> Option<Value> {
        TodoProgress::of(Some(&json!({ "phases": [{ "name": "Tasks", "tasks": tasks }], "updatedAt": 5 }))).map(|far| json!(far))
    }

    #[test]
    fn a_dropped_step_is_not_counted_and_the_first_one_in_hand_is_named() {
        let tasks = json!([
            { "content": "a", "status": "completed" }, { "content": "b  of\n c", "status": "in_progress" }, { "content": "x", "status": "in_progress" },
            { "content": "d", "status": "abandoned" }, { "content": "e" }, { "content": " ", "status": "pending" }, { "status": "completed" }, "junk"
        ]);
        assert_eq!(of(tasks), Some(json!({ "completed": 1, "total": 4, "current": "b of c" })));
        assert_eq!(of(json!([{ "content": "a", "status": "completed" }])), Some(json!({ "completed": 1, "total": 1 })), "nothing is in hand");
    }

    #[test]
    fn nothing_to_count_is_no_progress() {
        assert_eq!(of(json!([])), None);
        assert_eq!(of(json!([{ "content": "a", "status": "abandoned" }])), None);
        for record in [json!(null), json!("text"), json!([1]), json!({ "phases": 3 }), json!({ "phases": [null, { "tasks": "a" }] })] {
            assert_eq!(TodoProgress::of(Some(&record)), None, "{record}");
        }
        assert_eq!(TodoProgress::of(None), None);
    }

    #[test]
    fn a_long_step_is_cut_between_characters() {
        let named = |words: &str| of(json!([{ "content": words, "status": "in_progress" }])).unwrap()["current"].as_str().unwrap().to_owned();
        let fits = "가".repeat(CURRENT_CHARS);
        assert_eq!(named(&fits), fits);
        let cut = named(&format!("{fits}나"));
        assert_eq!((cut.chars().count(), cut.ends_with("가…")), (CURRENT_CHARS, true));
    }
}
