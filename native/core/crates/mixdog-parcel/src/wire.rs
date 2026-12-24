//! The messages of a transfer, without a stream.
//!
//! ```text
//! frame    = kind: u8, length: u32 big-endian, payload
//!
//! 1 Open    who dialled  { "v": 1, "offer": "<id>", "as": "receiver" | "sender" }
//! 2 Source  sender       { "size": n, "stamp": "…" }
//! 3 Resume  receiver     { "from": n, "tail": { "length": n, "sha256": "<hex>" } }
//! 4 Ready   sender       empty: bytes follow from `from`
//! 5 Allow   receiver     u64 big-endian: what lies below this offset may be sent
//! 6 Data    sender       u64 big-endian offset, 1 byte to 256 KiB
//! 7 End     sender       empty: every byte was sent, and the source is still what `Source` said
//! 8 Done    receiver     empty: the file is whole, on the disk and has its name
//! 9 Alive   both         empty
//! 10 Stop   both         { "why": "…", "detail": "…" }
//! ```
//!
//! Fields a reader does not know are ignored, so a later version can add some. A kind it does not know, or a length the kind
//! does not have, is the end: nothing is allocated from a length before [`Header::read`] has checked it.

use std::fmt;

use serde::Deserialize;
use serde::Deserializer;
use serde::Serialize;
use serde::Serializer;
use sha2::Digest as _;
use sha2::Sha256;

use crate::offer::Facts;
use crate::offer::OfferId;
use crate::offer::read_hex;

/// The version of the messages, in `Open`.
pub const VERSION: u32 = 1;

/// The longest payload of a message that is JSON.
pub const MAX_CONTROL_BYTES: usize = 16 * 1024;

/// The most bytes of the file in one `Data`.
pub const MAX_BLOCK_BYTES: usize = 256 * 1024;

/// The longest last piece both sides compare before they go on.
pub const MAX_TAIL_BYTES: u64 = 1024 * 1024;

/// The longest `detail` of a `Stop`, in characters.
pub const MAX_DETAIL_CHARS: usize = 512;

/// The kind and the length in front of every payload.
pub const HEADER_BYTES: usize = 5;

/// An offset, which `Allow` consists of and `Data` begins with.
pub(crate) const OFFSET_BYTES: usize = 8;

/// Why bytes are no message.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum WireError {
    #[error("a message of an unknown kind")]
    Kind,
    #[error("a message of a length its kind does not have")]
    Length,
    #[error("a message that does not read")]
    Malformed,
    #[error("another version of the messages")]
    Version,
}

/// What the side that dialled is in this transfer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Role {
    Receiver,
    Sender,
}

/// The first message: which offer the connection is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Open {
    v: u32,
    pub offer: OfferId,
    /// What the side that dialled is.
    #[serde(rename = "as")]
    pub role: Role,
}

impl Open {
    pub const fn new(offer: OfferId, role: Role) -> Self {
        Self { v: VERSION, offer, role }
    }
}

/// A SHA-256, as 64 lower-case hexadecimal digits.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Sha([u8; 32]);

impl Sha {
    pub fn of(bytes: &[u8]) -> Self {
        Self(Sha256::digest(bytes).into())
    }
}

impl fmt::Display for Sha {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|byte| write!(formatter, "{byte:02x}"))
    }
}

impl fmt::Debug for Sha {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "Sha({self})")
    }
}

impl Serialize for Sha {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Sha {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        read_hex(&text).map(Self).ok_or_else(|| serde::de::Error::custom("not a SHA-256"))
    }
}

/// The last piece the receiver holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tail {
    pub length: u64,
    pub sha256: Sha,
}

/// Where the receiver wants to go on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Resume {
    pub from: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tail: Option<Tail>,
}

/// Why a side ends a transfer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Why {
    /// A person or an agent ended it.
    Cancelled,
    /// It cannot be done now, but it could be another time.
    Later,
    /// The source is not what was offered, or not what it was before the break.
    Changed,
    /// The file does not fit on the receiving side.
    NoSpace,
    /// The sending side cannot read the source.
    Unreadable,
    /// The receiving side cannot write the file.
    Unwritable,
    /// The other side knows no such offer, or no longer.
    UnknownOffer,
    /// The other side did not keep to the messages.
    Protocol,
}

