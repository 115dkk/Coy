//! The account and config calls the Settings page and the first-run wizard make (`account/*`, `config/*`), and the
//! provider sign-in as a state machine without a window (oauth-login-flow.tsx `useOAuthLoginFlow`): begin, follow the
//! flow's status by polling `account/getOAuthProviderLoginStatus`, complete with a pasted code, cancel on close.

use std::sync::Arc;

use mixdog_app_server_client::{CallOptions, ClientError, ProtocolClient, engine::Client};
use serde_json::{Value, json};

use crate::provider_model::{Flow, FlowState};

/// How often a pending sign-in's status is read (Mixdog's recovery read: every 500 ms).
pub const STATUS_POLL_MS: u64 = 500;

/// A sign-in the core did not start: its catalog key, which the dialog looks up when it shows it.
pub const NOT_STARTED: &str = "The sign-in did not start.";

type Answer = Result<Value, ClientError>;

async fn call(client: &Client, method: &str, params: Value) -> Answer {
    client.call_raw(method, params, CallOptions::default()).await
}

/// `account/refreshProviderSetup`: recomputes the `providerSetup` section (its answer is empty; the section carries
/// the setup). `force` re-reads credentials, as Mixdog's `getProviderSetup({ force: true })` did.
pub async fn refresh_provider_setup(client: Arc<Client>, force: bool) -> Answer {
    call(&client, "account/refreshProviderSetup", json!({ "force": force })).await
}

/// `account/refreshProviderSetup` asking the owning core to unlock the keyring (Mixdog's Unlock keyring).
pub async fn unlock_keychain(client: Arc<Client>) -> Answer {
    call(&client, "account/refreshProviderSetup", json!({ "force": true, "unlockKeychain": true })).await
}

/// `account/saveProviderApiKey`.
pub async fn save_api_key(client: Arc<Client>, provider: String, secret: String) -> Answer {
    call(&client, "account/saveProviderApiKey", json!({ "providerId": provider, "secret": secret })).await
}

/// `account/forgetProviderAuth`: the provider's saved key, or one OAuth account.
pub async fn forget(client: Arc<Client>, provider: String, account: Option<String>) -> Answer {
    let mut params = json!({ "providerId": provider });
    if let Some(account) = account {
        params["accountId"] = json!(account);
    }
    call(&client, "account/forgetProviderAuth", params).await
}

/// What a sign-in signs in to (OAuthControl's `loginArgs`): a provider for the first time, with another account or with one
/// account again, or an MCP server. The core keeps a flow for each and reports all of them alike.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignInTarget {
    First,
    AddAccount,
    Account(String),
    McpServer,
}

impl SignInTarget {
    fn options(&self) -> Option<Value> {
        match self {
            SignInTarget::First | SignInTarget::McpServer => None,
            SignInTarget::AddAccount => Some(json!({ "addAccount": true })),
            SignInTarget::Account(id) => Some(json!({ "accountId": id })),
        }
    }
}

/// `account/beginOAuthProviderLogin`, or `mcp/beginMcpOAuthLogin`: the flow's first status record. The core opens the page in
/// the system's browser.
pub async fn begin_sign_in(client: Arc<Client>, provider: String, target: SignInTarget) -> Answer {
    if target == SignInTarget::McpServer {
        return call(&client, "mcp/beginMcpOAuthLogin", json!({ "name": provider })).await;
    }
    let mut params = json!({ "providerId": provider });
    if let Some(options) = target.options() {
        params["options"] = options;
    }
    call(&client, "account/beginOAuthProviderLogin", params).await
}

/// `account/getOAuthProviderLoginStatus`, or `mcp/getMcpOAuthLoginStatus`.
pub async fn sign_in_status(client: Arc<Client>, target: SignInTarget, flow_id: String) -> Answer {
    let method = if target == SignInTarget::McpServer { "mcp/getMcpOAuthLoginStatus" } else { "account/getOAuthProviderLoginStatus" };
    call(&client, method, json!({ "flowId": flow_id })).await
}

/// `account/completeOAuthProviderLogin` with the pasted redirect address or code.
pub async fn complete_sign_in(client: Arc<Client>, flow_id: String, code: String) -> Answer {
    call(&client, "account/completeOAuthProviderLogin", json!({ "flowId": flow_id, "callbackUrl": code })).await
}

