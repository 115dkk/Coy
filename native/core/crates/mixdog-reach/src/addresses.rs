//! Which of this PC's addresses an invitation names.

use std::net::IpAddr;

use mixdog_reach_wire::invitation::MAX_ADDRESSES;

/// Of the addresses of all interfaces those a phone can dial, the ones of a home network first, and as many as an invitation
/// holds. Loopback leads a phone to itself, and a link-local address needs the name of an interface beside it.
pub fn invitation_addresses(interfaces: impl IntoIterator<Item = IpAddr>) -> Vec<IpAddr> {
    let mut addresses: Vec<IpAddr> = Vec::new();
    for address in interfaces.into_iter().map(|address| address.to_canonical()) {
        if is_reachable(&address) && !addresses.contains(&address) {
            addresses.push(address);
        }
    }
    addresses.sort_by_key(rank);
    addresses.truncate(MAX_ADDRESSES);
    addresses
}

fn is_reachable(address: &IpAddr) -> bool {
    let link_local = match address {
        IpAddr::V4(address) => address.is_link_local() || address.is_broadcast(),
        IpAddr::V6(address) => address.is_unicast_link_local(),
    };
    !(address.is_unspecified() || address.is_loopback() || address.is_multicast() || link_local)
}

fn rank(address: &IpAddr) -> u8 {
    match address {
        IpAddr::V4(address) if address.is_private() => 0,
        IpAddr::V6(address) if address.is_unique_local() => 1,
        IpAddr::V4(_) => 2,
        IpAddr::V6(_) => 3,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(addresses: &[&str]) -> Vec<String> {
        invitation_addresses(addresses.iter().map(|address| address.parse().unwrap())).iter().map(IpAddr::to_string).collect()
    }

    #[test]
    fn a_home_networks_addresses_come_first() {
        let found = ["127.0.0.1", "::1", "2001:db8::5", "100.64.0.9", "fe80::1", "fd00::5", "169.254.7.7", "192.168.0.7", "10.8.0.2", "0.0.0.0", "192.168.0.7"];
        assert_eq!(of(&found), ["192.168.0.7", "10.8.0.2", "fd00::5", "100.64.0.9", "2001:db8::5"]);
        assert!(of(&["127.0.0.1", "::1", "fe80::1", "169.254.7.7"]).is_empty());
    }

    #[test]
    fn an_invitation_never_gets_more_than_it_holds() {
        let many: Vec<String> = (1..30).map(|n| format!("2001:db8::{n}")).chain(["192.168.0.7".to_owned()]).collect();
        let kept = of(&many.iter().map(String::as_str).collect::<Vec<_>>());
        assert_eq!((kept.len(), kept[0].as_str()), (MAX_ADDRESSES, "192.168.0.7"));
    }
}
