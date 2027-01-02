//! Bookmarks (`addOutlineEntries` of `pdf-edit-document.mjs`): a linked list under the catalog's `/Outlines`; new
//! entries go after whatever the file already has, so a merged report keeps its sources' entries too.
//!
//! [`PdfDocument::add_outline_entries`] writes one outline item per entry (`Title`, `Parent`, `Dest [page /Fit]`,
//! `Prev`, `Next`), links the first of them after the root's current `Last` (or makes it the `First`), moves `Last`
//! and adds the number of entries to `Count`; with no `/Outlines` it makes the root (`Type`, `First`, `Last`,
//! `Count`) and names it in the catalog. [`PdfDocument::outline_items`] reads the top-level list back.

use std::sync::Arc;

use crate::object::{Dict, Obj, Ref};
use crate::write::pages::{assert_range, invalid, not_a};
use crate::write::{PdfDocument, WriteError, encode_text_string};

/// A bookmark to add: the title and the zero-based index of the page it opens (`Fit`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutlineEntry {
    pub title: String,
    pub page_index: usize,
}

/// A top-level outline item as read back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutlineItem {
    pub title: String,
    /// The zero-based index of the page the destination's first element names, when it is a page of the tree.
    pub page_index: Option<usize>,
}

impl PdfDocument {
    /// `addOutlineEntries(document, entries)`: the number of entries added.
    pub fn add_outline_entries(&mut self, entries: &[OutlineEntry]) -> Result<usize, WriteError> {
        if entries.is_empty() {
            return Ok(0);
        }
        let pages = self.pages();
        let mut page_refs = Vec::with_capacity(entries.len());
        for entry in entries {
            assert_range(entry.page_index, "index", pages.len().saturating_sub(1))?;
            let Some(page) = pages.get(entry.page_index) else {
                return Err(invalid(format!("PDF page out of range: {}", entry.page_index + 1)));
            };
            page_refs.push(*page);
        }
        let items = entries
            .iter()
            .zip(page_refs)
            .map(|(entry, page)| (1, entry.title.as_str(), Obj::Array(Arc::new(vec![Obj::Ref(page), Obj::name("Fit")]))))
            .collect::<Vec<_>>();
        self.add_bookmarks(&items)
    }

    /// Append headings with explicit destinations, nesting each under the last shallower heading.
    pub fn add_bookmarks(&mut self, items: &[(u8, &str, Obj)]) -> Result<usize, WriteError> {
        if items.is_empty() {
            return Ok(0);
        }
        let catalog = self.store.trailer.root.ok_or_else(|| invalid("the file has no catalog"))?;
        let existing = self.existing_outline_root(catalog);
        let root = existing.unwrap_or_else(|| self.store.next_ref());
        let previous = existing.and_then(|r| self.store.dict(r)).and_then(|d| d.get_raw("Last")).cloned();
        let mut ancestors = vec![(0, root)];
        let mut first = None;
        let mut last = root;
        for (level, title, dest) in items {
            while ancestors.len() > 1 && ancestors.last().is_some_and(|(l, _)| l >= level) {
                ancestors.pop();
            }
            let parent = ancestors.last().map_or(root, |&(_, r)| r);
            let r = self.store.next_ref();
            let mut item = Dict::new();
            item.set("Title", Obj::Str(Arc::from(encode_text_string(title))));
            item.set("Parent", Obj::Ref(parent));
            item.set("Dest", dest.clone());
            if parent == root {
                if first.is_none() {
                    first = Some(r);
                    if let Some(prev) = &previous {
                        item.set("Prev", prev.clone());
                    }
                } else {
                    item.set("Prev", Obj::Ref(last));
                    self.store.modify_dict(last, |d| d.set("Next", Obj::Ref(r)));
                }
                last = r;
            } else {
                let prev = self.store.dict(parent).and_then(|d| d.get_raw("Last")).and_then(Obj::as_ref_value);
                if let Some(prev) = prev {
                    item.set("Prev", Obj::Ref(prev));
                    self.store.modify_dict(prev, |d| d.set("Next", Obj::Ref(r)));
                }
                self.store.modify_dict(parent, |d| {
                    if prev.is_none() {
                        d.set("First", Obj::Ref(r));
                    }
                    d.set("Last", Obj::Ref(r));
                });
            }
            for &(_, ancestor) in &ancestors[1..] {
                self.store.modify_dict(ancestor, |d| {
                    let count = d.get_raw("Count").and_then(Obj::as_num).unwrap_or_default();
                    d.set("Count", Obj::Num(count + 1.0));
                });
            }
            self.store.assign(r, Obj::Dict(Arc::new(item)));
            ancestors.push((*level, r));
        }
        if existing.is_none() {
            let mut dict = Dict::new();
            dict.set("Type", Obj::name("Outlines"));
            self.store.assign(root, Obj::Dict(Arc::new(dict)));
            self.store.modify_dict(catalog, |d| d.set("Outlines", Obj::Ref(root)));
        }
        self.append_to_outline_root(root, previous.as_ref(), first.unwrap_or(last), last, items.len())?;
        Ok(items.len())
    }

