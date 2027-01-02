//! A transparent browser gives us the actual alpha, even for an empty pixel.
use std::io::{self, Read, Write};

pub(super) fn png(mut input: impl Read) -> io::Result<Vec<u8>> {
    let mut number = || -> io::Result<u32> {
        let mut bytes = [0; 4];
        input.read_exact(&mut bytes)?;
        Ok(u32::from_ne_bytes(bytes))
    };
    let (width, height) = (number()?, number()?);
    let invalid = io::ErrorKind::InvalidData;
    if width == 0 || height == 0 || width > 16384 || height > 16384 || width * height > 100_000_000 {
        return Err(invalid.into());
    }
    let mut data = Vec::new();
    let mut encoder = png::Encoder::new(&mut data, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_compression(png::Compression::Fast);
    let mut writer = encoder.write_header()?;
    let mut output = writer.stream_writer()?;
    let mut row = vec![0; width as usize * 4];
    for _ in 0..height {
        input.read_exact(&mut row)?;
        output.write_all(&row)?;
    }
    if input.read(&mut [0])? != 0 {
        return Err(invalid.into());
    }
    output.finish()?;
    writer.finish()?;
    Ok(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_pictures_keep_their_alpha_without_a_matte() {
        for pixels in [[255, 0, 0, 255, 0, 0, 0, 0], [127, 25, 82, 128, 0, 0, 0, 1]] {
            let mut bytes = [2_u32.to_ne_bytes(), 1_u32.to_ne_bytes()].concat();
            bytes.extend(pixels);
            let encoded = png(bytes.as_slice()).unwrap();
            let mut image = png::Decoder::new(io::Cursor::new(encoded)).read_info().unwrap();
            let mut decoded = [0; 8];
            image.next_frame(&mut decoded).unwrap();
            assert_eq!(decoded, pixels);
            assert!(png(&bytes[..15]).is_err());
            bytes.push(0);
            assert!(png(bytes.as_slice()).is_err());
        }
    }
}