impl<'de> Deserialize<'de> for Why {
    /// A reason of a later version ends the transfer as well, and nothing says that another try would help.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(match String::deserialize(deserializer)?.as_str() {
            "cancelled" => Self::Cancelled,
            "later" => Self::Later,
            "changed" => Self::Changed,
            "noSpace" => Self::NoSpace,
            "unreadable" => Self::Unreadable,
            "unwritable" => Self::Unwritable,
            "unknownOffer" => Self::UnknownOffer,
            _ => Self::Protocol,
        })
    }
}

/// The last word of a side.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stop {
    pub why: Why,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    detail: Option<String>,
}

impl Stop {
    pub fn new(why: Why, detail: Option<&str>) -> Self {
        Self { why, detail: detail.map(one_line).filter(|detail| !detail.is_empty()) }
    }

    /// For a log or a tooltip, never for a decision: it is the other side's own text.
    pub fn detail(&self) -> Option<&str> {
        self.detail.as_deref()
    }
}

/// `text` without control characters and at most [`MAX_DETAIL_CHARS`] long. Both ends apply it.
fn one_line(text: &str) -> String {
    text.chars().filter(|character| !character.is_control()).take(MAX_DETAIL_CHARS).collect()
}

/// One message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Frame {
    Open(Open),
    Source(Facts),
    Resume(Resume),
    Ready,
    Allow(u64),
    Data { at: u64, bytes: Vec<u8> },
    End,
    Done,
    Alive,
    Stop(Stop),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Open = 1,
    Source = 2,
    Resume = 3,
    Ready = 4,
    Allow = 5,
    Data = 6,
    End = 7,
    Done = 8,
    Alive = 9,
    Stop = 10,
}

impl Kind {
    const ALL: [Self; 10] = [Self::Open, Self::Source, Self::Resume, Self::Ready, Self::Allow, Self::Data, Self::End, Self::Done, Self::Alive, Self::Stop];

    fn read(byte: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| *kind as u8 == byte)
    }

    fn lengths(self) -> std::ops::RangeInclusive<usize> {
        match self {
            Self::Open | Self::Source | Self::Resume | Self::Stop => 0..=MAX_CONTROL_BYTES,
            Self::Allow => OFFSET_BYTES..=OFFSET_BYTES,
            Self::Data => OFFSET_BYTES + 1..=OFFSET_BYTES + MAX_BLOCK_BYTES,
            Self::Ready | Self::End | Self::Done | Self::Alive => 0..=0,
        }
    }
}

/// A frame's kind and the length of its payload, both checked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    kind: Kind,
    length: usize,
}

impl Header {
    pub fn read(bytes: [u8; HEADER_BYTES]) -> Result<Self, WireError> {
        let [kind, length @ ..] = bytes;
        let kind = Kind::read(kind).ok_or(WireError::Kind)?;
        let length = usize::try_from(u32::from_be_bytes(length)).map_err(|_| WireError::Length)?;
        if !kind.lengths().contains(&length) {
            return Err(WireError::Length);
        }
        Ok(Self { kind, length })
    }

    /// The bytes of the payload in front of the body: the offset of `Allow` and `Data`.
    pub(crate) fn lead(self) -> usize {
        if matches!(self.kind, Kind::Allow | Kind::Data) { OFFSET_BYTES } else { 0 }
    }

    /// The bytes of the payload behind the [`lead`](Self::lead).
    pub(crate) fn body(self) -> usize {
        self.length - self.lead()
    }
}

impl Frame {
    /// The frame of `header`, whose payload is `lead` (of [`Header::lead`] bytes, else zeros) and `body`.
    pub(crate) fn read(header: Header, lead: [u8; OFFSET_BYTES], body: Vec<u8>) -> Result<Self, WireError> {
        fn json<'a, T: Deserialize<'a>>(body: &'a [u8]) -> Result<T, WireError> {
            serde_json::from_slice(body).map_err(|_| WireError::Malformed)
        }
        let offset = u64::from_be_bytes(lead);
        Ok(match header.kind {
            Kind::Open => {
                // The other fields of another version may have another shape.
                #[derive(Deserialize)]
                struct Versioned {
                    v: u32,
                }
                if json::<Versioned>(&body)?.v != VERSION {
                    return Err(WireError::Version);
                }
                Self::Open(json(&body)?)
            }
            Kind::Source => Self::Source(json(&body)?),
            Kind::Resume => Self::Resume(json(&body)?),
            Kind::Ready => Self::Ready,
            Kind::Allow => Self::Allow(offset),
            Kind::Data => Self::Data { at: offset, bytes: body },
            Kind::End => Self::End,
            Kind::Done => Self::Done,
            Kind::Alive => Self::Alive,
            Kind::Stop => {
                let Stop { why, detail } = json(&body)?;
                Self::Stop(Stop::new(why, detail.as_deref()))
            }
        })
    }

