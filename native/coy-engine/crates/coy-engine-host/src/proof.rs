//! The engine of the web shows that it does not reach this computer, before it claims (docs/adr/0030). It tries the two ways in which Servo connects,
//! with the rule that it was given and with the names that this system finds: an engine without the rule, or with one that lets this computer through,
//! is noticed here at every start. That Servo takes these ways for a page is for the tests to say (`vendor/servo-net/tests`, and the self test's `reach`).
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, TcpListener};

use url::Url;

use crate::engine::EngineError;

/// Asks an engine to connect to a server of this computer in every way that it has, by its address and by its name. The server is there: an engine that
/// asks no rule gets in. An error if it did, in words for a log.
pub fn prove(mut connects: impl FnMut(&Url) -> Result<(), EngineError>) -> Result<(), String> {
    let listens = |address: IpAddr| {
        let listener = TcpListener::bind((address, 0))?;
        listener.set_nonblocking(true)?;
        Ok((listener.local_addr()?.port(), listener))
    };
    let failed = |error: std::io::Error| format!("the engine cannot prove that it does not reach this computer: {error}");
    let four = listens(Ipv4Addr::LOCALHOST.into()).map_err(failed)?;
    // Some systems have no IPv6. The address is tried all the same, and at a port where nobody is.
    let six = listens(Ipv6Addr::LOCALHOST.into()).ok();
    let port_of_six = six.as_ref().map_or(four.0, |(port, _)| *port);
    // A name may lead to either.
    for (host, port) in [("127.0.0.1", four.0), ("[::1]", port_of_six), ("localhost", four.0), ("localhost", port_of_six)] {
        for scheme in ["http", "ws"] {
            let url = Url::parse(&format!("{scheme}://{host}:{port}/")).map_err(|error| error.to_string())?;
            let got_in = connects(&url).is_ok();
            // Whatever the engine says of it.
            let came = [Some(&four), six.as_ref()].into_iter().flatten().any(|(_, listener)| listener.accept().is_ok());
            if got_in || came {
                return Err(format!("the engine reaches this computer at {scheme}://{host}, so it does not show the web"));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::net::TcpStream;

    use super::*;

    fn connect(url: &Url) -> Result<(), EngineError> {
        let address = (url.host_str().unwrap().trim_matches(['[', ']']), url.port().unwrap());
        TcpStream::connect(address).map(drop).map_err(|error| EngineError(error.to_string()))
    }

    #[test]
    fn an_engine_that_refuses_everything_is_let_go_on() {
        let mut tried = Vec::new();
        prove(|url| {
            tried.push(format!("{}://{}", url.scheme(), url.host_str().unwrap()));
            Err(EngineError("refused".into()))
        })
        .unwrap();
        tried.dedup();
        for way in ["http://127.0.0.1", "ws://127.0.0.1", "http://[::1]", "ws://[::1]", "http://localhost", "ws://localhost"] {
            assert!(tried.iter().any(|url| url == way), "{way}: {tried:?}");
        }
    }

    #[test]
    fn one_way_that_is_open_is_enough_to_end_it() {
        let six = TcpListener::bind("[::1]:0").is_ok();
        for (scheme, host) in [("http", "127.0.0.1"), ("ws", "127.0.0.1"), ("http", "[::1]"), ("ws", "[::1]"), ("http", "localhost"), ("ws", "localhost")] {
            if host == "[::1]" && !six {
                continue;
            }
            let is_open = |url: &Url| url.scheme() == scheme && url.host_str() == Some(host);
            let why = prove(|url| if is_open(url) { connect(url) } else { Err(EngineError("refused".into())) }).unwrap_err();
            assert!(why.contains(&format!("{scheme}://{host},")), "{why}");
            // Nor does it help to say that nothing came of it.
            let denies = |url: &Url| if is_open(url) { connect(url).and(Err(EngineError("refused".into()))) } else { Err(EngineError("refused".into())) };
            assert!(prove(denies).is_err(), "{scheme}://{host}");
        }
    }
}
