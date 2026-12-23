use std::net::IpAddr;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use mixdog_reach_wire::Invitation;
use mixdog_reach_wire::KeyDigest;
use mixdog_reach_wire::PairingSecret;
use mixdog_reach_wire::invitation::INVITATION_PREFIX;
use mixdog_reach_wire::invitation::InvitationError;
use mixdog_reach_wire::invitation::MAX_ADDRESSES;
use mixdog_reach_wire::invitation::MAX_INVITATION_CHARS;

use crate::support::Noise;

fn with(port: u16, addresses: &[&str]) -> Result<Invitation, InvitationError> {
    let addresses = addresses.iter().map(|address| address.parse::<IpAddr>().unwrap()).collect();
    Invitation::new(KeyDigest::from_bytes([7; 32]), PairingSecret::from_bytes([9; 16]), port, addresses)
}

/// The text of `bytes`, whatever they say.
fn text_of(bytes: &[u8]) -> String {
    format!("{INVITATION_PREFIX}{}", URL_SAFE_NO_PAD.encode(bytes))
}

/// The bytes of a right invitation with one IPv4 and one IPv6 address.
fn bytes() -> Vec<u8> {
    let mut bytes = [vec![7; 32], vec![9; 16], 22690u16.to_be_bytes().to_vec(), vec![2, 4, 192, 168, 0, 7, 6]].concat();
    bytes.extend_from_slice(&"fd00::7".parse::<std::net::Ipv6Addr>().unwrap().octets());
    bytes
}

#[test]
fn an_invitation_comes_back_from_its_text() {
    let invitation = with(22690, &["192.168.0.7", "fd00::7"]).unwrap();
    assert_eq!(invitation.to_text().as_str(), text_of(&bytes()), "the layout is fixed");
    let read = Invitation::from_text(invitation.to_text().as_str()).unwrap();
    assert_eq!(read.host(), KeyDigest::from_bytes([7; 32]));
    assert_eq!(read.endpoints().map(|endpoint| endpoint.to_string()).collect::<Vec<_>>(), ["192.168.0.7:22690", "[fd00::7]:22690"]);
    assert_eq!(read.to_text(), invitation.to_text());

    let longest: Vec<String> = (1..=MAX_ADDRESSES).map(|n| format!("2001:db8::{n}")).collect();
    let longest = with(65535, &longest.iter().map(String::as_str).collect::<Vec<_>>()).unwrap().to_text();
    assert_eq!(longest.as_str().len(), MAX_INVITATION_CHARS);
    assert!(Invitation::from_text(longest.as_str()).is_ok());
}

/// The phone may be its own host, so loopback is an address; what names no single host is none.
#[test]
fn an_address_is_one_that_can_be_dialled() {
    for good in ["127.0.0.1", "::1", "10.0.0.1", "100.64.0.1", "203.0.113.5", "2001:db8::1", "169.254.3.4"] {
        assert!(with(1, &[good]).is_ok(), "{good}");
    }
    for bad in ["0.0.0.0", "::", "224.0.0.1", "ff02::1", "255.255.255.255", "fe80::1", "::ffff:192.168.0.7"] {
        assert_eq!(with(1, &[bad]).unwrap_err(), InvitationError::Addresses, "{bad}");
    }
    assert_eq!(with(1, &[]).unwrap_err(), InvitationError::Addresses);
    assert_eq!(with(1, &["10.0.0.1", "10.0.0.1"]).unwrap_err(), InvitationError::Addresses);
    let one_more: Vec<String> = (0..=MAX_ADDRESSES).map(|n| format!("10.0.0.{n}")).collect();
    let one_more: Vec<&str> = one_more.iter().map(String::as_str).collect();
    assert_eq!(with(1, &one_more).unwrap_err(), InvitationError::Addresses);
    assert!(with(1, &one_more[1..]).is_ok());
    assert_eq!(with(0, &["10.0.0.1"]).unwrap_err(), InvitationError::Port);
}

#[test]
fn a_damaged_text_is_refused() {
    let right = bytes();
    assert!(Invitation::from_text(&text_of(&right)).is_ok());
    for length in 0..right.len() {
        assert!(Invitation::from_text(&text_of(&right[..length])).is_err(), "cut to {length} bytes");
    }
    assert_eq!(Invitation::from_text(&text_of(&[&right[..], &[0]].concat())).unwrap_err(), InvitationError::Damaged);
    for (at, value) in [(50, 0), (50, 1), (50, 3), (50, 9), (50, 255), (51, 5), (51, 6), (56, 4), (56, 0)] {
        let mut changed = right.clone();
        changed[at] = value;
        assert!(Invitation::from_text(&text_of(&changed)).is_err(), "byte {at} as {value}");
    }
    let text = text_of(&right);
    for wrong in [
        String::new(),
        text.replace("coy-pair:1:", "coy-pair:2:"),
        text.replace("coy-pair:1:", "COY-PAIR:1:"),
        format!(" {text}"),
        format!("{text}\n"),
        format!("{text}="),
        format!("{text}{}", "A".repeat(MAX_INVITATION_CHARS)),
        text.replace("coy-pair:1:", "https://example.org/"),
    ] {
        assert!(Invitation::from_text(&wrong).is_err(), "{wrong:?}");
    }
}

/// Whatever a camera reads: the reader refuses it, or it is exactly a text that this crate writes. So two texts never mean the
/// same invitation, and nothing panics.
#[test]
fn garbage_is_refused_or_canonical() {
    let mut noise = Noise::new(23);
    let right = text_of(&bytes());
    let mut read = 0;
    for round in 0..60_000 {
        let text = match round % 3 {
            0 => noise.damage(&right),
            1 => {
                let mut changed = bytes();
                for _ in 0..=noise.below(3) {
                    let at = noise.below(changed.len());
                    changed[at] = noise.next() as u8;
                }
                text_of(&changed)
            }
            _ => {
                let length = noise.below(200);
                text_of(&(0..length).map(|_| noise.next() as u8).collect::<Vec<_>>())
            }
        };
        if let Ok(invitation) = Invitation::from_text(&text) {
            read += 1;
            assert_eq!(invitation.to_text().as_str(), text);
            assert!((1..=MAX_ADDRESSES).contains(&invitation.endpoints().count()));
        }
    }
    assert!(read > 1_000, "some of the garbage has to get far enough: {read}");
}

#[test]
fn the_secret_and_the_text_do_not_show_in_debug() {
    let invitation = with(22690, &["192.168.0.7"]).unwrap();
    let shown = format!("{invitation:?} {:?} {:?}", invitation.secret(), invitation.to_text());
    assert_eq!(shown, "Invitation { port: 22690, addresses: 1, .. } PairingSecret(..) InvitationText(..)");
}
