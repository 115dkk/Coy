//! Values of a script as JSON, with the place of what JSON cannot hold.

use std::collections::HashMap;

use boa_engine::Context;
use boa_engine::JsError;
use boa_engine::JsObject;
use boa_engine::JsResult;
use boa_engine::JsString;
use boa_engine::JsValue;
use boa_engine::JsVariant;
use boa_engine::builtins::error::Error;
use boa_engine::js_string;
use boa_engine::object::builtins::JsMap;
use boa_engine::object::builtins::JsPromise;
use boa_engine::object::builtins::JsRegExp;
use boa_engine::object::builtins::JsSet;
use boa_engine::property::PropertyKey;
use serde_json::Map;
use serde_json::Value;

/// How deep a value may nest: as deep as `serde_json` reads (127 levels), with room for the message or the line of the journal that
/// the value is in.
pub(crate) const DEPTH: usize = 120;

/// Why a value did not become JSON.
pub(crate) enum Refused {
    /// The value cannot, and this says where and why.
    Value(String),
    /// A getter or a `toJSON` of the script threw.
    Threw(JsError),
}

impl From<JsError> for Refused {
    fn from(error: JsError) -> Self {
        Refused::Threw(error)
    }
}

/// `value` as JSON of at most about `bytes` bytes; `None` for `undefined`. `name` is what an error calls it.
///
/// It reads as `JSON.stringify` does (own properties, getters, `toJSON`, no `undefined` ones), but where that would drop
/// something without a word (a function, a Map, NaN) this refuses.
pub(crate) fn to_json(value: &JsValue, name: &str, bytes: usize, context: &mut Context) -> Result<Option<Value>, Refused> {
    Walk { path: vec![name.to_owned()], left: bytes, bytes }.value(value, context)
}

struct Walk {
    path: Vec<String>,
    left: usize,
    bytes: usize,
}

impl Walk {
    fn refuse<T>(&self, what: &str) -> Result<T, Refused> {
        Err(Refused::Value(format!("{} {what}", self.path.concat())))
    }

    fn spend(&mut self, bytes: usize) -> Result<(), Refused> {
        match self.left.checked_sub(bytes) {
            Some(left) => self.left = left,
            None => return Err(Refused::Value(format!("{} is larger than {} bytes", self.path[0], self.bytes))),
        }
        Ok(())
    }

    fn value(&mut self, value: &JsValue, context: &mut Context) -> Result<Option<Value>, Refused> {
        self.spend(2)?;
        Ok(Some(match value.variant() {
            JsVariant::Undefined => return Ok(None),
            JsVariant::Null => Value::Null,
            JsVariant::Boolean(value) => Value::from(value),
            JsVariant::Integer32(number) => Value::from(number),
            JsVariant::Float64(number) => match whole(number) {
                Some(number) => Value::from(number),
                None if number.is_finite() => Value::from(number),
                None => return self.refuse(&format!("is {}, which JSON cannot hold", if number.is_nan() { "NaN" } else { "infinite" })),
            },
            JsVariant::String(text) => {
                self.spend(text.len())?;
                Value::String(rust_text(&text))
            }
            JsVariant::BigInt(_) => return self.refuse("is a BigInt, which JSON cannot hold"),
            JsVariant::Symbol(_) => return self.refuse("is a symbol, which JSON cannot hold"),
            JsVariant::Object(object) => return self.object(&object, context),
        }))
    }

