//! A picture in its document: as large as there is room, or with each of its points on one of the screen. It is decoded beside the interface,
//! and one that is changed on the disk takes the place of the old one when it is ready.

use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use gpui_kit::component::ElementExt;
use gpui_kit::*;

use crate::strings::t;
use crate::theme::AppTheme;
use crate::workbench::folder::FilePath;
use crate::workbench::fs::{Answer, Disk, Trouble};
use crate::workbench::side;

/// What the core gives as a picture (`previewRange`) and GPUI draws.
const ENDINGS: &[(&str, ImageFormat)] = &[
    ("png", ImageFormat::Png),
    ("jpg", ImageFormat::Jpeg),
    ("jpeg", ImageFormat::Jpeg),
    ("gif", ImageFormat::Gif),
    ("webp", ImageFormat::Webp),
    ("bmp", ImageFormat::Bmp),
    ("ico", ImageFormat::Ico),
    ("svg", ImageFormat::Svg),
];

/// How long nothing is said of a file that is still read.
pub const PATIENCE: Duration = Duration::from_millis(500);

/// The longest side that every graphics card takes.
const LONGEST: u32 = 8_192;

/// Each point takes four bytes while a picture is decoded, and a small file can say that it has billions of them. The largest that phones
/// take have 200 million.
const MOST_POINTS: u64 = 220_000_000;

/// All pictures of one that moves are held at once. One with more points than this in all of them, which a recording of the screen of a few hundred
/// kilobytes can have, shows the first and stands still.
const MOST_POINTS_MOVING: u64 = 80_000_000;

pub fn format(name: &str) -> Option<ImageFormat> {
    let ending = name.rsplit_once('.')?.1.to_lowercase();
    ENDINGS.iter().find(|(known, _)| *known == ending).map(|(_, format)| *format)
}

pub fn is_picture(name: &str) -> bool {
    format(name).is_some()
}

/// A picture that can be read as a text as well.
pub fn is_drawn(name: &str) -> bool {
    format(name) == Some(ImageFormat::Svg)
}

pub struct Drawn {
    pub image: Arc<RenderImage>,
    /// Its own, which is not that of `image` when that had to be made smaller.
    pub width: u32,
    pub height: u32,
    bytes: usize,
}

impl Drawn {
    /// Its size, in points and in bytes.
    pub fn about(&self) -> SharedString {
        format!("{} × {} · {}", self.width, self.height, bytes(self.bytes)).into()
    }
}

pub struct Picture {
    shows: Option<Result<Drawn, Trouble>>,
    /// At its own size.
    pub whole: bool,
    /// The room there is for it.
    room: Size<Pixels>,
    reading: Option<Task<()>>,
    /// It takes so long that somebody may ask themselves whether anything happens.
    slow: bool,
    _patience: Option<Task<()>>,
}

impl Picture {
    pub fn new() -> Picture {
        Picture { shows: None, whole: false, room: Size::default(), reading: None, slow: false, _patience: None }
    }

    pub fn read(&mut self, disk: &Disk, path: &FilePath, window: &mut Window, cx: &mut Context<Self>) {
        let Some(format) = format(path.name()) else { return };
        let (read, svg) = (disk.picture(path), cx.svg_renderer());
        self._patience = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PATIENCE).await;
            let _ = this.update(cx, |this, cx| {
                this.slow = true;
                cx.notify();
            });
        }));
        self.reading = Some(cx.spawn_in(window, async move |this, cx| {
            let answer = read.await;
            let drawn = cx.background_spawn(async move { answer.and_then(|picture| draw(format, picture, svg)) }).await;
            let _ = this.update_in(cx, |this, window, cx| {
                // Without a connection what was seen last is still there to be looked at.
                if matches!(drawn, Err(Trouble::Unreachable | Trouble::Busy)) && matches!(this.shows, Some(Ok(_))) {
                    return;
                }
                this.let_go(window, cx);
                this.shows = Some(drawn);
                cx.notify();
            });
        }));
    }

    /// Frees what the graphics card holds of it.
    pub fn let_go(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Ok(drawn)) = self.shows.take() {
            cx.drop_image(drawn.image, Some(window));
        }
    }

    /// Its size, in points and in bytes.
    pub fn about(&self) -> Option<SharedString> {
        if let Some(Ok(drawn)) = &self.shows { Some(drawn.about()) } else { None }
    }

    /// Whether it is larger than the room, so that it has two sizes to be seen in.
    pub fn is_large(&self) -> bool {
        let Some(Ok(drawn)) = &self.shows else { return false };
        self.whole || drawn.width as f32 > f32::from(self.room.width) || drawn.height as f32 > f32::from(self.room.height)
    }
}

