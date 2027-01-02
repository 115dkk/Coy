//! Hangul has its own page painter. Use the same image and contact-sheet contract as the PDF rasteriser, without a PDF round trip.

use std::path::Path;

use mixdog_fonts::registry::Registry;
use mixdog_fsio::WriteProof;
use mixdog_hwp::HwpPages;
use mixdog_office_base::write_note::WriteNote;
use mixdog_office_pdf::contact_sheets::{self, MAX_RENDER_IMAGES, Thumbnail};
use mixdog_office_pdf::render::{ContactSheet, PageImage, RenderedImage, RenderedPages, SheetPage, VisualCoverage};
use mixdog_rt::CancellationToken;
use serde_json::Value;

use crate::hwp;

pub(super) struct Preview<'a, P> {
    pub proof: &'a P,
    pub fonts: &'a Registry,
    pub note: &'a dyn WriteNote,
    pub cancel: &'a CancellationToken,
    pub output: &'a Path,
}

impl<P: WriteProof> Preview<'_, P> {
    fn check(&self) -> Result<(), String> {
        if self.cancel.is_cancelled() { Err("This operation was aborted".to_owned()) } else { Ok(()) }
    }

    fn path(&self, suffix: &str) -> String {
        let stem = self.output.file_stem().unwrap_or_default().to_string_lossy();
        self.output.with_file_name(format!("{stem}-{suffix}.png")).to_string_lossy().into_owned()
    }

    fn sheet(&self, document: &mut HwpPages, pages: Vec<usize>, width: f64) -> Result<RenderedImage, String> {
        let grid = contact_sheets::grid(pages.len(), width);
        let mut thumbnails = Vec::new();
        let mut page_images = Vec::new();
        for &page in &pages {
            self.check()?;
            let image = document.picture(page, grid.cell_width).map_err(|error| error.to_string())?;
            thumbnails.push(Thumbnail { page, png: image.png.clone() });
            page_images.push(SheetPage { page, width: image.width, height: image.height, png: image.png });
        }
        let sheet = contact_sheets::compose(self.proof, self.fonts, &thumbnails, grid, width)?;
        let path = self.path(&format!("pages-{}-{}", pages[0], pages[pages.len() - 1]));
        Ok(RenderedImage::Sheet(ContactSheet { pages, path, width: sheet.width, height: sheet.height, png: sheet.png, page_images }))
    }

    pub fn draw(&self, target: &Path, pages: Option<&[f64]>, max_width: f64, export: bool) -> Result<Value, String> {
        self.check()?;
        let mut document = hwp::pages(self.proof, target)?;
        let total = document.count();
        let reviewed_pages = mixdog_office_pdf::render::requested_pages(total, pages).map_err(|error| error.message)?;
        let width = max_width.clamp(1.0, 2400.0);
        let mut images = Vec::new();
        if reviewed_pages.len() <= MAX_RENDER_IMAGES {
            for &page in &reviewed_pages {
                self.check()?;
                let image = document.picture(page, width as u32).map_err(|error| error.to_string())?;
                let path = self.path(&format!("page-{page}"));
                images.push(RenderedImage::Page(PageImage { page, path, width: image.width, height: image.height, png: image.png }));
            }
        } else {
            for group in contact_sheets::page_groups(&reviewed_pages) {
                images.push(self.sheet(&mut document, group, contact_sheets::sheet_width(width))?);
            }
        }
        for image in &images {
            self.check()?;
            hwp::publish(self.proof, self.note, Path::new(image.path()), image.png())?;
        }
        if export {
            self.check()?;
            hwp::export_pdf(self.proof, self.note, &mut document, self.output)?;
        }
        let remaining_pages = if pages.is_none() { Vec::new() } else { (1..=total).filter(|page| !reviewed_pages.contains(page)).collect() };
        let visual_coverage = VisualCoverage { reviewed_pages, total, remaining_pages };
        Ok(RenderedPages { page_count: total, images, visual_coverage }.to_json())
    }
}