/// `account/cancelOAuthProviderLogin`, or `mcp/cancelMcpOAuthLogin`.
pub async fn cancel_sign_in(client: Arc<Client>, target: SignInTarget, flow_id: String) -> Answer {
    let method = if target == SignInTarget::McpServer { "mcp/cancelMcpOAuthLogin" } else { "account/cancelOAuthProviderLogin" };
    call(&client, method, json!({ "flowId": flow_id })).await
}

/// `account/testCustomProvider`.
pub async fn test_custom(client: Arc<Client>, input: Value) -> Answer {
    call(&client, "account/testCustomProvider", json!({ "input": input })).await
}

/// `account/discoverCustomProviderModels`.
pub async fn discover_custom(client: Arc<Client>, input: Value) -> Answer {
    call(&client, "account/discoverCustomProviderModels", json!({ "input": input })).await
}

/// `account/saveCustomProvider`.
pub async fn save_custom(client: Arc<Client>, input: Value) -> Answer {
    call(&client, "account/saveCustomProvider", json!({ "input": input })).await
}

/// `account/removeCustomProvider`.
pub async fn remove_custom(client: Arc<Client>, provider: String) -> Answer {
    call(&client, "account/removeCustomProvider", json!({ "providerId": provider })).await
}

/// `config/getProfile`: the profile with its picker lists.
pub async fn get_profile(client: Arc<Client>) -> Answer {
    call(&client, "config/getProfile", json!({})).await
}

/// `config/setProfile` with the fields that changed.
pub async fn set_profile(client: Arc<Client>, patch: Value) -> Answer {
    call(&client, "config/setProfile", json!({ "input": patch })).await
}

/// `config/completeOnboarding`: the wizard's Finish. Every step saved as it changed, so the payload names nothing.
pub async fn complete_onboarding(client: Arc<Client>) -> Answer {
    call(&client, "config/completeOnboarding", json!({ "payload": {} })).await
}

/// `config/skipOnboarding`: the wizard's Skip setup, after its confirmation.
pub async fn skip_onboarding(client: Arc<Client>) -> Answer {
    call(&client, "config/skipOnboarding", json!({})).await
}

/// Why the core refused a call, in its own words: what a domain says (`data.message`), or what was wrong with the call (`data.expected`).
pub fn reason(error: &ClientError) -> Option<String> {
    let ClientError::Rpc(body) = error else { return None };
    let data = body.data.as_ref()?;
    let said = |key: &str| data[key].as_str().filter(|text| !text.trim().is_empty()).map(str::to_owned);
    // Of a write that came too late, `expected` is the whole text of a file.
    said("message").or_else(|| said("expected").filter(|_| data["reason"] == "invalidParams"))
}

/// Why a setting is not on the disk, as far as a person can do something about it. The core's own words for it are the system's.
const NOT_WRITTEN: [(&str, &str); 3] = [
    ("configNoAccess", "Coy may not write to its settings file. Check who may write to the folder that it lies in."),
    ("configDiskFull", "The disk is full, or your share of it is used up. Free some space, then try again."),
    ("configInUse", "Another program is using the settings file. Close it, then try again."),
];

fn not_written(error: &ClientError) -> Option<&'static str> {
    let ClientError::Rpc(body) = error else { return None };
    let code = body.data.as_ref()?.get("code")?.as_str()?;
    NOT_WRITTEN.iter().find(|(known, _)| *known == code).map(|(_, words)| *words)
}

/// A failed call's text for the screen. The protocol's own words for a refusal (`rpc error -32602: invalidParams`) say nothing to a
/// person, so where the core gives no reason only that is said.
pub fn error_text(error: &ClientError) -> String {
    if let Some(words) = not_written(error) {
        return crate::strings::here(words).into_owned();
    }
    match error {
        ClientError::Rpc(_) => reason(error).unwrap_or_else(|| "The core refused this and gave no reason.".to_owned()),
        _ => error.to_string(),
    }
}

/// A failed sign-in call's text: a catalog key when the core gives a code for it, else [`error_text`].
pub fn sign_in_error(error: &ClientError) -> String {
    crate::mcp::failure_key(error).map_or_else(|| error_text(error), str::to_owned)
}

/// Where a sign-in stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignInPhase {
    /// `beginOAuthProviderLogin` is on its way.
    Starting,
    /// The core's flow: pending until it completes, fails, is cancelled or expires.
    Flow(Flow),
    /// The begin call failed: its message, or the catalog key of one ([`sign_in_error`]).
    Failed(String),
}

