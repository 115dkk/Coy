//! A person offers one tab, without telling the add-on anything about conversations.
use serde::{Deserialize, Serialize};

pub const PROTOCOL: u32 = 1;
pub const HOST_NAME: &str = "dev.dkk115.coy";
pub const HOST_PREFIX: &str = "browser-link-";
pub const REQUESTS: &[&str] = &[
    "host/browser/link/sites",
    "host/browser/link/open",
    "host/browser/link/current",
    "host/browser/link/close",
    "host/browser/page/navigate",
    "host/browser/page/share",
    "host/browser/page/unshare",
    "host/browser/page/read",
    "host/browser/page/eval",
    "host/browser/page/domQuiet",
    "host/browser/page/renderCheckpoint",
    "host/browser/page/sync",
    "host/browser/page/stop",
    "host/browser/snapshot",
    "host/browser/revision",
    "host/browser/ref/call",
    "host/browser/ref/mint",
    "host/browser/input/batch",
];

#[derive(Deserialize)]
pub struct ExtensionIds<'a> {
    #[serde(borrow)]
    pub chrome: Vec<&'a str>,
    pub firefox: Vec<&'a str>,
}

pub static IDS: std::sync::LazyLock<ExtensionIds<'static>> =
    std::sync::LazyLock::new(|| serde_json::from_str(include_str!("browser_link_ids.json")).expect("bundled extension ids"));

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum Browser {
    Chrome,
    Edge,
    Firefox,
}

impl Browser {
    pub const ALL: [Self; 3] = [Self::Chrome, Self::Edge, Self::Firefox];
    pub fn key(self) -> &'static str {
        match self {
            Self::Chrome => "chrome",
            Self::Edge => "edge",
            Self::Firefox => "firefox",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct BrowserLinkJoinParams {
    pub browser: Browser,
    pub version: String,
    pub protocol: u32,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct BrowserLinkJoinResult {
    pub host_id: String,
    pub token: String,
    pub endpoint: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct BrowserLinkSetParams {
    pub browser: Browser,
    pub on: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "codegen", ts(optional_fields))]
pub struct BrowserLinkAnswerParams {
    pub offer_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct BrowserLinkStopParams {
    pub page_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct BrowserLinkStatus {
    pub browser: Browser,
    pub found: bool,
    pub on: bool,
    pub joined: u32,
    pub sites: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "codegen", ts(optional))]
    pub folder: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct BrowserLinkOffer {
    pub offer_id: String,
    pub always: bool,
    pub browser: Browser,
    pub title: String,
    pub origin: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct BrowserLinks {
    pub browsers: Vec<BrowserLinkStatus>,
    pub offers: Vec<BrowserLinkOffer>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct HostBrowserLinkOfferParams {
    #[serde(default)]
    pub always: bool,
    pub page_id: String,
    pub url: String,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct HostBrowserLinkWithdrawParams {
    pub page_id: String,
}

impl std::fmt::Debug for BrowserLinkJoinResult {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BrowserLinkJoinResult").field("host_id", &self.host_id).finish_non_exhaustive()
    }
}

#[test]
fn installed_ids_match_the_add_on() {
    assert!(!IDS.chrome.is_empty() && !IDS.firefox.is_empty());
    assert!(IDS.chrome.iter().all(|id| id.len() == 32 && id.bytes().all(|b| (b'a'..=b'p').contains(&b))));
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct BrowserLinkForgetParams {
    pub browser: Browser,
    pub origin: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct HostBrowserLinkOpenedParams {
    pub page_id: String,
    pub url: String,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct HostBrowserLinkSitesParams {
    pub origins: Vec<String>,
}

/// A tab in a browser that the core has the person's word for. Only Firefox takes it: Chrome and Edge get a window of their own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct HostBrowserLinkOpenParams {
    pub url: String,
    pub timeout_ms: u32,
}

/// Without a page the tab ended up at `origin`, another site than the one asked for, and is closed again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "codegen", ts(optional_fields))]
pub struct HostBrowserLinkOpenResult {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page_id: Option<String>,
    pub origin: String,
    #[serde(default)]
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct HostBrowserLinkCurrentParams {
    pub timeout_ms: u32,
}

/// The tab in front. The person is asked about it by its title before anybody may use it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct HostBrowserLinkCurrentResult {
    pub page_id: String,
    pub origin: String,
    pub title: String,
}
