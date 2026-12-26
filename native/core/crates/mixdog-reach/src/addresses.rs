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

/// The local-only listener also works on a campus with globally routed interface addresses.
pub(crate) fn local_source(source: IpAddr, interfaces: &[(IpAddr, u8)]) -> bool {
    let source = source.to_canonical();
    if source.is_loopback() {
        return true;
    }
    match source {
        IpAddr::V4(ip) if ip.is_private() || ip.is_link_local() || matches!(ip.octets(), [100, 64..=127, _, _]) => return true,
        IpAddr::V6(ip) if ip.is_unique_local() || ip.is_unicast_link_local() => return true,
        _ => {}
    }
    interfaces.iter().any(|&(local, prefix)| match (source, local) {
        (IpAddr::V4(ip), IpAddr::V4(own)) if (1..=32).contains(&prefix) => (ip.to_bits() ^ own.to_bits()).leading_zeros() >= u32::from(prefix),
        (IpAddr::V6(ip), IpAddr::V6(own)) if (1..=128).contains(&prefix) => (ip.to_bits() ^ own.to_bits()).leading_zeros() >= u32::from(prefix.max(64)),
        _ => false,
    })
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

    #[test]
    fn a_forward_that_hides_the_source_counts_as_home() {
        let interfaces = [("192.168.1.8".parse().unwrap(), 24)];
        let phone = "203.0.113.19".parse().unwrap();
        let router = "192.168.1.1".parse().unwrap();
        assert!(!local_source(phone, &interfaces));
        assert!(local_source(router, &interfaces));
    }

    #[test]
    fn public_sources_need_a_local_interface_network() {
        let interfaces = [("203.0.113.132".parse().unwrap(), 25), ("2001:db8:1:2::5".parse().unwrap(), 48), ("2001:db8:2::1".parse().unwrap(), 96)];
        for source in [
            "127.0.0.1",
            "::1",
            "::ffff:10.0.0.1",
            "172.31.255.254",
            "192.168.0.1",
            "100.64.0.1",
            "100.127.255.255",
            "169.254.1.1",
            "fe80::5",
            "fd12::1",
            "203.0.113.129",
            "2001:db8:1:2::9",
            "2001:db8:2::abcd",
        ] {
            assert!(local_source(source.parse().unwrap(), &interfaces), "{source}");
        }
        for source in ["100.63.255.255", "100.128.0.1", "203.0.113.10", "::ffff:203.0.113.10", "2001:db8:1:3::1", "2001:db8:2::1:0:0", "198.51.100.1"] {
            assert!(!local_source(source.parse().unwrap(), &interfaces), "{source}");
        }
    }
}
