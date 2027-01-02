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

fn marker(dict: &Dict) -> Option<(f64, f64)> {
    let quad = dict.get_raw("QuadPoints")?.as_array()?;
    let [x, y, right, _, _, bottom, _, _] = quad.as_slice() else { return None };
    let (x, y) = (x.as_num()?, y.as_num()?);
    ((right.as_num()? - x - 1.5).abs() < 0.01 && (y - bottom.as_num()? - 1.5).abs() < 0.01).then_some((x, y))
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

pub(super) fn finish(pdf: &mut PdfDocument, print: &mut Printed) -> Result<(), String> {
    let headings = print.text["headings"].as_array().map_or(&[][..], Vec::as_slice);
    let mut entries = Vec::new();
    let mut removed = 0;
    let left = print.area.margin.left * 0.75;
    let top = (print.area.sheet.height - print.area.margin.top) * 0.75;
    let root = pdf.catalog_ref().ok_or("The print has no catalogue.")?;
    pdf.store_mut().modify_dict(root, |d| {
        d.delete("StructTreeRoot");
        d.delete("MarkInfo");
    });
    for (index, page) in pdf.pages().into_iter().enumerate() {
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
                let i = entries.len();
                if index == 0
                    && let Some(heading) = headings.get(i)
                    && let Some((x, y)) = marker(&dict)
                    && let Some(dest) = dest
                    && dest.as_array().and_then(|a| a.get(1)).is_some_and(|v| v.is_name("XYZ"))
                {
                    let dx = (i % print.columns) as f64 * 3.0;
                    let dy = (i / print.columns) as f64 * 3.0;
                    if (x - left - dx).abs() < 1.0 && (top - y - dy).abs() < 1.0 {
                        entries.push((heading["level"].as_u64().unwrap_or(1) as u8, heading["title"].as_str().unwrap_or_default(), dest.clone()));
                        continue;
                    }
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
    if entries.len() != headings.len() {
        return Err("Gecko did not print a destination for each heading.".into());
    }
    entries.retain(|(_, title, _)| !title.is_empty());
    pdf.add_bookmarks(&entries).map_err(|e| e.to_string())?;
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
