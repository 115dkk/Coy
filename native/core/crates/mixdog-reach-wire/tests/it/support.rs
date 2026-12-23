//! What the tests share: keys, invitations, and garbage that is the same on every run.

use std::net::IpAddr;
use std::sync::Arc;

use mixdog_reach_wire::Invitation;
use mixdog_reach_wire::PairingSecret;
use mixdog_reach_wire::Signer;
use mixdog_reach_wire::SoftwareKey;

pub fn key() -> Arc<SoftwareKey> {
    Arc::new(SoftwareKey::generate().expect("a key"))
}

pub fn invitation(host: &dyn Signer) -> Invitation {
    let addresses = ["192.168.0.7", "fd00::7"].map(|address| address.parse::<IpAddr>().expect("an address")).to_vec();
    Invitation::new(host.public_key().digest(), PairingSecret::random().expect("a secret"), 22690, addresses).expect("an invitation")
}

/// Numbers that look random and repeat with the seed (xorshift64*), so that a text that broke a reader breaks it again.
pub struct Noise(u64);

impl Noise {
    pub fn new(seed: u64) -> Self {
        Self(seed | 1)
    }

    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    pub fn below(&mut self, end: usize) -> usize {
        (self.next() % end as u64) as usize
    }

    /// `text` with one to four small damages: a byte replaced, removed, doubled, or the rest cut off.
    pub fn damage(&mut self, text: &str) -> String {
        const PUT: &[u8] = b"AZaz09-_=+/:{}[]\",\\ \0\x7f";
        let mut bytes = text.as_bytes().to_vec();
        for _ in 0..=self.below(4) {
            if bytes.is_empty() {
                break;
            }
            let at = self.below(bytes.len());
            match self.below(8) {
                0 => {
                    bytes.remove(at);
                }
                1 => bytes.insert(at, bytes[at]),
                2 => bytes.truncate(at),
                _ => bytes[at] = PUT[self.below(PUT.len())],
            }
        }
        String::from_utf8(bytes).expect("damage in ASCII stays ASCII")
    }
}
