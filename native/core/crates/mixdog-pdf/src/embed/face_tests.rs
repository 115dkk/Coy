//! A three-glyph font and a collection whose faces share all but names, weights and character maps.

use mixdog_fsio::Unlaned;
use skrifa::raw::tables::compute_checksum;
use skrifa::raw::tables::glyf::CurvePoint;
use skrifa::{FontRef, GlyphId, Tag};
use write_fonts::FontBuilder;
use write_fonts::tables::cmap::Cmap;
use write_fonts::tables::fvar::{AxisInstanceArrays, Fvar, VariationAxisRecord};
use write_fonts::tables::glyf::{GlyfLocaBuilder, Glyph, SimpleGlyph};
use write_fonts::tables::gvar::{GlyphDelta, GlyphDeltas, GlyphVariations, Gvar, Tent};
use write_fonts::tables::hmtx::{Hmtx, LongMetric};
use write_fonts::tables::name::{Name, NameRecord};
use write_fonts::types::{F2Dot14, Fixed, NameId};

use super::*;

fn words(values: &[u16]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_be_bytes()).collect()
}

fn small_font(name: &str, weight: u16, chars: &str) -> Vec<u8> {
    let mut font = FontBuilder::new();
    let mut shapes = GlyfLocaBuilder::new();
    let mut rectangle = SimpleGlyph::default();
    let points = [(10, 0), (10, 500), (110, 500), (110, 0)].map(|(x, y)| CurvePoint::on_curve(x, y));
    rectangle.contours.push(points.to_vec().into());
    rectangle.recompute_bounding_box();
    shapes.add_glyph(&Glyph::Empty).unwrap().add_glyph(&rectangle).unwrap().add_glyph(&rectangle).unwrap();
    let (glyf, loca, format) = shapes.build();
    font.add_table(&glyf).unwrap().add_table(&loca).unwrap();
    let mut head = vec![0; 27];
    head[0] = 1;
    head[9] = 1000;
    head[25] = format as u16;
    font.add_raw(Tag::new(b"head"), words(&head));
    let mut hhea = vec![0; 18];
    hhea[0] = 1;
    hhea[2] = 800;
    hhea[17] = 3;
    font.add_raw(Tag::new(b"hhea"), words(&hhea));
    font.add_raw(Tag::new(b"maxp"), words(&[1, 0, 3, 4, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0]));
    let mut os2 = vec![0; 39];
    os2[2] = weight;
    font.add_raw(Tag::new(b"OS/2"), words(&os2));
    font.add_table(&Hmtx::new(vec![LongMetric::new(500, 10); 3], vec![])).unwrap();
    font.add_table(&Cmap::from_mappings(chars.chars().map(|ch| (ch, GlyphId::new(1)))).unwrap()).unwrap();
    let names = [1, 6].map(|id| NameRecord::new(3, 1, 0x409, NameId::new(id), name.to_owned().into()));
    font.add_table(&Name::new(names.to_vec())).unwrap();
    font.build()
}

fn variable_font() -> Vec<u8> {
    let bytes = small_font("Test", 100, "A");
    let mut font = FontBuilder::new();
    font.copy_missing_tables(FontRef::new(&bytes).unwrap());
    let axis = VariationAxisRecord::new(Tag::new(b"wght"), Fixed::from_i32(100), Fixed::from_i32(100), Fixed::from_i32(700), 0, NameId::new(256));
    font.add_table(&Fvar::new(AxisInstanceArrays::new(vec![axis], vec![]))).unwrap();
    // Move the right edge by 120 and the right phantom point by 60 at the bold end.
    let deltas = [0, 0, 120, 120, 0, 60, 0, 0].map(|x| GlyphDelta::required(x, 0));
    let variation = GlyphDeltas::new(vec![Tent::new(F2Dot14::from_f32(1.0), None)], deltas.to_vec());
    let glyphs = vec![
        GlyphVariations::new(GlyphId::new(0), vec![]),
        GlyphVariations::new(GlyphId::new(1), vec![variation]),
        GlyphVariations::new(GlyphId::new(2), vec![]),
    ];
    font.add_table(&Gvar::new(glyphs, 1).unwrap()).unwrap();
    font.build()
}

