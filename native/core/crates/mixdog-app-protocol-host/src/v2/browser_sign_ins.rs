//! A person takes the sign-in of one site they name from their own Firefox into Coy's engines (ADR 0057). The desktop's window on this
//! computer asks for it. A value of a cookie goes from the core to an engine alone, and is in no answer.

use serde::Deserialize;
use serde::Serialize;

/// Whose pages find the sign-in: each has profiles of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum BrowserSignInTarget {
    /// The tabs that agents open.
    Agents,
    /// The person's own tabs in Coy.
    Person,
}

/// A site that was taken over. What Firefox has besides is not told.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "codegen", ts(optional_fields))]
pub struct BrowserSignIn {
    /// The registrable domain, as `github.com`.
    pub site: String,
    pub targets: Vec<BrowserSignInTarget>,
    /// When it was taken last, in milliseconds since 1970.
    pub at: i64,
    /// An engine that had pages open has it in memory and has not written it yet. It stays so when that engine did not end well: then the
    /// site has to be taken again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "codegen", ts(as = "Option<bool>"))]
    pub pending: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct BrowserSignIns {
    /// Whether this computer has a Firefox that has kept cookies.
    pub firefox: bool,
    pub taken: Vec<BrowserSignIn>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct BrowserSignInsTakeParams {
    /// As the person typed it: a name, or an address of the site.
    pub site: String,
    pub targets: Vec<BrowserSignInTarget>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct BrowserSignInsTakeResult {
    pub site: String,
    /// How many cookies of the site an engine has now, by its own count. Where several were asked, the lowest.
    pub cookies: u32,
    pub targets: Vec<BrowserSignInTarget>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct BrowserSignInsForgetParams {
    pub site: String,
    pub target: BrowserSignInTarget,
}

/// Which requests of other sites a cookie goes along with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum CookieSameSite {
    None,
    Lax,
    Strict,
}

/// One cookie on its way from the core to an engine.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "codegen", ts(optional_fields))]
pub struct HostBrowserSignInCookie {
    /// An address that the cookie belongs to: its host and its path.
    pub url: String,
    pub name: String,
    pub value: String,
    /// Left out for a cookie of that one host.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub domain: Option<String>,
    pub path: String,
    /// In milliseconds since 1970.
    pub expires: i64,
    pub secure: bool,
    pub http_only: bool,
    /// Left out where the site did not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub same_site: Option<CookieSameSite>,
}

/// Neither the value nor the name prints: the name alone can be a person's number at the site.
impl std::fmt::Debug for HostBrowserSignInCookie {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HostBrowserSignInCookie").finish_non_exhaustive()
    }
}

/// `host/browser/signIns/put` (core to engine): names no page, and is answered without one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct HostBrowserSignInsPutParams {
    pub cookies: Vec<HostBrowserSignInCookie>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct HostBrowserSignInsPutResult {
    /// How many of them the engine has, counted after it took them.
    pub put: u32,
}

/// `host/browser/signIns/forget` (core to engine): the cookies and the storage of the site and of all below it go.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "codegen", derive(schemars::JsonSchema, ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct HostBrowserSignInsForgetParams {
    pub site: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_cookie_is_not_printed() {
        let wire = json!({"url":"https://a.test/", "name":"user-4711", "value":"secret-value", "path":"/", "expires":1, "secure":true, "httpOnly":true});
        let cookie: HostBrowserSignInCookie = serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(serde_json::to_value(&cookie).unwrap(), wire, "what a site has not said is left out");
        let printed = format!("{:?}", HostBrowserSignInsPutParams { cookies: vec![cookie] });
        assert!(!printed.contains("secret") && !printed.contains("4711"), "{printed}");
    }

    #[test]
    fn a_row_says_that_it_is_pending_only_while_it_is() {
        let mut row = json!({"site":"a.test", "targets":["agents", "person"], "at":5});
        for pending in [false, true] {
            if pending {
                row["pending"] = json!(true);
            }
            let read: BrowserSignIn = serde_json::from_value(row.clone()).unwrap();
            assert_eq!(read.pending, pending);
            assert_eq!(serde_json::to_value(read).unwrap(), row);
        }
    }
}
