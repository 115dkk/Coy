//! Copy text for Cairo's print streams. A subset code is local to a font, not a glyph ID in the original face.

#[cfg(test)]
mod tests;

use super::pages::invalid;
use super::{LoadOptions, PdfDocument, WriteError, flate_stream};
use crate::{ByteStream, Dict, Lexer, Obj, Parser, Ref};
use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::collections::{HashMap, HashSet};
use std::fmt::Write;
use unicode_normalization::UnicodeNormalization;

/// What became of the letters of a print.
#[derive(Debug)]
pub struct Letters {
    /// Painted glyphs that still have no character.
    pub lost: usize,
    /// The text of each page after repair, with white space collapsed.
    pub pages: Vec<String>,
}

type Result<T> = std::result::Result<T, WriteError>;

#[derive(Default)]
struct Map {
    original: BTreeMap<u16, String>,
    changed: bool,
    wide: bool,
}

fn mismatch() -> WriteError {
    invalid("Expected a Cairo print stream")
}

fn decode(document: &PdfDocument, reference: Ref, options: &LoadOptions) -> Result<Vec<u8>> {
    let stream = document.store.get(reference).and_then(Obj::as_stream).ok_or_else(mismatch)?;
    Ok(stream.decode(&*options.filters, &options.guard)?)
}

fn code(bytes: &[u8]) -> Result<u16> {
    match bytes {
        [a, b] => Ok(u16::from_be_bytes([*a, *b])),
        [a] => Ok(u16::from(*a)),
        _ => Err(mismatch()),
    }
}

impl Map {
    // Cairo writes bfchar blocks, including for its single-byte subsets. Keep unused entries intact.
    fn read(bytes: Vec<u8>, options: &LoadOptions) -> Result<Self> {
        let mut lexer = Lexer::new(ByteStream::from_vec(bytes), options.guard.clone());
        let mut map = Map::default();
        loop {
            let token = lexer.get_obj()?;
            if token.is_eof() {
                return Ok(map);
            }
            if token.is_cmd("beginbfrange") || token.is_cmd("usecmap") {
                return Err(invalid("Expected a Cairo bfchar map"));
            }
            if !token.is_cmd("beginbfchar") {
                continue;
            }
            loop {
                let key = lexer.get_obj()?;
                if key.is_cmd("endbfchar") {
                    break;
                }
                let key = key.as_str().ok_or_else(mismatch)?;
                let value = lexer.get_obj()?;
                let bytes = value.as_str().ok_or_else(mismatch)?;
                let (pairs, rest) = bytes.as_chunks::<2>();
                if !rest.is_empty() || pairs.is_empty() || (!map.original.is_empty() && map.wide != (key.len() == 2)) {
                    return Err(mismatch());
                }
                map.wide = key.len() == 2;
                let units: Vec<_> = pairs.iter().copied().map(u16::from_be_bytes).collect();
                map.original.insert(code(key)?, String::from_utf16(&units).map_err(|_| mismatch())?);
            }
        }
    }

    fn stream(self) -> Obj {
        let width = if self.wide { 4 } else { 2 };
        let range = if self.wide { "<0000> <ffff>" } else { "<00> <ff>" };
        let mut out = format!(
            "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n\
             /CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n\
             /CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n1 begincodespacerange\n{range}\nendcodespacerange\n"
        );
        let entries: Vec<_> = self.original.into_iter().collect();
        for block in entries.chunks(100) {
            let _ = writeln!(out, "{} beginbfchar", block.len());
            for (key, old) in block {
                let _ = write!(out, "<{key:0width$x}> <");
                for unit in old.encode_utf16() {
                    let _ = write!(out, "{unit:04x}");
                }
                out.push_str(">\n");
            }
            out.push_str("endbfchar\n");
        }
        out.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
        flate_stream(Dict::new(), out.as_bytes())
    }
}

type Glyph = (Ref, u16);
type Line = Vec<(Glyph, bool)>;
type Maps = BTreeMap<Ref, Map>;

struct Reader<'a> {
    pdf: &'a PdfDocument,
    options: &'a LoadOptions,
    maps: &'a mut Maps,
    forms: HashSet<Ref>,
    lines: Vec<Line>,
}