    pub(crate) fn pack(self) -> Packed {
        fn json(value: &impl Serialize) -> Vec<u8> {
            serde_json::to_vec(value).expect("strings and numbers are JSON")
        }
        let (kind, offset, body) = match self {
            Self::Open(open) => (Kind::Open, None, json(&open)),
            Self::Source(facts) => (Kind::Source, None, json(&facts)),
            Self::Resume(resume) => (Kind::Resume, None, json(&resume)),
            Self::Ready => (Kind::Ready, None, Vec::new()),
            Self::Allow(below) => (Kind::Allow, Some(below), Vec::new()),
            Self::Data { at, bytes } => (Kind::Data, Some(at), bytes),
            Self::End => (Kind::End, None, Vec::new()),
            Self::Done => (Kind::Done, None, Vec::new()),
            Self::Alive => (Kind::Alive, None, Vec::new()),
            Self::Stop(stop) => (Kind::Stop, None, json(&stop)),
        };
        let lead = offset.map(u64::to_be_bytes);
        let length = body.len() + lead.map_or(0, |lead| lead.len());
        debug_assert!(kind.lengths().contains(&length), "{kind:?} of {length} bytes");
        let mut head = Vec::with_capacity(HEADER_BYTES + OFFSET_BYTES);
        head.push(kind as u8);
        head.extend_from_slice(&u32::try_from(length).expect("a frame is short").to_be_bytes());
        head.extend_from_slice(lead.as_ref().map_or(&[], |lead| &lead[..]));
        Packed { head, body, is_data: kind == Kind::Data }
    }

    /// The frame as it goes over the stream.
    pub fn to_bytes(self) -> Vec<u8> {
        let Packed { mut head, body, .. } = self.pack();
        head.extend_from_slice(&body);
        head
    }

    /// For a message about a frame that came out of turn.
    pub(crate) fn name(&self) -> &'static str {
        match self {
            Self::Open(_) => "Open",
            Self::Source(_) => "Source",
            Self::Resume(_) => "Resume",
            Self::Ready => "Ready",
            Self::Allow(_) => "Allow",
            Self::Data { .. } => "Data",
            Self::End => "End",
            Self::Done => "Done",
            Self::Alive => "Alive",
            Self::Stop(_) => "Stop",
        }
    }
}

/// A frame ready to be written. The bytes of a block stay where they are.
pub(crate) struct Packed {
    head: Vec<u8>,
    body: Vec<u8>,
    is_data: bool,
}

impl Packed {
    /// What is left behind the first `written` bytes, up to the next seam; empty at the end.
    pub(crate) fn rest(&self, written: usize) -> &[u8] {
        match written.checked_sub(self.head.len()) {
            None => &self.head[written..],
            Some(written) => &self.body[written..],
        }
    }

