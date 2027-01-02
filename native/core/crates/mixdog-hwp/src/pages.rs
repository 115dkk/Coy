//! A print layout shared by the pages a reader turns to. Neither the SVG nor the engine escapes this crate.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock};

use mixdog_ooxml_text::{CONTAINER_MAX_INFLATED_BYTES, PART_MAX_INFLATED_BYTES};
use pdf_writer::{Content, Name, Pdf, Rect, Ref};
use resvg::{tiny_skia, usvg};
use rhwp::document_core::DocumentCore;
use rhwp::paint::RenderProfile;
use rhwp::parser::FileFormat;
use rhwp::renderer::pdf::{PdfExportOptions, apply_pdf_font_options, pdf_font_fallback_selector_with_limits, svg2pdf_to_chunk};

use crate::HwpError;
use crate::engine::guarded;

pub(crate) const MAX_PAGES: usize = 2_000;
pub(crate) const MAX_PAPER: u32 = 72 * 7_200; // 72 inches, in HWP units
const MAX_PIXELS: usize = 32_000_000;
/// A page is drawn at least so many pixels wide, before it is made as small as it was asked for.
const FINE_WIDTH: u32 = 2_000;
const MAX_BYTES: usize = CONTAINER_MAX_INFLATED_BYTES as usize;

pub struct HwpPages {
    core: DocumentCore,
    count: usize,
}

pub struct HwpPicture {
    pub png: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

fn render(detail: impl ToString) -> HwpError {
    HwpError::Render { detail: detail.to_string() }
}

fn open(bytes: &[u8], password: Option<&str>) -> Result<DocumentCore, HwpError> {
    let protected = match crate::census::for_layout(bytes) {
        Ok(_) => false,
        Err(HwpError::PasswordProtected) => true,
        Err(HwpError::UnsupportedVersion { .. }) if rhwp::parser::detect_format(bytes) == FileFormat::Hwp3 => {
            rhwp::parser::hwp3::crypto::is_hwp3_password_protected(bytes).map_err(render)?
        }
        Err(error) => return Err(error),
    };
    if protected {
        let password = password.filter(|p| !p.is_empty()).ok_or(HwpError::PasswordProtected)?;
        DocumentCore::from_bytes_with_password(bytes, password.as_bytes()).map_err(|_| HwpError::WrongPassword)
    } else {
        DocumentCore::from_bytes(bytes).map_err(|error| HwpError::Damaged { detail: error.to_string() })
    }
}

impl HwpPages {
    pub fn open(bytes: &[u8], password: Option<&str>) -> Result<Self, HwpError> {
        guarded(|| {
            let core = open(bytes, password)?;
            let count = core.page_count() as usize;
            if !(1..=MAX_PAGES).contains(&count) {
                return Err(render(format!("the document has {count} pages (expected 1 to {MAX_PAGES})")));
            }
            for section in &core.document().sections {
                let paper = &section.section_def.page_def;
                if paper.width.max(paper.height) > MAX_PAPER {
                    return Err(render("a sheet of paper is over 72 inches across"));
                }
            }
            let mut remaining = 256 * 1024 * 1024;
            for part in &core.document().bin_data_content {
                let data = part.data.load_limited_shared(remaining.min(PART_MAX_INFLATED_BYTES as usize));
                let data = data.ok_or_else(|| render("the embedded files are too large"))?;
                remaining -= data.len();
                if pixels(&data) > MAX_PIXELS {
                    return Err(render("an embedded picture is too large"));
                }
            }
            core.set_render_cache_limit(2);
            Ok(Self { core, count })
        })
    }

    pub fn count(&self) -> usize {
        self.count
    }