/// One provider's sign-in as the dialog shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignIn {
    pub provider: String,
    pub target: SignInTarget,
    pub phase: SignInPhase,
    /// The status read failed (Mixdog's `statusError`); cleared by the next good read.
    pub status_failed: bool,
    /// A pasted code was sent and is being checked.
    pub pasted: bool,
    /// The paste's own error, apart from the flow's.
    pub paste_error: Option<String>,
    /// The flow completed but the provider list could not be read again afterwards.
    pub refresh_failed: bool,
}

impl SignIn {
    pub fn new(provider: impl Into<String>, target: SignInTarget) -> SignIn {
        SignIn {
            provider: provider.into(),
            target,
            phase: SignInPhase::Starting,
            status_failed: false,
            pasted: false,
            paste_error: None,
            refresh_failed: false,
        }
    }

    pub fn flow(&self) -> Option<&Flow> {
        match &self.phase {
            SignInPhase::Flow(flow) => Some(flow),
            _ => None,
        }
    }

    /// The flow id while the flow is pending: what the status poll reads and what closing cancels.
    pub fn pending_flow(&self) -> Option<&str> {
        self.flow().filter(|flow| flow.state == FlowState::Pending).map(|flow| flow.flow_id.as_str())
    }

    pub fn completed(&self) -> bool {
        self.flow().is_some_and(|flow| flow.state == FlowState::Complete)
    }

    /// The begin call's answer.
    pub fn on_begun(&mut self, answer: Result<Value, String>) {
        if !matches!(self.phase, SignInPhase::Starting) {
            return;
        }
        self.phase = match answer.as_ref().map(Flow::from_status) {
            Ok(Some(flow)) => SignInPhase::Flow(flow),
            Ok(None) => SignInPhase::Failed(NOT_STARTED.to_owned()),
            Err(message) => SignInPhase::Failed(message.clone()),
        };
    }

    /// A status read's answer, adopted only for this pending flow (`mergeFlowStatus`). True when what the dialog shows
    /// changed.
    pub fn on_status(&mut self, answer: Result<Value, String>) -> bool {
        let SignInPhase::Flow(current) = &self.phase else { return false };
        if current.state.terminal() {
            return false;
        }
        match answer.as_ref().map(Flow::from_status) {
            Ok(Some(next)) => {
                let merged = current.merged(&next);
                let changed = merged != *current || self.status_failed;
                self.status_failed = false;
                if merged.state.terminal() {
                    self.pasted = false;
                }
                self.phase = SignInPhase::Flow(merged);
                changed
            }
            _ => {
                let changed = !self.status_failed;
                self.status_failed = true;
                changed
            }
        }
    }

    /// A pasted code went out.
    pub fn on_paste_sent(&mut self) {
        self.pasted = true;
        self.paste_error = None;
    }

    /// The completion call's answer: its status is adopted like a status read; a refusal is the paste's error.
    pub fn on_pasted(&mut self, answer: Result<Value, String>) {
        match answer {
            Ok(status) => {
                if Flow::from_status(&status).is_none() {
                    self.pasted = false;
                    self.paste_error = Some("Sign-in could not be completed with this authorization code.".to_owned());
                } else {
                    self.on_status(Ok(status));
                }
            }
            Err(message) => {
                self.pasted = false;
                self.paste_error = Some(message);
            }
        }
    }

    /// Closing the dialog: the flow to cancel when it is still pending and not settling (closing a settling sign-in
    /// cancels nothing).
    pub fn close(&self) -> Option<String> {
        self.flow().filter(|flow| flow.state == FlowState::Pending && !flow.settling).map(|flow| flow.flow_id.clone())
    }
}

