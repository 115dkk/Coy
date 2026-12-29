//! A person offers one tab, without telling the add-on anything about conversations.
use serde::{Deserialize, Serialize};

pub const PROTOCOL: u32 = 1;
pub const HOST_NAME: &str = "dev.dkk115.coy";
pub const HOST_PREFIX: &str = "browser-link-";
pub const REQUESTS: &[&str] = &[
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

// Extract the two ids at compile time. The test below checks the shape against the JSON reader.
const IDS: &str = include_str!("../../../../../browser-extension/ids.json");
const fn id(mut index: usize) -> &'static str {
    let mut bytes = IDS.as_bytes();
    while let Some((byte, rest)) = bytes.split_first() {
        bytes = rest;
        if *byte == b'"' {
            if index == 0 {
                break;
            }
            index -= 1;
        }
    }
    let mut end = 0;
    while bytes[end] != b'"' {
        end += 1;
    }
    match std::str::from_utf8(bytes.split_at(end).0) {
        Ok(value) => value,
        Err(_) => panic!("extension id"),
    }
}
pub const CHROME_IDS: &[&str] = &[id(2)];
pub const FIREFOX_IDS: &[&str] = &[id(6)];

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
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct BrowserLinkOffer {
    pub offer_id: String,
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
    assert_eq!(serde_json::from_str::<serde_json::Value>(IDS).unwrap(), serde_json::json!({"chrome":CHROME_IDS,"firefox":FIREFOX_IDS}));
}