    /// Pages are numbered from one, like the pages of a PDF preview.
    pub fn picture(&mut self, page: usize, max_width: u32) -> Result<HwpPicture, HwpError> {
        guarded(move || {
            if !(1..=4096).contains(&max_width) {
                return Err(render("page width must be between 1 and 4096 pixels"));
            }
            let tree = self.tree(page)?;
            let scale = max_width as f32 / tree.size().width();
            let height = (tree.size().height() * scale).ceil() as u32;
            let pixels = max_width as usize * height as usize;
            if height > 8192 || pixels > MAX_PIXELS {
                return Err(render("the page image is too large"));
            }
            // Drawn at the size of a small page, thin lines and the letters of a scanned picture would lose some of their strokes.
            let mut fine = FINE_WIDTH.div_ceil(max_width).min(4);
            while pixels * (fine * fine) as usize > MAX_PIXELS {
                fine -= 1;
            }
            let mut image = tiny_skia::Pixmap::new(max_width * fine, height * fine).ok_or_else(|| render("invalid page size"))?;
            image.fill(tiny_skia::Color::WHITE);
            let scale = scale * fine as f32;
            resvg::render(&tree, tiny_skia::Transform::from_scale(scale, scale), &mut image.as_mut());
            if fine > 1 {
                image = shrunk(&image, fine as usize).ok_or_else(|| render("invalid page size"))?;
            }
            Ok(HwpPicture { png: image.encode_png().map_err(render)?, width: max_width, height })
        })
    }

    /// Print just the requested pages, in that order, keeping the text selectable.
    pub fn pdf(&mut self, pages: &[usize]) -> Result<Vec<u8>, HwpError> {
        guarded(move || {
            if pages.is_empty() || pages.len() > MAX_PAGES {
                return Err(render("invalid number of pages to print"));
            }
            let mut pdf = Pdf::new();
            let mut next = Ref::new(1);
            let catalog = next.bump();
            let root = next.bump();
            pdf.catalog(catalog).pages(root);
            let mut kids = Vec::with_capacity(pages.len());
            for &page in pages {
                let tree = self.tree(page)?;
                let (chunk, object) = svg2pdf_to_chunk(&tree, true).map_err(render)?;
                if chunk.len() > MAX_BYTES - pdf.len() {
                    return Err(render("the PDF is too large"));
                }
                let mut refs = HashMap::new();
                chunk.renumber_into(&mut pdf, |old| *refs.entry(old).or_insert_with(|| next.bump()));
                let form = *refs.get(&object).ok_or_else(|| render("missing page content"))?;
                let id = next.bump();
                let stream = next.bump();
                let name = Name(b"Page");
                // The form occupies a unit square. SVG pixels are 1/96 inch, PDF points 1/72.
                let (w, h) = (tree.size().width() * 0.75, tree.size().height() * 0.75);
                pdf.page(id).parent(root).media_box(Rect::new(0., 0., w, h)).contents(stream).resources().x_objects().pair(name, form);
                let mut content = Content::new();
                content.transform([w, 0., 0., h, 0., 0.]).x_object(name);
                pdf.stream(stream, &content.finish());
                kids.push(id);
                if pdf.len() > MAX_BYTES {
                    return Err(render("the PDF is too large"));
                }
            }
            pdf.pages(root).count(kids.len() as i32).kids(kids);
            Ok(pdf.finish())
        })
    }

