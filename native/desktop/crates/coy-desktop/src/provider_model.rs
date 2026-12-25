//! The Providers panel's model without a window: the provider rows of the `providerSetup` section, the account
//! rosters of the `providerAccounts` section, a sign-in flow's status record and the custom provider form
//! (provider-panel.tsx, ProviderAccountsList.tsx, oauth-login-flow.tsx, oauth-failure-copy.ts,
//! custom-provider-section.tsx).

use std::collections::HashMap;

use serde_json::{Value, json};

use crate::strings::facts_of;

// ECMAScript includes the BOM in whitespace, but not NEXT LINE.
fn whitespace(c: char) -> bool {
    c == '\u{feff}' || (c.is_whitespace() && c != '\u{85}')
}

fn trim(text: &str) -> &str {
    text.trim_matches(whitespace)
}

fn text(value: &Value) -> Option<&str> {
    value.as_str().filter(|s| !s.is_empty())
}

fn string(value: &Value) -> String {
    text(value).unwrap_or_default().to_owned()
}

fn rows(value: &Value) -> impl Iterator<Item = (&str, &Value)> {
    value.as_array().into_iter().flatten().filter_map(|row| Some((text(&row["id"])?, row)))
}

/// A status pill's tone (`settingsStatus`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// Ready or connected.
    Positive,
    /// In progress or needing attention.
    Warning,
    /// Failed or blocked.
    Danger,
    /// Inactive or unclassified.
    Neutral,
}

/// A status pill with its catalog key and tone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    /// The normalized label, before translation.
    pub label: String,
    /// The pill's color category.
    pub tone: Tone,
}

/// Normalize separators and capitalization, then apply Mixdog's ordered substring tests.
pub fn settings_status(raw: &str) -> Status {
    let mut separated = false;
    let mut cleaned = String::new();
    for c in raw.chars() {
        if c == '_' || c == '-' {
            if !separated {
                cleaned.push(' ');
            }
            separated = true;
        } else {
            cleaned.push(c);
            separated = false;
        }
    }
    let mut chars = trim(&cleaned).chars();
    let label: String = match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => "Unknown".into(),
    };
    let lower = label.to_lowercase();
    let contains = |words: &[&str]| words.iter().any(|word| lower.contains(word));
    let tone = if contains(&["failed", "error", "invalid", "missing", "rejected", "expired", "reauth required"]) {
        Tone::Danger
    } else if contains(&["pending", "installing", "checking", "starting", "connecting", "updating", "running update"]) {
        Tone::Warning
    } else if contains(&["not connected", "disabled", "off", "stopped", "unknown", "idle"]) {
        Tone::Neutral
    } else if lower == "set" || contains(&["connected", "enabled", "ready", "detected", "complete", "installed", "running", "active", "on", "saved"]) {
        Tone::Positive
    } else {
        Tone::Neutral
    };
    Status { label, tone }
}

/// A localized message with optional details, or the provider's own sanitized text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Notice {
    /// A message from the catalog.
    Worded {
        /// The exact English catalog key.
        key: &'static str,
        /// Values for the named placeholders.
        args: Vec<(&'static str, String)>,
        /// The original message behind the summary.
        detail: Option<String>,
    },
    /// Provider text that has no catalog key.
    Raw(String),
}

fn worded(key: &'static str) -> Notice {
    Notice::Worded { key, args: Vec::new(), detail: None }
}

fn with_arg(key: &'static str, name: &'static str, value: impl ToString) -> Notice {
    Notice::Worded { key, args: Vec::from([(name, value.to_string())]), detail: None }
}

fn with_detail(mut notice: Notice, raw: &str) -> Notice {
    if let Notice::Worded { detail, .. } = &mut notice
        && !raw.is_empty()
    {
        *detail = Some(raw.to_owned());
    }
    notice
}

/// The keyring problem reported by `setup.keychain`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeychainIssue {
    /// The core's keyring state.
    pub state: String,
    /// The explanation supplied by the core.
    pub message: String,
    /// The affected private file, if any.
    pub path: Option<String>,
}

impl KeychainIssue {
    /// Whether Mixdog offered to unlock the keyring.
    pub fn can_unlock(&self) -> bool {
        ["locked", "error", "unreachable"].contains(&self.state.as_str())
    }
}

/// The provider as a person reads it: the name of a row the core lists it in.
pub use coy_presentation::models::provider_label;

/// An OAuth provider row from `setup.oauth`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OAuthProvider {
    /// The provider id.
    pub id: String,
    /// The provider name, label or id, in that order.
    pub name: String,
    /// Whether the provider has authenticated.
    pub authenticated: bool,
    /// Whether another sign-in is required.
    pub reauth_required: bool,
    /// Whether the wizard considers this login usable.
    pub connected: bool,
    /// The wizard's status key, independent of the explicit usability flag.
    pub status_key: &'static str,
}

impl OAuthProvider {
    fn from_row(id: &str, row: &Value) -> Self {
        let authenticated = row["authenticated"] == true;
        let reauth_required = row["reauthRequired"] == true;
        let connected = row["usable"].as_bool().unwrap_or(authenticated && !reauth_required);
        let status_key = if reauth_required {
            "Reauth required"
        } else if authenticated {
            "Connected"
        } else {
            "Not connected"
        };
        Self { id: id.into(), name: provider_label(id, row), authenticated, reauth_required, connected, status_key }
    }
}

/// Where an API-key row's key comes from (`credentialNote`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CredentialNote {
    /// `Stored in a private file`.
    PrivateFile,
    /// `From an environment variable`, followed by the variable name when known.
    Environment {
        /// The name of the variable, not its value.
        name: Option<String>,
    },
}

/// A built-in API-key provider from `setup.api`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiProvider {
    /// The provider id.
    pub id: String,
    /// The provider name, label or id.
    pub name: String,
    /// Whether the provider has authenticated.
    pub authenticated: bool,
    /// The panel's status, accounting for pending secrets.
    pub status: Status,
    /// The secondary text describing the effective key's source.
    pub note: Option<CredentialNote>,
    /// The HTTPS page for obtaining or managing keys.
    pub key_page: Option<String>,
    /// Whether the row offers Forget.
    pub can_forget: bool,
    /// Whether this row needs the Vertex AI form.
    pub vertex: bool,
    /// Raw wizard guidance for an unauthenticated provider.
    pub detail: Option<String>,
}

fn api_status(row: &Value, authenticated: bool, pending: bool) -> &str {
    if pending && !authenticated {
        return "Checking…";
    }
    let status = text(&row["status"]);
    if row["reauthRequired"] == true {
        return status.unwrap_or("Reauth required");
    }
    if authenticated && status.is_none_or(|s| ["valid", "set", "access only"].iter().any(|word| s.eq_ignore_ascii_case(word))) {
        return "Connected";
    }
    status.unwrap_or("Not connected")
}

impl ApiProvider {
    fn from_row(id: &str, row: &Value, pending: bool) -> Self {
        let authenticated = row["authenticated"] == true;
        let note = match text(&row["credentialSource"]) {
            Some("private-file") => Some(CredentialNote::PrivateFile),
            Some("environment") => Some(CredentialNote::Environment { name: text(&row["envName"]).map(str::to_owned) }),
            _ => None,
        };
        let detail = if authenticated { None } else { text(&row["detail"]).or_else(|| text(&row["status"])).map(str::to_owned) };
        Self {
            id: id.into(),
            name: provider_label(id, row),
            authenticated,
            status: settings_status(api_status(row, authenticated, pending)),
            note,
            key_page: text(&row["url"]).filter(|url| url.starts_with("https://")).map(str::to_owned),
            can_forget: row["stored"] == true || (row["env"] != true && authenticated) || (row["authMode"] == "adc" && row["enabled"] == true),
            vertex: id == "vertex-ai",
            detail,
        }
    }
}

/// A custom provider from `setup.api`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomProvider {
    /// The provider id.
    pub id: String,
    /// The provider name, label or id.
    pub name: String,
    /// The API format's stored value.
    pub protocol: String,
    /// The configured endpoint.
    pub base_url: String,
    /// The number of model rows with ids.
    pub models: usize,
    /// The status derived from configuration, enablement and authentication, in that order.
    pub status: Status,
    /// The core's explanation of an invalid configuration.
    pub config_error: Option<String>,
}