pub fn bytes(count: usize) -> String {
    match count {
        0..1_000 => format!("{count} B"),
        1_000..1_000_000 => format!("{:.0} KB", count as f64 / 1e3),
        _ => format!("{:.1} MB", count as f64 / 1e6),
    }
}

/// A picture that a page names.
#[derive(Debug, PartialEq, Eq)]
pub enum InPage {
    /// It stands in the address itself.
    Data(ImageFormat, Vec<u8>),
    /// The way from the file of the page.
    File(ImageFormat, String),
    /// On a server, or nothing that can be drawn.
    Elsewhere,
}

pub fn in_page(address: &str) -> InPage {
    if let Some((kind, data)) = address.strip_prefix("data:image/").and_then(|data| data.split_once(";base64,")) {
        let kind = ENDINGS.iter().find(|(ending, _)| *ending == kind.trim_end_matches("+xml"));
        let bytes = base64::engine::general_purpose::STANDARD.decode(data.trim());
        return kind.zip(bytes.ok()).map_or(InPage::Elsewhere, |((_, format), bytes)| InPage::Data(*format, bytes));
    }
    let path = address.split(['?', '#']).next().unwrap_or_default();
    match format(path).filter(|_| !address.contains(':') && !address.starts_with("//")) {
        Some(format) => InPage::File(format, path.replace("%20", " ")),
        None => InPage::Elsewhere,
    }
}

pub fn draw_for_page(format: ImageFormat, bytes: Vec<u8>, svg: SvgRenderer) -> Answer<Arc<RenderImage>> {
    draw(format, bytes, svg).map(|drawn| drawn.image)
}

pub fn draw(format: ImageFormat, bytes: Vec<u8>, svg: SvgRenderer) -> Answer<Drawn> {
    let length = bytes.len();
    let points = points(&bytes).unwrap_or(0);
    if points > MOST_POINTS {
        return Err(Trouble::ChangedKind);
    }
    // GPUI draws one of lines twice as fine as it is large, for the screens that have the points for it.
    let scale = if format == ImageFormat::Svg { 2 } else { 1 };
    let still = if points * frames(format, &bytes) > MOST_POINTS_MOVING { still(&bytes) } else { None };
    let image = still.map_or_else(|| Image::from_bytes(format, bytes).to_image_data(svg), Ok).map_err(|error| {
        log::info!("a picture that cannot be drawn: {error}");
        Trouble::ChangedKind
    })?;
    let size = image.size(0);
    let (width, height) = (size.width.0 as u32, size.height.0 as u32);
    let image = if width.max(height) > LONGEST { smaller(&image, width, height).unwrap_or(image) } else { image };
    Ok(Drawn { image, width: width / scale, height: height / scale, bytes: length })
}

/// How many points a picture says it has; `None` for one of lines.
fn points(bytes: &[u8]) -> Option<u64> {
    let reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?;
    let (width, height) = reader.into_dimensions().ok()?;
    Some(u64::from(width) * u64::from(height))
}

/// How many pictures one that moves is made of, by the parts that its file names, without decoding them.
fn frames(format: ImageFormat, bytes: &[u8]) -> u64 {
    let frames = match format {
        ImageFormat::Gif => gif_frames(bytes),
        ImageFormat::Webp => webp_frames(bytes),
        _ => 1,
    };
    frames.max(1)
}

