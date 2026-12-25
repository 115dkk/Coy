//! Which addresses are of the web (docs/adr/0030). A page of the web may load what it likes, and Servo has no rule that keeps it from the servers
//! on this computer or from the devices in the house. So the engine that shows the web asks here before it connects, for the address that a
//! name has led to as well as for one that is written out.
//!
//! The blocks are those of IANA's registries as they were on 2026-12-24, which have the reasons and the RFCs:
//! <https://www.iana.org/assignments/iana-ipv4-special-registry>, <https://www.iana.org/assignments/iana-ipv6-special-registry> and
//! <https://www.iana.org/assignments/ipv6-address-space>. Rust's own `IpAddr::is_global` would say much the same, and is not stable.
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, UdpSocket};

/// The rule for a connection of the engine that shows the web: the address is of the web, and it is not one of the house all the same.
pub fn lets_through(address: IpAddr) -> bool {
    is_of_the_web(address) && !is_of_this_house(address)
}

/// Whether an address belongs to the public internet, by the number alone. What is in doubt does not.
pub fn is_of_the_web(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(address) => is_public_v4(address),
        IpAddr::V6(address) => is_public_v6(address),
    }
}

/// The blocks in which no server of the web is, each with the number of its bits that count.
const CLOSED_V4: [(Ipv4Addr, u32); 16] = [
    (Ipv4Addr::new(0, 0, 0, 0), 8),       // "This network". Most systems take 0.0.0.0 for this computer.
    (Ipv4Addr::new(10, 0, 0, 0), 8),      // Private use.
    (Ipv4Addr::new(100, 64, 0, 0), 10),   // Shared: between a provider and its customers, and private networks such as Tailscale's.
    (Ipv4Addr::new(127, 0, 0, 0), 8),     // This computer.
    (Ipv4Addr::new(169, 254, 0, 0), 16),  // Link-local, and what a cloud tells its own machines.
    (Ipv4Addr::new(172, 16, 0, 0), 12),   // Private use.
    (Ipv4Addr::new(192, 0, 0, 0), 24),    // For protocols. The two in it that are global are the next router's, whichever that is.
    (Ipv4Addr::new(192, 0, 2, 0), 24),    // Documentation.
    (Ipv4Addr::new(192, 88, 99, 0), 24),  // The nearest relay of 6to4, given up in 2015.
    (Ipv4Addr::new(192, 168, 0, 0), 16),  // Private use.
    (Ipv4Addr::new(198, 18, 0, 0), 15),   // Measuring devices.
    (Ipv4Addr::new(198, 51, 100, 0), 24), // Documentation.
    (Ipv4Addr::new(203, 0, 113, 0), 24),  // Documentation.
    (Ipv4Addr::new(224, 0, 0, 0), 4),     // Multicast, which has a registry of its own.
    (Ipv4Addr::new(240, 0, 0, 0), 4),     // Reserved.
    (Ipv4Addr::BROADCAST, 32),            // Everybody in the house. In the block before, and named so that nobody has to know that.
];

fn is_public_v4(address: Ipv4Addr) -> bool {
    CLOSED_V4.iter().all(|&(block, bits)| (address.to_bits() ^ block.to_bits()) >> (32 - bits) != 0)
}

/// The part of IPv6 that is given out to the public. All that lies outside of it is reserved or special: loopback, link-local, unique-local,
/// multicast, and the old and new ways to write an IPv4 address (`::a.b.c.d`, `::ffff:a.b.c.d`, `64:ff9b:1::/48`).
const GLOBAL_V6: (Ipv6Addr, u32) = (Ipv6Addr::new(0x2000, 0, 0, 0, 0, 0, 0, 0), 3);

/// What is not of the web within it.
const CLOSED_V6: [(Ipv6Addr, u32); 3] = [
    // For protocols, with Teredo (`2001::/32`) in it: a computer behind somebody's router, whose IPv4 address is a part of its own. The few in here
    // that are global are no servers of the web.
    (Ipv6Addr::new(0x2001, 0, 0, 0, 0, 0, 0, 0), 23),
    (Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 0), 32), // Documentation.
    (Ipv6Addr::new(0x3fff, 0, 0, 0, 0, 0, 0, 0), 20),     // Documentation.
];

/// How a network that has only IPv6 writes the IPv4 addresses of the internet: the last four bytes are one.
const TRANSLATED: (Ipv6Addr, u32) = (Ipv6Addr::new(0x64, 0xff9b, 0, 0, 0, 0, 0, 0), 96);
/// 6to4: the four bytes behind the first two are the IPv4 address of the router that the packets go to.
const SIX_TO_FOUR: (Ipv6Addr, u32) = (Ipv6Addr::new(0x2002, 0, 0, 0, 0, 0, 0, 0), 16);

