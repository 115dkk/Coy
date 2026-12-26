//! What a check of the connection came to, in a person's words. The core answers with a code of the system or of the tunnel, and whether the
//! way led through a proxy.

use super::words;
use serde_json::Value;
use url::Url;

/// What to do where nothing can be reached and no proxy is in between.
pub const NO_WAY_OUT: &str = words::CHECK_THE_INTERNET_CONNECTION_ON_A_COMPANY;
/// Where the name and the password of a proxy go. `choice` is the name of the first choice.
pub const LOGIN: &str = words::IF_THE_PROXY_ASKS_FOR_A_USER;

const GOOD: &str = words::HOST_CAN_BE_REACHED;
const GOOD_THROUGH: &str = words::HOST_CAN_BE_REACHED_THROUGH_THE_PROXY;
const NOT_REACHED: &str = words::HOST_CANNOT_BE_REACHED;
const SILENT: &str = words::THE_PROXY_PROXY_IS_NOT_RESPONDING;
const NOT_FOUND: &str = words::THE_PROXY_PROXY_CANNOT_BE_FOUND;
const REFUSES: &str = words::THE_PROXY_PROXY_REFUSED_THE_CONNECTION_TO;
const WANTS_LOGIN: &str = words::THE_PROXY_PROXY_ASKS_FOR_A_USER;
const NO_PROXY: &str = words::WHAT_ANSWERS_AT_PROXY_IS_NOT_A;
const UNKNOWN: &str = words::COULD_NOT_REACH_HOST_THROUGH_PROXY_CODE;
const NOT_TRUSTED: &str = words::THIS_COMPUTER_DOES_NOT_TRUST_THE_CERTIFICATE;

const ADDRESS: &str = words::CHECK_THAT_THE_ADDRESS_AND_THE_PORT;
const VARIABLE: &str = words::CHECK_THE_USER_NAME_AND_PASSWORD_IN;
const CERTIFICATE: &str = words::ON_A_COMPANY_NETWORK_THE_CERTIFICATE_OF;

pub const ALL: [&str; 15] = [
    NO_WAY_OUT,
    LOGIN,
    GOOD,
    GOOD_THROUGH,
    NOT_REACHED,
    SILENT,
    NOT_FOUND,
    REFUSES,
    WANTS_LOGIN,
    NO_PROXY,
    UNKNOWN,
    NOT_TRUSTED,
    ADDRESS,
    VARIABLE,
    CERTIFICATE,
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub good: bool,
    pub says: &'static str,
    /// What to do about it.
    pub advice: Option<&'static str>,
    pub host: String,
    pub proxy: String,
    pub variable: String,
    pub code: String,
}

/// The name of the computer in an origin such as `https://api.openai.com`, with its port where it has one of its own.
pub fn host_of(origin: &str) -> String {
    let Ok(url) = Url::parse(origin) else { return origin.to_owned() };
    let host = url.host_str().unwrap_or(origin);
    url.port().map_or_else(|| host.to_owned(), |port| format!("{host}:{port}"))
}

