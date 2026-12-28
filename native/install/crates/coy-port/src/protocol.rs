use std::io::{self, Write};
use std::net::IpAddr;

pub const MAGIC: &[u8] = b"CPT1";

pub enum Message<'a> {
    Listening,
    Taken,
    Failed(i32),
    Socket(u32, &'a [u8]),
}

impl Message<'_> {
    pub fn write(self, mut out: impl Write) -> io::Result<()> {
        let (kind, number, bytes): (_, _, &[u8]) = match self {
            Self::Listening => (b'L', None, &[]),
            Self::Taken => (b'T', None, &[]),
            Self::Failed(error) => (b'F', Some(error.to_le_bytes()), &[]),
            Self::Socket(seq, bytes) => (b'S', Some(seq.to_le_bytes()), bytes),
        };
        let len = bytes.len() + if number.is_some() { 4 } else { 0 };
        let [lo, hi] = u16::try_from(len).map_err(io::Error::other)?.to_le_bytes();
        out.write_all(&[kind, lo, hi])?;
        if let Some(number) = number {
            out.write_all(&number)?;
        }
        out.write_all(bytes)?;
        out.flush()
    }
}

pub struct Request {
    pub port: u16,
    pub pid: u32,
    pub addresses: Vec<IpAddr>,
}

impl Request {
    pub fn parse(mut args: impl Iterator<Item = String>) -> Option<Self> {
        if args.next()? != "listen" {
            return None;
        }
        let port = args.next()?.parse().ok()?;
        let pid = args.next()?.parse().ok()?;
        let addresses = args.map(|address| address.parse().ok()).collect::<Option<Vec<_>>>()?;
        (port != 0 && pid != 0 && !addresses.is_empty()).then_some(Self { port, pid, addresses })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn byte_order_and_lengths() {
        let mut bytes = MAGIC.to_vec();
        for message in [Message::Listening, Message::Taken, Message::Failed(-2), Message::Socket(0x1234, &[9, 8])] {
            message.write(&mut bytes).unwrap();
        }
        assert_eq!(bytes, b"CPT1L\0\0T\0\0F\x04\0\xfe\xff\xff\xffS\x06\x004\x12\0\0\x09\x08");
    }

    #[test]
    fn only_a_port_a_core_and_literal_addresses() {
        let parse = |line: &str| Request::parse(line.split_whitespace().map(String::from));
        let request = parse("listen 3500 42 0.0.0.0 ::").unwrap();
        assert_eq!((request.port, request.pid), (3500, 42));
        assert_eq!(request.addresses, [IpAddr::from([0; 4]), IpAddr::from([0u16; 8])]);
        for bad in
            ["", "dial 1 2 ::", "listen 65536 1 ::", "listen 0 1 ::", "listen 1 0 ::", "listen 1 x ::", "listen 1 2", "listen 1 2 [::]", "listen 1 2 :: host"]
        {
            assert!(parse(bad).is_none(), "{bad}");
        }
    }
}
