//! What one side offers the other: the words that go over the conversation before any byte does.

use std::fmt;
use std::str::FromStr;

use serde::Deserialize;
use serde::Serialize;

/// The longest [`Stamp`], in characters.
pub const MAX_STAMP_CHARS: usize = 128;

/// The first size that is refused. Offsets then also fit the signed numbers of file systems and of Kotlin.
pub const SIZE_END: u64 = 1 << 63;

/// The name of an offer: 16 random bytes in the caller's hands, shown as 32 lower-case hexadecimal digits. Whoever knows it and
/// has a paired connection gets the file, so it has to be unguessable.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct OfferId([u8; 16]);

impl OfferId {
    pub const fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    pub const fn as_bytes(&self) -> &[u8; 16] {
        &self.0
    }
}

impl fmt::Display for OfferId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|byte| write!(formatter, "{byte:02x}"))
    }
}

impl fmt::Debug for OfferId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "OfferId({self})")
    }
}

impl FromStr for OfferId {
    type Err = &'static str;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        read_hex(text).map(Self).ok_or("not the id of an offer")
    }
}

impl TryFrom<String> for OfferId {
    type Error = &'static str;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        text.parse()
    }
}

// `From` is this module's own enum below, so the trait goes by its whole path.
impl std::convert::From<OfferId> for String {
    fn from(id: OfferId) -> Self {
        id.to_string()
    }
}

/// `N` bytes written as exactly `2 * N` lower-case hexadecimal digits.
pub(crate) fn read_hex<const N: usize>(text: &str) -> Option<[u8; N]> {
    let digit = |byte: u8| match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        _ => None,
    };
    let mut bytes = [0; N];
    if text.len() != 2 * N {
        return None;
    }
    let (pairs, _) = text.as_bytes().as_chunks();
    for (byte, [high, low]) in bytes.iter_mut().zip(pairs) {
        *byte = digit(*high)? << 4 | digit(*low)?;
    }
    Some(bytes)
}

/// Tells two versions of a source apart: equal stamps mean that nobody wrote to it in between. What it is made of is the
/// source's own affair; the other side only compares it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Stamp(String);

impl Stamp {
    /// `None` when `text` is longer than [`MAX_STAMP_CHARS`].
    pub fn new(text: impl Into<String>) -> Option<Self> {
        let text = text.into();
        (text.chars().count() <= MAX_STAMP_CHARS).then_some(Self(text))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for Stamp {
    type Error = &'static str;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        Self::new(text).ok_or("the stamp is too long")
    }
}

impl std::convert::From<Stamp> for String {
    fn from(stamp: Stamp) -> Self {
        stamp.0
    }
}

/// What makes a source the same source.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Facts {
    pub size: u64,
    pub stamp: Stamp,
}

/// Who offers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum From {
    Person,
    Agent { session: String },
}

/// One file on offer. `name` is the offering side's word; the receiving side cleans it
/// ([`clean_file_name`](crate::clean_file_name)) before it names anything by it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Offer {
    pub id: OfferId,
    pub name: String,
    pub size: u64,
    pub stamp: Stamp,
    pub from: From,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

impl Offer {
    /// The source as it was when it was offered.
    pub fn facts(&self) -> Facts {
        Facts { size: self.size, stamp: self.stamp.clone() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The words that go over the conversation, as a client in another language has to write them.
    #[test]
    fn an_offer_is_fixed() {
        let id: OfferId = "000102030405060708090a0b0c0d0e0f".parse().unwrap();
        assert_eq!(id.as_bytes(), &std::array::from_fn(|at| at as u8));
        let mut offer = Offer { id, name: "a.apk".into(), size: 7, stamp: Stamp::new("s").unwrap(), from: From::Person, note: None };
        let person = r#"{"id":"000102030405060708090a0b0c0d0e0f","name":"a.apk","size":7,"stamp":"s","from":{"kind":"person"}}"#;
        assert_eq!(serde_json::to_string(&offer).unwrap(), person);
        assert_eq!(serde_json::from_str::<Offer>(person).unwrap(), offer);
        (offer.from, offer.note) = (From::Agent { session: "x".into() }, Some("the build".into()));
        let agent = serde_json::to_string(&offer).unwrap();
        assert!(agent.ends_with(r#""from":{"kind":"agent","session":"x"},"note":"the build"}"#), "{agent}");
        assert_eq!(serde_json::from_str::<Offer>(&agent).unwrap(), offer);
    }

    #[test]
    fn an_id_and_a_stamp_have_one_shape() {
        for wrong in ["", "00", "000102030405060708090A0B0C0D0E0F", "000102030405060708090a0b0c0d0e0f00", "g00102030405060708090a0b0c0d0e0f"] {
            assert!(wrong.parse::<OfferId>().is_err(), "{wrong:?}");
        }
        assert!(Stamp::new("가".repeat(MAX_STAMP_CHARS)).is_some());
        assert!(Stamp::new("a".repeat(MAX_STAMP_CHARS + 1)).is_none());
        assert!(serde_json::from_str::<Stamp>(&format!("{:?}", "a".repeat(MAX_STAMP_CHARS + 1))).is_err());
    }
}
