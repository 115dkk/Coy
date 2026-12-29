//! `browser/surface/attach`: a desktop of this computer is given a page of the engine host (`coy-engine`, ADR 0009). The core starts
//! the engine when it is needed, asks it with `host/browser/surface/attach`, and passes its answer on. Frames and input do not
//! pass through the core: the desktop speaks to the engine at `address`, and shows `token` once. With `browser/surface/close` it says
//! that the page is gone.

use serde::Deserialize;
use serde::Serialize;

/// Which engine a page comes from (ADRs 0030 and 0040). Each is a process with a profile of its own, and judges every address by it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum BrowserSurfaceEngine {
    /// Shows the pages that this computer serves.
    #[default]
    Here,
    /// Shows the web, and reaches neither this computer nor the network it is in.
    Web,
    /// Shows the web with Gecko, with a profile of its own.
    Gecko,
    Agent,
    AgentGecko,
}

impl BrowserSurfaceEngine {
    fn is_here(&self) -> bool {
        *self == Self::Here
    }
}

/// The page a desktop wants, the same from the desktop to the core and from the core to the engine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "codegen", ts(optional_fields))]
pub struct BrowserSurfaceAttachParams {
    /// The address to open. An engine refuses one that is not its own to show.
    pub url: String,
    /// Left out for the engine of this computer.
    #[serde(default, skip_serializing_if = "BrowserSurfaceEngine::is_here")]
    #[cfg_attr(feature = "codegen", ts(as = "Option<BrowserSurfaceEngine>"))]
    pub engine: BrowserSurfaceEngine,
    /// The page an earlier attach gave, for a desktop that lost its link to it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page_id: Option<String>,
}

/// Where the page is reached.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct BrowserSurfaceAttachResult {
    pub page_id: String,
    /// The loopback address (`127.0.0.1:<port>`) of the page's link.
    pub address: String,
    /// Opens the link once. Whoever has it reads and drives the page.
    pub token: String,
}

/// The token never prints: a `{:?}` of the answer (a log line, a panic, a failed test) shows that one is held.
impl std::fmt::Debug for BrowserSurfaceAttachResult {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BrowserSurfaceAttachResult").field("page_id", &self.page_id).field("address", &self.address).field("token", &"<redacted>").finish()
    }
}

/// `browser/surface/share`: the desktop that last attached this page lends it to one conversation or takes it back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct BrowserSurfaceShareParams {
    pub page_id: String,
    pub engine: BrowserSurfaceEngine,
    pub thread_id: String,
    /// The origin that the person saw when they shared it. The page may have gone on since, and the core hears of no page of a person's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    pub on: bool,
}

/// Whether the page is shared after the request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
pub struct BrowserSurfaceShareResult {
    pub shared: bool,
}

/// The site the person shared. Leaving it ends the share, even if the page comes back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
pub struct BrowserPageShare {
    pub origin: String,
}

/// `browser/surface/close`: the page is gone for the person. The core ends an engine that no desktop has a page of. The page itself is
/// closed over its link.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct BrowserSurfaceCloseParams {
    /// As the attach gave it. One the core does not know is no error.
    pub page_id: String,
}

/// `host/browser/pages` (engine to core): how many pages the engine has open. It is sent whenever the number changes; the core
/// ends an engine that has had none for a while.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct HostBrowserPagesParams {
    pub count: u32,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_wire_forms_are_camel_case() {
        let params: BrowserSurfaceAttachParams = serde_json::from_value(json!({ "url": "http://localhost:3000/" })).unwrap();
        assert_eq!(params, BrowserSurfaceAttachParams { url: "http://localhost:3000/".into(), engine: BrowserSurfaceEngine::Here, page_id: None });
        assert_eq!(serde_json::to_value(&params).unwrap(), json!({ "url": "http://localhost:3000/" }));
        let again = json!({ "url": "http://localhost:3000/", "pageId": "p1" });
        assert_eq!(serde_json::to_value(serde_json::from_value::<BrowserSurfaceAttachParams>(again.clone()).unwrap()).unwrap(), again);
        let web = json!({ "url": "https://example.com/", "engine": "web" });
        let params: BrowserSurfaceAttachParams = serde_json::from_value(web.clone()).unwrap();
        assert_eq!(params.engine, BrowserSurfaceEngine::Web);
        assert_eq!(serde_json::to_value(&params).unwrap(), web);
        // Whoever names the engine of this computer means what one who names none means.
        let here: BrowserSurfaceAttachParams = serde_json::from_value(json!({ "url": "http://localhost/", "engine": "here" })).unwrap();
        assert_eq!(serde_json::to_value(&here).unwrap(), json!({ "url": "http://localhost/" }));
        assert!(serde_json::from_value::<BrowserSurfaceAttachParams>(json!({ "url": "http://localhost/", "engine": "there" })).is_err());
        assert_eq!(serde_json::to_value(BrowserSurfaceCloseParams { page_id: "p1".into() }).unwrap(), json!({ "pageId": "p1" }));
        let answer = json!({ "pageId": "p1", "address": "127.0.0.1:4000", "token": "t" });
        assert_eq!(serde_json::to_value(serde_json::from_value::<BrowserSurfaceAttachResult>(answer.clone()).unwrap()).unwrap(), answer);
        assert_eq!(serde_json::to_value(HostBrowserPagesParams { count: 2 }).unwrap(), json!({ "count": 2 }));
    }

    #[test]
    fn only_a_shared_tab_names_its_origin() {
        let mut row = json!({"pageId":"person", "tabId":"p7", "engine":"web", "threadId":"a", "leadThreadId":"a",
            "url":"https://mail.test/inbox", "title":"Inbox", "active":false, "working":false});
        for shared in [false, true] {
            if shared {
                row["shared"] = json!({"origin":"https://mail.test"});
            }
            assert_eq!(json!(serde_json::from_value::<BrowserAgentPage>(row.clone()).unwrap()), row);
        }
    }

    #[test]
    fn the_token_is_not_printed() {
        let answer = BrowserSurfaceAttachResult { page_id: "p1".into(), address: "127.0.0.1:4000".into(), token: "one-time".into() };
        let printed = format!("{answer:?}");
        assert!(printed.contains("p1") && printed.contains("<redacted>") && !printed.contains("one-time"), "{printed}");
    }
}

/// The program is separate from what its pages have stored. Removing one leaves the other alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum GeckoState {
    Absent,
    Downloading,
    Unpacking,
    Ready,
    Failed,
    Unsupported,
}

/// What the desktop can tell the person before asking, and while they wait.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "codegen", ts(optional_fields))]
pub struct GeckoStatus {
    pub state: GeckoState,
    pub version: String,
    pub bytes: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub received: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "codegen", ts(optional_fields))]
pub struct BrowserAgentPage {
    /// The tab, which stays the same when its page goes from one engine to another.
    pub tab_id: String,
    /// The page as its engine knows it. A desktop attaches to it, and closes it by this name.
    pub page_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine: Option<BrowserSurfaceEngine>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub browser: Option<super::browser_link::Browser>,
    pub thread_id: String,
    /// The conversation of the person that `threadId` works for, or is.
    pub lead_thread_id: String,
    pub url: String,
    pub title: String,
    pub active: bool,
    pub working: bool,
    /// Present only on a person's tab. Both thread ids then name the conversation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shared: Option<BrowserPageShare>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
pub struct BrowserAgentPages {
    pub pages: Vec<BrowserAgentPage>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum BrowserProfile {
    Agent,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[cfg_attr(feature = "codegen", ts(optional_fields))]
pub struct BrowserSurfaceClearParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub which: Option<BrowserProfile>,
}
