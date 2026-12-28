use super::connectors::Service;
use super::words;
use serde_json::Value;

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

/// The core's codes for what it cannot do, in Mixdog's words (localized-error.ts).
pub const FAILURES: [(&str, &str); 20] = [
    ("MCP_NAME_REQUIRED", words::ENTER_A_SERVER_NAME),
    ("MCP_COMMAND_OR_URL_REQUIRED", words::ENTER_A_SERVER_COMMAND_OR_URL),
    ("MCP_INVALID_URL", words::THE_SERVER_URL_IS_NOT_VALID),
    ("MCP_URL_CREDENTIALS", words::THE_SERVER_URL_MUST_NOT_INCLUDE_A),
    ("MCP_INSECURE_URL", words::THE_SERVER_URL_MUST_USE_HTTPS_HTTP),
    ("MCP_INSECURE_WEBSOCKET_URL", words::THE_WEBSOCKET_URL_MUST_USE_WSS_WS),
    ("MCP_NOT_CONFIGURED", words::THIS_CONNECTOR_OR_SERVER_IS_NOT_CONFIGURED),
    ("MCP_NAME_TAKEN", words::THAT_NAME_IS_ALREADY_IN_USE_CHOOSE),
    ("MCP_PLUGIN_MANAGED", words::THIS_SERVER_IS_MANAGED_BY_A_PLUGIN),
    ("MCP_DISABLED", words::THIS_CONNECTOR_OR_SERVER_IS_TURNED_OFF),
    ("MCP_NO_OAUTH", words::THIS_SERVER_DOES_NOT_USE_OAUTH_SIGN),
    ("MCP_NOT_SIGNED_IN", words::THIS_SERVER_IS_NOT_SIGNED_IN),
    ("MCP_MULTIPLE_ACCOUNTS", words::SELECT_THE_SPECIFIC_ACCOUNT_TO_SIGN_IN),
    ("MCP_INVALID_CONFIG", words::THE_SERVER_CONFIGURATION_IS_NOT_VALID),
    ("MCP_SESSION_UNAVAILABLE", words::THE_SESSION_IS_NO_LONGER_AVAILABLE),
    ("MCP_LOGIN_TIMED_OUT", words::SIGN_IN_TIMED_OUT_TRY_AGAIN),
    ("MCP_LOGIN_NOT_PENDING", words::SIGN_IN_IS_NO_LONGER_ACTIVE_START),
    ("MCP_LOGIN_NOT_COMPLETED", words::SIGN_IN_WAS_NOT_COMPLETED),
    ("MCP_LOGIN_NOT_FOUND", words::THIS_SIGN_IN_REQUEST_WAS_NOT_FOUND),
    ("MCP_CREDENTIAL_STORE", words::COULDN_T_ACCESS_THE_SAVED_SIGN_INS),
];

/// The catalog key of one of the core's codes.
pub fn code_key(code: &str) -> Option<&'static str> {
    FAILURES.iter().find(|(known, _)| *known == code).map(|(_, key)| *key)
}

/// How Coy reaches a server: it starts a program, or it goes to an address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Command,
    Address,
}

impl Kind {
    pub const ALL: [Kind; 2] = [Kind::Command, Kind::Address];

    pub fn label(self) -> &'static str {
        match self {
            Kind::Command => words::COMMAND,
            Kind::Address => words::ADDRESS,
        }
    }

    pub fn about(self) -> &'static str {
        match self {
            Kind::Command => words::AN_MCP_SERVER_THAT_RUNS_ON_THIS,
            Kind::Address => words::A_REMOTE_MCP_SERVER_IF_IT_NEEDS,
        }
    }

    /// What of such a server the core keeps by name: the field, its title and what it is.
    pub fn pairs(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Kind::Command => ("env", "Environment", "Environment variables passed to the server."),
            Kind::Address => ("headers", "Headers", "HTTP request headers."),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Connected,
    Connecting,
    SignIn,
    Failed,
    Off,
    Away,
}

impl State {
    pub fn read(status: &str) -> State {
        match status {
            "connected" => State::Connected,
            "pending" => State::Connecting,
            "sign-in required" => State::SignIn,
            "failed" => State::Failed,
            "disabled" => State::Off,
            _ => State::Away,
        }
    }

    pub fn words(self) -> (&'static str, Tone) {
        match self {
            State::Connected => (words::CONNECTED, Tone::Positive),
            State::Connecting => (words::CONNECTING, Tone::Neutral),
            State::SignIn => (words::SIGN_IN_REQUIRED, Tone::Warning),
            State::Failed => (words::FAILED, Tone::Danger),
            State::Off => (words::DISABLED, Tone::Neutral),
            State::Away => (words::NOT_CONNECTED, Tone::Neutral),
        }
    }
}