impl CustomProvider {
    fn from_row(id: &str, row: &Value) -> Self {
        let config_error = text(&row["configError"]).map(str::to_owned);
        let status = if config_error.is_some() {
            "Failed"
        } else if row["enabled"] == false {
            "Disabled"
        } else if row["authenticated"] == false {
            "No API key"
        } else {
            "Connected"
        };
        Self {
            id: id.into(),
            name: provider_label(id, row),
            protocol: string(&row["protocol"]),
            base_url: string(&row["baseURL"]),
            models: rows(&row["models"]).count(),
            status: settings_status(status),
            config_error,
        }
    }
}

/// The three provider groups shown by the panel, in page order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderPage {
    /// Whether the client manages the providers.
    pub managed_by_client: bool,
    /// Whether credential checks are still running.
    pub pending_secrets: bool,
    /// A keyring problem with a message to show.
    pub keychain: Option<KeychainIssue>,
    /// Sign-in providers in setup order.
    pub oauth: Vec<OAuthProvider>,
    /// Built-in key providers in setup order.
    pub api: Vec<ApiProvider>,
    /// Custom providers in setup order.
    pub custom: Vec<CustomProvider>,
}

impl ProviderPage {
    /// Read an object from `providerSetup`, skipping rows without ids. A missing section has no page yet.
    pub fn from_setup(setup: &Value) -> Option<ProviderPage> {
        setup.as_object()?;
        let pending_secrets = setup["pendingSecrets"] == true;
        let issue = &setup["keychain"];
        let keychain = text(&issue["message"]).map(|message| KeychainIssue {
            state: string(&issue["state"]),
            message: message.into(),
            path: text(&issue["path"]).map(str::to_owned),
        });
        let oauth = rows(&setup["oauth"]).map(|(id, row)| OAuthProvider::from_row(id, row)).collect();
        let mut api = Vec::new();
        let mut custom = Vec::new();
        for (id, row) in rows(&setup["api"]) {
            if row["custom"] == true {
                custom.push(CustomProvider::from_row(id, row));
            } else {
                api.push(ApiProvider::from_row(id, row, pending_secrets));
            }
        }
        Some(Self { managed_by_client: setup["managedByClient"] == true, pending_secrets, keychain, oauth, api, custom })
    }

    /// The providers whose models a task can run on, with the number of rows a custom one has.
    pub fn connected(&self) -> Vec<(String, usize)> {
        let signed_in = self.oauth.iter().filter(|row| row.connected).map(|row| (row.id.clone(), 0));
        let keyed = self.api.iter().filter(|row| row.authenticated).map(|row| (row.id.clone(), 0));
        signed_in.chain(keyed).chain(self.custom.iter().map(|row| (row.id.clone(), row.models))).collect()
    }

    /// Every provider's name by its id.
    pub fn names(&self) -> HashMap<String, String> {
        let signed_in = self.oauth.iter().map(|row| (&row.id, &row.name));
        let keyed = self.api.iter().map(|row| (&row.id, &row.name));
        let custom = self.custom.iter().map(|row| (&row.id, &row.name));
        signed_in.chain(keyed).chain(custom).map(|(id, name)| (id.clone(), name.clone())).collect()
    }
}

/// The scope of a provider's usage limit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AccountLimit {
    /// All models on this account.
    Account,
    /// Only the listed model families.
    Model(Vec<String>),
}

/// A status pill after an account's name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pill {
    /// The catalog key.
    pub key: &'static str,
    /// The value for `{{name}}`, if needed.
    pub name: Option<String>,
    /// The pill's color category.
    pub tone: Tone,
}

/// One account in a provider's roster.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    /// The account id within the provider.
    pub id: String,
    /// The account label or its id.
    pub label: String,
    /// Whether this account has authenticated.
    pub authenticated: bool,
    /// Whether another sign-in is required.
    pub reauth_required: bool,
    /// The account email, if supplied.
    pub email: Option<String>,
    /// The provider's identity description.
    pub identity: Option<String>,
    /// The name of the subscription plan.
    pub plan: Option<String>,
    /// Whether the user's usage cap stopped this account.
    pub cap_reached: bool,
    /// A limit imposed by the provider.
    pub limit: Option<AccountLimit>,
}

impl Account {
    fn from_row(id: &str, row: &Value) -> Self {
        let limit = &row["limit"];
        let limit = match text(&limit["scope"]) {
            Some("account") => Some(AccountLimit::Account),
            Some("model") => limit["families"].as_array().map(|items| AccountLimit::Model(items.iter().filter_map(text).map(str::to_owned).collect())),
            _ => None,
        };
        Self {
            id: id.into(),
            label: text(&row["label"]).unwrap_or(id).into(),
            authenticated: row["authenticated"] == true,
            reauth_required: row["reauthRequired"] == true,
            email: text(&row["email"]).map(str::to_owned),
            identity: text(&row["identity"]).map(str::to_owned),
            plan: text(&row["plan"]).map(str::to_owned),
            cap_reached: row["capReached"] == true,
            limit,
        }
    }

    /// The identity and the plan, without what the label says. Email takes precedence over identity.
    pub fn meta(&self) -> Vec<&str> {
        let identity = self.email.as_deref().filter(|s| !s.is_empty()).or(self.identity.as_deref());
        // The core sets an account's organization behind its id.
        let identity = identity.into_iter().flat_map(facts_of).filter(|s| *s != self.label);
        identity.chain(self.plan.as_deref()).filter(|s| !s.is_empty()).collect()
    }

    /// Show selection first, then at most one of reauthentication, usage cap or provider limit.
    pub fn pills(&self, selected: bool) -> Vec<Pill> {
        let mut pills = Vec::new();
        if selected {
            pills.push(Pill { key: "In use", name: None, tone: Tone::Positive });
        }
        if self.reauth_required {
            pills.push(Pill { key: "Reauth required", name: None, tone: Tone::Danger });
        } else if self.cap_reached {
            pills.push(Pill { key: "Usage cap reached", name: None, tone: Tone::Warning });
        } else if let Some(limit) = &self.limit {
            let (key, name) = match limit {
                AccountLimit::Account => ("Limit reached", None),
                AccountLimit::Model(families) => ("{{name}} limit", Some(families.join(", "))),
            };
            pills.push(Pill { key, name, tone: Tone::Danger });
        }
        pills
    }
}

/// A provider's roster from `providerAccounts`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountPool {
    /// The provider id.
    pub provider: String,
    /// The id selected by the core, if any.
    pub selected_id: Option<String>,
    /// The accounts in roster order.
    pub accounts: Vec<Account>,
}

impl AccountPool {
    /// Require an accounts array and skip entries without an id.
    pub fn from_section(value: &Value) -> Option<AccountPool> {
        value["accounts"].as_array()?;
        Some(Self {
            provider: string(&value["provider"]),
            selected_id: text(&value["selectedId"]).map(str::to_owned),
            accounts: rows(&value["accounts"]).map(|(id, row)| Account::from_row(id, row)).collect(),
        })
    }

    /// Whether the given account id is selected.
    pub fn is_selected(&self, account: &str) -> bool {
        self.selected_id.as_deref() == Some(account)
    }
}

/// A sign-in flow's state in the core.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlowState {
    /// Waiting for sign-in.
    Pending,
    /// Sign-in succeeded.
    Complete,
    /// Sign-in failed.
    Failed,
    /// Sign-in was cancelled or superseded.
    Cancelled,
    /// Time ran out before sign-in completed.
    Expired,
}

impl FlowState {
    /// Read an exact state word from a status record.
    pub fn parse(text: &str) -> Option<FlowState> {
        match text {
            "pending" => Some(Self::Pending),
            "complete" => Some(Self::Complete),
            "failed" => Some(Self::Failed),
            "cancelled" => Some(Self::Cancelled),
            "expired" => Some(Self::Expired),
            _ => None,
        }
    }

    /// Whether the flow no longer accepts updates.
    pub fn terminal(self) -> bool {
        self != Self::Pending
    }

    /// The dialog's pill for the state word.
    pub fn status(self) -> Status {
        settings_status(match self {
            Self::Pending => "pending",
            Self::Complete => "complete",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
            Self::Expired => "expired",
        })
    }
}