impl Reader<'_> {
    fn font(&mut self, resources: &Dict, name: &str) -> Option<Ref> {
        let store = &self.pdf.store;
        let fonts = store.lookup(resources, "Font")?.as_dict()?;
        let face = store.lookup(fonts, name)?.as_dict()?;
        let key = face.get_raw("ToUnicode")?.as_ref_value()?;
        if let Entry::Vacant(slot) = self.maps.entry(key) {
            let bytes = decode(self.pdf, key, self.options).ok()?;
            let map = Map::read(bytes, self.options).ok()?;
            if map.original.is_empty() {
                return None;
            }
            slot.insert(map);
        }
        Some(key)
    }

    fn form(&mut self, resources: &Dict, name: &str, depth: usize) -> Option<()> {
        let store = &self.pdf.store;
        let objects = store.lookup(resources, "XObject")?.as_dict()?;
        let key = objects.get_raw(name)?.as_ref_value()?;
        let form = store.get(key)?.as_stream()?;
        if !form.dict.get_raw("Subtype")?.is_name("Form") || depth >= 64 || !self.forms.insert(key) {
            return None;
        }
        let local = store.lookup(&form.dict, "Resources").and_then(Obj::as_dict);
        let bytes = decode(self.pdf, key, self.options).ok()?;
        self.read(bytes, local.map_or(resources, AsRef::as_ref), depth + 1);
        Some(())
    }

    fn read(&mut self, bytes: Vec<u8>, resources: &Dict, depth: usize) {
        let lexer = Lexer::new(ByteStream::from_vec(bytes), self.options.guard.clone());
        let Ok(mut parser) = Parser::new(lexer, None, false, false) else { return };
        let mut operands = Vec::new();
        let (mut inside, mut font) = (false, None);
        let mut stack = Vec::new();
        let (mut baseline, mut scale, mut last) = (0.0, 1.0, f64::INFINITY);
        while let Ok(token) = parser.get_obj(None) {
            let Obj::Cmd(cmd) = token else {
                if token.is_eof() {
                    break;
                }
                operands.push(token);
                continue;
            };
            match (&*cmd, operands.as_slice()) {
                ("q", _) => stack.push(font),
                ("Q", _) => font = stack.pop().flatten(),
                ("Do", [Obj::Name(name)]) => {
                    self.form(resources, name, depth);
                    last = f64::INFINITY;
                }
                ("BT", _) => inside = true,
                ("ET", _) => inside = false,
                ("Tf", [Obj::Name(name), _]) => font = self.font(resources, name),
                ("Tm", [_, _, _, Obj::Num(d), _, Obj::Num(y)]) => {
                    scale = *d;
                    baseline = *y;
                }
                ("Td" | "TD", [_, Obj::Num(y)]) => baseline += y * scale,
                ("T*", _) => last = f64::INFINITY,
                ("Tj" | "TJ" | "'" | "\"", [.., value]) if inside => {
                    if (baseline - last).abs() > 0.01 || matches!(&*cmd, "'" | "\"") || font.is_none() {
                        self.lines.push(Vec::new());
                        last = baseline;
                    }
                    if let (Some(key), Some(line)) = (font, self.lines.last_mut()) {
                        let width = if self.maps[&key].wide { 2 } else { 1 };
                        let items = value.as_array().map_or(std::slice::from_ref(value), |a| a.as_slice());
                        let mut gap = true;
                        for item in items {
                            if let Some(bytes) = item.as_str() {
                                for chunk in bytes.chunks_exact(width) {
                                    if let Ok(c) = code(chunk) {
                                        line.push(((key, c), gap && !line.is_empty()));
                                        gap = false;
                                    }
                                }
                            } else if item.as_num().is_some_and(|n| n < -200.0) {
                                // A cell boundary or just letter spacing: the space is optional.
                                gap = true;
                            }
                        }
                    }
                }
                _ => {}
            }
            operands.clear();
        }
    }
}

fn known(maps: &Maps, (font, code): Glyph) -> Option<&str> {
    maps[&font].original.get(&code).map(String::as_str).filter(|s| *s != "�")
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Part {
    Known(char),
    Gap,
    Hole,
}

fn folded(text: &str) -> impl Iterator<Item = char> + '_ {
    text.nfkd().flat_map(char::to_lowercase).map(|c| if c.is_whitespace() { ' ' } else { c })
}

// Index short known runs once. Offsets are in folded characters; a hole consumes whole source characters.
struct Dictionary {
    text: Vec<char>,
    source: Vec<char>,
    offsets: Vec<usize>,
    starts: Vec<usize>,
    index: HashMap<[char; 3], Vec<usize>>,
}

