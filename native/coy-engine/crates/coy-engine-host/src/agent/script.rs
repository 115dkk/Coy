//! Only the agent's fixed entry point is called in the page. Requests are always data.
use super::{Refusal, Reply};
use crate::{EngineError, host::random};
use serde_json::{Value, json};

const SOURCE: &str = include_str!("../../../../../page-agent/page-agent.js");

pub struct Ask {
    /// Servo evaluates this expression. Gecko already holds the function in its actor.
    pub servo: String,
    pub text: String,
    pub web: bool,
}

pub(crate) struct Script {
    pub origin: Option<String>,
    name: String,
    secret: String,
    web: bool,
}
impl Script {
    pub fn new(web: bool) -> Result<Self, EngineError> {
        let key = || random().map_err(|_| EngineError("could not name the page agent".into()));
        Ok(Self { origin: None, name: key()?, secret: key()?, web })
    }
    pub fn install(&self) -> String {
        // Do not put the secret in the installed function's source: Function.prototype.toString can read it.
        format!(
            r#"if (window === top && !Object.hasOwn(window, '{0}')) ((secret, agent) => {{
          Object.defineProperty(window, '{0}', {{value: (key, text) => key === secret ? agent(text) : undefined}});
        }})('{1}', {SOURCE}({{evaluate:true,events:true,web:{2}}}));"#,
            self.name, self.secret, self.web
        )
    }
    pub fn start(&self) -> String {
        // Each share has its own key. A saved entry point must lose its agent as well as its place on the window.
        format!(
            r#"(() => {{
          if (this !== this.top || this.location.origin !== {origin} || this['{name}']) return;
          let agent = {SOURCE}({{evaluate:false,events:true,web:{web}}});
          const end = () => {{
            const old = agent;
            agent = null;
            delete this['{name}'];
            this.removeEventListener('pagehide', end, true);
            old?.dispose();
          }};
          const entry = (key, text) => key !== secret ? undefined : text === null ? end() : agent?.(text);
          const secret = '{secret}';
          Object.defineProperty(this, '{name}', {{value: entry, configurable: true}});
          this.addEventListener('pagehide', end, true);
        }})()"#,
            origin = json!(self.origin),
            name = self.name,
            secret = self.secret,
            web = self.web
        )
    }
    pub fn end(&self) -> String {
        format!("this['{}']?.('{}', null)", self.name, self.secret)
    }
    pub fn ask(&self, request: &Value) -> Ask {
        let text = request.to_string();
        let mut servo = String::new();
        if let Some(origin) = &self.origin {
            // The request can race a navigation after the embedder has checked its WebView.
            servo = format!("{}; this.location.origin === {} && ", self.start(), json!(origin));
        }
        servo.push_str(&format!("this['{}']('{}', {})", self.name, self.secret, json!(text)));
        Ask { servo, text, web: self.web }
    }
}

pub fn element(p: &Value, current: &Value) -> Result<String, Refusal> {
    let Some(snapshot) = p["snapshotId"].as_str().filter(|id| current == *id) else { return Err(Refusal::stale()) };
    let (prefix, short) = p["ref"].as_str().and_then(|id| id.rsplit_once('-')).ok_or_else(Refusal::stale)?;
    if prefix != snapshot || short.is_empty() {
        return Err(Refusal::stale());
    }
    Ok(short.into())
}

pub fn request(method: &str, p: &Value, current: &Value) -> Reply {
    let mut req = match method {
        "snapshot" | "revision" | "ref/mint" | "page/read" => {
            let mut req = p.clone();
            req["do"] = json!(method.rsplit('/').next());
            if method == "ref/mint" && (current.is_null() || p["snapshotId"] != *current) {
                return Err(Refusal::stale());
            }
            req
        }
        "page/eval" | "ref/call" => {
            let call = method == "ref/call";
            if !call && p["asset"] == "selector-query" && (current.is_null() || p["assetArgs"][0] != *current) {
                return Err(Refusal::stale());
            }
            let mut req = if p["asset"].is_null() {
                // The runner's ref wrapper takes the model's script as its first argument.
                let text = if call { p["args"][0].as_str().or_else(|| p["functionDeclaration"].as_str()) } else { p["expression"].as_str() };
                json!({"do":"evaluate","text":text.ok_or_else(||Refusal::invalid("expected script text"))?})
            } else {
                json!({"do":if call {"call"} else {"run"},"name":p["asset"],"args":p["assetArgs"],"frame":p["frame"]})
            };
            if call {
                req["snapshotId"] = current.clone();
                req["ref"] = json!(element(p, current)?);
            }
            req
        }
        _ => return Err(Refusal::invalid("unknown page script")),
    };
    if let Some(fields) = req.as_object_mut() {
        fields.remove("pageId");
        fields.remove("expect");
    }
    Ok(req)
}

pub fn answer(method: &str, p: &Value, mut response: Value, snapshot: &mut Value, document: &Value) -> Reply {
    let eval = matches!(method, "page/eval" | "ref/call");
    if response.get("ok").is_none() {
        let why = response["why"].as_str().unwrap_or("the page returned no answer");
        return match response["no"].as_str() {
            Some("threw") if eval => Ok(json!({"exception":{"text":why,"line":response["line"],"column":response["column"]}})),
            Some("staleSnapshot") => Err(Refusal::stale()),
            Some("gone") => Err(Refusal::failed(format!("detached element or frame: {why}"))),
            Some("badRequest") => Err(Refusal::invalid(why)),
            Some("refused") => Err(Refusal::refused(why)),
            _ => Err(Refusal::failed(why)),
        };
    }
    let mut result = response["ok"].take();
    if method == "snapshot" {
        let id = result["snapshotId"].as_str().ok_or_else(|| Refusal::failed("the snapshot has no name"))?;
        let next = json!(id);
        let list = result.pointer_mut("/payload/elements").ok_or_else(|| Refusal::failed("missing snapshot elements"))?;
        prefix(list, &next)?;
        result["documentId"] = document.clone();
        *snapshot = next;
    } else if method == "ref/mint" || (method == "page/eval" && p["asset"] == "selector-query") {
        let list = result.get_mut("matches").ok_or_else(|| Refusal::failed("missing selector matches"))?;
        prefix(list, snapshot)?;
    }
    if eval {
        Ok(json!({"value":result}))
    } else if result.is_object() {
        Ok(result)
    } else {
        Err(Refusal::failed("expected a page result"))
    }
}
fn prefix(list: &mut Value, snapshot: &Value) -> Result<(), Refusal> {
    let id = snapshot.as_str().ok_or_else(Refusal::stale)?;
    for entry in list.as_array_mut().ok_or_else(|| Refusal::failed("expected a list of elements"))? {
        let short = entry["ref"].as_str().ok_or_else(Refusal::stale)?;
        entry["ref"] = json!(format!("{id}-{short}"));
    }
    Ok(())
}
