use super::*;
use crate::Guard;
use crate::codec_glue::CodecFilters;
use std::sync::Arc;

fn options() -> LoadOptions {
    LoadOptions { ignore_encryption: false, filters: Arc::new(CodecFilters), guard: Guard::new(None, Default::default()) }
}

fn print(content: &[u8], mapping: &[u8]) -> (PdfDocument, Ref, Ref) {
    let mut doc = PdfDocument::create_at(0);
    let page = doc.add_page(300.0, 200.0).unwrap();
    let stream = doc.store.register(flate_stream(Dict::new(), content));
    let cmap = doc.store.register(flate_stream(Dict::new(), mapping));
    let mut resources = Dict::new();
    if !mapping.is_empty() {
        let mut font = Dict::new();
        font.set("ToUnicode", Obj::Ref(cmap));
        let mut fonts = Dict::new();
        fonts.set("F", Obj::Dict(Arc::new(font)));
        resources.set("Font", Obj::Dict(Arc::new(fonts)));
    }
    doc.store.modify_dict(page, |dict| {
        dict.set("Resources", Obj::Dict(Arc::new(resources)));
        dict.set("Contents", Obj::Ref(stream));
    });
    (PdfDocument::load(doc.save(Default::default()), &options()).unwrap(), stream, cmap)
}

fn content(doc: &PdfDocument) -> Vec<u8> {
    let page = doc.store.dict(doc.pages()[0]).unwrap();
    decode(doc, page.get_raw("Contents").unwrap().as_ref_value().unwrap(), &options()).unwrap()
}

const MAP: &[u8] = b"4 beginbfchar <41><0041> <42><0042> <43><0043> <58><fffd> endbfchar";

#[test]
fn only_the_map_changes_and_hidden_words_are_not_painted() {
    let paint = b"BT /F 1 Tf [(A)3(BX)]TJ (CY)Tj ET";
    let (mut pdf, _, cmap) = print(paint, MAP);
    let result = pdf.solve_gecko_letters("SECRET ab, C! HIDDEN", &options()).unwrap();
    assert_eq!(result.pages, ["AB,C!"]);
    assert_eq!(result.lost, 0);
    assert_eq!(pdf.store.dirty_numbers().collect::<Vec<_>>(), [cmap.num]);
    let mut saved = PdfDocument::load(pdf.save(Default::default()), &options()).unwrap();
    assert_eq!(content(&saved), paint);
    assert_eq!(saved.solve_gecko_letters("", &options()).unwrap().pages, result.pages);
    assert!(!saved.store.is_dirty());
}

#[test]
fn intersect_instead_of_voting_and_repeat() {
    let (mut pdf, _, _) = print(b"BT /F 1 Tf (ABCX)Tj 0 1 Td (CBAX)Tj 0 1 Td (AXBY)Tj ET", MAP);
    let result = pdf.solve_gecko_letters("ABC! ABC! ABC, CBA, CBA? A,B.", &options()).unwrap();
    assert_eq!(result.pages, ["ABC, CBA, A,B."]);
}

#[test]
fn no_match_no_consensus_or_too_few_letters() {
    for text in ["ABC! ABC?", "ABC! CBA?", "AB!"] {
        let (mut pdf, _, _) = print(b"BT /F 1 Tf (ABCX)Tj 0 1 Td (CBAX)Tj 0 1 Td (ABX)Tj ET", MAP);
        assert_eq!(pdf.solve_gecko_letters(text, &options()).unwrap().lost, 3);
        assert!(!pdf.store.is_dirty());
    }
}

#[test]
fn a_space_a_ligature_and_compatibility_spellings() {
    let (mut pdf, _, _) = print(b"BT /F 1 Tf (AXBC)Tj 0 1 Td (ABYC)Tj ET", MAP);
    assert_eq!(pdf.solve_gecko_letters("A   BC ABffiC", &options()).unwrap().pages, ["A BC ABffiC"]);
    let (mut pdf, _, _) = print(b"BT /F 1 Tf (AB)Tj ET", b"2 beginbfchar <41><fb03> <42><2f00> endbfchar");
    assert_eq!(pdf.solve_gecko_letters("ffi 一 ⼀", &options()).unwrap().pages, ["ffi⼀"]);
}

#[test]
fn arrays_inline_images_quotes_and_letter_spacing() {
    let (mut pdf, first, _) = print(b"BI /W 1 /H 1 /BPC 8 /CS /G ID x EI BT /F 1 Tf", MAP);
    let last = pdf.store.register(flate_stream(Dict::new(), b"[(A)-410(B)-410(C)-410(X)]TJ (ABCX)' 1 2 (ABCX)\" ET"));
    let page = pdf.pages()[0];
    let array = pdf.store.register(Obj::Array(Arc::new(vec![Obj::Ref(first), Obj::Ref(last)])));
    pdf.store.modify_dict(page, |d| d.set("Contents", Obj::Ref(array)));
    let letters = pdf.solve_gecko_letters("ab\u{ad}c!", &options()).unwrap();
    assert_eq!(letters.pages, ["ABC! ABC! ABC!"]);
}