impl Dictionary {
    fn new(document: &str) -> Self {
        let mut source = Vec::new();
        let mut starts = Vec::new();
        let mut text = Vec::new();
        let mut offsets = Vec::new();
        let mut index = HashMap::<_, Vec<_>>::new();
        for mut c in document.chars().filter(|&c| c != '\u{ad}') {
            if c.is_whitespace() {
                c = ' ';
                if source.last() == Some(&c) {
                    continue;
                }
            }
            starts.push(text.len());
            let mut buf = [0; 4];
            for ch in folded(c.encode_utf8(&mut buf)) {
                offsets.push(source.len());
                text.push(ch);
            }
            source.push(c);
        }
        starts.push(text.len());
        offsets.push(source.len());
        for (i, &c) in text.iter().enumerate() {
            index.entry([c, '\0', '\0']).or_default().push(i);
            if let Some(&[a, b, d]) = text.get(i..i + 3) {
                index.entry([a, b, d]).or_default().push(i);
            }
        }
        Self { text, source, offsets, starts, index }
    }

    fn spelling(&self, old: &str) -> Option<String> {
        let normalized: String = old.nfkc().collect();
        if normalized == old {
            return None;
        }
        let key: Vec<_> = folded(old).collect();
        let mut spelling = None;
        for &i in self.index.get(&[*key.first()?, '\0', '\0'])? {
            if !self.text[i..].starts_with(&key) {
                continue;
            }
            let (a, b) = (self.offsets[i], self.offsets[i + key.len()]);
            if self.starts[a] != i || self.starts[b] != i + key.len() {
                continue;
            }
            let s: String = self.source[a..b].iter().collect();
            if !s.nfkc().eq(normalized.chars()) {
                continue;
            }
            if old == s || spelling.as_ref().is_some_and(|v| *v != s) {
                return None;
            }
            spelling = Some(s);
        }
        spelling
    }

    fn matches(&self, pattern: &[Part]) -> Vec<HashSet<String>> {
        use Part::*;
        let anchor = pattern
            .iter()
            .enumerate()
            .filter_map(|(i, p)| {
                let Known(c) = *p else { return None };
                let key = match pattern[i..] {
                    [Known(a), Known(b), Known(d), ..] => [a, b, d],
                    _ => [c, '\0', '\0'],
                };
                Some((i, self.index.get(&key).map_or(&[][..], Vec::as_slice)))
            })
            .min_by_key(|(_, positions)| positions.len());
        let Some((at, positions)) = anchor else { return Vec::new() };
        let mut answers = vec![HashSet::new(); pattern.iter().filter(|p| **p == Hole).count()];
        for width in [1, 3] {
            let mut found = false;
            for &i in positions {
                let Some(left) = self.walk(pattern[..at].iter().rev(), i, true, width) else { continue };
                let Some(right) = self.walk(pattern[at + 1..].iter(), i + 1, false, width) else { continue };
                found = true;
                for (set, choices) in answers.iter_mut().zip(left.into_iter().rev().chain(right)) {
                    for (a, b) in choices {
                        set.insert(self.source[a..b].iter().collect());
                    }
                }
            }
            if found {
                for set in &mut answers {
                    if set.iter().any(|s: &String| s.chars().count() == 1) {
                        set.retain(|s| s.chars().count() == 1);
                    }
                }
                return answers;
            }
        }
        Vec::new()
    }

    // Keep only transitions that can finish the line, not every way to reach the same position.
    fn walk<'a>(&self, parts: impl Iterator<Item = &'a Part>, start: usize, back: bool, width: usize) -> Option<Vec<Vec<(usize, usize)>>> {
        let mut live = vec![start];
        let mut steps = Vec::new();
        for part in parts {
            let mut edges = Vec::new();
            for &i in &live {
                let next = if back { i.checked_sub(1) } else { Some(i + 1) };
                let c = self.text.get(if back { i.wrapping_sub(1) } else { i });
                match part {
                    Part::Gap => {
                        edges.push((i, i));
                        if c == Some(&' ') {
                            edges.push((i, next?));
                        }
                    }
                    Part::Known(want) if Some(want) == c => edges.push((i, next?)),
                    Part::Hole if self.starts[self.offsets[i]] == i => {
                        for n in 1..=width {
                            let j = if back { self.offsets[i].wrapping_sub(n) } else { self.offsets[i] + n };
                            if let Some(&to) = self.starts.get(j) {
                                edges.push((i, to));
                            }
                        }
                    }
                    _ => {}
                }
            }
            if edges.is_empty() {
                return None;
            }
            live.clear();
            live.extend(edges.iter().map(|e| e.1));
            live.sort_unstable();
            live.dedup();
            steps.push((part, edges));
        }
        let mut result = Vec::new();
        for (part, mut edges) in steps.into_iter().rev() {
            edges.retain(|e| live.binary_search(&e.1).is_ok());
            if *part == Part::Hole {
                result.push(edges.iter().map(|&(i, j)| (self.offsets[i.min(j)], self.offsets[i.max(j)])).collect());
            }
            live.clear();
            live.extend(edges.iter().map(|e| e.0));
            live.dedup();
        }
        result.reverse();
        Some(result)
    }
}

