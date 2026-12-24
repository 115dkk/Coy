//! Archives as Coy's workflow makes them, and as nobody should. Written byte by byte, because no library writes the second kind.
use std::io::Write as _;

/// One entry, with what the archive says about it.
#[derive(Clone, Debug)]
pub struct Entry {
    pub name: Vec<u8>,
    /// The letter of its kind in a tar: `0` for a file, `5` for a folder.
    pub kind: u8,
    pub mode: u32,
    pub bytes: Vec<u8>,
    /// The size that it claims, if it is not the true one.
    pub claims: Option<u64>,
}

pub fn file(name: &str, bytes: &[u8]) -> Entry {
    Entry { name: name.into(), kind: b'0', mode: 0o644, bytes: bytes.into(), claims: None }
}

pub fn program(name: &str, bytes: &[u8]) -> Entry {
    Entry { mode: 0o755, ..file(name, bytes) }
}

pub fn folder(name: &str) -> Entry {
    Entry { kind: b'5', mode: 0o755, ..file(name, b"") }
}

fn header(entry: &Entry) -> [u8; 512] {
    let mut header = [0; 512];
    let name = &entry.name[..entry.name.len().min(100)];
    header[..name.len()].copy_from_slice(name);
    let mut put = |at: usize, text: String| header[at..at + text.len()].copy_from_slice(text.as_bytes());
    put(100, format!("{:07o}", entry.mode));
    put(108, "0000000\u{0}0000000".into());
    put(124, format!("{:011o}", entry.claims.unwrap_or(entry.bytes.len() as u64)));
    put(136, "00000000000".into());
    put(257, "ustar  ".into());
    header[156] = entry.kind;
    header[148..156].fill(b' ');
    let sum: u32 = header.iter().copied().map(u32::from).sum();
    header[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
    header
}

/// As `tar -czf` of GNU makes it: a name over 100 characters comes in an entry before.
pub fn tar_gz(entries: &[Entry]) -> Vec<u8> {
    let mut tar = Vec::new();
    let mut put = |entry: &Entry| {
        tar.extend_from_slice(&header(entry));
        tar.extend_from_slice(&entry.bytes);
        tar.resize(tar.len().next_multiple_of(512), 0);
    };
    for entry in entries {
        if entry.name.len() > 100 {
            put(&Entry { kind: b'L', ..file("././@LongLink", &[&entry.name[..], &[0]].concat()) });
        }
        put(entry);
    }
    tar.resize(tar.len() + 1024, 0);
    gz(&tar)
}

pub fn gz(bytes: &[u8]) -> Vec<u8> {
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    gz.write_all(bytes).unwrap();
    gz.finish().unwrap()
}

/// As PowerShell makes it: nothing says which system it is from, and a folder is a name with a slash at its end. `unix` puts the kinds and
/// modes in, as Info-ZIP does.
pub fn zip(entries: &[Entry], unix: bool) -> Vec<u8> {
    let (mut zip, mut list) = (Vec::new(), Vec::new());
    for entry in entries {
        let mut name = entry.name.clone();
        if entry.kind == b'5' && !name.ends_with(b"/") && !name.ends_with(b"\\") {
            name.push(b'/');
        }
        let mut sum = flate2::Crc::new();
        sum.update(&entry.bytes);
        let at = zip.len() as u32;
        let size = entry.claims.unwrap_or(entry.bytes.len() as u64) as u32;
        let deflated = {
            let mut deflate = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::fast());
            deflate.write_all(&entry.bytes).unwrap();
            deflate.finish().unwrap()
        };
        // Version, flags (the name is UTF-8), deflate, time, date, checksum, sizes, length of the name.
        let mut common = [20_u16, 1 << 11, 8, 0, 0x21].map(u16::to_le_bytes).concat();
        common.extend([sum.sum(), deflated.len() as u32, size].map(u32::to_le_bytes).concat());
        common.extend((name.len() as u16).to_le_bytes());
        zip.extend([b"PK\x03\x04", &common[..], &[0, 0], &name, &deflated].concat());

        let kind = match entry.kind {
            b'0' => 0o100_000,
            b'2' => 0o120_000,
            b'3' => 0o020_000,
            b'5' => 0o040_000,
            _ => 0o010_000,
        };
        let attributes = if unix { (kind | entry.mode) << 16 } else { 0 };
        let made_by = if unix { [20, 3] } else { [20, 0] };
        list.extend([b"PK\x01\x02", &made_by[..], &common, &[0; 8], &attributes.to_le_bytes(), &at.to_le_bytes(), &name].concat());
    }
    let (at, count) = (zip.len() as u32, (entries.len() as u16).to_le_bytes());
    zip.extend_from_slice(&list);
    zip.extend([b"PK\x05\x06", &[0; 4][..], &count, &count, &(list.len() as u32).to_le_bytes(), &at.to_le_bytes(), &[0, 0]].concat());
    zip
}
