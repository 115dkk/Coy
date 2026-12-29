//! The sign-in of a site that a person takes over from their own Firefox (docs/adr/0057), and its way out again. Both requests name no page
//! and are answered without one. What a cookie holds is said nowhere: a refusal has words of its own and not those of a parser, which quotes.
use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;

use serde::de::Error as _;
use serde::{Deserialize, Deserializer};
use serde_json::{Value, json};
use url::Url;

use crate::core::{INVALID_PARAMS, Refusal};
use crate::engine::{Engine, EngineError};

pub const PUT: &str = "host/browser/signIns/put";
pub const FORGET: &str = "host/browser/signIns/forget";
pub const SERVES: &[&str] = &[PUT, FORGET];

/// The words of an engine that has no part in it.
pub(crate) const NOT_HERE: &str = "this engine takes no sign-ins";

/// Told once, when the engine has done what it was asked: at once, or in a later turn.
pub type Then<T> = Box<dyn FnOnce(Result<T, EngineError>)>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SameSite {
    None,
    Lax,
    Strict,
}

#[derive(Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cookie {
    /// Its host and its path, encrypted in any case: an engine takes a cookie for such a connection from no other address.
    #[serde(deserialize_with = "address")]
    pub url: Url,
    pub name: String,
    pub value: String,
    /// It counts for all that is below this. None: for the host of `url` alone.
    #[serde(default)]
    pub domain: Option<String>,
    pub path: String,
    /// In milliseconds since 1970.
    pub expires: i64,
    pub secure: bool,
    pub http_only: bool,
    /// None: the site has not said it.
    #[serde(default)]
    pub same_site: Option<SameSite>,
}

fn address<'de, D: Deserializer<'de>>(from: D) -> Result<Url, D::Error> {
    Url::parse(&String::deserialize(from)?).map_err(|_| D::Error::custom("no address"))
}

impl fmt::Debug for Cookie {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Cookie").finish_non_exhaustive()
    }
}

#[derive(Deserialize)]
struct Put {
    cookies: Vec<Cookie>,
}

#[derive(Deserialize)]
struct Forget {
    site: String,
}

/// The answers that are ready for the core, each to the number of its request.
pub(crate) type Answers = Rc<RefCell<Vec<(Value, Result<Value, Refusal>)>>>;

/// Hands the request to the engine. `done` gets the answer for the core.
pub(crate) fn ask(engine: &mut impl Engine, method: &str, params: Value, done: impl FnOnce(Result<Value, Refusal>) + 'static) {
    let expected = |what: &str| Err(Refusal::new(INVALID_PARAMS, format!("{what} expected")));
    let failed = |error: EngineError| Refusal::failed(error.0);
    if method == PUT {
        match serde_json::from_value(params) {
            Ok(Put { cookies }) => engine.put(cookies, Box::new(move |put| done(put.map(|put| json!({ "put": put })).map_err(failed)))),
            Err(_) => done(expected("cookies")),
        }
    } else {
        match serde_json::from_value(params) {
            Ok(Forget { site }) => engine.forget(&site, Box::new(move |forgotten| done(forgotten.map(|()| json!({})).map_err(failed)))),
            Err(_) => done(expected("a site")),
        }
    }
}