    /// How many bytes of the file it carries.
    pub(crate) fn data(&self) -> usize {
        if self.is_data { self.body.len() } else { 0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::offer::Stamp;

    fn read(bytes: &[u8]) -> Result<Frame, WireError> {
        let (head, payload) = bytes.split_first_chunk().expect("a header");
        let header = Header::read(*head)?;
        assert_eq!(header.lead() + header.body(), payload.len());
        let mut lead = [0; OFFSET_BYTES];
        lead[..header.lead()].copy_from_slice(&payload[..header.lead()]);
        Frame::read(header, lead, payload[header.lead()..].to_vec())
    }

    fn json(kind: u8, text: &str) -> Vec<u8> {
        [&[kind][..], &(text.len() as u32).to_be_bytes(), text.as_bytes()].concat()
    }

    /// Every frame byte for byte, as an end in another language has to write and read it.
    #[test]
    fn the_frames_are_fixed() {
        let id = OfferId::from_bytes([0xab; 16]);
        let sha = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        let table = [
            (Frame::Open(Open::new(id, Role::Receiver)), json(1, &format!(r#"{{"v":1,"offer":"{}","as":"receiver"}}"#, "ab".repeat(16)))),
            (Frame::Source(Facts { size: 5, stamp: Stamp::new("s").unwrap() }), json(2, r#"{"size":5,"stamp":"s"}"#)),
            (Frame::Resume(Resume { from: 0, tail: None }), json(3, r#"{"from":0}"#)),
            (
                Frame::Resume(Resume { from: 9, tail: Some(Tail { length: 3, sha256: Sha::of(b"abc") }) }),
                json(3, &format!(r#"{{"from":9,"tail":{{"length":3,"sha256":"{sha}"}}}}"#)),
            ),
            (Frame::Ready, vec![4, 0, 0, 0, 0]),
            (Frame::Allow(0x0102), vec![5, 0, 0, 0, 8, 0, 0, 0, 0, 0, 0, 1, 2]),
            (Frame::Data { at: 3, bytes: b"xy".to_vec() }, vec![6, 0, 0, 0, 10, 0, 0, 0, 0, 0, 0, 0, 3, b'x', b'y']),
            (Frame::End, vec![7, 0, 0, 0, 0]),
            (Frame::Done, vec![8, 0, 0, 0, 0]),
            (Frame::Alive, vec![9, 0, 0, 0, 0]),
            (Frame::Stop(Stop::new(Why::NoSpace, None)), json(10, r#"{"why":"noSpace"}"#)),
            (Frame::Stop(Stop::new(Why::UnknownOffer, Some("a\nb"))), json(10, r#"{"why":"unknownOffer","detail":"ab"}"#)),
        ];
        for (frame, bytes) in table {
            assert_eq!(frame.clone().to_bytes(), bytes, "{frame:?}");
            assert_eq!(read(&bytes).as_ref(), Ok(&frame));
        }
    }

    #[test]
    fn a_later_version_may_add_fields_and_reasons() {
        assert_eq!(read(&json(3, r#"{"from":0,"tail":null,"blocks":[1]}"#)), Ok(Frame::Resume(Resume { from: 0, tail: None })));
        assert_eq!(read(&json(10, r#"{"why":"tired"}"#)), Ok(Frame::Stop(Stop::new(Why::Protocol, None))));
        assert_eq!(read(&json(1, r#"{"v":2,"parcel":7}"#)), Err(WireError::Version));
    }

    #[test]
    fn a_length_is_checked_before_anything_else() {
        let header = |kind: u8, length: u32| {
            let [a, b, c, d] = length.to_be_bytes();
            Header::read([kind, a, b, c, d])
        };
        for (kind, longest) in [(1, 16 * 1024), (2, 16 * 1024), (3, 16 * 1024), (4, 0), (5, 8), (6, 8 + 256 * 1024), (7, 0), (8, 0), (9, 0), (10, 16 * 1024)] {
            assert!(header(kind, longest).is_ok(), "{kind}");
            for wrong in [longest + 1, u32::MAX] {
                assert_eq!(header(kind, wrong), Err(WireError::Length), "{kind}");
            }
        }
        for (kind, short) in [(5, 7), (5, 0), (6, 8), (6, 0)] {
            assert_eq!(header(kind, short), Err(WireError::Length), "{kind}");
        }
        for unknown in [0, 11, 255] {
            assert_eq!(header(unknown, 0), Err(WireError::Kind));
        }
    }

    #[test]
    fn what_does_not_read_is_an_error() {
        let long = format!(r#"{{"size":1,"stamp":"{}"}}"#, "a".repeat(129));
        for (kind, text) in [
            (1, r#"{"v":1,"offer":"x","as":"sender"}"#),
            (1, r#"{"v":1,"offer":"abababababababababababababababab","as":"both"}"#),
            (2, ""),
            (2, r#"{"size":-1,"stamp":"s"}"#),
            (2, r#"{"size":1.5,"stamp":"s"}"#),
            (2, r#"{"size":18446744073709551616,"stamp":"s"}"#),
            (2, &long),
            (3, r#"{"from":1,"tail":{"length":1,"sha256":"BA"}}"#),
            (10, "{}"),
        ] {
            assert_eq!(read(&json(kind, text)), Err(WireError::Malformed), "{text}");
        }
    }

    #[test]
    fn a_detail_has_an_end() {
        let stop = Stop::new(Why::Later, Some(&"가".repeat(10_000)));
        assert_eq!(stop.detail().unwrap().chars().count(), MAX_DETAIL_CHARS);
        assert!(Frame::Stop(stop).to_bytes().len() <= HEADER_BYTES + MAX_CONTROL_BYTES);
        let sent = format!(r#"{{"why":"later","detail":"{}"}}"#, "a".repeat(9_000));
        let Ok(Frame::Stop(read)) = read(&json(10, &sent)) else { panic!("a long detail is cut, not refused") };
        assert_eq!(read.detail().unwrap().len(), MAX_DETAIL_CHARS);
    }
}