fn is_public_v6(address: Ipv6Addr) -> bool {
    let within = |(block, bits): (Ipv6Addr, u32)| (address.to_bits() ^ block.to_bits()) >> (128 - bits) == 0;
    if within(TRANSLATED) {
        return is_public_v4(Ipv4Addr::from_bits(address.to_bits() as u32));
    }
    if within(SIX_TO_FOUR) {
        return is_public_v4(Ipv4Addr::from_bits((address.to_bits() >> 80) as u32));
    }
    within(GLOBAL_V6) && !CLOSED_V6.into_iter().any(within)
}

/// Whether an address of the web is one of this computer's or, with IPv6, of a device beside it. A provider gives a house with IPv6 public addresses
/// for all that is in it, and the server of a page knows the one that it was asked from.
fn is_of_this_house(address: IpAddr) -> bool {
    sends_from(address).is_some_and(|own| are_neighbours(own, address))
}

/// By IPv4 only the address itself says it, since nothing in it tells how large the network is. In IPv6 a network has the first 64 bits.
fn are_neighbours(own: IpAddr, other: IpAddr) -> bool {
    match (own, other) {
        (IpAddr::V6(own), IpAddr::V6(other)) => own.to_bits() >> 64 == other.to_bits() >> 64,
        _ => own == other,
    }
}