/// A sign-in flow as the dialog shows it, read from the core's status record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Flow {
    /// The id used to match incoming updates.
    pub flow_id: String,
    /// The provider id.
    pub provider: String,
    /// The current sign-in state.
    pub state: FlowState,
    /// The browser sign-in URL.
    pub url: Option<String>,
    /// The preferred URL for manual sign-in.
    pub manual_url: Option<String>,
    /// The device code to enter in the browser.
    pub user_code: Option<String>,
    /// Whether the sign-in finishes without the person: an MCP server's does once the browser has come back.
    pub settling: bool,
    /// Whether the core accepts a pasted code or redirect.
    pub manual_code_supported: bool,
    /// The diagnostic from the core, if any, or its catalog key when an MCP server's sign-in gives a code.
    pub error: Option<String>,
}

impl Flow {
    /// Require a nonempty flow id and a recognized state. Empty optional strings count as absent.
    pub fn from_status(status: &Value) -> Option<Flow> {
        Some(Self {
            flow_id: text(&status["flowId"])?.into(),
            provider: string(&status["provider"]),
            state: FlowState::parse(text(&status["state"])?)?,
            url: text(&status["url"]).map(str::to_owned),
            manual_url: text(&status["manualUrl"]).map(str::to_owned),
            user_code: text(&status["userCode"]).map(str::to_owned),
            settling: status["settling"] == true || matches!(text(&status["step"]), Some("connecting" | "tools")),
            manual_code_supported: status["manualCodeSupported"] == true,
            error: text(&status["errorCode"]).and_then(crate::mcp::code_key).or(text(&status["error"])).map(str::to_owned),
        })
    }

    /// Adopt updates only for this pending flow. Keep omitted page fields until the flow ends.
    pub fn merged(&self, next: &Flow) -> Flow {
        if self.state.terminal() || self.flow_id != next.flow_id {
            return self.clone();
        }
        let sticky = |current: &Option<String>, update: &Option<String>| {
            if next.state.terminal() { None } else { update.as_ref().or(current.as_ref()).cloned() }
        };
        Self {
            url: sticky(&self.url, &next.url),
            manual_url: sticky(&self.manual_url, &next.manual_url),
            user_code: sticky(&self.user_code, &next.user_code),
            ..next.clone()
        }
    }

    /// Prefer the manual sign-in page and hide both pages while settling.
    pub fn page_url(&self) -> Option<&str> {
        if self.settling { None } else { self.manual_url.as_deref().or(self.url.as_deref()) }
    }

    /// The page's host with its port, falling back to the complete text if there is no host.
    pub fn page_host(&self) -> Option<String> {
        let page = self.page_url()?;
        Some(url_parts(page).map_or_else(|| page.to_owned(), |(_, authority, _)| authority.to_ascii_lowercase()))
    }

    /// The device code to enter on the sign-in page, while not complete.
    pub fn code_to_enter(&self) -> Option<&str> {
        if self.state == FlowState::Complete { None } else { self.user_code.as_deref() }
    }

    /// Whether the dialog should offer the paste field now.
    pub fn shows_paste(&self) -> bool {
        self.state == FlowState::Pending && !self.settling && self.manual_code_supported && manual_code_flow(&self.provider)
    }
}

/// Providers that accept manual sign-in codes with this window's own core.
pub fn manual_code_flow(provider: &str) -> bool {
    ["anthropic-oauth", "mimo-oauth", "command-code-oauth", "acp-antigravity"].contains(&provider)
}

/// The paste field's title and placeholder catalog keys.
pub fn paste_labels(provider: &str) -> (&'static str, &'static str) {
    if provider == "anthropic-oauth" {
        ("Anthropic authorization code", "Authorization code or code#state")
    } else {
        ("Sign-in redirect URL or code", "Paste the final redirect URL or code")
    }
}

/// The dialog's explanation of an unsuccessful sign-in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlowFailure {
    /// The cause's catalog key.
    pub summary: &'static str,
    /// The recovery instructions' catalog key, if known.
    pub recovery: Option<&'static str>,
    /// The original error for the details view.
    pub detail: Option<String>,
}

/// Explain an expired or failed flow, or a cancellation that supplied a reason.
pub fn flow_failure(flow: &Flow) -> Option<FlowFailure> {
    let detail = flow.error.as_deref().filter(|s| !s.is_empty());
    let (summary, recovery) = match flow.state {
        FlowState::Pending | FlowState::Complete => return None,
        FlowState::Cancelled if detail.is_none() => return None,
        FlowState::Expired => ("This sign-in expired before it was finished.", Some("Close this dialog and sign in again.")),
        FlowState::Failed | FlowState::Cancelled => match detail.and_then(localize_oauth_failure) {
            Some((cause, remedy)) => (cause, Some(remedy)),
            None => ("Sign-in didn't finish.", None),
        },
    };
    Some(FlowFailure { summary, recovery, detail: detail.map(str::to_owned) })
}

// JavaScript word boundaries use ASCII letters, digits and underscore.
fn word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn oauth_code(part: &str) -> Option<&str> {
    let token = part.strip_suffix(':')?.rsplit(|c| !word(c)).next()?;
    let (provider, code) = token.split_once("_OAUTH_")?;
    let upper_digit = |b: u8| b.is_ascii_uppercase() || b.is_ascii_digit();
    (provider.starts_with(|c: char| c.is_ascii_uppercase())
        && provider.bytes().all(upper_digit)
        && !code.is_empty()
        && code.bytes().all(|b| upper_digit(b) || b == b'_'))
    .then_some(token)
}

/// Look up the first syntactically valid OAuth failure code, even if a later code is better known.
pub fn localize_oauth_failure(text: &str) -> Option<(&'static str, &'static str)> {
    Some(match text.split_inclusive(':').find_map(oauth_code)? {
        "DEVIN_OAUTH_CALLBACK_PORT_IN_USE" => {
            ("Another program is using the local port Devin sign-in needs.", "Close that program or any other Devin sign-in in progress, then try again.")
        }
        "DEVIN_OAUTH_CALLBACK_SERVER_FAILED" => {
            ("The local callback server for the Devin sign-in failed.", "Start the sign-in again. If it keeps failing, try again later.")
        }
        "DEVIN_OAUTH_LOGIN_TIMED_OUT" => {
            ("The Devin sign-in was not finished in time.", "Start the sign-in again and finish it in the browser within five minutes.")
        }
        "DEVIN_OAUTH_AUTHORIZATION_DENIED" => ("Devin did not authorize this sign-in.", "Start the sign-in again and approve the request in the browser."),
        "DEVIN_OAUTH_STATE_MISMATCH" => (
            "The pasted address belongs to a different Devin sign-in.",
            "Paste the address from the sign-in page this dialog opened, or start the sign-in again.",
        ),
        "DEVIN_OAUTH_CODE_REQUIRED" => ("The pasted address has no authorization code.", "Paste the full address you were redirected to after signing in."),
        "DEVIN_OAUTH_TOKEN_EXCHANGE_FAILED" => ("Devin could not complete the sign-in.", "Start the sign-in again. If it keeps failing, try again later."),
        _ => return None,
    })
}

fn line_break(c: char) -> bool {
    ['\n', '\r', '\u{2028}', '\u{2029}'].contains(&c)
}

/// Summarize already sanitized diagnostics, leaving agent output and long lines for the details view.
pub fn failure_reason_summary(raw: &str) -> String {
    const ENDED: &str = "the agent process ended";
    let first = raw.split(line_break).next().unwrap_or_default();
    for (start, _) in first.to_ascii_lowercase().match_indices(ENDED) {
        let end = start + ENDED.len();
        if !raw[..start].ends_with(word)
            && let Some(rest) = raw[end..].strip_prefix(':').and_then(|s| s.strip_prefix(whitespace))
            && !rest.is_empty()
        {
            return trim(&raw[..end]).into();
        }
    }
    let line = raw.split('\n').map(trim).find(|s| !s.is_empty()).unwrap_or(raw);
    if line.chars().nth(180).is_none() {
        return line.into();
    }
    let prefix: String = line.chars().take(179).collect();
    let mut summary = prefix.trim_end_matches(whitespace).to_owned();
    summary.push('…');
    summary
}

/// The API format a custom provider speaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Protocol {
    /// OpenAI Chat Completions.
    #[default]
    OpenAiChat,
    /// OpenAI Responses.
    OpenAiResponses,
    /// Anthropic Messages.
    Anthropic,
}