#[test]
fn regular_and_bold_freeze_only_the_encoded_glyphs_at_the_measured_width() {
    let regular = Font::embedded(EmbeddedFace::from_bytes(variable_font()).unwrap());
    let bold = embed_bold_font(&Unlaned, &regular, "test.ttf", "A");
    for (font, width, right) in [(regular, 530, 170), (bold, 560, 230)] {
        assert_eq!(font.width_of_text_at_size("A", 1000.0).unwrap(), f64::from(width));
        assert_eq!(font.encode_text("A").unwrap(), [0, 1]);
        let Kind::Embedded(face) = font.kind else { panic!("expected an embedded font") };
        let (bytes, bounds) = face.instance.as_ref().unwrap().subset(&face.data, &[0, 1]).unwrap();
        assert_eq!(bounds, [10, 0, right, 500]);
        assert_eq!(compute_checksum(&bytes), 0xB1B0_AFBA);
        let sfnt = Sfnt::parse(&bytes);
        assert_eq!(be_u16(sfnt.table(b"maxp").unwrap(), 4), Some(2));
        assert_eq!(be_u16(sfnt.table(b"hmtx").unwrap(), 4), Some(width));
        assert_eq!(be_i16(sfnt.table(b"glyf").unwrap(), 6), Some(right));
        for tag in [b"fvar", b"gvar", b"avar", b"HVAR", b"MVAR", b"STAT"] {
            assert!(sfnt.table(tag).is_none());
        }
    }
}

fn collection(faces: &[(&str, u16, &str)]) -> Vec<u8> {
    let mut bytes = b"ttcf\0\x01\0\0".to_vec();
    bytes.extend_from_slice(&(faces.len() as u32).to_be_bytes());
    bytes.resize(12 + faces.len() * 4, 0);
    let mut shared = HashMap::new();
    for (i, &(name, weight, chars)) in faces.iter().enumerate() {
        let face = small_font(name, weight, chars);
        let start = bytes.len();
        bytes[12 + i * 4..16 + i * 4].copy_from_slice(&(start as u32).to_be_bytes());
        let tables = Sfnt::parse(&face).tables;
        bytes.extend_from_slice(&face[..12 + 16 * tables.len()]);
        for (j, (_, offset, length)) in tables.into_iter().enumerate() {
            let content = &face[offset..offset + length];
            let new_offset = shared.entry(content.to_vec()).or_insert_with(|| {
                let offset = bytes.len() as u32;
                bytes.extend_from_slice(content);
                bytes.resize(bytes.len().next_multiple_of(4), 0);
                offset
            });
            let at = start + 20 + j * 16;
            bytes[at..at + 4].copy_from_slice(&new_offset.to_be_bytes());
        }
    }
    bytes
}

#[test]
fn collection_uses_names_and_weight_not_face_indices() {
    let chars = "한かカ漢1";
    let bytes = collection(&[("Mono-KR", 400, chars), ("Heavy-JP", 700, chars), ("First", 400, chars), ("Test-KR", 400, chars), ("Test-JP", 400, chars)]);
    for (text, name) in [("漢1", "First"), ("カ漢", "Test-JP"), ("か", "Test-JP"), ("か한1", "Test-KR")] {
        let face = EmbeddedFace::for_text(bytes.clone(), text, 400.0).unwrap();
        assert_eq!(face.name(), name);
        assert_eq!(compute_checksum(&face.data), 0xB1B0_AFBA);
        assert!(face.has_glyph('漢'));
        assert_eq!(face.encode_text("漢"), [0, 1]);
    }
}

#[test]
fn collection_needs_one_face_for_the_whole_text() {
    let bytes = collection(&[("One", 400, "한"), ("Two", 400, "A"), ("Three", 400, "한A"), ("Four", 400, "한A")]);
    let face = EmbeddedFace::for_text(bytes, "한A", 400.0).unwrap();
    assert_eq!(face.name(), "Three");
}

#[test]
fn a_collection_does_not_combine_the_coverage_of_two_faces() {
    let bytes = collection(&[("One", 400, "한"), ("Two", 400, "A")]);
    let face = EmbeddedFace::for_text(bytes, "한A", 400.0).unwrap();
    assert!(!Font::embedded(face).covers("한A"));
}

#[test]
fn cff2_is_not_a_truetype_instance() {
    let bytes = variable_font();
    let mut builder = FontBuilder::new();
    builder.copy_missing_tables(FontRef::new(&bytes).unwrap());
    builder.add_raw(Tag::new(b"CFF2"), vec![2, 0, 5, 0, 0]);
    assert_eq!(EmbeddedFace::from_bytes(builder.build()).unwrap_err().to_string(), "The font has no glyph outlines (a glyf or CFF table)");
}

#[test]
fn the_provisioned_fonts_follow_the_system_fonts() {
    let paths = FontEnv::host().system_fonts;
    let Some(home) = std::env::home_dir() else { return };
    let user = FontDirs::for_host(&|name| std::env::var(name).ok(), &home).user;
    let start = paths.len() - NOTO_FONTS.len();
    for (i, region) in ["KR", "JP", "SC", "TC", ""].iter().enumerate() {
        assert_eq!(Path::new(&paths[start + i]), user.join(format!("NotoSans{region}-Variable.ttf")));
    }
    if cfg!(target_os = "linux") {
        assert_eq!(paths[start - 1], "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc");
    }
}