fn gif_frames(bytes: &[u8]) -> u64 {
    // A table of colours has three bytes for each, and their number stands in three bits of the byte that says that there is one.
    let table = |at: usize| bytes.get(at).filter(|flags| **flags & 0x80 != 0).map_or(0, |flags| 3 << ((flags & 7) + 1));
    let (mut at, mut frames) = (13 + table(10), 0);
    loop {
        at += match bytes.get(at) {
            Some(0x21) => 2,
            Some(0x2c) => {
                frames += 1;
                11 + table(at + 9)
            }
            _ => return frames,
        };
        // Blocks follow, each with its length in front, and an empty one is the last.
        while let Some(length) = bytes.get(at).filter(|length| **length > 0) {
            at += 1 + usize::from(*length);
        }
        at += 1;
    }
}

fn webp_frames(bytes: &[u8]) -> u64 {
    let (mut rest, mut frames) = (bytes.get(12..).unwrap_or_default(), 0);
    while let Some(([name @ .., a, b, c, d], after)) = rest.split_first_chunk::<8>() {
        frames += u64::from(name == b"ANMF");
        let length = u32::from_le_bytes([*a, *b, *c, *d]) as usize;
        rest = after.get(length.saturating_add(length % 2)..).unwrap_or_default();
    }
    frames
}

/// The first picture alone, with its colours in the order of GPUI.
fn still(bytes: &[u8]) -> Option<Arc<RenderImage>> {
    let mut first = image::load_from_memory(bytes).ok()?.into_rgba8();
    first.pixels_mut().for_each(|point| point.0.swap(0, 2));
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(first)])))
}

/// One that a graphics card takes, of the first frame.
fn smaller(large: &RenderImage, width: u32, height: u32) -> Option<Arc<RenderImage>> {
    let by = f64::from(LONGEST) / f64::from(width.max(height));
    let side = |side: u32| ((f64::from(side) * by) as u32).max(1);
    let whole = image::ImageBuffer::<image::Rgba<u8>, _>::from_raw(width, height, large.as_bytes(0)?)?;
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(image::imageops::thumbnail(&whole, side(width), side(height)))])))
}

impl Render for Picture {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let drawn = match &self.shows {
            Some(Ok(drawn)) => drawn,
            Some(Err(Trouble::ChangedKind)) => return side::says(t(cx, "This picture cannot be shown."), None, &app).px(px(18.)).into_any_element(),
            Some(Err(trouble)) => return side::says(trouble.words(cx), None, &app).px(px(18.)).into_any_element(),
            None if self.slow => return side::says(t(cx, "Loading…"), None, &app).px(px(18.)).into_any_element(),
            None => return Empty.into_any_element(),
        };
        let (width, height) = (px(drawn.width as f32), px(drawn.height as f32));
        let picture = img(drawn.image.clone()).id("picture");
        let this = cx.entity().downgrade();
        let frame = div().size_full().on_prepaint(move |bounds, window, cx| {
            let _ = this.update(cx, |this, cx| {
                if this.room != bounds.size {
                    this.room = bounds.size;
                    // Its buttons are drawn by the document.
                    cx.defer_in(window, |_, _, cx| cx.notify());
                }
            });
        });
        if self.whole {
            // It stands in the middle while it is smaller than the room, and is moved about when it is not.
            let inner = div().flex().items_center().justify_center().min_w_full().min_h_full().flex_none().child(picture.flex_none().w(width).h(height));
            return frame.child(div().id("around").size_full().overflow_scroll().flex().child(inner)).into_any_element();
        }
        let fits = picture.max_w_full().max_h_full().w(width).h(height).object_fit(ObjectFit::ScaleDown);
        frame.child(div().size_full().p(px(16.)).flex().items_center().justify_center().child(fits)).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

    use super::*;

    #[test]
    fn a_picture_is_known_by_its_ending() {
        assert!(is_picture("a.PNG") && is_picture("그림.jpeg") && !is_picture("png") && !is_picture("a.txt"));
        assert!(is_drawn("logo.svg") && !is_drawn("a.png"));
        assert_eq!([bytes(12), bytes(33_600), bytes(5_250_000)], ["12 B", "34 KB", "5.2 MB"]);
    }

