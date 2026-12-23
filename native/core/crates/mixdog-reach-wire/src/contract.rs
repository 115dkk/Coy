//! The number that lets a phone in (ADR 0023): it names what a phone may expect of a host's protocol 2, and it changes only
//! when an older reader could not go on. Versions of the programs do not have to match.
//!
//! A paired phone opens a WebSocket at [`UPGRADE_PATH`] inside the TLS connection and names its number in [`CONTRACT_HEADER`].
//! The host answers `101`, or `426` with [`UpgradeRequired`] as its body; either answer names the host's version in
//! [`CORE_VERSION_HEADER`]. An `Origin` header is refused with `403`: it says that a web page dials.
//!
//! A pairing's WebSocket has the same path and none of these headers: a host does not tell its version to a phone it does not
//! know. The phone hears of an unserved contract on its first connection after the pairing.

use serde::Deserialize;
use serde::Serialize;

/// The contract this build speaks.
pub const CONTRACT: u32 = 1;

/// The oldest contract a host of this build still serves.
pub const OLDEST_SERVED: u32 = 1;

/// The path of the WebSocket upgrade, on a paired phone's connection and on a pairing's. The ALPN tells the two apart.
pub const UPGRADE_PATH: &str = "/phone";

/// The request header with the phone's contract, in decimal.
pub const CONTRACT_HEADER: &str = "Coy-Phone-Contract";

/// The answer header with the version of the host's core.
pub const CORE_VERSION_HEADER: &str = "Coy-Core-Version";

/// Where a phone's contract stands to the ones this build serves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Served {
    Yes,
    /// The phone's app has to be updated.
    PhoneTooOld,
    /// The host has to be updated.
    HostTooOld,
}

pub const fn served(contract: u32) -> Served {
    if contract < OLDEST_SERVED {
        Served::PhoneTooOld
    } else if contract > CONTRACT {
        Served::HostTooOld
    } else {
        Served::Yes
    }
}

/// The value of [`CONTRACT_HEADER`]: decimal digits without a sign, a space or a leading zero.
pub fn read_contract(value: &str) -> Option<u32> {
    let digits = !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit());
    (digits && !value.starts_with('0')).then(|| value.parse().ok()).flatten()
}

/// The body of the `426` a host answers a contract with that it does not serve: enough for the app to say which side to
/// update. `contract` is the newest the host serves, `oldest` the oldest.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpgradeRequired {
    pub core_version: String,
    pub contract: u32,
    pub oldest: u32,
}

impl UpgradeRequired {
    pub fn new(core_version: impl Into<String>) -> Self {
        Self { core_version: core_version.into(), contract: CONTRACT, oldest: OLDEST_SERVED }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_contract_is_a_plain_number() {
        assert_eq!(read_contract("1"), Some(1));
        assert_eq!(read_contract("4294967295"), Some(u32::MAX));
        for wrong in ["", "0", "01", "+1", "-1", " 1", "1 ", "1.0", "0x1", "one", "4294967296", "１"] {
            assert_eq!(read_contract(wrong), None, "{wrong:?}");
        }
    }

    #[test]
    fn the_range_says_which_side_is_behind() {
        assert_eq!(served(OLDEST_SERVED), Served::Yes);
        assert_eq!(served(CONTRACT), Served::Yes);
        assert_eq!(served(OLDEST_SERVED - 1), Served::PhoneTooOld);
        assert_eq!(served(CONTRACT + 1), Served::HostTooOld);
    }

    /// The body as both ends have to write and read it, and a later host's with a field this one does not know.
    #[test]
    fn the_body_of_the_426_is_fixed() {
        assert_eq!(serde_json::to_string(&UpgradeRequired::new("1.5.8")).unwrap(), r#"{"coreVersion":"1.5.8","contract":1,"oldest":1}"#);
        let later: UpgradeRequired = serde_json::from_str(r#"{"coreVersion":"3.0.0","contract":9,"oldest":7,"where":"x"}"#).unwrap();
        assert_eq!((later.contract, later.oldest), (9, 7));
    }
}