#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::time::Duration;

    use mixdog_app_server_client::{
        ConnectOptions, Json, Target, connect,
        mock::{MockConn, MockNetwork},
    };
    use tokio::time::timeout;

    use super::*;
    use crate::provider_model::flow_failure;
    use coy_i18n::{Locale, Strings};

    const WAIT: Duration = Duration::from_secs(5);

    fn options() -> Json {
        serde_json::from_str(include_str!("../../../../../packages/protocol-client/conformance/options.json")).unwrap()
    }

    async fn next(conn: &MockConn) -> Json {
        serde_json::from_str(&timeout(WAIT, conn.next_sent()).await.expect("outgoing frame")).unwrap()
    }

    async fn open() -> (MockConn, Arc<Client>) {
        let net = Arc::new(MockNetwork::default());
        let opts = ConnectOptions::new(Target { id: "local".into() }, net.clone(), serde_json::from_value(options()["clientInfo"].clone()).unwrap());
        let connecting = tokio::spawn(connect(opts));
        let conn = timeout(WAIT, net.accept()).await.unwrap();
        let call = next(&conn).await;
        assert_eq!(call["method"], "initialize");
        let mut result = options()["initializeResult"].clone();
        result["serverInstanceId"] = json!("core");
        conn.server_send(&json!({"id":call["id"],"result":result}));
        assert_eq!(next(&conn).await["method"], "initialized");
        (conn, Arc::new(connecting.await.unwrap().unwrap()))
    }

    #[test]
    fn a_setting_that_is_not_written_says_why_in_the_persons_words() {
        let said = |code: &str, message: &str| {
            let data = json!({ "reason": "domainError", "domain": "config", "code": code, "message": message });
            error_text(&ClientError::Rpc(serde_json::from_value(json!({ "code": -32600, "message": "refused", "data": data })).unwrap()))
        };
        let system = "config: Permission denied (os error 13)";
        assert_eq!(said("configFailed", system), system, "no more is known than the system says");
        for (code, words) in NOT_WRITTEN {
            assert_eq!(said(code, system), words);
            for locale in Locale::ALL.into_iter().filter(|locale| *locale != Locale::En) {
                assert_ne!(Strings::new(locale).t(words), words, "{locale:?}");
            }
        }
    }

    /// Runs `request` against the mock core: checks the method and params it sent, answers with `reply` (a result, or
    /// an error when it has `code`), and returns what the call came to, as the dialog sees it.
    async fn exchange(
        conn: &MockConn,
        request: impl Future<Output = Answer> + Send + 'static,
        method: &str,
        params: Json,
        reply: Json,
    ) -> Result<Value, String> {
        let pending = tokio::spawn(request);
        let sent = next(conn).await;
        assert_eq!(sent["method"], method);
        for (key, value) in params.as_object().unwrap() {
            assert_eq!(&sent["params"][key], value, "{method} {key}");
        }
        if reply.get("code").is_some() {
            conn.server_send(&json!({"id":sent["id"],"error":reply}));
        } else {
            conn.server_send(&json!({"id":sent["id"],"result":reply}));
        }
        pending.await.unwrap().map_err(|error| error_text(&error))
    }

    fn status(flow: &str, state: &str, extra: Json) -> Json {
        let mut value = json!({
            "flowId": flow, "provider": "anthropic-oauth", "url": null, "manualUrl": null, "userCode": null, "state": state,
            "completed": state == "complete", "settling": false, "error": null, "manualCodeSupported": false
        });
        for (key, field) in extra.as_object().unwrap() {
            value[key] = field.clone();
        }
        value
    }

    const PAGE: &str = "https://claude.com/cai/oauth/authorize?code=true&redirect_uri=http%3A%2F%2Flocalhost%3A54545%2Fcallback";

    #[tokio::test]
    async fn a_sign_in_begins_follows_its_status_and_completes() {
        let (conn, client) = open().await;
        let mut sign_in = SignIn::new("anthropic-oauth", SignInTarget::First);
        assert_eq!(sign_in.phase, SignInPhase::Starting);
        let begun = exchange(
            &conn,
            begin_sign_in(client.clone(), "anthropic-oauth".into(), SignInTarget::First),
            "account/beginOAuthProviderLogin",
            json!({"providerId":"anthropic-oauth"}),
            status("oauth_a_1", "pending", json!({"url": PAGE, "manualUrl": PAGE, "manualCodeSupported": true})),
        )
        .await;
        sign_in.on_begun(begun);
        let flow = sign_in.flow().unwrap();
        assert_eq!(flow.page_host().as_deref(), Some("claude.com"));
        assert!(flow.shows_paste(), "Anthropic takes the code pasted back");
        assert_eq!(sign_in.pending_flow(), Some("oauth_a_1"));

        // A status that omits the page keeps it while the flow is pending.
        let read = exchange(
            &conn,
            sign_in_status(client.clone(), SignInTarget::First, "oauth_a_1".into()),
            "account/getOAuthProviderLoginStatus",
            json!({"flowId":"oauth_a_1"}),
            status("oauth_a_1", "pending", json!({"manualCodeSupported": true})),
        )
        .await;
        assert!(!sign_in.on_status(read), "nothing the dialog shows changed");
        assert_eq!(sign_in.flow().unwrap().page_url(), Some(PAGE));

        // A failed read says so and the next good one clears it.
        let failed = exchange(
            &conn,
            sign_in_status(client.clone(), SignInTarget::First, "oauth_a_1".into()),
            "account/getOAuthProviderLoginStatus",
            json!({}),
            json!({"code":-32603,"message":"internal"}),
        )
        .await;
        assert!(sign_in.on_status(failed));
        assert!(sign_in.status_failed);

        let done = exchange(
            &conn,
            sign_in_status(client.clone(), SignInTarget::First, "oauth_a_1".into()),
            "account/getOAuthProviderLoginStatus",
            json!({}),
            status("oauth_a_1", "complete", json!({})),
        )
        .await;
        assert!(sign_in.on_status(done));
        assert!(sign_in.completed() && !sign_in.status_failed);
        assert_eq!(sign_in.flow().unwrap().page_url(), None, "a terminal status drops the page");
        assert_eq!(sign_in.pending_flow(), None, "nothing left to poll");
        assert_eq!(sign_in.close(), None, "closing a completed sign-in cancels nothing");
    }

    #[tokio::test]
    async fn a_failed_sign_in_shows_why_and_a_pasted_code_is_checked() {
        let (conn, client) = open().await;
        let mut sign_in = SignIn::new("anthropic-oauth", SignInTarget::AddAccount);
        let begun = exchange(
            &conn,
            begin_sign_in(client.clone(), "anthropic-oauth".into(), SignInTarget::AddAccount),
            "account/beginOAuthProviderLogin",
            json!({"providerId":"anthropic-oauth","options":{"addAccount":true}}),
            status("oauth_a_2", "pending", json!({"url": PAGE, "manualUrl": PAGE, "manualCodeSupported": true})),
        )
        .await;
        sign_in.on_begun(begun);

        sign_in.on_paste_sent();
        let refused = exchange(
            &conn,
            complete_sign_in(client.clone(), "oauth_a_2".into(), "bad#code".into()),
            "account/completeOAuthProviderLogin",
            json!({"flowId":"oauth_a_2","callbackUrl":"bad#code"}),
            json!({"code":-32600,"message":"domainError","data":{"reason":"domainError","domain":"account","message":"Invalid authorization code."}}),
        )
        .await;
        sign_in.on_pasted(refused);
        assert_eq!(sign_in.paste_error.as_deref(), Some("Invalid authorization code."));
        assert!(!sign_in.pasted);
        assert_eq!(sign_in.pending_flow(), Some("oauth_a_2"), "a refused code leaves the flow pending");

        let failed = exchange(
            &conn,
            sign_in_status(client.clone(), SignInTarget::First, "oauth_a_2".into()),
            "account/getOAuthProviderLoginStatus",
            json!({}),
            status("oauth_a_2", "failed", json!({"error":"DEVIN_OAUTH_LOGIN_TIMED_OUT: no callback"})),
        )
        .await;
        sign_in.on_status(failed);
        let failure = flow_failure(sign_in.flow().unwrap()).unwrap();
        assert_eq!(failure.summary, "The Devin sign-in was not finished in time.");
        assert_eq!(failure.detail.as_deref(), Some("DEVIN_OAUTH_LOGIN_TIMED_OUT: no callback"));
        assert!(!sign_in.on_status(Ok(status("oauth_a_2", "complete", json!({})))), "an ended flow takes no later status");
    }

    #[tokio::test]
    async fn closing_a_pending_sign_in_cancels_its_flow() {
        let (conn, client) = open().await;
        let mut sign_in = SignIn::new("openai-oauth", SignInTarget::Account("acct-2".into()));
        let begun = exchange(
            &conn,
            begin_sign_in(client.clone(), "openai-oauth".into(), SignInTarget::Account("acct-2".into())),
            "account/beginOAuthProviderLogin",
            json!({"providerId":"openai-oauth","options":{"accountId":"acct-2"}}),
            status("oauth_b_1", "pending", json!({"provider":"openai-oauth","url":"https://auth.openai.com/codex/device","userCode":"EBF6-E8KI8"})),
        )
        .await;
        sign_in.on_begun(begun);
        assert_eq!(sign_in.flow().unwrap().code_to_enter(), Some("EBF6-E8KI8"));
        assert!(!sign_in.flow().unwrap().shows_paste(), "a device code is typed on the provider's page, not pasted here");
        let flow = sign_in.close().expect("a pending flow is cancelled on close");
        let cancelled = exchange(
            &conn,
            cancel_sign_in(client.clone(), sign_in.target.clone(), flow),
            "account/cancelOAuthProviderLogin",
            json!({"flowId":"oauth_b_1"}),
            status("oauth_b_1", "cancelled", json!({"provider":"openai-oauth"})),
        )
        .await;
        sign_in.on_status(cancelled);
        assert_eq!(sign_in.flow().unwrap().state, FlowState::Cancelled);
        assert_eq!(flow_failure(sign_in.flow().unwrap()), None, "a cancellation the person asked for needs no explanation");
    }

    #[tokio::test]
    async fn an_mcp_server_signs_in_by_its_own_calls() {
        let (conn, client) = open().await;
        let mut sign_in = SignIn::new("linear", SignInTarget::McpServer);
        let record = |state: &str, extra: Json| {
            let mut value = json!({ "flowId": "mcp_oauth_1", "state": state });
            value.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            value
        };
        let begun = exchange(
            &conn,
            begin_sign_in(client.clone(), "linear".into(), SignInTarget::McpServer),
            "mcp/beginMcpOAuthLogin",
            json!({"name":"linear"}),
            record("pending", json!({"url":"https://mcp.linear.app/authorize?state=1"})),
        )
        .await;
        sign_in.on_begun(begun);
        assert_eq!(sign_in.flow().unwrap().page_host().as_deref(), Some("mcp.linear.app"));
        assert_eq!(sign_in.close().as_deref(), Some("mcp_oauth_1"), "nobody signed in yet, so closing takes it back");

        let read = |answer| {
            exchange(
                &conn,
                sign_in_status(client.clone(), SignInTarget::McpServer, "mcp_oauth_1".into()),
                "mcp/getMcpOAuthLoginStatus",
                json!({"flowId":"mcp_oauth_1"}),
                answer,
            )
        };
        let connecting = read(record("pending", json!({"step":"connecting"}))).await;
        assert!(sign_in.on_status(connecting));
        assert_eq!(sign_in.close(), None, "the browser came back: the core finishes it");
        let failed = read(record("failed", json!({"error":"MCP OAuth sign-in timed out","errorCode":"MCP_LOGIN_TIMED_OUT"}))).await;
        sign_in.on_status(failed);
        assert_eq!(flow_failure(sign_in.flow().unwrap()).unwrap().detail.as_deref(), Some("Sign-in timed out. Try again."));

        exchange(
            &conn,
            cancel_sign_in(client.clone(), SignInTarget::McpServer, "mcp_oauth_2".into()),
            "mcp/cancelMcpOAuthLogin",
            json!({"flowId":"mcp_oauth_2"}),
            record("cancelled", json!({})),
        )
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn an_expired_or_refused_sign_in_says_what_to_do() {
        let (conn, client) = open().await;
        let mut refused = SignIn::new("nope-oauth", SignInTarget::First);
        let answer = exchange(
            &conn,
            begin_sign_in(client.clone(), "nope-oauth".into(), SignInTarget::First),
            "account/beginOAuthProviderLogin",
            json!({"providerId":"nope-oauth"}),
            json!({"code":-32600,"message":"domainError","data":{"reason":"domainError","domain":"account","message":"Unknown OAuth provider."}}),
        )
        .await;
        refused.on_begun(answer);
        assert_eq!(refused.phase, SignInPhase::Failed("Unknown OAuth provider.".into()));
        assert_eq!(refused.close(), None);

        let mut expired = SignIn::new("anthropic-oauth", SignInTarget::First);
        expired.on_begun(Ok(status("oauth_c_1", "pending", json!({"url": PAGE}))));
        expired.on_status(Ok(status("oauth_c_1", "expired", json!({"error":"The authorization request expired."}))));
        let failure = flow_failure(expired.flow().unwrap()).unwrap();
        assert_eq!(failure.summary, "This sign-in expired before it was finished.");
        assert_eq!(failure.recovery, Some("Close this dialog and sign in again."));
    }
}