impl Protocol {
    /// All formats in the form's menu order.
    pub const ALL: [Protocol; 3] = [Self::OpenAiChat, Self::OpenAiResponses, Self::Anthropic];

    /// The stored protocol identifier.
    pub fn value(self) -> &'static str {
        match self {
            Self::OpenAiChat => "openai-chat",
            Self::OpenAiResponses => "openai-responses",
            Self::Anthropic => "anthropic",
        }
    }

    /// The product name, never translated.
    pub fn label(self) -> &'static str {
        match self {
            Self::OpenAiChat => "OpenAI Chat Completions",
            Self::OpenAiResponses => "OpenAI Responses",
            Self::Anthropic => "Anthropic Messages",
        }
    }

    /// Recognize a stored protocol identifier.
    pub fn from_value(value: &str) -> Option<Protocol> {
        Self::ALL.into_iter().find(|protocol| protocol.value() == value)
    }
}

/// The product name for a known protocol, otherwise the original value.
pub fn protocol_label(value: &str) -> String {
    Protocol::from_value(value).map(Protocol::label).unwrap_or(value).into()
}

/// Maximum number of characters in a trimmed display name.
pub const CUSTOM_NAME_MAX: usize = 200;

/// The desktop form for adding a provider with one key or no authentication.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CustomDraft {
    /// The display name as typed.
    pub name: String,
    /// The selected API format.
    pub protocol: Protocol,
    /// The endpoint as typed.
    pub base_url: String,
    /// Whether to use the provider without authentication.
    pub keyless: bool,
    /// The key as typed, including any surrounding spaces.
    pub api_key: String,
    /// Manually listed model ids in order.
    pub models: Vec<String>,
    /// The model id typed but not yet added.
    pub model_draft: String,
}

// Parse explicit scheme://host[:port] URLs, not arbitrary browser navigation input.
// Keep brackets around IPv6 hosts and never mistake user information for the host.
fn url_parts(url: &str) -> Option<(&str, &str, &str)> {
    let (scheme, rest) = url.split_once("://")?;
    if !scheme.starts_with(|c: char| c.is_ascii_alphabetic()) || !scheme.chars().all(|c| c.is_ascii_alphanumeric() || ['+', '-', '.'].contains(&c)) {
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next()?;
    if authority.contains('\\') || authority.contains(char::is_control) {
        return None;
    }
    let host_port = authority.rsplit('@').next()?;
    let (host, suffix) = if host_port.starts_with('[') {
        let (addr, suffix) = host_port.split_once(']')?;
        addr.strip_prefix('[')?.parse::<std::net::Ipv6Addr>().ok()?;
        host_port.split_at(host_port.len() - suffix.len())
    } else {
        let host = host_port.split(':').next()?;
        if host.is_empty() || host.contains(whitespace) || host.contains(['[', ']', '<', '>', '^', '|', '%']) {
            return None;
        }
        host_port.split_at(host.len())
    };
    if !suffix.is_empty() {
        let port = suffix.strip_prefix(':')?;
        if !port.bytes().all(|b| b.is_ascii_digit()) || port.parse::<u16>().is_err() {
            return None;
        }
    }
    Some((scheme, host_port, host))
}

fn valid_base_url(url: &str) -> bool {
    let Some((scheme, _, host)) = url_parts(url) else { return false };
    scheme.eq_ignore_ascii_case("https")
        || (scheme.eq_ignore_ascii_case("http") && (host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1" || host == "[::1]"))
}

// Struct serialization fixes the renderer's field order before conversion to Value.
// Value itself retains that order only when serde_json has preserve_order enabled.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct CustomInput<'a> {
    schema_version: u8,
    name: &'a str,
    protocol: &'static str,
    #[serde(rename = "baseURL")]
    base_url: &'a str,
    auth: &'static str,
    model_overrides: ManualModels<'a>,
    #[serde(skip_serializing_if = "Option::is_none")]
    api_key: Option<&'a str>,
}

struct ManualModels<'a> {
    listed: &'a [String],
    draft: &'a str,
}

impl serde::Serialize for ManualModels<'_> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let draft = (!self.draft.is_empty()).then_some(self.draft);
        let mut seen = std::collections::HashSet::new();
        let ids = self.listed.iter().map(String::as_str).chain(draft).filter(|id| seen.insert(*id));
        let manual = json!({"manual": true});
        serializer.collect_map(ids.map(|id| (id, &manual)))
    }
}

impl CustomDraft {
    /// Return a required-name or length notice for an invalid display name.
    pub fn name_error(&self) -> Option<Notice> {
        let name = trim(&self.name);
        if name.is_empty() {
            Some(worded("Enter a display name."))
        } else if name.chars().nth(CUSTOM_NAME_MAX).is_some() {
            Some(with_arg("The display name must be at most {{max}} characters.", "max", CUSTOM_NAME_MAX))
        } else {
            None
        }
    }

    /// Whether saving requires a key that has not yet been typed.
    pub fn needs_key(&self) -> bool {
        !self.keyless && trim(&self.api_key).is_empty()
    }

    /// The test button is enabled as soon as the Base URL is nonblank.
    pub fn connection_ready(&self) -> bool {
        !trim(&self.base_url).is_empty()
    }

    /// Build the version 2 input for testing or saving. Only HTTPS and loopback HTTP are accepted.
    pub fn input(&self) -> Result<Value, Notice> {
        let input = self.ordered_input();
        if !valid_base_url(input.base_url) {
            return Err(worded("Base URL must use HTTPS (HTTP is allowed only for localhost)."));
        }
        serde_json::to_value(input).map_err(|error| failure_notice(&error.to_string()))
    }

    fn ordered_input(&self) -> CustomInput<'_> {
        CustomInput {
            schema_version: 2,
            name: trim(&self.name),
            protocol: self.protocol.value(),
            base_url: trim(&self.base_url),
            auth: if self.keyless { "none" } else { "key" },
            model_overrides: ManualModels { listed: &self.models, draft: trim(&self.model_draft) },
            api_key: (!self.keyless && !self.needs_key()).then_some(&self.api_key),
        }
    }
}

/// Model ids in discovery order, skipping rows without ids.
pub fn discovered_models(found: &Value) -> Vec<String> {
    rows(&found["models"]).map(|(id, _)| id.into()).collect()
}

/// Prefer the explicit discovery error, even when manual rows survived. Otherwise report an empty list.
pub fn discovery_error(found: &Value) -> Option<Value> {
    if found["error"].is_object() {
        Some(found["error"].clone())
    } else if rows(&found["models"]).next().is_none() {
        Some(json!({"kind": "empty"}))
    } else {
        None
    }
}

fn server_failure(error: &Value) -> bool {
    error["kind"] == "request" && error["status"].as_f64().is_some_and(|n| n >= 500.0)
}

/// Explain discovery failures using the core's error kind before trying to recognize the message.
pub fn discovery_failure(error: &Value) -> Notice {
    let status = || error["status"].as_f64().map_or_else(|| string(&error["status"]), |n| n.to_string());
    match text(&error["kind"]) {
        Some("unavailable") => with_arg(
            "The model list could not be loaded (HTTP {{status}}). Check the URL or add model IDs manually; \
             a model request is needed to verify the connection.",
            "status",
            status(),
        ),
        Some("authentication") => worded("Model discovery was refused (authentication or access error). Check the API key and its access permissions."),
        Some("empty") => worded("Automatic discovery returned no models. Add model IDs manually."),
        Some("timeout") => worded("The service did not return its model list in time. Retry later, or add model IDs manually."),
        _ if server_failure(error) => {
            with_arg("The service failed to return its model list (HTTP {{status}}). Retry later, or add model IDs manually.", "status", status())
        }
        _ => {
            let raw = text(&error["message"]).unwrap_or_default();
            let notice = friendly_message(raw).unwrap_or_else(|| worded("Model discovery failed. Check your connection and retry."));
            with_detail(notice, raw)
        }
    }
}

/// Whether a discovery failure should open manual model entry.
pub fn needs_manual_entry(error: &Value) -> bool {
    ["unavailable", "empty", "timeout"].contains(&text(&error["kind"]).unwrap_or_default()) || server_failure(error)
}

