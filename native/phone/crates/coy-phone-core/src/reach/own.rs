//! The networks that this phone makes itself (ADR 0043): USB tethering, and a hotspot just the same. The computer gets another address
//! there each time, so the phone looks for it: it asks the addresses of its own network, and no other, for the port that it knows. Who
//! answers still has to prove the computer's key.

use std::future::Future;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::pin::pin;
use std::time::Duration;

use futures::{StreamExt, stream::FuturesUnordered};
use mixdog_app_server_client::DialFailure;
use tokio::net::TcpStream;
use tokio::time::timeout;

/// How many addresses are asked at the same time, and how long each may take. There is one cable or one hop to all of them.
const AT_ONCE: usize = 64;
const ASKED: Duration = Duration::from_millis(500);

/// This phone's address in a network that it makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OwnNetwork {
    pub address: Ipv4Addr,
    pub prefix: u8,
    /// It lies on a USB cable.
    pub cable: bool,
}

impl OwnNetwork {
    /// A larger one counts as the 256 addresses around the phone's own.
    fn mask(self) -> u32 {
        u32::MAX << (32 - u32::from(self.prefix.clamp(24, 30)))
    }

    pub(super) fn holds(self, ip: IpAddr) -> bool {
        matches!(ip.to_canonical(), IpAddr::V4(ip) if ip != self.address && (ip.to_bits() ^ self.address.to_bits()) & self.mask() == 0)
    }

    fn others(self) -> impl Iterator<Item = Ipv4Addr> {
        let first = self.address.to_bits() & self.mask();
        (first + 1..first | !self.mask()).map(Ipv4Addr::from_bits).filter(move |ip| *ip != self.address)
    }
}

/// Tries `one` at every address that has one of the `ports` open. The first answer that settles it: the computer, or its word that this
/// phone is not let in. `None` when it is in none of the networks.
pub(super) async fn search<T, F>(networks: &[OwnNetwork], ports: &[u16], one: impl Fn(SocketAddr) -> F) -> Option<Result<T, DialFailure>>
where
    F: Future<Output = Result<T, DialFailure>>,
{
    let mut addresses = Vec::new();
    for ip in networks.iter().flat_map(|own| own.others()) {
        for &port in ports {
            addresses.push(SocketAddr::from((ip, port)));
        }
    }
    let mut left = addresses.into_iter();
    let (mut asked, mut tried) = (FuturesUnordered::new(), FuturesUnordered::new());
    loop {
        while asked.len() < AT_ONCE
            && let Some(endpoint) = left.next()
        {
            asked.push(async move { matches!(timeout(ASKED, TcpStream::connect(endpoint)).await, Ok(Ok(_))).then_some(endpoint) });
        }
        tokio::select! {
            Some(open) = asked.next(), if !asked.is_empty() => tried.extend(open.map(&one)),
            Some(result) = tried.next(), if !tried.is_empty() => {
                if result.as_ref().map_or_else(DialFailure::terminal, |_| true) {
                    return Some(result);
                }
            }
            else => return None,
        }
    }
}

/// The known addresses and the search beside each other. What went wrong with the known ones is told unless the search settles it.
pub(super) async fn beside<T>(
    known: impl Future<Output = Result<T, DialFailure>>,
    search: impl Future<Output = Option<Result<T, DialFailure>>>,
) -> Result<T, DialFailure> {
    let (mut known, mut search) = (pin!(known), pin!(search));
    tokio::select! {
        result = &mut known => match result {
            Err(why) if !why.terminal() => search.await.unwrap_or(Err(why)),
            settled => settled,
        },
        found = &mut search => match found {
            Some(settled) => settled,
            None => known.await,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;

    fn own(address: &str, prefix: u8) -> OwnNetwork {
        OwnNetwork { address: address.parse().unwrap(), prefix, cable: true }
    }

    #[test]
    fn only_its_own_network_is_asked_and_never_more_than_the_addresses_around() {
        let asked = |own: OwnNetwork| own.others().map(|ip| ip.to_string()).collect::<Vec<_>>();
        let all = asked(own("192.168.42.129", 24));
        assert_eq!((all.len(), all[0].as_str(), all[252].as_str()), (253, "192.168.42.1", "192.168.42.254"));
        assert!(!all.contains(&"192.168.42.129".to_owned()), "not itself");
        assert_eq!(asked(own("10.1.2.3", 8)).len(), 253);
        assert_eq!(asked(own("172.20.10.1", 28)).len(), 13);
        assert_eq!(asked(own("192.168.42.1", 32)), ["192.168.42.2"]);
        let network = own("192.168.42.129", 24);
        let holds = |ip: &str| network.holds(ip.parse().unwrap());
        assert!(holds("192.168.42.37") && holds("::ffff:192.168.42.37"));
        assert!(!holds("192.168.42.129") && !holds("192.168.43.37") && !holds("::1"));
    }

    #[tokio::test]
    async fn the_one_that_is_right_is_found_among_others_with_the_port_open() {
        let right = TcpListener::bind("127.0.7.200:0").await.unwrap();
        let port = right.local_addr().unwrap().port();
        let _wrong = TcpListener::bind(("127.0.7.20", port)).await.unwrap();
        let one = |endpoint: SocketAddr| async move { if endpoint.ip().to_string() == "127.0.7.200" { Ok(endpoint) } else { Err(DialFailure::Unreachable) } };
        let networks = [own("127.0.7.1", 24)];
        assert_eq!(search(&networks, &[port], one).await.unwrap().unwrap(), right.local_addr().unwrap());
        drop(right);
        assert!(search(&networks, &[port], one).await.is_none());
        assert!(search(&[], &[port], one).await.is_none());
    }

    #[tokio::test]
    async fn what_went_wrong_with_the_known_addresses_is_told_unless_the_search_settles_it() {
        let known = |result: Result<u8, DialFailure>| async move { result };
        let search = |result: Option<Result<u8, DialFailure>>| async move { result };
        let gone = || Err(DialFailure::Unreachable);
        assert!(matches!(beside(known(gone()), search(Some(Ok(1)))).await, Ok(1)));
        assert!(matches!(beside(known(Ok(2)), search(None)).await, Ok(2)));
        assert!(matches!(beside(known(gone()), search(None)).await, Err(DialFailure::Unreachable)));
        assert!(matches!(beside(known(Ok(2)), std::future::pending()).await, Ok(2)), "nobody waits for the search");
    }
}