    fn object(&mut self, object: &JsObject, context: &mut Context) -> Result<Option<Value>, Refused> {
        if self.path.len() > DEPTH {
            let start = self.path[..6.min(self.path.len())].concat();
            return Err(Refused::Value(format!("{} nests deeper than {DEPTH} levels, or holds itself: {start}...", self.path[0])));
        }
        if object.is_callable() {
            return self.refuse("is a function, which JSON cannot hold");
        }
        if JsPromise::from_object(object.clone()).is_ok() {
            return self.refuse("is a promise: await it first");
        }
        if JsMap::from_object(object.clone()).is_ok() {
            return self.refuse("is a Map, which JSON cannot hold: use Object.fromEntries(map)");
        }
        if JsSet::from_object(object.clone()).is_ok() {
            return self.refuse("is a Set, which JSON cannot hold: use [...set]");
        }
        if JsRegExp::from_object(object.clone()).is_ok() {
            return self.refuse("is a regular expression, which JSON cannot hold");
        }
        if object.is::<Error>() {
            return self.refuse("is an Error, which JSON cannot hold: use its message");
        }
        let to_json = object.get(js_string!("toJSON"), context)?;
        if let Some(to_json) = to_json.as_callable() {
            let value = to_json.call(&object.clone().into(), &[], context)?;
            self.path.push(".toJSON()".to_owned());
            let json = self.value(&value, context)?;
            self.path.pop();
            return Ok(json);
        }
        if object.is_array() {
            let length = object.get(js_string!("length"), context)?.to_length(context)?;
            // Each item takes bytes, so a sparse array of any length is refused before it is walked.
            if length > self.left as u64 {
                self.spend(self.left + 1)?;
            }
            let mut items = Vec::new();
            for at in 0..length {
                let item = object.get(at, context)?;
                items.push(self.part(format!("[{at}]"), &item, context)?.unwrap_or(Value::Null));
            }
            return Ok(Some(Value::Array(items)));
        }
        let mut fields = Map::new();
        for key in object.own_property_keys(context)? {
            let name = match &key {
                PropertyKey::String(name) => rust_text(name),
                PropertyKey::Index(index) => index.get().to_string(),
                PropertyKey::Symbol(_) => continue,
            };
            // A proxy has no properties of its own to look at: what it lists counts.
            if object.borrow().properties().get(&key).is_some_and(|property| property.enumerable() == Some(false)) {
                continue;
            }
            self.spend(name.len())?;
            let value = object.get(key, context)?;
            if let Some(value) = self.part(format!(".{name}"), &value, context)? {
                fields.insert(name, value);
            }
        }
        Ok(Some(Value::Object(fields)))
    }

    fn part(&mut self, step: String, value: &JsValue, context: &mut Context) -> Result<Option<Value>, Refused> {
        self.path.push(step);
        let json = self.value(value, context)?;
        self.path.pop();
        Ok(json)
    }
}

/// A number JSON writes without a point, when `number` is one: `2`, not `2.0`.
fn whole(number: f64) -> Option<i64> {
    const EXACT: f64 = 9_007_199_254_740_992.0;
    (number.fract() == 0.0 && number.abs() <= EXACT).then_some(number as i64)
}

/// A text of the script. Half of a surrogate pair, which is what cutting an emoji in two leaves, becomes U+FFFD.
pub(crate) fn rust_text(text: &JsString) -> String {
    text.to_std_string_lossy()
}

/// Whether `value` nests no deeper than what [`to_json`] writes. [`JsValue::from_json`] recurses as deep as its value.
pub(crate) fn is_shallow(value: &Value) -> bool {
    let mut level: Vec<&Value> = vec![value];
    for _ in 0..=DEPTH {
        level = level
            .into_iter()
            .flat_map(|value| -> Box<dyn Iterator<Item = &Value>> {
                match value {
                    Value::Array(items) => Box::new(items.iter()),
                    Value::Object(fields) => Box::new(fields.values()),
                    _ => Box::new(std::iter::empty()),
                }
            })
            .collect();
        if level.is_empty() {
            return true;
        }
    }
    false
}

/// Whether an object of the script nests deeper than `depth`, or holds itself. Getters are not run. The prelude asks this before the
/// engine's own `JSON.stringify` and `flat`, which recurse on the native stack without a bound of their own.
pub(crate) fn is_deeper_than(value: &JsValue, depth: usize, context: &mut Context) -> JsResult<bool> {
    // The deepest place each object was seen at: one held in two places is walked again only where it is deeper.
    let mut seen = HashMap::<JsObject, usize>::new();
    let mut left: Vec<(JsObject, usize)> = value.as_object().map(|object| (object.clone(), 1)).into_iter().collect();
    while let Some((object, at)) = left.pop() {
        if at > depth {
            return Ok(true);
        }
        if seen.get(&object).is_some_and(|before| *before >= at) {
            continue;
        }
        seen.insert(object.clone(), at);
        for key in object.own_property_keys(context)? {
            let property = object.borrow().properties().get(&key);
            if let Some(inner) = property.as_ref().and_then(|property| property.value()).and_then(JsValue::as_object) {
                left.push((inner.clone(), at + 1));
            }
        }
    }
    Ok(false)
}
