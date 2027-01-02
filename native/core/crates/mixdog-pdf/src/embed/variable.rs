//! Freeze only the TrueType outlines that have a CID. The shaper still sees the original font.

use mixdog_fonts::Face;
use skrifa::instance::{Location, Size};
use skrifa::metrics::{GlyphMetrics, Metrics};
use skrifa::outline::DrawError;
use skrifa::raw::TableProvider;
use skrifa::raw::tables::glyf::CurvePoint;
use skrifa::{FontRef, GlyphId, MetadataProvider};
use write_fonts::FontBuilder;
use write_fonts::from_obj::ToOwnedTable;
use write_fonts::tables::glyf::{Bbox, GlyfLocaBuilder, Glyph, SimpleGlyph};
use write_fonts::tables::head::{Head, MacStyle};
use write_fonts::tables::hhea::Hhea;
use write_fonts::tables::hmtx::{Hmtx, LongMetric};
use write_fonts::tables::maxp::Maxp;

use super::EmbedError;

pub(super) struct Instance {
    pub settings: [(String, f32); 1],
    pub metrics: Metrics,
    location: Location,
}

fn damaged(error: impl std::fmt::Display) -> EmbedError {
    EmbedError::new(format!("Cannot instantiate the TrueType font: {error}"))
}

impl Instance {
    pub fn new(data: &[u8], weight: f32) -> Result<Self, EmbedError> {
        let font = FontRef::new(data).map_err(damaged)?;
        let location = font.axes().location([("wght", weight)]);
        let metrics = font.metrics(Size::unscaled(), &location);
        Ok(Self { settings: [("wght".to_owned(), weight)], metrics, location })
    }

    pub fn name(&self, face: &Face) -> String {
        let weight = self.settings[0].1;
        let Some(axis) = face.axes.iter().find(|axis| axis.tag == "wght") else { return face.postscript_name.clone() };
        let target = weight.clamp(axis.min, axis.max);
        for named in &face.instances {
            if named.coordinates.iter().zip(&face.axes).all(|((tag, value), axis)| *value == if tag == "wght" { target } else { axis.default })
                && let Some(name) = &named.postscript_name
            {
                return name.clone();
            }
        }
        let family: String = face.family.chars().filter(char::is_ascii_alphanumeric).collect();
        let style = if target == 400.0 {
            "Regular".to_owned()
        } else if target == 700.0 {
            "Bold".to_owned()
        } else {
            target.to_string()
        };
        format!("{family}-{style}")
    }

    pub fn widths<'a>(&'a self, data: &'a [u8]) -> Option<GlyphMetrics<'a>> {
        Some(FontRef::new(data).ok()?.glyph_metrics(Size::unscaled(), &self.location))
    }

    pub fn subset(&self, data: &[u8], glyphs: &[u16]) -> Result<(Vec<u8>, [i16; 4]), EmbedError> {
        let font = FontRef::new(data).map_err(damaged)?;
        let outlines = font.outline_glyphs();
        let widths = font.glyph_metrics(Size::unscaled(), &self.location);
        let mut head: Head = font.head().map_err(damaged)?.to_owned_table();
        let mut hhea: Hhea = font.hhea().map_err(damaged)?.to_owned_table();
        let mut maxp: Maxp = font.maxp().map_err(damaged)?.to_owned_table();
        let mut builder = GlyfLocaBuilder::new();
        let mut metrics = Vec::with_capacity(glyphs.len());
        let mut bounds: Option<Bbox> = None;
        let mut min_right = i16::MAX;
        let mut max_points = 0;
        let mut max_contours = 0;
        for &id in glyphs {
            let gid = GlyphId::new(u32::from(id));
            let advance = widths.advance_width(gid).ok_or_else(|| damaged("missing advance"))?.round() as u16;
            let outline = outlines.get(gid).ok_or_else(|| damaged("missing outline"))?;
            // The scaler also resolves composite transforms and the deltas of their components.
            let glyph = outline
                .with_scaled_glyf_outline(Size::unscaled(), &self.location, None, |scaled| {
                    let mut glyph = SimpleGlyph { overlaps: true, ..Default::default() };
                    let mut start = 0;
                    for &last in scaled.contours.iter() {
                        let end = usize::from(last) + 1;
                        let points = scaled.points.get(start..end).filter(|p| !p.is_empty()).ok_or(DrawError::Malformed)?;
                        let flags = scaled.flags.get(start..end).ok_or(DrawError::Malformed)?;
                        let contour: Vec<_> =
                            points.iter().zip(flags).map(|(p, flag)| CurvePoint::new(p.x.to_i32() as i16, p.y.to_i32() as i16, flag.is_on_curve())).collect();
                        glyph.contours.push(contour.into());
                        start = end;
                    }
                    max_points = max_points.max(u16::try_from(start).map_err(|_| DrawError::Malformed)?);
                    max_contours = max_contours.max(glyph.contours.len() as u16);
                    glyph.recompute_bounding_box();
                    Ok(glyph)
                })
                .map_err(damaged)?;
            // In a variable TrueType font the left side bearing is the instanced xMin.
            let bbox = glyph.bbox;
            metrics.push(LongMetric::new(advance, bbox.x_min));
            if glyph.contours.is_empty() {
                builder.add_glyph(&Glyph::Empty).map_err(damaged)?;
            } else {
                bounds = Some(bounds.map_or(bbox, |old| old.union(bbox)));
                min_right = min_right.min((i32::from(advance) - i32::from(bbox.x_max)).clamp(-32768, 32767) as i16);
                builder.add_glyph(&glyph).map_err(damaged)?;
            }
        }
        let (glyf, loca, format) = builder.build();
        let bbox = bounds.unwrap_or_default();
        head.index_to_loc_format = format as i16;
        if self.settings[0].1 >= 700.0 {
            head.mac_style.insert(MacStyle::BOLD);
        } else {
            head.mac_style.remove(MacStyle::BOLD);
        }
        head.x_min = bbox.x_min;
        head.x_max = bbox.x_max;
        head.y_min = bbox.y_min;
        head.y_max = bbox.y_max;
        hhea.ascender = (self.metrics.ascent.round() as i16).into();
        hhea.descender = (self.metrics.descent.round() as i16).into();
        hhea.line_gap = (self.metrics.leading.round() as i16).into();
        hhea.advance_width_max = metrics.iter().map(|m| m.advance).max().unwrap_or(0).into();
        hhea.min_left_side_bearing = bbox.x_min.into();
        hhea.min_right_side_bearing = if bounds.is_some() { min_right } else { 0 }.into();
        hhea.x_max_extent = bbox.x_max.into();
        hhea.number_of_h_metrics = glyphs.len() as u16;
        maxp.num_glyphs = hhea.number_of_h_metrics;
        maxp.max_points = Some(max_points);
        maxp.max_contours = Some(max_contours);
        maxp.max_composite_points = Some(0);
        maxp.max_composite_contours = Some(0);
        maxp.max_component_elements = Some(0);
        maxp.max_component_depth = Some(0);
        let mut output = FontBuilder::new();
        output.add_table(&head).map_err(damaged)?;
        output.add_table(&hhea).map_err(damaged)?;
        output.add_table(&maxp).map_err(damaged)?;
        output.add_table(&Hmtx::new(metrics, Vec::new())).map_err(damaged)?;
        output.add_table(&glyf).map_err(damaged)?;
        output.add_table(&loca).map_err(damaged)?;
        Ok((output.build(), [bbox.x_min, bbox.y_min, bbox.x_max, bbox.y_max]))
    }
}