/// The result of `testCustomProvider`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TestOutcome {
    /// The connection worked.
    Connected {
        /// The number of the pooled key that served the request, if reported.
        key_number: Option<u64>,
    },
    /// The test stopped during model discovery.
    Discovery {
        /// The reason and guidance for the user.
        notice: Notice,
        /// Whether to open manual model entry.
        manual_entry: bool,
    },
    /// The connection test failed outside discovery.
    Failed,
}

/// Interpret the core's answer, distinguishing discovery failures from failed test requests.
pub fn test_outcome(result: &Value) -> TestOutcome {
    if result["ok"] == true {
        TestOutcome::Connected { key_number: result["key"]["number"].as_u64().filter(|n| *n != 0) }
    } else if result["phase"] == "discovery" {
        let error = &result["error"];
        TestOutcome::Discovery { notice: discovery_failure(error), manual_entry: needs_manual_entry(error) }
    } else {
        TestOutcome::Failed
    }
}

impl TestOutcome {
    /// The success or failure message to show under the form.
    pub fn notice(&self) -> Notice {
        match self {
            Self::Connected { key_number: Some(number) } => with_arg("Connection successful with key {{number}}.", "number", number),
            Self::Connected { key_number: None } => worded("Connection successful."),
            Self::Discovery { notice, .. } => notice.clone(),
            Self::Failed => worded("Connection test failed."),
        }
    }
}

fn strip_provider_tag(raw: &str) -> &str {
    trim(raw.strip_prefix("[custom-provider]").unwrap_or(raw))
}

fn digits(s: &str) -> (&str, &str) {
    let count = s.bytes().take_while(u8::is_ascii_digit).count();
    s.split_at(count)
}

fn timeout_seconds(lower: &str) -> Option<String> {
    for tail in lower.split("first byte timed out after ").skip(1) {
        let (ms, unit) = digits(tail);
        if !ms.is_empty() && unit.starts_with("ms") {
            let seconds = (ms.parse::<f64>().ok()? / 1000.0).round();
            return Some(if seconds.is_infinite() { "Infinity".into() } else { seconds.to_string() });
        }
    }
    lower.split("timed out after ").skip(1).find_map(|tail| {
        let (seconds, unit) = digits(tail);
        (!seconds.is_empty() && !unit.strip_prefix('s')?.starts_with(word)).then(|| seconds.into())
    })
}

fn model_status(message: &str) -> Option<&str> {
    message.match_indices("models ").find_map(|(start, prefix)| {
        let (status, after) = digits(&message[start + prefix.len()..]);
        (!message[..start].ends_with(word) && status.len() == 3 && !after.starts_with(word)).then_some(status)
    })
}

fn friendly_message(raw: &str) -> Option<Notice> {
    let message = strip_provider_tag(raw);
    let lower = message.to_ascii_lowercase();
    if let Some(seconds) = timeout_seconds(&lower) {
        return Some(with_arg("The server did not respond: timed out after {{seconds}} seconds.", "seconds", seconds));
    }
    let name = lower.strip_prefix("typeerror:").unwrap_or(&lower).trim_start_matches(whitespace);
    let name = name.strip_prefix("custom provider ").unwrap_or(name);
    if ["name is invalid", "name is required", "name must"].iter().any(|s| name.starts_with(s)) {
        return Some(with_arg("Enter a valid display name (at most {{max}} characters, no control characters).", "max", CUSTOM_NAME_MAX));
    }
    if let Some(status) = model_status(message) {
        return Some(with_arg("The model list request failed (HTTP {{status}}).", "status", status));
    }
    let connection = lower.strip_prefix("error:").unwrap_or(&lower).trim_start_matches(whitespace);
    if ["connection error", "connection error.", "fetch failed"].contains(&connection)
        || (connection.starts_with("connect econnrefused") && !connection.contains(line_break))
    {
        return Some(worded("Could not connect to the server. Check the URL and that the server is running."));
    }
    if lower.match_indices("unknown custom provider").any(|(start, phrase)| !lower[..start].ends_with(word) && !lower[start + phrase.len()..].starts_with(word))
    {
        return Some(worded("This custom provider was deleted."));
    }
    None
}

