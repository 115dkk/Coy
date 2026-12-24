//! Pixels between an engine, which paints RGBA, and the frame channel, which carries BGRA.
use base64::{Engine as _, engine::general_purpose::STANDARD};
use image::codecs::png::PngEncoder;
use image::{ExtendedColorType, ImageEncoder, RgbaImage, imageops};

/// The side of a tab's icon at four times its size on the screen. A page may name a picture of any size as its icon.
const ICON: u32 = 64;

pub fn swizzle(src: &[u8], dst: &mut [u8]) {
    assert_eq!(src.len(), dst.len());
    assert!(src.len().is_multiple_of(4));
    for (&[r, g, b, a], bgra) in src.as_chunks::<4>().0.iter().zip(dst.as_chunks_mut::<4>().0) {
        *bgra = [b, g, r, a];
    }
}

/// A page's icon as the link has it: a PNG in a `data:` address, made smaller where it is large.
pub fn icon(rgba: &[u8], width: u32, height: u32) -> Option<String> {
    let mut picture = RgbaImage::from_raw(width, height, rgba.to_vec()).filter(|_| width > 0 && height > 0)?;
    if width.max(height) > ICON {
        let side = |length: u32, other: u32| (u64::from(ICON) * u64::from(length) / u64::from(length.max(other))).max(1) as u32;
        picture = imageops::thumbnail(&picture, side(width, height), side(height, width));
    }
    let mut png = Vec::new();
    PngEncoder::new(&mut png).write_image(picture.as_raw(), picture.width(), picture.height(), ExtendedColorType::Rgba8).ok()?;
    Some(format!("data:image/png;base64,{}", STANDARD.encode(png)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_icon_becomes_a_png_no_larger_than_a_tab_needs() {
        let size = |rgba: &[u8], width, height| {
            let address = icon(rgba, width, height)?;
            let png = STANDARD.decode(address.strip_prefix("data:image/png;base64,").unwrap()).unwrap();
            let picture = image::load_from_memory(&png).unwrap().into_rgba8();
            Some((picture.dimensions(), picture.get_pixel(0, 0).0))
        };
        assert_eq!(size(&[1, 2, 3, 255], 1, 1), Some(((1, 1), [1, 2, 3, 255])));
        let red = [200, 0, 0, 255].repeat(512 * 128);
        assert_eq!(size(&red, 512, 128), Some(((64, 16), [200, 0, 0, 255])));
        assert_eq!(size(&red, 512 * 128, 1).unwrap().0, (64, 1));
        for (width, height) in [(0, 0), (2, 1), (u32::MAX, u32::MAX)] {
            assert_eq!(size(&[1, 2, 3, 255], width, height), None);
        }
    }
}
