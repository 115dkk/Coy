use mixdog_hwp::{HwpError, HwpPages};

use crate::fixture::*;

#[test]
fn only_the_requested_sheet_is_painted() {
    let second = p(&t("The second page")).replace("pageBreak=\"0\"", "pageBreak=\"1\"");
    for bytes in both(&(p(&t("First page 첫째 쪽")) + &second)) {
        let mut pages = HwpPages::open(&bytes, None).unwrap();
        assert_eq!(pages.count(), 2);
        assert!(pages.picture(0, 800).is_err());
        assert!(pages.picture(3, 800).is_err());
        assert!(pages.picture(1, u32::MAX).is_err());
        assert!(pages.pdf(&[3]).is_err());
        let page = pages.picture(1, 800).unwrap();
        let image = image::load_from_memory(&page.png).unwrap().into_rgb8();
        assert_eq!(image.dimensions(), (800, page.height));
        assert!(image.enumerate_pixels().any(|(x, y, rgb)| x < 400 && y < 300 && rgb[0] < 128));
        assert_ne!(pages.picture(2, 800).unwrap().png, page.png);
        let pdf = pages.pdf(&[2, 1]).unwrap();
        assert!(pdf.starts_with(b"%PDF-"));
        assert!(pdf.windows(10).any(|bytes| bytes == b"/ToUnicode"));
    }
}

#[test]
fn a_password_opens_only_the_document_it_belongs_to() {
    let document = rhwp::parser::parse_document(&hwpx(&p(&t("private")))).unwrap();
    let hwp = rhwp::serializer::serialize_hwp_with_password(&document, b"abc123").unwrap();
    let hwpx = rhwp::serializer::serialize_hwpx_with_password(&document, b"abc123").unwrap();
    for bytes in [hwp, hwpx] {
        assert!(matches!(HwpPages::open(&bytes, None), Err(HwpError::PasswordProtected)));
        assert!(matches!(HwpPages::open(&bytes, Some("wrong")), Err(HwpError::WrongPassword)));
        assert_eq!(HwpPages::open(&bytes, Some("abc123")).unwrap().picture(1, 320).unwrap().width, 320);
    }
}

#[test]
fn a_sheet_ten_metres_tall_is_refused() {
    let paper = r#"<hp:secPr><hp:pagePr width="59528" height="2834646"/></hp:secPr>"#;
    let bytes = hwpx(&p(&format!("{paper}<hp:t>Text</hp:t>")));
    assert!(matches!(HwpPages::open(&bytes, None), Err(HwpError::TooComplex { .. })));
}

#[test]
fn a_hundred_thousand_pages_stop_before_layout() {
    let page = p(&t("x")).replace("pageBreak=\"0\"", "pageBreak=\"1\"");
    let bytes = hwpx(&page.repeat(100_000));
    assert!(matches!(HwpPages::open(&bytes, None), Err(HwpError::TooComplex { detail }) if detail.contains("page breaks")));
}