    fn tree(&mut self, page: usize) -> Result<usvg::Tree, HwpError> {
        if !(1..=self.count).contains(&page) {
            return Err(render(format!("page {page} is outside 1 to {}", self.count)));
        }
        let svg = self.core.render_page_svg_layer_with_profile_native((page - 1) as u32, RenderProfile::Print).map_err(render)?;
        parse(&svg)
    }
}

/// Each pixel is the mean of `by` times `by`. The page is opaque, so its colours need no weighing.
fn shrunk(image: &tiny_skia::Pixmap, by: usize) -> Option<tiny_skia::Pixmap> {
    let (width, height) = (image.width() as usize / by, image.height() as usize / by);
    let mut small = tiny_skia::Pixmap::new(width as u32, height as u32)?;
    let mut sums = vec![0_u32; width * 4];
    let count = (by * by) as u32;
    for (rows, line) in image.data().chunks_exact(width * 4 * by * by).zip(small.data_mut().chunks_exact_mut(width * 4)) {
        sums.fill(0);
        for row in rows.chunks_exact(width * 4 * by) {
            for (block, sum) in row.chunks_exact(4 * by).zip(sums.as_chunks_mut::<4>().0) {
                for pixel in block.as_chunks::<4>().0 {
                    for (sum, value) in sum.iter_mut().zip(pixel) {
                        *sum += u32::from(*value);
                    }
                }
            }
        }
        for (value, sum) in line.iter_mut().zip(&sums) {
            *value = ((sum + count / 2) / count) as u8;
        }
    }
    Some(small)
}

static FONTS: LazyLock<Arc<usvg::fontdb::Database>> = LazyLock::new(|| {
    let defaults = PdfExportOptions::default();
    let mut db = usvg::fontdb::Database::new();
    db.load_system_fonts();
    db.set_serif_family(defaults.fallback_serif);
    db.set_sans_serif_family(defaults.fallback_sans);
    db.set_monospace_family(defaults.fallback_mono);
    Arc::new(db)
});

fn pixels(bytes: &[u8]) -> usize {
    imagesize::blob_size(bytes).map_or(0, |size| if size.width.max(size.height) > 16384 { usize::MAX } else { size.width.saturating_mul(size.height) })
}

fn parse(svg: &str) -> Result<usvg::Tree, HwpError> {
    if svg.len() > MAX_BYTES {
        return Err(render("the page is too large"));
    }
    // usvg's default string resolver reads local files. Use the same closed resolver for print and preview.
    let refused = AtomicBool::new(false);
    let remaining = AtomicUsize::new(MAX_PIXELS);
    let options = usvg::Options {
        fontdb: Arc::clone(&FONTS),
        font_resolver: usvg::FontResolver { select_fallback: pdf_font_fallback_selector_with_limits(4096, 65536), ..Default::default() },
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_string: Box::new(|_, _| {
                refused.store(true, Ordering::Relaxed);
                None
            }),
            resolve_data: Box::new(|mime, data, opts| {
                let size = pixels(&data);
                if remaining.try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(size)).is_err() {
                    refused.store(true, Ordering::Relaxed);
                    return None;
                }
                usvg::ImageHrefResolver::default_data_resolver()(mime, data, opts)
            }),
        },
        ..Default::default()
    };
    let tree = usvg::Tree::from_str(&apply_pdf_font_options(svg, &PdfExportOptions::default()), &options).map_err(render)?;
    if refused.load(Ordering::Relaxed) {
        return Err(render("the page contains an external or oversized picture"));
    }
    Ok(tree)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_cannot_load_an_image_from_a_path_or_address() {
        for href in ["/missing.png", "https://example.invalid/image.png"] {
            let svg = format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20">
                <image width="20" height="20" href="{href}"/></svg>"#
            );
            assert!(parse(&svg).is_err());
        }
    }

    #[test]
    fn a_line_between_two_pixels_is_drawn_faintly_and_not_left_out() {
        let mut image = tiny_skia::Pixmap::new(4, 2).unwrap();
        image.fill(tiny_skia::Color::WHITE);
        for at in [4, 20] {
            image.data_mut()[at..at + 3].fill(0);
        }
        assert_eq!(shrunk(&image, 2).unwrap().data(), [128, 128, 128, 255, 255, 255, 255, 255]);
    }

    #[test]
    fn a_tiny_png_header_cannot_claim_a_giant_bitmap() {
        let mut png = tiny_skia::Pixmap::new(1, 1).unwrap().encode_png().unwrap();
        png[16..20].copy_from_slice(&100_000_u32.to_be_bytes());
        png[20..24].copy_from_slice(&100_000_u32.to_be_bytes());
        assert!(pixels(&png) > MAX_PIXELS);
    }
}