/// Reads the answer of `config/testNetworkProxy`.
pub fn outcome(answer: &Value) -> Outcome {
    let route = &answer["route"];
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    let (origin, code) = (text(&answer["origin"]), text(&answer["code"]));
    let (proxy, variable) = (text(&route["proxy"]), text(&route["envVar"]));
    // A request without TLS is handed to the proxy, whose own answer for a computer that it cannot reach then stands for the computer's.
    let handed = !proxy.is_empty() && origin.starts_with("http:") && matches!(answer["status"].as_u64(), Some(502..=504));
    let good = answer["ok"] == true && !handed;
    let (says, advice) = if good {
        (if proxy.is_empty() { GOOD } else { GOOD_THROUGH }, None)
    } else if ["CERT_", "UNABLE_TO_", "ERR_TLS_"].iter().any(|start| code.starts_with(start)) {
        (NOT_TRUSTED, Some(CERTIFICATE))
    } else if proxy.is_empty() {
        (NOT_REACHED, Some(NO_WAY_OUT))
    } else {
        // Who has written the address into a variable can have the name and the password in it.
        let login = if variable.is_empty() { LOGIN } else { VARIABLE };
        let (says, advice) = match code.as_str() {
            "ECONNREFUSED" | "EHOSTUNREACH" | "ENETUNREACH" | "EADDRNOTAVAIL" | "ETIMEDOUT" | "UND_ERR_HEADERS_TIMEOUT" => (SILENT, ADDRESS),
            "ENOTFOUND" => (NOT_FOUND, ADDRESS),
            _ if handed => (NOT_REACHED, NO_WAY_OUT),
            // The core has one code for each answer but "yes", also for the one that asks for a password.
            "UND_ERR_ABORTED" => (REFUSES, login),
            "UND_ERR_INVALID_ARG" => (WANTS_LOGIN, login),
            code if code.starts_with("UND_ERR_SOCKS5_AUTH") => (WANTS_LOGIN, login),
            "UND_ERR_SOCKS5_VERSION" | "UND_ERR_SOCKS5_REPLY_VERSION" | "UND_ERR_PRX_CONN" | "UND_ERR_SOCKET" => (NO_PROXY, ADDRESS),
            code if code.starts_with("UND_ERR_SOCKS5_REPLY_") => (REFUSES, login),
            "UNKNOWN" if proxy.starts_with("https:") => (NO_PROXY, ADDRESS),
            _ => (UNKNOWN, ADDRESS),
        };
        (says, Some(advice))
    };
    Outcome { good, says, advice, host: host_of(&origin), proxy, variable, code }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn failed(code: &str, proxy: Option<&str>, variable: Option<&str>) -> (&'static str, Option<&'static str>) {
        let route = json!({ "via": "manual", "proxy": proxy, "envVar": variable });
        let said = outcome(&json!({ "ok": false, "ms": 3, "origin": "https://api.anthropic.com", "code": code, "route": route }));
        assert!(!said.good);
        (said.says, said.advice)
    }

    /// The codes are those that the core gave to a proxy of a trial: nobody there, no such name, a password that is missing, and so on.
    #[test]
    fn a_failure_says_what_is_wrong_and_what_to_do() {
        let through = |code: &str| failed(code, Some("127.0.0.1:9"), None);
        assert_eq!(through("ECONNREFUSED"), (SILENT, Some(ADDRESS)));
        assert_eq!(through("ETIMEDOUT"), (SILENT, Some(ADDRESS)));
        assert_eq!(through("ENOTFOUND"), (NOT_FOUND, Some(ADDRESS)));
        assert_eq!(through("UND_ERR_ABORTED"), (REFUSES, Some(LOGIN)));
        assert_eq!(through("UND_ERR_INVALID_ARG"), (WANTS_LOGIN, Some(LOGIN)));
        assert_eq!(through("UND_ERR_SOCKS5_AUTH_REJECTED"), (WANTS_LOGIN, Some(LOGIN)));
        assert_eq!(through("UND_ERR_SOCKS5_REPLY_2"), (REFUSES, Some(LOGIN)));
        assert_eq!(through("UND_ERR_SOCKS5_VERSION"), (NO_PROXY, Some(ADDRESS)));
        assert_eq!(through("ELSE"), (UNKNOWN, Some(ADDRESS)));
        assert_eq!(failed("UNKNOWN", Some("https://127.0.0.1:9"), None), (NO_PROXY, Some(ADDRESS)));
        assert_eq!(failed("UND_ERR_ABORTED", Some("127.0.0.1:9"), Some("HTTPS_PROXY")), (REFUSES, Some(VARIABLE)));
        assert_eq!(through("UNABLE_TO_VERIFY_LEAF_SIGNATURE"), (NOT_TRUSTED, Some(CERTIFICATE)));
        assert_eq!(failed("ENOTFOUND", None, None), (NOT_REACHED, Some(NO_WAY_OUT)), "without a proxy it is the way out");
    }

    #[test]
    fn a_proxy_that_answers_for_a_computer_it_cannot_reach_is_no_connection() {
        let answer = |status: u16, proxy: Option<&str>| {
            outcome(&json!({ "ok": true, "ms": 1, "origin": "http://model.example:8080", "status": status, "route": { "proxy": proxy } }))
        };
        assert_eq!((answer(200, Some("p:1")).says, answer(404, None).says), (GOOD_THROUGH, GOOD), "any answer of the computer will do");
        let handed = answer(502, Some("p:1"));
        assert_eq!((handed.good, handed.says, handed.host.as_str()), (false, NOT_REACHED, "model.example:8080"));
        assert!(answer(502, None).good, "it is the computer itself that says so");
    }

    #[test]
    fn a_host_is_named_without_what_goes_without_saying() {
        assert_eq!(["https://api.openai.com", "http://10.0.0.2:8080", "x"].map(host_of), ["api.openai.com", "10.0.0.2:8080", "x"]);
    }
}
