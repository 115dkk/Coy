//! The line the core writes to the program's standard input.
use std::io::BufRead;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;

use coy_page_link::Shows;
use serde::Deserialize;
use url::{Host, Url};

const LONGEST: u64 = 64 * 1024;

/// A profile is not an address rule. All four web profiles use exactly the same rule.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Kind {
    #[default]
    Here,
    Web,
    Gecko,
    Agent,
    AgentGecko,
}
impl Kind {
    pub fn shows(self) -> Shows {
        if self == Self::Here { Shows::Here } else { Shows::Web }
    }
    pub fn agent(self) -> bool {
        matches!(self, Self::Agent | Self::AgentGecko)
    }
}

/// How to reach the core and who to be there. It holds the token, so it has no `Debug`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Start {
    /// `ws://127.0.0.1:<port>/rpc`, or the address and port alone.
    pub endpoint: String,
    pub token: String,
    /// The core knows by it which of its processes has claimed.
    pub host_id: String,
    /// The folder of cookies and storage.
    pub profile: PathBuf,
    /// Where the second engine finds Gecko. Servo needs no such folder.
    pub gecko: Option<PathBuf>,
    /// Keep the profile kind for attach, and use its address rule everywhere else.
    #[serde(default, rename = "shows")]
    pub(crate) kind: Kind,
    #[serde(skip)]
    pub shows: Shows,
    /// The core's own version: it takes no client of another. Without it the core refuses this one.
    #[serde(default)]
    pub version: Option<String>,
}

impl Start {
    pub fn fence_kind(&self) -> coy_engine_fence::Kind {
        use coy_engine_fence::Kind as Fence;
        match self.kind {
            Kind::Here => Fence::Here,
            Kind::Web => Fence::Web,
            Kind::Gecko => Fence::Gecko,
            Kind::Agent => Fence::Agent,
            Kind::AgentGecko => Fence::AgentGecko,
        }
    }

    pub fn read(from: impl BufRead) -> Result<Self, String> {
        Self::of(&Self::line(from)?)
    }

    pub(crate) fn line(from: impl BufRead) -> Result<String, String> {
        let mut line = String::new();
        from.take(LONGEST).read_line(&mut line).map_err(|error| format!("standard input: {error}"))?;
        Ok(line)
    }

    pub(crate) fn of(line: &str) -> Result<Self, String> {
        // Where and not what: the error's own text may quote the line, and the token with it.
        let mut start: Self =
            serde_json::from_str(line).map_err(|error| format!("standard input has no start line of the core (column {})", error.column()))?;
        start.shows = start.kind.shows();
        Ok(start)
    }

    /// The core listens on this computer. The token goes nowhere else.
    pub(crate) fn address(&self) -> Result<SocketAddr, String> {
        let address = self.endpoint.parse().ok().or_else(|| {
            let url = Url::parse(&self.endpoint).ok().filter(|url| url.scheme() == "ws" && url.path() == "/rpc")?;
            let ip = match url.host()? {
                Host::Ipv4(ip) => IpAddr::V4(ip),
                Host::Ipv6(ip) => IpAddr::V6(ip),
                Host::Domain("localhost") => IpAddr::V4(Ipv4Addr::LOCALHOST),
                Host::Domain(_) => return None,
            };
            Some(SocketAddr::new(ip, url.port()?))
        });
        address.filter(|address: &SocketAddr| address.ip().is_loopback()).ok_or_else(|| "the core's endpoint is not one of this computer".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn start(endpoint: &str) -> Start {
        Start::read(format!("{{\"endpoint\":\"{endpoint}\",\"token\":\"t\",\"hostId\":\"h\",\"profile\":\"/p\"}}\nrest").as_bytes()).unwrap()
    }

    #[test]
    fn the_core_is_on_this_computer_or_nowhere() {
        for endpoint in ["ws://127.0.0.1:4000/rpc", "ws://localhost:4000/rpc", "127.0.0.1:4000"] {
            assert_eq!(start(endpoint).address().unwrap(), "127.0.0.1:4000".parse().unwrap(), "{endpoint}");
        }
        assert_eq!(start("ws://[::1]:4000/rpc").address().unwrap(), "[::1]:4000".parse().unwrap());
        for endpoint in ["ws://example.com:4000/rpc", "ws://192.168.0.2:4000/rpc", "192.168.0.2:4000", "http://127.0.0.1:4000/rpc", "ws://127.0.0.1/rpc", ""] {
            assert!(start(endpoint).address().is_err(), "{endpoint}");
        }
    }

    #[test]
    fn only_the_second_program_needs_the_folder_of_gecko() {
        assert!(start("x").gecko.is_none());
        let line = r#"{"endpoint":"e","token":"t","hostId":"h","profile":"/p","gecko":"/g"}"#;
        assert_eq!(Start::of(line).unwrap().gecko, Some("/g".into()));
    }

    #[test]
    fn the_core_says_which_engine_this_is() {
        let of = |more: &str| Start::of(&format!("{{\"endpoint\":\"e\",\"token\":\"t\",\"hostId\":\"h\",\"profile\":\"/p\"{more}}}")).map(|start| start.shows);
        assert_eq!((of(""), of(",\"shows\":\"here\""), of(",\"shows\":\"web\"")), (Ok(Shows::Here), Ok(Shows::Here), Ok(Shows::Web)));
        for name in ["web", "gecko", "agent", "agentGecko"] {
            assert_eq!(of(&format!(r#","shows":"{name}""#)), Ok(Shows::Web));
        }
        // What it does not know it does not take for one of the two.
        assert!(of(",\"shows\":\"all\"").is_err() && of(",\"shows\":null").is_err());
    }

    #[test]
    fn a_wrong_line_is_refused_without_repeating_the_token() {
        assert_eq!(start("x").version, None);
        for line in ["", "\n", "secret", "{\"token\":\"secret\"}", "{\"endpoint\":\"e\",\"token\":[\"secret\"],\"hostId\":\"h\",\"profile\":\"p\"}"] {
            let Err(error) = Start::read(line.as_bytes()) else { panic!("{line} was taken") };
            assert!(!error.contains("secret"), "{error}");
        }
    }
}
