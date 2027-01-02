use std::collections::HashSet;
use std::sync::Arc;

use mixdog_pdf::write::PdfDocument;
use mixdog_pdf::{Dict, Obj, Ref};
use serde_json::json;
use url::Url;

use super::Printed;

fn local(address: &[u8], port: Option<u16>) -> bool {
    let Ok(url) = Url::parse(&String::from_utf8_lossy(address)) else { return true };
    if !matches!(url.scheme(), "https" | "http" | "mailto" | "tel") {
        return true;
    }
    let host = url.host_str().unwrap_or_default().trim_end_matches('.');
    host == "document.coy" || (matches!(host, "localhost" | "127.0.0.1" | "[::1]") && port.is_some() && url.port() == port)
}

fn marker(dict: &Dict) -> Option<()> {
    let quad = dict.get_raw("QuadPoints")?.as_array()?;
    let [x, y, right, _, _, bottom, _, _] = quad.as_slice() else { return None };
    let (x, y) = (x.as_num()?, y.as_num()?);
    ((right.as_num()? - x - 1.875).abs() < 0.01 && (y - bottom.as_num()? - 1.125).abs() < 0.01).then_some(())
}

// The writer serializes even unreferenced objects. Dropping /Annots alone would leave the addresses in the file.
fn discard_unreachable(pdf: &mut PdfDocument) {
    let store = pdf.store();
    let mut seen = HashSet::<Ref>::new();
    let mut pending = [store.trailer.root, store.trailer.info].into_iter().flatten().map(Obj::Ref).collect::<Vec<_>>();
    while let Some(item) = pending.pop() {
        match item {
            Obj::Ref(r) if seen.insert(r) => pending.extend(store.get(r).cloned()),
            Obj::Array(items) => pending.extend(items.iter().cloned()),
            _ => {
                if let Some(dict) = item.dict_or_stream_dict() {
                    pending.extend(dict.iter().map(|(_, v)| v.clone()));
                }
            }
        }
    }
    let unused = store.iter().map(|(r, _)| r).filter(|r| !seen.contains(r)).collect::<Vec<_>>();
    for r in unused {
        pdf.store_mut().delete(r);
    }
}

pub(super) fn finish(print: &mut Printed) -> Result<(), String> {
    let pdf = &mut print.pdf;
    let headings = print.text["headings"].as_array().map_or(&[][..], Vec::as_slice);
    let mut destinations = Vec::new();
    let mut removed = 0;
    let root = pdf.catalog_ref().ok_or("The print has no catalogue.")?;
    pdf.store_mut().modify_dict(root, |d| {
        d.delete("StructTreeRoot");
        d.delete("MarkInfo");
    });
    for page in pdf.pages() {
        let mut seen = HashSet::new();
        let mut keep = Vec::new();
        for annotation in pdf.page_annotations(page) {
            let Some(dict) = pdf.store().resolve_dict(&annotation) else { continue };
            let mut dict = (**dict).clone();
            dict.delete("StructParent");
            if dict.get_raw("Subtype").is_some_and(|s| s.is_name("Link")) {
                let dest = pdf.store().lookup(&dict, "Dest");
                let action = pdf.store().lookup(&dict, "A").and_then(Obj::as_dict);
                let uri = action.and_then(|a| pdf.store().lookup(a, "URI")).and_then(Obj::as_str);
                if !headings.is_empty() && marker(&dict).is_some() && uri.is_none() {
                    if let Some(dest) = dest
                        && dest.as_array().and_then(|a| a.get(1)).is_some_and(|v| v.is_name("XYZ"))
                    {
                        destinations.push(dest.clone());
                    }
                    continue;
                }
                let rect = dict.get_raw("Rect");
                if !seen.insert(format!("{rect:?} {dest:?} {uri:?}")) {
                    continue;
                }
                if uri.is_some_and(|s| local(s, print.port)) {
                    removed += 1;
                    continue;
                }
            }
            if let Some(r) = annotation.as_ref_value() {
                pdf.store_mut().assign(r, Obj::Dict(Arc::new(dict)));
                keep.push(annotation);
            } else {
                keep.push(Obj::Dict(Arc::new(dict)));
            }
        }
        pdf.store_mut().modify_dict(page, |d| {
            d.delete("StructParents");
            if keep.is_empty() {
                d.delete("Annots");
            } else {
                d.set("Annots", Obj::Array(Arc::new(keep)));
            }
        });
    }
    if destinations.len() == headings.len() {
        let entries = headings
            .iter()
            .zip(destinations)
            .filter_map(|(h, dest)| {
                let title = h["title"].as_str()?;
                (!title.is_empty()).then_some((h["level"].as_u64().unwrap_or(1) as u8, title, dest))
            })
            .collect::<Vec<_>>();
        pdf.add_bookmarks(&entries).map_err(|e| e.to_string())?;
    } else {
        print.warnings.push(json!({"code":"missing_bookmarks", "severity":"warning", "element":"h1–h3",
            "message":"Gecko did not print a destination for each heading; the PDF has no bookmarks."}));
    }
    discard_unreachable(pdf);
    if removed != 0 {
        let noun = if removed == 1 { "link" } else { "links" };
        print.warnings.push(json!({"code":"local_link", "severity":"warning", "element":"a",
            "message":format!("Removed {removed} local {noun}; use a web address or a link to a heading in this document.")}));
    }
    Ok(())
}

#[test]
fn only_the_engine_port_is_private_on_localhost() {
    for address in ["file:///doc", "http://document.coy/f", "http://LOCALHOST:7891/", "http://127.0.0.1:7891/"] {
        assert!(local(address.as_bytes(), Some(7891)));
    }
    for address in ["http://localhost:8080/", "https://example.org/", "https://document.coy.example.org/"] {
        assert!(!local(address.as_bytes(), Some(7891)));
    }
}

#[test]
fn missing_destination_drops_all_markers_but_not_the_authors_link() {
    let mut pdf = PdfDocument::create_at(0);
    let page = pdf.add_page(200., 300.).unwrap();
    let link = |width| {
        let mut d = Dict::new();
        d.set("Subtype", Obj::name("Link"));
        let coords = [71., 92., 71. + width, 92., 71. + width, 90.875, 71., 90.875];
        d.set("QuadPoints", Obj::Array(Arc::new(coords.into_iter().map(Obj::Num).collect())));
        d.set("Dest", Obj::Array(Arc::new(vec![Obj::Ref(page), Obj::name("XYZ"), Obj::Num(0.), Obj::Num(200.), Obj::Null])));
        Obj::Dict(Arc::new(d))
    };
    pdf.store_mut().modify_dict(page, |d| d.set("Annots", Obj::Array(Arc::new(vec![link(1.875), link(80.)]))));
    let area = super::printable_area(&json!({"size":"A4"})).unwrap();
    let text = json!({"headings":[{"level":1,"title":"One"},{"level":1,"title":"Two"}]});
    let mut print = Printed { area, text, pdf, port: None, charts: 0, warnings: Vec::new() };
    finish(&mut print).unwrap();
    assert_eq!(print.warnings[0]["code"], "missing_bookmarks");
    assert_eq!(print.pdf.page_annotations(page).len(), 1);
    assert!(!print.pdf.store().dict(print.pdf.catalog_ref().unwrap()).unwrap().has("Outlines"));
}