    #[test]
    fn a_picture_of_a_page_is_a_file_or_stands_in_the_address() {
        assert_eq!(in_page("../art/a%20b.png?raw=1"), InPage::File(ImageFormat::Png, "../art/a b.png".into()));
        assert_eq!(in_page("data:image/svg+xml;base64,PHN2Zy8+"), InPage::Data(ImageFormat::Svg, b"<svg/>".to_vec()));
        assert_eq!(
            [in_page("https://example.com/a.png"), in_page("//cdn/a.png"), in_page("a.txt"), in_page("data:image/png;base64,?")],
            [const { InPage::Elsewhere }; 4]
        );
    }

    #[test]
    fn one_that_no_graphics_card_takes_is_made_smaller() {
        let large = RenderImage::new(vec![image::Frame::new(image::RgbaImage::new(10_000, 100))]);
        let small = smaller(&large, 10_000, 100).unwrap().size(0);
        assert_eq!((small.width.0, small.height.0), (8_192, 81));
    }

    #[test]
    fn the_points_are_known_before_they_are_decoded() {
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbaImage::new(30, 20).write_to(&mut png, image::ImageFormat::Png).unwrap();
        assert_eq!(points(png.get_ref()), Some(600));
        assert_eq!(points(b"<svg/>"), None);
        // It says that it is 65 536 wide and as high.
        let mut large = png.into_inner();
        large[16..24].copy_from_slice(&[0, 1, 0, 0, 0, 1, 0, 0]);
        let checksum = crc(&large[12..29]).to_be_bytes();
        large[29..33].copy_from_slice(&checksum);
        assert!(points(&large).is_some_and(|points| points > MOST_POINTS));
    }

    /// Of one point each, one with a table of colours of its own.
    #[test]
    fn the_pictures_of_one_that_moves_are_counted() {
        let picture = |table: &[u8]| {
            let mut picture = vec![0x21, 0xf9, 4, 0, 5, 0, 0, 0, 0x2c, 0, 0, 0, 0, 1, 0, 1, 0, if table.is_empty() { 0 } else { 0x80 }];
            picture.extend_from_slice(table);
            picture.extend_from_slice(&[2, 2, 0x44, 1, 0]);
            picture
        };
        let head = [b"GIF89a".as_slice(), &[1, 0, 1, 0, 0x80, 0, 0, 0, 0, 0, 255, 255, 255]].concat();
        let gif = |pictures: usize| [head.clone(), picture(&[0, 0, 0, 1, 1, 1]), picture(&[]).repeat(pictures - 1), vec![0x3b]].concat();
        assert_eq!([frames(ImageFormat::Gif, &gif(1)), frames(ImageFormat::Gif, &gif(300))], [1, 300]);
        assert!(still(&gif(300)).is_some_and(|image| image.frame_count() == 1));
        assert_eq!([frames(ImageFormat::Gif, &gif(9)[..60]), frames(ImageFormat::Gif, b""), frames(ImageFormat::Png, &gif(9))], [2, 1, 1]);
        let part = |name: &[u8], length: u32| [name, &length.to_le_bytes(), &vec![0; (length + length % 2) as usize]].concat();
        let webp = [b"RIFF\0\0\0\0WEBP".to_vec(), part(b"VP8X", 10), part(b"ANIM", 6), part(b"ANMF", 21).repeat(4)].concat();
        assert_eq!([frames(ImageFormat::Webp, &webp), frames(ImageFormat::Webp, b"RIFF")], [4, 1]);
    }

    fn crc(bytes: &[u8]) -> u32 {
        !bytes.iter().fold(!0, |crc, byte| (0..8).fold(crc ^ u32::from(*byte), |crc, _| if crc & 1 == 1 { crc >> 1 ^ 0xedb8_8320 } else { crc >> 1 }))
    }
}