/// A server as the list shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Server {
    pub name: String,
    /// The service that it stands for.
    pub service: Option<&'static Service>,
    pub kind: Option<Kind>,
    /// The program that is started, or the host of the address. For a service that the core connected, whose account it is.
    pub place: String,
    pub state: State,
    pub enabled: bool,
    pub tools: i64,
    pub error: Option<String>,
    pub warnings: Vec<String>,
    /// The plugin that brings the server, which is then not the person's to change.
    pub plugin: Option<String>,
    /// The configuration names it, and the plugin that brings it, if any, is on.
    pub switchable: bool,
    /// The person's own server, with one connection that the form can show.
    pub editable: bool,
    /// It stands in the person's configuration, and removing it by its name removes all of it.
    pub removable: bool,
    /// The name to sign in under, when the server has a sign-in. A server with accounts signs in by account.
    pub account: Option<String>,
    pub signed_in: bool,
}

impl Server {
    /// A row of `mcp/mcpStatus`, and what the person's configuration holds under its name.
    pub fn read(row: &Value, config: &Value) -> Option<Server> {
        let text = |value: &Value| value.as_str().map(str::trim).filter(|text| !text.is_empty()).map(str::to_owned);
        let name = text(&row["name"])?;
        // What the core connected has an address that stands for its accounts and leads nowhere.
        let marked = row["connector"].is_string();
        let kind = match row["transport"].as_str() {
            _ if marked => None,
            Some("stdio") => Some(Kind::Command),
            Some("http" | "sse" | "ws") => Some(Kind::Address),
            _ => None,
        };
        let place = match kind {
            Some(Kind::Command) => config["command"].as_str().map(program),
            Some(Kind::Address) => config["url"].as_str().and_then(host),
            None => None,
        };
        let plugin = row["owner"].is_object().then(|| text(&row["owner"]["id"]).unwrap_or_default());
        let accounts: Vec<&Value> = row["accounts"].as_array().into_iter().flatten().collect();
        let signed_in = |of: &&Value| of["oauth"]["signedIn"] == true;
        let account = if accounts.is_empty() {
            row["oauth"].is_object().then(|| name.clone())
        } else {
            let with_sign_in: Vec<&Value> = accounts.iter().copied().filter(|account| account["oauth"].is_object()).collect();
            with_sign_in.iter().find(|account| account["authRequired"] == true).or(with_sign_in.first()).and_then(|account| text(&account["name"]))
        };
        let signed_in = signed_in(&row) || accounts.iter().any(signed_in);
        let one = accounts.len() < 2;
        let own = plugin.is_none() && row["configured"] == true;
        let whose: Vec<&str> = if accounts.is_empty() { vec![row] } else { accounts }.into_iter().filter_map(whose).collect();
        Some(Server {
            service: Service::of(row, config),
            kind,
            place: if marked { whose.join(", ") } else { place.unwrap_or_default().to_owned() },
            state: State::read(row["status"].as_str().unwrap_or_default()),
            enabled: row["enabled"] != false,
            tools: row["toolCount"].as_i64().unwrap_or_default(),
            error: text(&row["error"]),
            warnings: row["warnings"].as_array().into_iter().flatten().filter_map(text).collect(),
            switchable: row["configured"] == true && row["pluginEnabled"] != false,
            plugin,
            editable: own && kind.is_some() && one,
            removable: own && one,
            signed_in,
            account,
            name,
        })
    }

    /// The rows of an answer: a read is the status itself, a change that names its server has it inside.
    pub fn list(answer: &Value, configs: &Value) -> Option<Vec<Server>> {
        let rows = answer["servers"].as_array().or(answer["status"]["servers"].as_array())?;
        Some(rows.iter().filter_map(|row| Server::read(row, &configs[row["name"].as_str()?])).collect())
    }
}

/// Whose account a connection uses, as the service or the person named it.
fn whose(account: &Value) -> Option<&str> {
    let named = |value: &'static str| account[value]["account"].as_str();
    named("oauth").or(named("appPassword")).or(account["oauth"]["workspace"].as_str()).map(str::trim).filter(|name| !name.is_empty())
}

/// The file name of a program: its folder says little, and is long.
pub fn program(command: &str) -> &str {
    command.trim().rsplit(['/', '\\']).find(|part| !part.is_empty()).unwrap_or_default()
}

/// The host of an address, with its port. What follows it may hold a key.
pub fn host(url: &str) -> Option<&str> {
    let rest = url.split_once("://")?.1;
    rest.split(['/', '?', '#']).next()?.rsplit('@').next()
}

/// The core would put hyphens where it cannot take a character, so that a name in Korean comes to nothing. The form asks for a
/// name that is saved as it is typed, but for capital letters, which become small.
pub fn nameable(name: &str) -> bool {
    let name = name.trim();
    let allowed = name.chars().all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c));
    allowed && !name.is_empty() && !name.starts_with('-') && !name.ends_with('-')
}

pub fn split_command_line(text: &str) -> Option<(String, Vec<String>)> {
    let (mut words, mut word, mut quote) = (Vec::new(), None::<String>, None);
    for c in text.chars() {
        match quote {
            Some(open) if c == open => quote = None,
            None if c == '"' || c == '\'' => {
                quote = Some(c);
                word.get_or_insert_default();
            }
            None if c.is_whitespace() => words.extend(word.take()),
            _ => word.get_or_insert_default().push(c),
        }
    }
    words.extend(word);
    if quote.is_some() || words.first().is_none_or(|program| program.is_empty() || program == text) {
        return None;
    }
    let program = words.remove(0);
    words.retain(|word| !word.is_empty());
    Some((program, words))
}
