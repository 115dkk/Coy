//! A picture in its document: as large as there is room, or with each of its points on one of the screen. It is decoded beside the interface,
//! and one that is changed on the disk takes the place of the old one when it is ready.

use std::sync::Arc;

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

/// The longest side that every graphics card takes.
const LONGEST: u32 = 8_192;

fn format(name: &str) -> Option<ImageFormat> {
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

struct Drawn {
    image: Arc<RenderImage>,
    /// Its own, which is not that of `image` when that had to be made smaller.
    width: u32,
    height: u32,
    bytes: usize,
}

pub struct Picture {
    shows: Option<Result<Drawn, Trouble>>,
    /// At its own size.
    pub whole: bool,
    /// The room there is for it.
    room: Size<Pixels>,
    reading: Option<Task<()>>,
}

impl Picture {
    pub fn new() -> Picture {
        Picture { shows: None, whole: false, room: Size::default(), reading: None }
    }

    pub fn read(&mut self, disk: &Disk, path: &FilePath, window: &mut Window, cx: &mut Context<Self>) {
        let Some(format) = format(path.name()) else { return };
        let (read, svg) = (disk.picture(path), cx.svg_renderer());
        self.reading = Some(cx.spawn_in(window, async move |this, cx| {
            let answer = read.await;
            let drawn = cx.background_spawn(async move { answer.and_then(|picture| draw(format, picture.bytes, svg)) }).await;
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
        let Some(Ok(drawn)) = &self.shows else { return None };
        Some(format!("{} × {} · {}", drawn.width, drawn.height, bytes(drawn.bytes)).into())
    }

    /// Whether it is larger than the room, so that it has two sizes to be seen in.
    pub fn is_large(&self) -> bool {
        matches!(&self.shows, Some(Ok(drawn)) if self.whole || drawn.width as f32 > f32::from(self.room.width) || drawn.height as f32 > f32::from(self.room.height))
    }
}

pub fn bytes(count: usize) -> String {
    match count {
        0..1_000 => format!("{count} B"),
        1_000..1_000_000 => format!("{:.0} KB", count as f64 / 1e3),
        _ => format!("{:.1} MB", count as f64 / 1e6),
    }
}

fn draw(format: ImageFormat, bytes: Vec<u8>, svg: SvgRenderer) -> Answer<Drawn> {
    let length = bytes.len();
    // It is drawn twice as fine, for the screens that have the points for it.
    let scale = if format == ImageFormat::Svg { 2 } else { 1 };
    let image = match format {
        ImageFormat::Svg => svg.render_single_frame(&bytes, scale as f32).map_err(|error| error.to_string()),
        _ => Image::from_bytes(format, bytes).to_image_data(svg).map_err(|error| error.to_string()),
    };
    let image = image.map_err(|error| {
        log::info!("a picture that cannot be drawn: {error}");
        Trouble::ChangedKind
    })?;
    let size = image.size(0);
    let (width, height) = (size.width.0 as u32, size.height.0 as u32);
    let image = if width.max(height) > LONGEST { smaller(&image, width, height).unwrap_or(image) } else { image };
    Ok(Drawn { image, width: width / scale, height: height / scale, bytes: length })
}

/// One that a graphics card takes, of the first frame.
fn smaller(large: &RenderImage, width: u32, height: u32) -> Option<Arc<RenderImage>> {
    let by = f64::from(LONGEST) / f64::from(width.max(height));
    let side = |side: u32| ((f64::from(side) * by) as u32).max(1);
    let whole = image::RgbaImage::from_raw(width, height, large.as_bytes(0)?.to_vec())?;
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(image::imageops::thumbnail(&whole, side(width), side(height)))])))
}

impl Render for Picture {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let drawn = match &self.shows {
            Some(Ok(drawn)) => drawn,
            Some(Err(Trouble::ChangedKind)) => return side::says(t(cx, "This picture cannot be shown."), None, &app).px(px(18.)).into_any_element(),
            Some(Err(trouble)) => return side::says(trouble.words(cx), None, &app).px(px(18.)).into_any_element(),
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
    fn one_that_no_graphics_card_takes_is_made_smaller() {
        let large = RenderImage::new(vec![image::Frame::new(image::RgbaImage::new(10_000, 100))]);
        let small = smaller(&large, 10_000, 100).unwrap().size(0);
        assert_eq!((small.width.0, small.height.0), (8_192, 81));
    }
}
