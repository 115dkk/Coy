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