/// Explain a thrown test or save error, retaining its raw details only behind a friendly message.
pub fn failure_notice(raw: &str) -> Notice {
    if let Some(notice) = friendly_message(raw) {
        return with_detail(notice, raw);
    }
    let own = strip_provider_tag(raw);
    Notice::Raw(if own.is_empty() { "request failed".into() } else { own.into() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_labels_and_tone_precedence() {
        for (raw, label, tone) in [
            ("Set", "Set", Tone::Positive),
            ("Not connected", "Not connected", Tone::Neutral),
            ("Reauth required", "Reauth required", Tone::Danger),
            ("Checking…", "Checking…", Tone::Warning),
            ("no_key", "No key", Tone::Neutral),
            ("", "Unknown", Tone::Neutral),
            ("Env", "Env", Tone::Neutral),
            ("Connected", "Connected", Tone::Positive),
            ("\u{feff}--running_-_update-", "Running update", Tone::Warning),
            ("checking-error", "Checking error", Tone::Danger),
            ("offset", "Offset", Tone::Neutral),
            ("unset", "Unset", Tone::Neutral),
            ("only", "Only", Tone::Positive),
        ] {
            assert_eq!(settings_status(raw), Status { label: label.into(), tone });
        }
    }

    #[test]
    fn setup_groups_credentials_and_pending_secrets() {
        let mut setup = json!({
            "keychain": {"state":"locked", "message":"Keyring is locked."},
            "oauth": [
                {"id":"anthropic-oauth", "name":"Anthropic", "group":"oauth", "authenticated":true, "usable":true, "reauthRequired":false},
                {"id":"openai-oauth", "name":"OpenAI", "group":"oauth", "authenticated":false, "usable":false}
            ],
            "api": [
                {"id":"openrouter", "name":"OpenRouter", "authenticated":true, "stored":true, "env":false,
                 "credentialSource":"keychain", "status":"Set", "detail":"stored in keychain", "url":"https://openrouter.ai/keys"},
                {"id":"openai", "name":"OpenAI", "authenticated":true, "stored":false, "env":true, "envName":"OPENAI_API_KEY",
                 "credentialSource":"environment", "status":"Env"},
                {"id":"vertex-ai", "name":"Vertex AI", "authMode":"service-account", "authenticated":false, "stored":false,
                 "env":false, "status":"Not Set", "detail":"Location: global", "url":"http://example.com"},
                {"id":"custom-1", "name":"Example", "custom":true, "enabled":true, "authenticated":true,
                 "protocol":"openai-chat", "baseURL":"https://example.com/v1", "models":[{"id":"first"},{"id":"second"}]}
            ],
            "local": [{"id":"mixdog-local", "group":"local"}]
        });
        let page = ProviderPage::from_setup(&setup).unwrap();
        assert!(!page.managed_by_client && !page.pending_secrets);
        let connected = [("anthropic-oauth", 0), ("openrouter", 0), ("openai", 0), ("custom-1", 2)];
        assert_eq!(page.connected(), connected.map(|(id, models)| (id.to_owned(), models)));
        let issue = page.keychain.unwrap();
        assert!(issue.can_unlock());
        assert_eq!(issue.message, "Keyring is locked.");
        assert_eq!((page.oauth.len(), page.api.len(), page.custom.len()), (2, 3, 1));
        assert_eq!(page.oauth[0].name, "Anthropic");
        assert!(page.oauth[0].connected && !page.oauth[1].connected);
        assert_eq!((page.oauth[0].status_key, page.oauth[1].status_key), ("Connected", "Not connected"));
        let router = &page.api[0];
        assert_eq!(router.name, "OpenRouter");
        assert_eq!(router.status, settings_status("Connected"));
        assert!(router.can_forget && router.note.is_none() && router.detail.is_none());
        assert_eq!(router.key_page.as_deref(), Some("https://openrouter.ai/keys"));
        let openai = &page.api[1];
        assert_eq!(openai.note, Some(CredentialNote::Environment { name: Some("OPENAI_API_KEY".into()) }));
        assert_eq!(openai.status, settings_status("Env"));
        assert!(!openai.can_forget);
        let vertex = &page.api[2];
        assert!(vertex.vertex && !vertex.can_forget && vertex.key_page.is_none());
        assert_eq!(vertex.detail.as_deref(), Some("Location: global"));
        assert_eq!(vertex.status, settings_status("Not Set"));
        let custom = &page.custom[0];
        assert_eq!((custom.name.as_str(), custom.protocol.as_str(), custom.base_url.as_str()), ("Example", "openai-chat", "https://example.com/v1"));
        assert_eq!(custom.models, 2);
        assert_eq!(custom.status, settings_status("Connected"));
        setup["pendingSecrets"] = json!(true);
        let pending = ProviderPage::from_setup(&setup).unwrap();
        assert!(pending.pending_secrets);
        assert_eq!(pending.api[..2], page.api[..2]);
        assert_eq!(pending.api[2].status, settings_status("Checking…"));
        assert_eq!(pending.custom, page.custom);
    }

    #[test]
    fn setup_fallbacks_and_custom_status_priority() {
        let page = ProviderPage::from_setup(&json!({
            "managedByClient":true, "keychain":{"state":"unsafe-store", "message":"Check file", "path":"/example"},
            "oauth":[{}, {"id":"a","authenticated":true}, {"id":"b","authenticated":true,"usable":false},
                     {"id":"c","label":"C","authenticated":true,"reauthRequired":true,"usable":null}],
            "api":[null, {"id":""}, {"id":"vertex-ai","authMode":"adc","enabled":true,"status":"Expired"},
                   {"id":"key","authenticated":true,"credentialSource":"private-file","status":"ACCESS ONLY"},
                   {"id":"again","reauthRequired":true},
                   {"id":"x","custom":true,"configError":"Invalid config","enabled":false,"authenticated":false},
                   {"id":"y","custom":true,"enabled":false,"authenticated":false},
                   {"id":"z","custom":true,"authenticated":false,"models":[{},null,{"id":"ok"}]}]
        }))
        .unwrap();
        assert!(page.managed_by_client);
        let issue = page.keychain.unwrap();
        assert_eq!(issue.path.as_deref(), Some("/example"));
        assert!(!issue.can_unlock());
        assert!(page.oauth[0].connected && !page.oauth[1].connected && !page.oauth[2].connected);
        assert_eq!(page.oauth[0].name, "a");
        assert_eq!(page.oauth[1].status_key, "Connected");
        assert_eq!(page.oauth[2].name, "C");
        assert_eq!(page.oauth[2].status_key, "Reauth required");
        assert!(page.api[0].can_forget && page.api[1].can_forget);
        assert_eq!(page.api[0].detail.as_deref(), Some("Expired"));
        assert_eq!(page.api[1].note, Some(CredentialNote::PrivateFile));
        assert_eq!(page.api[1].status.label, "Connected");
        assert_eq!(page.api[2].status.label, "Reauth required");
        assert_eq!(page.custom[0].config_error.as_deref(), Some("Invalid config"));
        assert_eq!(page.custom[2].models, 1);
        assert_eq!(page.custom.iter().map(|r| r.status.label.as_str()).collect::<Vec<_>>(), ["Failed", "Disabled", "No API key"]);
    }

    #[test]
    fn roster_meta_selection_and_pills() {
        let pool = AccountPool::from_section(&json!({
            "provider":"openai-oauth", "selectedId":"a", "auto":true, "useCredits":false,
            "accounts":[
                {"id":"a","label":"one@example.org","email":"one@example.org","identity":"one@example.org · Org","plan":"Pro",
                 "authenticated":true,"capReached":true,"limit":{"scope":"account"}},
                {"id":"b","label":"Work","email":"two@example.org","identity":"Org","plan":"Team",
                 "limit":{"scope":"model","families":["Alpha","Beta"]}},
                {"id":"c","label":null,"identity":"Org","limit":{"scope":"account"}},
                {"id":"d","reauthRequired":true,"capReached":true,"limit":{"scope":"account"}}, {}, null
            ]
        }))
        .unwrap();
        assert_eq!(pool.provider, "openai-oauth");
        assert_eq!(pool.accounts.len(), 4);
        let a = &pool.accounts[0];
        assert!(pool.is_selected(&a.id) && !pool.is_selected("b") && a.authenticated);
        assert_eq!(a.meta(), ["Pro"]);
        let selected = Pill { key: "In use", name: None, tone: Tone::Positive };
        assert_eq!(a.pills(true), [selected.clone(), Pill { key: "Usage cap reached", name: None, tone: Tone::Warning }]);
        assert_eq!(pool.accounts[1].meta(), ["two@example.org", "Team"]);
        assert_eq!(pool.accounts[1].pills(false), [Pill { key: "{{name}} limit", name: Some("Alpha, Beta".into()), tone: Tone::Danger }]);
        assert_eq!(pool.accounts[2].label, "c");
        assert_eq!(pool.accounts[2].meta(), ["Org"]);
        assert_eq!(pool.accounts[2].pills(false), [Pill { key: "Limit reached", name: None, tone: Tone::Danger }]);
        assert_eq!(pool.accounts[3].pills(true), [selected, Pill { key: "Reauth required", name: None, tone: Tone::Danger }]);
    }

    #[test]
    fn an_accounts_id_and_its_organization_are_two_facts() {
        let account = Account::from_row("e", &json!({ "label": "Work", "identity": "user-1 \u{b7} Example", "plan": "Team" }));
        assert_eq!(account.meta(), ["user-1", "Example", "Team"]);
    }

    fn flow(state: &str, error: Option<&str>) -> Flow {
        Flow::from_status(&json!({
            "flowId":"login-1", "provider":"anthropic-oauth", "url":null, "manualUrl":null, "userCode":null,
            "state":state, "completed":state == "complete", "settling":false, "error":error, "manualCodeSupported":false
        }))
        .unwrap()
    }

    #[test]
    fn flow_pages_codes_and_sticky_updates() {
        let url = "https://auth.example.com:8443/authorize?x=1";
        let pending = Flow::from_status(&json!({"flowId":"login-1", "provider":"anthropic-oauth", "url":url,
            "state":"pending", "completed":false, "manualUrl":null, "settling":false, "manualCodeSupported":false}))
        .unwrap();
        assert_eq!(pending.page_host().as_deref(), Some("auth.example.com:8443"));
        assert_eq!(pending.page_url(), Some(url));
        assert!(!pending.shows_paste());
        let device = Flow::from_status(&json!({"flowId":"login-1","provider":"anthropic-oauth","state":"pending",
            "url":"", "manualUrl":"https://manual.example.org?code=1", "manualCodeSupported":true,"userCode":"ABCD"}))
        .unwrap();
        let both = pending.merged(&device);
        assert_eq!(both.url.as_deref(), Some(url));
        assert_eq!(both.page_url(), Some("https://manual.example.org?code=1"));
        assert_eq!(both.page_host().as_deref(), Some("manual.example.org"));
        assert_eq!(both.code_to_enter(), Some("ABCD"));
        assert!(both.shows_paste());
        let mut update = flow("pending", None);
        update.settling = true;
        let settling = both.merged(&update);
        assert_eq!(settling.manual_url, both.manual_url);
        assert_eq!(settling.user_code, both.user_code);
        assert!(settling.page_url().is_none() && !settling.shows_paste());
        update.flow_id = "login-2".into();
        assert_eq!(both.merged(&update), both);
        let complete = both.merged(&Flow { state: FlowState::Complete, ..both.clone() });
        assert_eq!((complete.url.as_ref(), complete.manual_url.as_ref(), complete.user_code.as_ref()), (None, None, None));
        assert_eq!(complete.merged(&pending), complete);
        assert_eq!(complete.state.status(), settings_status("Complete"));
        assert!(!Flow { provider: "openai-oauth".into(), ..both }.shows_paste());
    }

    #[test]
    fn paste_providers_and_host_fallback() {
        for provider in ["anthropic-oauth", "mimo-oauth", "command-code-oauth", "acp-antigravity"] {
            assert!(manual_code_flow(provider));
        }
        assert_eq!(paste_labels("anthropic-oauth"), ("Anthropic authorization code", "Authorization code or code#state"));
        assert_eq!(paste_labels("mimo-oauth"), ("Sign-in redirect URL or code", "Paste the final redirect URL or code"));
        let mut page = flow("pending", None);
        for (url, host) in [("not a URL", "not a URL"), ("https://name@EXAMPLE.org#x", "example.org"), ("http://[::1]:9999/", "[::1]:9999")] {
            page.url = Some(url.into());
            assert_eq!(page.page_host().as_deref(), Some(host));
        }
    }

    #[test]
    fn ended_flow_explanations() {
        for state in ["pending", "complete"] {
            assert_eq!(flow_failure(&flow(state, Some("ignored"))), None);
        }
        assert_eq!(flow_failure(&flow("cancelled", None)), None);
        let generic = FlowFailure { summary: "Sign-in didn't finish.", recovery: None, detail: None };
        assert_eq!(flow_failure(&flow("failed", None)), Some(generic.clone()));
        for state in ["failed", "cancelled"] {
            assert_eq!(flow_failure(&flow(state, Some("reason"))), Some(FlowFailure { detail: Some("reason".into()), ..generic }));
        }
        let error = "DEVIN_OAUTH_LOGIN_TIMED_OUT: deadline elapsed";
        assert_eq!(
            flow_failure(&flow("failed", Some(error))),
            Some(FlowFailure {
                summary: "The Devin sign-in was not finished in time.",
                recovery: Some("Start the sign-in again and finish it in the browser within five minutes."),
                detail: Some(error.into())
            })
        );
        assert_eq!(
            flow_failure(&flow("expired", Some(error))),
            Some(FlowFailure {
                summary: "This sign-in expired before it was finished.",
                recovery: Some("Close this dialog and sign in again."),
                detail: Some(error.into())
            })
        );
    }

    #[test]
    fn first_oauth_code_at_a_word_boundary() {
        for code in [
            "DEVIN_OAUTH_CALLBACK_PORT_IN_USE:",
            "DEVIN_OAUTH_CALLBACK_SERVER_FAILED:",
            "DEVIN_OAUTH_LOGIN_TIMED_OUT:",
            "DEVIN_OAUTH_AUTHORIZATION_DENIED:",
            "DEVIN_OAUTH_STATE_MISMATCH:",
            "DEVIN_OAUTH_CODE_REQUIRED:",
            "DEVIN_OAUTH_TOKEN_EXCHANGE_FAILED:",
        ] {
            assert!(localize_oauth_failure(code).is_some());
        }
        for raw in ["xDEVIN_OAUTH_CODE_REQUIRED:", "_DEVIN_OAUTH_CODE_REQUIRED:", "DEVIN_OAUTH_CODE_REQUIRED", "X2_OAUTH_UNKNOWN_1: DEVIN_OAUTH_CODE_REQUIRED:"]
        {
            assert_eq!(localize_oauth_failure(raw), None);
        }
        assert_eq!(localize_oauth_failure("Error: DEVIN_OAUTH_CODE_REQUIRED: failed").unwrap().0, "The pasted address has no authorization code.");
    }

    #[test]
    fn diagnostic_summary() {
        assert_eq!(failure_reason_summary("Login: The agent process ended: stdout\nstderr"), "Login: The agent process ended");
        assert_eq!(failure_reason_summary(" \n  first reason \r\nsecond reason"), "first reason");
        assert_eq!(failure_reason_summary(&"界".repeat(300)), "界".repeat(179) + "…");
        assert_eq!(failure_reason_summary(&"a".repeat(180)), "a".repeat(180));
    }

    #[test]
    fn draft_prechecks_and_protocols() {
        let mut draft = CustomDraft { name: " \t".into(), api_key: " ".into(), ..Default::default() };
        assert_eq!(draft.name_error(), Some(worded("Enter a display name.")));
        assert!(draft.needs_key() && !draft.connection_ready());
        draft.name = "界".repeat(201);
        assert_eq!(draft.name_error(), Some(with_arg("The display name must be at most {{max}} characters.", "max", 200)));
        draft.name.pop();
        assert_eq!(draft.name_error(), None);
        draft.api_key = "key".into();
        draft.base_url = "not yet valid".into();
        assert!(!draft.needs_key() && draft.connection_ready());
        assert_eq!(draft.protocol, Protocol::OpenAiChat);
        for protocol in Protocol::ALL {
            assert_eq!(Protocol::from_value(protocol.value()), Some(protocol));
            assert_eq!(protocol_label(protocol.value()), protocol.label());
        }
        assert_eq!(protocol_label("future"), "future");
    }

    #[test]
    fn keyed_input_serialization_and_manual_overrides() {
        let mut draft = CustomDraft {
            name: "  Example ".into(),
            protocol: Protocol::OpenAiResponses,
            base_url: " https://example.org/v1 ".into(),
            keyless: false,
            api_key: " key ".into(),
            models: Vec::from(["z".into(), "a".into()]),
            model_draft: " b ".into(),
        };
        let input = draft.input().unwrap();
        let expected = json!({
            "schemaVersion":2, "name":"Example", "protocol":"openai-responses", "baseURL":"https://example.org/v1", "auth":"key",
            "modelOverrides":{"z":{"manual":true}, "a":{"manual":true}, "b":{"manual":true}}, "apiKey":" key "
        });
        let ordered = "{\"schemaVersion\":2,\"name\":\"Example\",\"protocol\":\"openai-responses\",\"baseURL\":\"https://example.org/v1\",\"auth\":\"key\",\
                       \"modelOverrides\":{\"z\":{\"manual\":true},\"a\":{\"manual\":true},\"b\":{\"manual\":true}},\"apiKey\":\" key \"}";
        assert_eq!(serde_json::to_string(&draft.ordered_input()).unwrap(), ordered);
        // With preserve_order this also checks renderer insertion order. Otherwise Value sorts both objects.
        assert_eq!(serde_json::to_string(&input).unwrap(), serde_json::to_string(&expected).unwrap());
        draft.model_draft = " z ".into();
        draft.api_key = "  ".into();
        let input = draft.input().unwrap();
        assert_eq!(input["modelOverrides"], json!({"z":{"manual":true}, "a":{"manual":true}}));
        assert!(input.get("apiKey").is_none());
    }

    #[test]
    fn keyless_loopback_and_url_validation() {
        let mut draft = CustomDraft { name: "Local".into(), base_url: "http://localhost:11434/v1".into(), keyless: true, ..Default::default() };
        assert!(!draft.needs_key());
        draft.api_key = "ignored".into();
        assert_eq!(
            draft.input().unwrap(),
            json!({
                "schemaVersion":2, "name":"Local", "protocol":"openai-chat", "baseURL":"http://localhost:11434/v1", "auth":"none", "modelOverrides":{}
            })
        );
        for url in ["http://127.0.0.1", "http://[::1]:123/v1", "HTTP://LOCALHOST?x=1", "https://[2001:db8::1]/"] {
            draft.base_url = url.into();
            assert!(draft.input().is_ok());
        }
        for url in [
            "http://example.com",
            "ftp://x",
            "http://localhost.example.org",
            "http://localhost@evil.example",
            "http://[::2]",
            "http://localhost:65536",
            "http://localhost:abc",
            "https://",
            "https:///v1",
            "https://bad host",
            "https://[bad]",
        ] {
            draft.base_url = url.into();
            assert_eq!(draft.input(), Err(worded("Base URL must use HTTPS (HTTP is allowed only for localhost).")));
        }
    }

    #[test]
    fn discovery_rows_and_explicit_error_precedence() {
        let mut answer = json!({"models":[{"id":"y","hidden":true}, {}, {"id":""}, {"id":"x"}]});
        assert_eq!(discovered_models(&answer), ["y", "x"]);
        assert_eq!(discovery_error(&answer), None);
        let error = json!({"kind":"request","status":503,"message":"Unavailable"});
        answer["error"] = error.clone();
        assert_eq!(discovery_error(&answer), Some(error));
        assert_eq!(discovery_error(&json!({"models":[]})), Some(json!({"kind":"empty"})));
    }

    #[test]
    fn discovery_guidance_and_manual_entry() {
        let unavailable = "The model list could not be loaded (HTTP {{status}}). Check the URL or add model IDs manually; \
             a model request is needed to verify the connection.";
        let refused = "Model discovery was refused (authentication or access error). Check the API key and its access permissions.";
        let timeout = "The service did not return its model list in time. Retry later, or add model IDs manually.";
        let server = "The service failed to return its model list (HTTP {{status}}). Retry later, or add model IDs manually.";
        for (error, expected, manual) in [
            (json!({"kind":"unavailable","status":404}), with_arg(unavailable, "status", 404), true),
            (json!({"kind":"authentication","status":401}), worded(refused), false),
            (json!({"kind":"empty"}), worded("Automatic discovery returned no models. Add model IDs manually."), true),
            (json!({"kind":"timeout"}), worded(timeout), true),
            (json!({"kind":"request","status":503}), with_arg(server, "status", 503), true),
        ] {
            assert_eq!(discovery_failure(&error), expected);
            assert_eq!(needs_manual_entry(&error), manual);
        }
        let message = "connect ECONNREFUSED 127.0.0.1:9";
        let request = json!({"kind":"request","status":400,"message":message});
        assert!(!needs_manual_entry(&request));
        assert_eq!(
            discovery_failure(&request),
            Notice::Worded {
                key: "Could not connect to the server. Check the URL and that the server is running.",
                args: Vec::new(),
                detail: Some(message.into())
            }
        );
        assert_eq!(
            discovery_failure(&json!({"kind":"request","message":"unknown reason"})),
            Notice::Worded { key: "Model discovery failed. Check your connection and retry.", args: Vec::new(), detail: Some("unknown reason".into()) }
        );
    }

    #[test]
    fn connection_test_outcomes_and_notices() {
        let success = test_outcome(&json!({"ok":true}));
        assert_eq!(success, TestOutcome::Connected { key_number: None });
        assert_eq!(success.notice(), worded("Connection successful."));
        let pooled = test_outcome(&json!({"ok":true,"key":{"id":"k2","number":2}}));
        assert_eq!(pooled, TestOutcome::Connected { key_number: Some(2) });
        assert_eq!(pooled.notice(), with_arg("Connection successful with key {{number}}.", "number", 2));
        let discovery = test_outcome(&json!({"ok":false,"phase":"discovery","error":{"kind":"empty","message":"No models were found for this provider"}}));
        let notice = worded("Automatic discovery returned no models. Add model IDs manually.");
        assert_eq!(discovery, TestOutcome::Discovery { notice: notice.clone(), manual_entry: true });
        assert_eq!(discovery.notice(), notice);
        let failed = test_outcome(&json!({"ok":false}));
        assert_eq!(failed, TestOutcome::Failed);
        assert_eq!(failed.notice(), worded("Connection test failed."));
    }

    #[test]
    fn timeout_rounding_priority_and_raw_errors() {
        for (raw, seconds) in [
            ("[custom-provider] connection test timed out after 20s", "20"),
            ("first byte timed out after 1500ms", "2"),
            ("timed out after 5s; FIRST BYTE TIMED OUT AFTER 1499ms", "1"),
            ("TIMED OUT AFTER 003S.", "003"),
        ] {
            assert_eq!(
                failure_notice(raw),
                Notice::Worded {
                    key: "The server did not respond: timed out after {{seconds}} seconds.",
                    args: Vec::from([("seconds", seconds.into())]),
                    detail: Some(raw.into())
                }
            );
        }
        assert_eq!(failure_notice("[custom-provider] something odd"), Notice::Raw("something odd".into()));
        assert_eq!(failure_notice(""), Notice::Raw("request failed".into()));
        assert_eq!(failure_notice("[custom-provider]  "), Notice::Raw("request failed".into()));
    }

    #[test]
    fn friendly_message_patterns_and_boundaries() {
        for raw in ["TypeError: Custom provider name is invalid", "name is required", "NAME MUST be shorter"] {
            assert_eq!(friendly_message(raw), Some(with_arg("Enter a valid display name (at most {{max}} characters, no control characters).", "max", 200)));
        }
        assert_eq!(friendly_message("GET /models 403: denied"), Some(with_arg("The model list request failed (HTTP {{status}}).", "status", 403)));
        for raw in ["Error: fetch failed", "Connection error.", "CONNECTION ERROR", "connect ECONNREFUSED 127.0.0.1:9"] {
            assert_eq!(friendly_message(raw), Some(worded("Could not connect to the server. Check the URL and that the server is running.")));
        }
        assert_eq!(friendly_message("Error: UNKNOWN CUSTOM PROVIDER."), Some(worded("This custom provider was deleted.")));
        for raw in ["timed out after 1second", "submodels 400", "models 4000", "models 400_", "Models 400", "fetch failed!", "unknown custom providers"] {
            assert_eq!(friendly_message(raw), None);
        }
    }

    #[test]
    fn malformed_sections_and_statuses() {
        assert!(ProviderPage::from_setup(&json!([])).is_none());
        let page = ProviderPage::from_setup(&json!({"keychain":{"message":""},"oauth":false,"api":[null,{"id":4}]})).unwrap();
        assert!(page.keychain.is_none() && page.oauth.is_empty() && page.api.is_empty());
        assert!(AccountPool::from_section(&json!({"accounts":{}})).is_none());
        assert!(AccountPool::from_section(&Value::Null).is_none());
        assert!(Flow::from_status(&json!({"state":"pending","flowId":""})).is_none());
        assert!(Flow::from_status(&json!({"state":"unknown","flowId":"1"})).is_none());
        assert!(Flow::from_status(&Value::Null).is_none());
        assert_eq!(test_outcome(&Value::Null), TestOutcome::Failed);
    }
    /// The rows of a `providerSetup` value a development core published (fixtures/provider-setup.json): one API key
    /// saved, one custom provider with a key and one without, no OAuth sign-in.
    #[test]
    fn rows_from_a_recorded_core_snapshot() {
        let recorded: Value = serde_json::from_str(include_str!("../fixtures/provider-setup.json")).unwrap();
        let page = ProviderPage::from_setup(&recorded["providerSetup"]).unwrap();
        assert!(!page.pending_secrets && !page.managed_by_client && page.keychain.is_none());
        let oauth: Vec<&str> = page.oauth.iter().map(|row| row.id.as_str()).collect();
        assert_eq!(oauth, ["openai-oauth", "anthropic-oauth", "grok-oauth", "muse-code-oauth", "command-code-oauth", "opencode-go-oauth", "acp-antigravity"]);
        assert!(page.oauth.iter().all(|row| !row.connected && row.status_key == "Not connected"));
        let openrouter = &page.api[0];
        assert_eq!((openrouter.id.as_str(), openrouter.name.as_str()), ("openrouter", "OpenRouter"));
        assert_eq!(openrouter.status, Status { label: "Connected".into(), tone: Tone::Positive }, "a stored key (`Set`) reads Connected");
        assert_eq!(openrouter.note, Some(CredentialNote::PrivateFile));
        assert!(openrouter.can_forget);
        assert_eq!(openrouter.key_page.as_deref(), Some("https://openrouter.ai/keys"));
        let openai = page.api.iter().find(|row| row.id == "openai").unwrap();
        assert_eq!(openai.status, Status { label: "Off".into(), tone: Tone::Neutral }, "a provider without a key shows the core's own word");
        assert!(!openai.can_forget && openai.note.is_none());
        assert!(page.api.iter().find(|row| row.id == "vertex-ai").unwrap().vertex);
        assert_eq!(page.api.len(), 8, "the eight built-in API-key providers; custom ones are apart");
        let custom: Vec<(&str, &str, usize)> = page.custom.iter().map(|row| (row.name.as_str(), row.base_url.as_str(), row.models)).collect();
        assert_eq!(custom, [("Stand-in", "http://127.0.0.1:18431", 1), ("Probe key", "http://127.0.0.1:18431", 1)]);
        let names = page.names();
        assert_eq!((names["anthropic-oauth"].as_str(), names["openai"].as_str()), (page.oauth[1].name.as_str(), openai.name.as_str()));
        assert_eq!(names[&page.custom[0].id], "Stand-in");
        assert_eq!(names.len(), 7 + 8 + 2);
        assert!(page.custom.iter().all(|row| row.status.label == "Connected" && row.protocol == "openai-chat"));
        let pools: Vec<AccountPool> = recorded["providerAccounts"].as_object().unwrap().values().filter_map(AccountPool::from_section).collect();
        assert_eq!(pools.len(), 7);
        assert!(pools.iter().all(|pool| pool.accounts.is_empty() && pool.selected_id.is_none()));
        assert_eq!(recorded["onboarding"]["completed"], Value::Bool(true));
    }
}
