//! A fitted picture can be much smaller than the original. The core leaves some originals to range reads.

use coy_presentation::prompt::picture_mime;
use serde::Deserialize;
use serde_json::json;

use super::{Connection, Engine, STANDARD, SeenFailure, SeenFile, SeenPicture};
use SeenFailure::{Failed, TooLarge};

#[derive(Deserialize)]
struct Preview {
    data: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
    size: u64,
    version: String,
}

#[derive(Deserialize)]
struct Part {
    data: String,
    offset: u64,
    size: u64,
    version: String,
}

impl Connection {
    pub async fn file_picture(&self, file: &SeenFile, width: u32, height: u32) -> Result<SeenPicture, SeenFailure> {
        let params = json!({"root": file.root, "rel": file.rel, "fit": {"width": width, "height": height, "drawn": true}});
        let mut preview: Preview = self.seen_call("projectFs/previewFile", params).await?;
        let bytes = match preview.data.take() {
            Some(data) => STANDARD.decode(data).map_err(|_| Failed)?,
            None => self.original(file, &preview).await?,
        };
        // Android draws each of these. An SVG comes as the picture of one (`drawn`), or from an older computer as its text.
        let mime = picture_mime(&bytes).or_else(|| bytes.starts_with(b"BM").then_some("image/bmp")).ok_or(Failed)?;
        let (width, height) = preview.width.zip(preview.height).or_else(|| dimensions(mime, &bytes)).ok_or(Failed)?;
        if width == 0 || height == 0 {
            return Err(Failed);
        }
        Ok(SeenPicture { bytes, width, height })
    }

    async fn original(&self, file: &SeenFile, preview: &Preview) -> Result<Vec<u8>, SeenFailure> {
        if preview.size > 64 << 20 {
            return Err(TooLarge);
        }
        let mut bytes = Vec::new();
        while (bytes.len() as u64) < preview.size {
            let offset = bytes.len() as u64;
            let length = (preview.size - offset).min(1 << 20);
            let params = json!({"root": file.root, "rel": file.rel, "offset": offset, "length": length});
            let part: Part = self.seen_call("projectFs/previewRange", params).await?;
            if part.offset != offset || part.size != preview.size || part.version != preview.version {
                return Err(Failed);
            }
            STANDARD.decode_vec(part.data, &mut bytes).map_err(|_| Failed)?;
            if bytes.len() as u64 != offset + length {
                return Err(Failed);
            }
        }
        Ok(bytes)
    }
}

/// Only an original served in parts comes without its dimensions.
fn dimensions(mime: &str, bytes: &[u8]) -> Option<(u32, u32)> {
    let big = |side: &[u8]| Some(u32::from_be_bytes(side.try_into().ok()?));
    let little = |side: &[u8]| Some(u32::from_le_bytes(side.try_into().ok()?));
    match mime {
        "image/png" => Some((big(bytes.get(16..20)?)?, big(bytes.get(20..24)?)?)),
        "image/webp" => match bytes.get(12..16)? {
            b"VP8X" => {
                let side = |at| {
                    let &[a, b, c] = bytes.get(at..at + 3)? else { return None };
                    Some(u32::from_le_bytes([a, b, c, 0]) + 1)
                };
                Some((side(24)?, side(27)?))
            }
            b"VP8L" => {
                let both = little(bytes.get(21..25)?)?;
                Some(((both & 0x3fff) + 1, ((both >> 14) & 0x3fff) + 1))
            }
            b"VP8 " => {
                let both = little(bytes.get(26..30)?)?;
                Some((both & 0x3fff, (both >> 16) & 0x3fff))
            }
            _ => None,
        },
        "image/gif" => {
            let &[a, b, c, d] = bytes.get(6..10)? else { return None };
            Some((u16::from_le_bytes([a, b]).into(), u16::from_le_bytes([c, d]).into()))
        }
        // A negative height is that of a picture written from the top.
        "image/bmp" => Some((little(bytes.get(18..22)?)?, little(bytes.get(22..26)?)?.cast_signed().unsigned_abs())),
        "image/jpeg" => jpeg(bytes.get(2..)?),
        _ => None,
    }
}

fn jpeg(mut rest: &[u8]) -> Option<(u32, u32)> {
    let word = |pair: &[u8]| Some(u16::from_be_bytes(pair.try_into().ok()?));
    while let [0xff, marker, body @ ..] = rest {
        if *marker == 0xff {
            rest = &rest[1..];
            continue;
        }
        let length = usize::from(word(body.get(..2)?)?);
        if matches!(marker, 0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf) {
            return Some((word(body.get(5..7)?)?.into(), word(body.get(3..5)?)?.into()));
        }
        rest = body.get(length..)?;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_original_can_give_its_size_without_a_decoder() {
        let jpeg = b"\xff\xd8\xff\xe0\x00\x04xx\xff\xc2\x00\x0b\x08\x00\x32\x00\x64";
        assert_eq!(dimensions("image/jpeg", jpeg), Some((100, 50)));
        assert_eq!(dimensions("image/jpeg", &jpeg[..13]), None);
        let webp = b"RIFF....WEBPVP8X....abcd\x63\0\0\x31\0\0";
        assert_eq!(dimensions("image/webp", webp), Some((100, 50)));
        assert_eq!(dimensions("image/webp", &webp[..29]), None);
        assert_eq!(dimensions("image/gif", b"GIF89a\x64\0\x32\0"), Some((100, 50)));
        let bmp = [b"BM".as_slice(), &[0; 16], &100i32.to_le_bytes(), &(-50i32).to_le_bytes()].concat();
        assert_eq!(dimensions("image/bmp", &bmp), Some((100, 50)));
    }
}