/// The address of this computer that the system would send from. It sends nothing: a socket of UDP is only told whom it would be for. None
/// if there is no way to that address, and then there is none for a connection.
fn sends_from(address: IpAddr) -> Option<IpAddr> {
    let any = if address.is_ipv4() { IpAddr::V4(Ipv4Addr::UNSPECIFIED) } else { IpAddr::V6(Ipv6Addr::UNSPECIFIED) };
    let socket = UdpSocket::bind((any, 0)).ok()?;
    socket.connect((address, 443)).ok()?;
    Some(socket.local_addr().ok()?.ip())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_is_of_the_web_or_of_the_house() {
        const WEB: bool = true;
        const HOUSE: bool = false;
        for (address, expected, why) in [
            ("8.8.8.8", WEB, "a server that everybody knows"),
            ("1.1.1.1", WEB, "low, and public"),
            ("93.184.215.14", WEB, "example.com's own"),
            ("223.255.255.255", WEB, "the last one before multicast"),
            ("192.31.196.1", WEB, "special and global (AS112)"),
            ("192.175.48.1", WEB, "the same"),
            ("0.0.0.0", HOUSE, "unspecified, and on most systems this computer"),
            ("0.0.0.1", HOUSE, "all of 0.0.0.0/8 is this network"),
            ("0.255.255.255", HOUSE, "up to its end"),
            ("1.0.0.0", WEB, "one past it"),
            ("9.255.255.255", WEB, "one before the private block"),
            ("10.0.0.0", HOUSE, "private"),
            ("10.255.255.255", HOUSE, "up to its end"),
            ("11.0.0.0", WEB, "one past it"),
            ("100.63.255.255", WEB, "one before the shared block"),
            ("100.64.0.0", HOUSE, "shared: Tailscale and providers"),
            ("100.100.100.200", HOUSE, "in it, and what a cloud tells its machines"),
            ("100.127.255.255", HOUSE, "up to its end"),
            ("100.128.0.0", WEB, "one past it"),
            ("126.255.255.255", WEB, "one before loopback"),
            ("127.0.0.1", HOUSE, "this computer"),
            ("127.0.0.53", HOUSE, "its name server"),
            ("127.255.255.255", HOUSE, "all of 127.0.0.0/8 is"),
            ("128.0.0.0", WEB, "one past it"),
            ("169.253.255.255", WEB, "one before link-local"),
            ("169.254.0.0", HOUSE, "link-local"),
            ("169.254.169.254", HOUSE, "what a cloud tells its machines"),
            ("169.254.255.255", HOUSE, "up to its end"),
            ("169.255.0.0", WEB, "one past it"),
            ("172.15.255.255", WEB, "one before the private block"),
            ("172.16.0.0", HOUSE, "private"),
            ("172.17.0.1", HOUSE, "in it, and where Docker is"),
            ("172.31.255.255", HOUSE, "up to its end"),
            ("172.32.0.0", WEB, "one past it"),
            ("192.0.0.0", HOUSE, "for protocols"),
            ("192.0.0.9", HOUSE, "global by the registry, and yet the nearest router (PCP)"),
            ("192.0.0.10", HOUSE, "the same (TURN)"),
            ("192.0.0.171", HOUSE, "how a network says that it translates"),
            ("192.0.0.255", HOUSE, "up to its end"),
            ("192.0.1.0", WEB, "one past it"),
            ("192.0.2.1", HOUSE, "documentation"),
            ("192.0.3.0", WEB, "one past it"),
            ("192.88.99.1", HOUSE, "the nearest relay of 6to4"),
            ("192.167.255.255", WEB, "one before the private block"),
            ("192.168.0.0", HOUSE, "private"),
            ("192.168.0.1", HOUSE, "the router"),
            ("192.168.255.255", HOUSE, "up to its end"),
            ("192.169.0.0", WEB, "one past it"),
            ("198.17.255.255", WEB, "one before the measuring devices"),
            ("198.18.0.0", HOUSE, "measuring devices, and what some proxies answer names with"),
            ("198.19.255.255", HOUSE, "up to their end"),
            ("198.20.0.0", WEB, "one past them"),
            ("198.51.100.1", HOUSE, "documentation"),
            ("203.0.113.1", HOUSE, "documentation"),
            ("224.0.0.0", HOUSE, "multicast"),
            ("224.0.0.251", HOUSE, "in it, and where names of the house are asked for"),
            ("239.255.255.250", HOUSE, "in it, and where devices are looked for"),
            ("240.0.0.0", HOUSE, "reserved"),
            ("255.255.255.254", HOUSE, "up to its end"),
            ("255.255.255.255", HOUSE, "everybody in the house"),
            ("2606:4700:4700::1111", WEB, "a server that everybody knows"),
            ("2001:4860:4860::8888", WEB, "past the block for protocols, although it begins alike"),
            ("2620:4f:8000::1", WEB, "special and global (AS112)"),
            ("2000::", WEB, "the first one of the part that is given out"),
            ("3ffe:ffff::1", WEB, "in it, one before documentation"),
            ("1fff:ffff:ffff:ffff:ffff:ffff:ffff:ffff", HOUSE, "one before the part that is given out"),
            ("4000::", HOUSE, "one past it: nobody has it"),
            ("::", HOUSE, "unspecified"),
            ("::1", HOUSE, "this computer"),
            ("::2", HOUSE, "0.0.0.2 in the old way to carry an IPv4 address"),
            ("::127.0.0.1", HOUSE, "this computer in the old way"),
            ("::8.8.8.8", HOUSE, "the old way leads nowhere, whatever it carries"),
            ("::ffff:127.0.0.1", HOUSE, "this computer, mapped"),
            ("::ffff:192.168.0.1", HOUSE, "the router, mapped"),
            ("::ffff:8.8.8.8", HOUSE, "no name leads to a mapped address, and who writes one out hides something"),
            ("::ffff:0:127.0.0.1", HOUSE, "this computer, by a translator's older form"),
            ("64:ff9b::8.8.8.8", WEB, "how a network without IPv4 writes a public address"),
            ("64:ff9b::127.0.0.1", HOUSE, "this computer, translated"),
            ("64:ff9b::10.0.0.1", HOUSE, "a private address, translated"),
            ("64:ff9b::a9fe:a9fe", HOUSE, "169.254.169.254, translated"),
            ("64:ff9b::1:8.8.8.8", HOUSE, "beside the block, which has 96 bits"),
            ("64:ff9b:1::8.8.8.8", HOUSE, "a translator of the house, and where in it the IPv4 address stands only the house knows"),
            ("64:ff9b:1::127.0.0.1", HOUSE, "the same"),
            ("100::1", HOUSE, "thrown away by every router"),
            ("100:0:0:1::1", HOUSE, "a dummy"),
            ("2001::1", HOUSE, "Teredo"),
            ("2001:0:4136:e378:8000:63bf:80ff:fffe", HOUSE, "Teredo, which carries 127.0.0.1 turned over"),
            ("2001:1::1", HOUSE, "global by the registry, and yet the nearest router (PCP)"),
            ("2001:2::1", HOUSE, "measuring devices"),
            ("2001:10::1", HOUSE, "names of a protocol that was given up"),
            ("2001:20::1", HOUSE, "names of a protocol, no servers"),
            ("2001:1ff:ffff::1", HOUSE, "the end of the block for protocols"),
            ("2001:200::1", WEB, "one past it, in Japan"),
            ("2001:db7:ffff::1", WEB, "one before documentation"),
            ("2001:db8::1", HOUSE, "documentation"),
            ("2001:db9::1", WEB, "one past it"),
            ("2002:808:808::1", WEB, "6to4 through 8.8.8.8"),
            ("2002:7f00:1::1", HOUSE, "6to4 through 127.0.0.1"),
            ("2002:c0a8:1::1", HOUSE, "6to4 through 192.168.0.1"),
            ("2002::1", HOUSE, "6to4 through 0.0.0.0"),
            ("3fff::1", HOUSE, "documentation"),
            ("3fff:fff:ffff::1", HOUSE, "up to its end"),
            ("3fff:1000::1", WEB, "one past it"),
            ("5f00::1", HOUSE, "the inside of a provider's network"),
            ("fc00::1", HOUSE, "unique-local"),
            ("fd7a:115c:a1e0::1", HOUSE, "in it, and Tailscale's"),
            ("fdff:ffff::1", HOUSE, "up to its end"),
            ("fe80::1", HOUSE, "link-local"),
            ("febf:ffff::1", HOUSE, "up to its end"),
            ("fec0::1", HOUSE, "what was private before fc00::/7"),
            ("ff02::fb", HOUSE, "multicast, where names of the house are asked for"),
            ("ff0e::1", HOUSE, "multicast, however far it reaches"),
        ] {
            assert_eq!(is_of_the_web(address.parse().unwrap()), expected, "{address}: {why}");
        }
    }

    /// The registry's blocks as they are printed there, and what it says of whether they are global. No answer stands for a block that was given up,
    /// or for one of which it depends on what it carries.
    #[test]
    fn no_block_of_the_registry_that_is_not_global_is_let_through() {
        let blocks = "0.0.0.0/8 10.0.0.0/8 100.64.0.0/10 127.0.0.0/8 169.254.0.0/16 172.16.0.0/12 192.0.0.0/24 192.0.2.0/24 192.88.99.0/24 192.168.0.0/16 \
            198.18.0.0/15 198.51.100.0/24 203.0.113.0/24 224.0.0.0/4 240.0.0.0/4 255.255.255.255/32 ::1/128 ::/128 ::/96 ::ffff:0:0/96 64:ff9b:1::/48 \
            100::/64 100:0:0:1::/64 2001::/23 2001::/32 2001:2::/48 2001:10::/28 2001:db8::/32 3fff::/20 5f00::/16 fc00::/7 fe80::/10 fec0::/10 ff00::/8";
        for block in blocks.split_whitespace() {
            let (first, bits) = block.split_once('/').unwrap();
            let bits: u32 = bits.parse().unwrap();
            let (first, last) = match first.parse().unwrap() {
                IpAddr::V4(first) => (IpAddr::V4(first), IpAddr::V4(Ipv4Addr::from_bits(first.to_bits() | u32::MAX.checked_shr(bits).unwrap_or(0)))),
                IpAddr::V6(first) => (IpAddr::V6(first), IpAddr::V6(Ipv6Addr::from_bits(first.to_bits() | u128::MAX.checked_shr(bits).unwrap_or(0)))),
            };
            assert!(!is_of_the_web(first) && !is_of_the_web(last), "{block}");
        }
    }

    #[test]
    fn a_house_with_public_addresses_is_a_house() {
        for (own, other, expected, why) in [
            ("93.184.215.14", "93.184.215.14", true, "this computer by its public address"),
            ("93.184.215.14", "93.184.215.15", false, "the next one may be anybody's"),
            ("2606:4700:1:2:aaaa::1", "2606:4700:1:2:aaaa::1", true, "this computer"),
            ("2606:4700:1:2:aaaa::1", "2606:4700:1:2:bbbb::1", true, "a device in the same house"),
            ("2606:4700:1:2:aaaa::1", "2606:4700:1:3:aaaa::1", false, "another network"),
            ("93.184.215.14", "2606:4700:1:2::1", false, "nothing in common"),
        ] {
            assert_eq!(are_neighbours(own.parse().unwrap(), other.parse().unwrap()), expected, "{own} and {other}: {why}");
        }
    }

    #[test]
    fn the_system_says_from_where_it_would_send() {
        // The one public thing about this computer that every computer has: it is asked about itself.
        let here = IpAddr::V4(Ipv4Addr::LOCALHOST);
        assert_eq!(sends_from(here), Some(here));
        assert!(is_of_this_house(here) && !lets_through(here));
        // A public address of its own, where it has one, or none that is public.
        if let Some(own) = sends_from("8.8.8.8".parse().unwrap()) {
            assert!(!lets_through(own), "{own}");
            assert!(lets_through("8.8.8.8".parse().unwrap()));
        }
    }
}
