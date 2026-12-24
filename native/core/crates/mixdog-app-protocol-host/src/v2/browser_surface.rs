//! `browser/surface/attach`: a desktop of this computer is given a page of the engine host (`coy-engine`, ADR 0009). The core starts
//! the engine when it is needed, asks it with `host/browser/surface/attach`, and passes its answer on. Frames and input do not
//! pass through the core: the desktop speaks to the engine at `address`, and shows `token` once.

use serde::Deserialize;
use serde::Serialize;

/// The page a desktop wants, the same from the desktop to the core and from the core to the engine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "codegen", ts(optional_fields))]
pub struct BrowserSurfaceAttachParams {
    /// The address to open. The engine shows only pages this computer serves.
    pub url: String,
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
        assert_eq!(params, BrowserSurfaceAttachParams { url: "http://localhost:3000/".into(), page_id: None });
        assert_eq!(serde_json::to_value(&params).unwrap(), json!({ "url": "http://localhost:3000/" }));
        let again = json!({ "url": "http://localhost:3000/", "pageId": "p1" });
        assert_eq!(serde_json::to_value(serde_json::from_value::<BrowserSurfaceAttachParams>(again.clone()).unwrap()).unwrap(), again);
        let answer = json!({ "pageId": "p1", "address": "127.0.0.1:4000", "token": "t" });
        assert_eq!(serde_json::to_value(serde_json::from_value::<BrowserSurfaceAttachResult>(answer.clone()).unwrap()).unwrap(), answer);
        assert_eq!(serde_json::to_value(HostBrowserPagesParams { count: 2 }).unwrap(), json!({ "count": 2 }));
    }

    #[test]
    fn the_token_is_not_printed() {
        let answer = BrowserSurfaceAttachResult { page_id: "p1".into(), address: "127.0.0.1:4000".into(), token: "one-time".into() };
        let printed = format!("{answer:?}");
        assert!(printed.contains("p1") && printed.contains("<redacted>") && !printed.contains("one-time"), "{printed}");
    }
}