fn expands_rtl(s: &str) -> bool {
    s.chars().count() > 1 && s.contains(|c| matches!(c, '\u{590}'..='\u{8ff}' | '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{feff}'))
}

fn solve(maps: &mut Maps, pages: &[Vec<Line>], dictionary: &Dictionary, margin_boxes: bool) {
    for map in maps.values_mut() {
        for old in map.original.values_mut() {
            if let Some(new) = dictionary.spelling(old)
                && !expands_rtl(&new)
            {
                *old = new;
                map.changed = true;
            }
        }
    }
    loop {
        let mut candidates = BTreeMap::<Glyph, HashSet<String>>::new();
        let mut cache = HashMap::new();
        for line in pages.iter().flatten() {
            if line.iter().all(|&(key, _)| known(maps, key).is_some()) {
                continue;
            }
            let mut pattern = Vec::new();
            let mut holes = Vec::new();
            let mut count = 0;
            for &(key, gap) in line {
                if gap {
                    pattern.push(Part::Gap);
                }
                if let Some(s) = known(maps, key) {
                    count += s.chars().count();
                    for c in folded(s) {
                        if c == ' ' && pattern.last() == Some(&Part::Known(' ')) {
                            continue;
                        }
                        pattern.push(Part::Known(c));
                    }
                } else {
                    pattern.push(Part::Hole);
                    holes.push(key);
                }
            }
            // A folio like “1 / 6” has only two known digits. In the separate print there is no hidden body text.
            if count < 3 && !margin_boxes {
                continue;
            }
            let sets = cache.entry(pattern).or_insert_with_key(|p| dictionary.matches(p));
            for (key, set) in holes.into_iter().zip(sets.iter()) {
                candidates.entry(key).and_modify(|s| s.retain(|v| set.contains(v))).or_insert_with(|| set.clone());
            }
        }
        let mut changed = false;
        for ((font, code), set) in candidates {
            if set.len() == 1
                && let Some(s) = set.into_iter().next()
                && !s.contains('�')
                && !expands_rtl(&s)
                && let Some(map) = maps.get_mut(&font)
            {
                map.original.insert(code, s);
                map.changed = true;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
}

impl PdfDocument {
    /// Restore the characters of Gecko's painted glyphs from the document's text, without changing the paint.
    pub fn solve_gecko_letters(&mut self, document: &str, options: &LoadOptions) -> Result<Letters> {
        self.solve_print(document, options, false)
    }

    /// The source here consists only of the margin boxes made for this print, not arbitrary DOM text.
    pub fn solve_gecko_margins(&mut self, boxes: &str, options: &LoadOptions) -> Result<Letters> {
        self.solve_print(boxes, options, true)
    }

    fn solve_print(&mut self, document: &str, options: &LoadOptions, margin_boxes: bool) -> Result<Letters> {
        let refs = self.pages();
        if refs.is_empty() {
            return Err(mismatch());
        }
        let mut maps = Maps::new();
        let mut pages = Vec::new();
        for page in refs {
            let mut reader = Reader { pdf: self, options, maps: &mut maps, forms: HashSet::new(), lines: Vec::new() };
            if !self.is_encrypted()
                && let Ok(bytes) = self.page_bytes(page, options)
            {
                let resources = self.inherited(page, "Resources").and_then(Obj::as_dict);
                reader.read(bytes, resources.map_or(&Dict::new(), AsRef::as_ref), 0);
            }
            pages.push(reader.lines);
        }
        solve(&mut maps, &pages, &Dictionary::new(document), margin_boxes);
        let mut lost = 0;
        let pages = pages
            .iter()
            .map(|lines| {
                let mut text = String::new();
                for line in lines {
                    text.push(' ');
                    for &(key, _) in line {
                        if let Some(value) = known(&maps, key) {
                            text.push_str(value);
                        } else {
                            lost += 1;
                            text.push('�');
                        }
                    }
                }
                text.split_whitespace().collect::<Vec<_>>().join(" ")
            })
            .collect();
        for (reference, map) in maps {
            if map.changed {
                self.store.assign(reference, map.stream());
            }
        }
        Ok(Letters { lost, pages })
    }
}
