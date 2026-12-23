//! The schema of an answer: whether it can be used, what the agent is told about it, and the value in what it answers.

use serde_json::Map;
use serde_json::Value;

use crate::values;

/// How many mistakes a complaint names. More would not be read.
const MISTAKES: usize = 5;
/// How long one of them may be: a message can quote the whole value.
const MISTAKE_CHARS: usize = 300;

pub(crate) struct Schema {
    validator: jsonschema::Validator,
    text: String,
}

impl Schema {
    /// `Err` says why no answer could ever be checked against it.
    pub fn new(schema: &Value) -> Result<Schema, String> {
        let Value::Object(fields) = schema else { return Err("opts.schema must be a JSON Schema object".to_owned()) };
        if fields.get("type").and_then(Value::as_str) != Some("object") {
            return Err(
                "the root of opts.schema must be an object: { type: 'object', properties: { ... } }. Put a list or a single value into a property".to_owned()
            );
        }
        let validator = jsonschema::validator_for(schema).map_err(|error| format!("opts.schema is not a JSON Schema: {}", clip(&error.to_string())))?;
        if let Some(why) = impossible(schema, "the answer") {
            return Err(format!("no answer can fit opts.schema: {why}"));
        }
        Ok(Schema { validator, text: schema.to_string() })
    }

    /// The last paragraph of the prompt.
    pub fn paragraph(&self) -> String {
        paragraph(&self.text)
    }

    /// The value in an answer: the last complete JSON object in it that fits. `Err` is a complaint for the agent.
    pub fn read(&self, answer: &str) -> Result<Value, String> {
        let mut found = objects(answer);
        if let Some(fits) = found.iter().rposition(|value| values::is_shallow(value) && self.validator.is_valid(value)) {
            return Ok(found.swap_remove(fits));
        }
        let wrong = match found.last() {
            None if answer.contains('{') => "It holds no complete JSON object.".to_owned(),
            None => "It holds no JSON object.".to_owned(),
            Some(value) if !values::is_shallow(value) => format!("Its JSON nests deeper than {} levels.", values::DEPTH),
            Some(value) => {
                let mistakes = self.validator.iter_errors(value).take(MISTAKES).map(|mistake| describe(&mistake));
                std::iter::once("Its JSON does not fit the schema:".to_owned()).chain(mistakes).collect::<Vec<_>>().join("\n- ")
            }
        };
        Err(format!("Your last message could not be used. {wrong}\n\n{}", self.paragraph()))
    }
}

/// What the agent is told of the schema `text`.
pub(crate) fn paragraph(text: &str) -> String {
    format!(
        "Your last message must be exactly one JSON value that fits the JSON Schema below, and nothing else: no words before or after it and no \
         code fence. A program reads it, not a person.\n\n{text}"
    )
}

fn describe(mistake: &jsonschema::ValidationError<'_>) -> String {
    let place = mistake.instance_path().to_string();
    let place = if place.is_empty() { "the value itself".to_owned() } else { place };
    format!("{place}: {}", clip(&mistake.to_string()))
}

fn clip(text: &str) -> String {
    match text.char_indices().nth(MISTAKE_CHARS) {
        Some((end, _)) => format!("{}...", &text[..end]),
        None => text.to_owned(),
    }
}

/// The JSON objects in a text that are not inside another one, in order. What is around them (a code fence, prose) is skipped.
fn objects(text: &str) -> Vec<Value> {
    // A brace that opens no JSON costs what the parser read before it knew, so a text made of such braces would cost its square.
    // Past this many bytes the search gives up with what it has.
    let mut patience = text.len().saturating_mul(4).saturating_add(1 << 16);
    let newlines: Vec<usize> = text.match_indices('\n').map(|(at, _)| at).collect();
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(brace) = text[at..].find('{') {
        let start = at + brace;
        let mut stream = serde_json::Deserializer::from_str(&text[start..]).into_iter::<Value>();
        match stream.next() {
            Some(Ok(value)) => {
                at = start + stream.byte_offset();
                found.push(value);
            }
            Some(Err(error)) => {
                // Where the parser stood: the column counts from the last newline it passed.
                let passed = newlines.partition_point(|newline| *newline < start);
                let line_start = if error.line() <= 1 { start } else { newlines.get(passed + error.line() - 2).map_or(text.len(), |newline| newline + 1) };
                let read = (line_start + error.column()).saturating_sub(start).max(1);
                if read >= patience {
                    break;
                }
                patience -= read;
                at = start + 1;
            }
            None => break,
        }
    }
    found
}

/// Why nothing fits `schema`, for the ways of that which are plain to see. A schema it says nothing about may still be impossible.
fn impossible(schema: &Value, place: &str) -> Option<String> {
    let fields = match schema {
        Value::Bool(false) => return Some(format!("{place} is `false`, which nothing fits")),
        Value::Object(fields) => fields,
        _ => return None,
    };
    if fields.get("enum").and_then(Value::as_array).is_some_and(Vec::is_empty) {
        return Some(format!("{place} has an empty enum"));
    }
    if let Some(values) = fields.get("enum").and_then(Value::as_array)
        && let Some(kind) = fields.get("type")
        && !values.iter().any(|value| is_a(value, kind))
    {
        return Some(format!("no value of the enum of {place} is of its type"));
    }
    for (least, most) in [("minimum", "maximum"), ("minLength", "maxLength"), ("minItems", "maxItems"), ("minProperties", "maxProperties")] {
        let number = |key: &str| fields.get(key).and_then(Value::as_f64);
        if let (Some(low), Some(high)) = (number(least), number(most))
            && low > high
        {
            return Some(format!("{place} has {least} {low} above {most} {high}"));
        }
    }
    // An optional part that cannot be is simply left out, so only what must be there counts.
    if is_type(fields, "array") && fields.get("minItems").and_then(Value::as_f64).is_some_and(|least| least > 0.0) {
        return fields.get("items").and_then(|items| impossible(items, &format!("each item of {place}")));
    }
    if !is_type(fields, "object") {
        return None;
    }
    let properties = fields.get("properties").and_then(Value::as_object);
    let closed = fields.get("additionalProperties") == Some(&Value::Bool(false)) && !fields.contains_key("patternProperties");
    fields.get("required")?.as_array()?.iter().filter_map(Value::as_str).find_map(|name| match properties.and_then(|known| known.get(name)) {
        Some(property) => impossible(property, &format!("`{name}` of {place}")),
        None => closed.then(|| format!("{place} requires `{name}`, which is not among its properties, and allows no others")),
    })
}