    /// The catalog's `/Outlines` dictionary, when it has one. One written inline in the catalog becomes an indirect
    /// object, so its items can name it as their `Parent`.
    fn existing_outline_root(&mut self, catalog_ref: Ref) -> Option<Ref> {
        let outlines = self.store.dict(catalog_ref).and_then(|catalog| catalog.get_raw("Outlines")).cloned();
        match &outlines {
            Some(Obj::Ref(r)) if matches!(self.store.get(*r), Some(Obj::Dict(_))) => Some(*r),
            Some(Obj::Dict(dict)) => {
                let promoted = self.store.register(Obj::Dict(dict.clone()));
                self.store.modify_dict(catalog_ref, |catalog| catalog.set("Outlines", Obj::Ref(promoted)));
                Some(promoted)
            }
            _ => None,
        }
    }

    /// The items `first` to `last` (`added` of them) join the end of an existing root: its last item points on to
    /// `first`, and `Last` and `Count` move.
    fn append_to_outline_root(&mut self, root_ref: Ref, previous_last: Option<&Obj>, first: Ref, last: Ref, added: usize) -> Result<(), WriteError> {
        if let Some(previous) = previous_last {
            let Obj::Ref(previous_ref) = previous else {
                return Err(invalid("the outline's Last is not a reference"));
            };
            self.store.modify_dict(*previous_ref, |item| item.set("Next", Obj::Ref(first))).ok_or_else(|| not_a("PDFDict", "Last"))?;
        }
        let count = self.store.dict(root_ref).and_then(|root| self.store.lookup(root, "Count")).and_then(Obj::as_num).unwrap_or(0.0);
        let total = count.max(0.0) + added as f64;
        let set_first = previous_last.is_none();
        self.store.modify_dict(root_ref, |root| {
            if set_first {
                root.set("First", Obj::Ref(first));
            }
            root.set("Last", Obj::Ref(last));
            root.set("Count", Obj::Num(total));
        });
        Ok(())
    }
}

#[test]
fn skipped_levels_and_repeated_titles_keep_their_own_destinations() {
    let mut pdf = PdfDocument::create_at(0);
    let page = pdf.add_page(200.0, 300.0).unwrap();
    let dest = |top| Obj::Array(Arc::new(vec![Obj::Ref(page), Obj::name("XYZ"), Obj::Num(0.0), Obj::Num(top), Obj::Null]));
    pdf.add_bookmarks(&[(1, "A", dest(290.0)), (3, "B", dest(230.0)), (2, "B", dest(190.0)), (3, "C", dest(130.0)), (1, "D", dest(90.0))]).unwrap();
    let child = |r, key| pdf.store.dict(r).unwrap().get_raw(key).unwrap().as_ref_value().unwrap();
    let root = child(pdf.catalog_ref().unwrap(), "Outlines");
    let a = child(root, "First");
    let first = child(a, "First");
    let second = child(first, "Next");
    assert_eq!(child(second, "Prev"), first);
    assert_eq!(child(second, "Parent"), a);
    assert_eq!(child(a, "Last"), second);
    assert_eq!(child(a, "Next"), child(root, "Last"));
    assert_eq!(pdf.store.dict(a).unwrap().get_raw("Count").unwrap().as_num(), Some(3.0));
    assert_eq!(pdf.store.dict(second).unwrap().get_raw("Dest").unwrap().as_array().unwrap()[3].as_num(), Some(190.0));
}