#[test]
fn leave_unreadable_maps_and_pages_without_text_alone() {
    let bad = b"1 beginbfrange <00> <ff> <0000> endbfrange";
    let (mut pdf, _, cmap) = print(b"BT /F 1 Tf (ABCX)Tj ET", bad);
    pdf.add_page(200., 200.).unwrap();
    let result = pdf.solve_gecko_letters("ABC!", &options()).unwrap();
    assert_eq!(result.pages, ["", ""]);
    assert_eq!(decode(&pdf, cmap, &options()).unwrap(), bad);
    assert!(PdfDocument::create_at(0).solve_gecko_letters("", &options()).is_err());
}

#[test]
fn a_form_uses_its_own_font_and_is_read_once_even_if_it_calls_itself() {
    let (mut pdf, _, _) = print(b"/Group Do /Group Do BT /F 1 Tf (A)Tj ET", MAP);
    let page = pdf.pages()[0];
    let group = pdf.store.next_ref();
    let mut objects = Dict::new();
    objects.set("Group", Obj::Ref(group));
    let mut resources = (**pdf.inherited(page, "Resources").unwrap().as_dict().unwrap()).clone();
    resources.set("XObject", Obj::Dict(Arc::new(objects)));
    pdf.store.modify_dict(page, |d| d.set("Resources", Obj::Dict(Arc::new(resources.clone()))));
    let cmap = pdf.store.register(flate_stream(Dict::new(), b"4 beginbfchar <41><005a> <42><0042> <43><0043> <58><fffd> endbfchar"));
    let mut font = Dict::new();
    font.set("ToUnicode", Obj::Ref(cmap));
    let mut fonts = Dict::new();
    fonts.set("F", Obj::Dict(Arc::new(font)));
    resources.set("Font", Obj::Dict(Arc::new(fonts)));
    let mut form = Dict::new();
    form.set("Subtype", Obj::name("Form"));
    form.set("Resources", Obj::Dict(Arc::new(resources)));
    pdf.store.assign(group, flate_stream(form, b"/Group Do BT /F 1 Tf 0 1 -1 0 42 96 Tm (ABCX)Tj ET"));
    assert_eq!(pdf.solve_gecko_letters("ZBC!", &options()).unwrap().pages, ["ZBC! A"]);
}

#[test]
fn a_reader_reverses_glyphs_not_the_letters_within_lam_alef() {
    let (mut pdf, _, _) = print(b"BT /F 1 Tf (ABC)Tj ET", b"3 beginbfchar <41><feb3> <42><fefc> <43><0645> endbfchar");
    assert_eq!(pdf.solve_gecko_letters("سلام", &options()).unwrap().pages, ["سﻼم"]);
}

#[test]
fn overlay_restores_the_page_state_and_keeps_the_two_maps_apart() {
    let (mut pdf, _, _) = print(b"1 0 0 -1 0 200 cm BT /F 1 Tf (ABC)Tj ET", MAP);
    let (mut donor, _, _) = print(b"BT /F 1 Tf (ABCX)Tj ET", MAP);
    donor.solve_gecko_letters("ABC!", &options()).unwrap();
    let page = pdf.pages()[0];
    pdf.overlay_page(&donor, donor.pages()[0], page, &options()).unwrap();
    let mut saved = PdfDocument::load(pdf.save(Default::default()), &options()).unwrap();
    let paint = String::from_utf8(saved.page_bytes(page, &options()).unwrap()).unwrap();
    assert!(paint.starts_with("q\n") && paint.contains("Q\n/Artifact BMC\nq /Overlay") && paint.contains(" Do Q\nEMC"));
    assert_eq!(saved.solve_gecko_letters("", &options()).unwrap().pages, ["ABC ABC!"]);
}

#[test]
fn the_digits_of_a_short_folio_anchor_the_lost_spaces_and_slash() {
    let (mut pdf, _, _) = print(b"BT /F 1 Tf (AXYXA)Tj ET", b"3 beginbfchar <41><0031> <58><fffd> <59><fffd> endbfchar");
    assert_eq!(pdf.solve_gecko_letters("1 / 1", &options()).unwrap().lost, 3);
    assert_eq!(pdf.solve_gecko_margins("1 / 1", &options()).unwrap().pages, ["1 / 1"]);
}