fn is_type(fields: &Map<String, Value>, name: &str) -> bool {
    fields.get("type").and_then(Value::as_str) == Some(name)
}

/// Whether `value` is of the `type` of a schema, a name or a list of names.
fn is_a(value: &Value, kind: &Value) -> bool {
    match kind {
        Value::Array(kinds) => kinds.iter().any(|kind| is_a(value, kind)),
        Value::String(kind) => match kind.as_str() {
            "string" => value.is_string(),
            "number" => value.is_number(),
            "integer" => value.as_f64().is_some_and(|number| number.fract() == 0.0),
            "boolean" => value.is_boolean(),
            "null" => value.is_null(),
            "array" => value.is_array(),
            "object" => value.is_object(),
            _ => true,
        },
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn verdict() -> Schema {
        Schema::new(&json!({ "type": "object", "properties": { "real": { "type": "boolean" }, "why": { "type": "string" } }, "required": ["real"] })).unwrap()
    }

    #[test]
    fn the_value_is_found_in_a_fence_and_in_prose() {
        let schema = verdict();
        for text in [
            r#"{"real":true}"#,
            "```json\n{\"real\": true}\n```",
            "I looked at {the file}. My verdict:\n\n{\"real\": true}\n\nTell me {if you} need more.",
            "First I thought {\"real\": false}, but no: {\"real\": true}",
        ] {
            assert_eq!(schema.read(text), Ok(json!({ "real": true })), "{text}");
        }
    }

    #[test]
    fn the_last_value_that_fits_wins_over_a_later_one_that_does_not() {
        assert_eq!(verdict().read(r#"{"real":true} is my answer to {"question":1}"#), Ok(json!({ "real": true })));
    }

    #[test]
    fn braces_inside_a_text_of_the_value_are_not_values() {
        assert_eq!(verdict().read(r#"{"real":true,"why":"it says {\"real\":false}"}"#), Ok(json!({ "real": true, "why": "it says {\"real\":false}" })));
    }

    #[test]
    fn a_complaint_names_the_place_and_repeats_the_schema() {
        let complaint = verdict().read(r#"{"real":"yes"}"#).unwrap_err();
        assert!(complaint.contains("/real"), "{complaint}");
        assert!(complaint.contains(r#""required":["real"]"#), "{complaint}");
        assert!(verdict().read("I am done.").unwrap_err().contains("no JSON object"));
        assert!(verdict().read(r#"{"real": tr"#).unwrap_err().contains("no complete JSON object"));
    }

    #[test]
    fn a_complaint_does_not_repeat_a_long_answer() {
        let answer = json!({ "real": "x".repeat(100_000) }).to_string();
        assert!(verdict().read(&answer).unwrap_err().len() < 2_000);
    }

    #[test]
    fn a_text_of_nothing_but_braces_is_given_up_on() {
        // Each of these opens an object the parser reads to the end of the text before it knows.
        let text = "{\"a\":[".repeat(20_000) + &"{\"a\":\"\n".repeat(20_000);
        assert!(verdict().read(&text).is_err());
        let text = format!("{}{{\"a\":\"{}", "{\"a\":1,\n".repeat(10), "{\\\"".repeat(200_000));
        assert!(verdict().read(&text).is_err());
    }

    #[test]
    fn a_schema_nothing_fits_is_refused_with_the_reason() {
        for (schema, reason) in [
            (json!([]), "must be a JSON Schema object"),
            (json!({ "type": "array" }), "must be an object"),
            (json!({ "properties": {} }), "must be an object"),
            (json!({ "type": "object", "properties": { "a": { "type": "text" } } }), "not a JSON Schema"),
            (json!({ "type": "object", "properties": { "a": { "$ref": "https://example.com/a.json" } } }), "not a JSON Schema"),
            (json!({ "type": "object", "properties": { "a": { "enum": [] } }, "required": ["a"] }), "empty enum"),
            (json!({ "type": "object", "properties": { "a": { "type": "string", "enum": [1, 2] } }, "required": ["a"] }), "of its type"),
            (json!({ "type": "object", "properties": {}, "required": ["a"], "additionalProperties": false }), "requires `a`"),
            (json!({ "type": "object", "properties": { "a": { "type": "integer", "minimum": 3, "maximum": 1 } }, "required": ["a"] }), "above maximum"),
            (json!({ "type": "object", "properties": { "a": { "type": "array", "minItems": 1, "items": false } }, "required": ["a"] }), "is `false`"),
        ] {
            let error = Schema::new(&schema).err().unwrap_or_default();
            assert!(error.contains(reason), "{schema}: {error}");
        }
        assert!(Schema::new(&json!({ "type": "object", "properties": { "a": false } })).is_ok(), "an impossible part that may be left out");
    }
}
