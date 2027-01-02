//! Gecko lays out and prints the document under its own `@page` rules. Read the page before printing for
//! what the file cannot tell us, and the print afterwards for what only Gecko knows, including pagination.

mod links;

use std::collections::HashMap;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use std::time::Instant;

use aho_corasick::AhoCorasick;
use mixdog_core_api::domain::ext::BrowserEndpoint;
use mixdog_js::is_js_space;
use mixdog_js::js_to_lowercase;
use mixdog_js::math::round as js_round;
use mixdog_pdf::Guard;
use mixdog_pdf::Obj;
use mixdog_pdf::codec_glue::CodecFilters;
use mixdog_pdf::write::DocumentProperties;
use mixdog_pdf::write::LoadOptions;
use mixdog_pdf::write::PdfDocument;
use mixdog_pdf::write::SaveOptions;
use mixdog_pdf::write::gecko::Letters;
use mixdog_rt::CancellationToken;
use mixdog_rt::LaneToken;
use mixdog_rt::LaneTokens;
use serde_json::Map;
use serde_json::Value;
use serde_json::json;
use unicode_normalization::UnicodeNormalization;

use crate::html_browser::AuthorLanes;
use crate::html_browser::HtmlBrowser;
use crate::html_browser::LAYOUT_TIMEOUT;
use crate::html_browser::RunError;
use crate::html_browser::html_failure;
use crate::html_browser::run_in_browser;
use crate::measure_deck::Canvas;
use crate::measure_deck::file_url;
use crate::measure_deck::inject_icons;
use crate::page::Page;
use crate::page::PdfOptions;
use crate::page::Viewport;
use crate::page::WaitUntil;
use crate::page::page_function;

const PRINT_TEXT: &str = include_str!("../assets/page/pdf-print.js");
const MARGINS: &str = concat!(include_str!("../assets/page/pdf-print.js"), include_str!("../assets/page/pdf-margins.js"));
const PRINT_SCRIPT: &str = r###"
// Runs inside the page: the unnamed @page rules that apply to print, later declarations winning.
function readPageRule() {
  const out = { size: '', margin: {} };
  const visit = (list) => {
    for (const rule of list) {
      if (rule instanceof CSSPageRule && !rule.selectorText) {
        const size = rule.style.getPropertyValue('size');
        if (size) out.size = size;
        for (const side of ['top', 'right', 'bottom', 'left']) {
          const value = rule.style.getPropertyValue(`margin-${side}`);
          if (value) out.margin[side] = value;
        }
      } else if (rule instanceof CSSImportRule && rule.styleSheet && (!rule.media.length || matchMedia(rule.media.mediaText).matches)) {
        visit(rule.styleSheet.cssRules);
      } else if (rule instanceof CSSMediaRule && window.matchMedia(rule.conditionText).matches) {
        visit(rule.cssRules);
      }
    }
  };
  for (const sheet of document.styleSheets) {
    try {
      if (!sheet.disabled && (!sheet.media.length || matchMedia(sheet.media.mediaText).matches)) visit(sheet.cssRules);
    } catch {}
  }
  return out;
}

// Runs inside the page, laid out at the printable width under print media.
// Errors refuse the document; warnings ride on the result. Designed pages
// are measured on their canvas before printing, so only their pictures are read here.
function measurePrintLayout(area, frame) {
  const describe = (element) => {
    const id = element.id ? `#${element.id}` : '';
    const className = typeof element.className === 'string' ? element.className.trim() : '';
    const classes = className ? `.${className.split(/\s+/).join('.')}` : '';
    const text = (element.textContent || '').replace(/\s+/g, ' ').trim().slice(0, 40);
    return `<${element.localName}${id}${classes}>${text ? ` "${text}"` : ''}`;
  };
  const px = (value) => Math.round(value);
  const findings = [];
  for (const image of document.images) {
    const src = image.getAttribute('src') || '';
    if (/^(?:https?:)?\/\//i.test(src)) {
      findings.push({
        code: 'remote_image',
        severity: 'error',
        element: describe(image),
        message: `${src} is a web address; save the picture beside the document or inline it as a data: URI.`,
      });
    } else if (!image.complete || image.naturalWidth === 0) {
      findings.push({
        code: 'image_missing',
        severity: 'error',
        element: describe(image),
        message: `${src || '(no src)'} did not load; the path resolves from the PDF's folder.`,
      });
    }
  }
  if (frame) return { findings };
  const clipped = (element) => {
    for (let parent = element.parentElement; parent && parent !== document.body; parent = parent.parentElement) {
      if (getComputedStyle(parent).overflowX !== 'visible') return true;
    }
    return false;
  };
  const outside = (box) => box.right > area.width + 1 || box.left < -1;
  const tall = new Set();
  for (const element of document.body.querySelectorAll('*')) {
    const style = getComputedStyle(element);
    if (style.display === 'none' || style.position === 'fixed') continue;
    const box = element.getBoundingClientRect();
    if (!box.width && !box.height) continue;
    const parent = element.parentElement;
    if (
      outside(box) &&
      !clipped(element) &&
      !(parent && parent !== document.body && outside(parent.getBoundingClientRect()))
    ) {
      findings.push({
        code: 'overflow_x',
        severity: 'error',
        element: describe(element),
        message: `spans ${px(box.left)}–${px(box.right)} px of a ${px(area.width)} px printable width; print cuts what lies past the margin.`,
      });
    }
    const unbreakable =
      ['img', 'svg', 'canvas', 'video'].includes(element.localName) ||
      ['avoid', 'avoid-page'].includes(style.breakInside);
    if (unbreakable && box.height > area.height + 1) {
      let ancestor = element.parentElement;
      while (ancestor && !tall.has(ancestor)) ancestor = ancestor.parentElement;
      tall.add(element);
      if (!ancestor) {
        findings.push({
          code: 'unbreakable_too_tall',
          severity: 'warning',
          element: describe(element),
          message: `is ${px(box.height)} px tall and may not break, but a page holds ${px(area.height)} px; print splits it anyway. ` +
            'Shorten it or let it break.',
        });
      }
    }
  }
  return { findings };
}
"###;

/// The page function `drawDataCharts()`: every `[data-chart]` element filled with its SVG.
const CHARTS_SCRIPT: &str = include_str!("../assets/page/pdf-html-charts.js");

/// CSS px per unit (96 px to the inch).
fn px_per_unit(unit: &str) -> Option<f64> {
    Some(match unit {
        "px" => 1.0,
        "in" => 96.0,
        "cm" => 96.0 / 2.54,
        "mm" => 96.0 / 25.4,
        "q" => 96.0 / 101.6,
        "pt" => 96.0 / 72.0,
        "pc" => 16.0,
        _ => return None,
    })
}

/// The named sheets in millimetres, portrait.
fn named_sheet_mm(name: &str) -> Option<(f64, f64)> {
    Some(match name {
        "a3" => (297.0, 420.0),
        "a4" => (210.0, 297.0),
        "a5" => (148.0, 210.0),
        "b4" => (250.0, 353.0),
        "b5" => (176.0, 250.0),
        "letter" => (215.9, 279.4),
        "legal" => (215.9, 355.6),
        "ledger" => (279.4, 431.8),
        _ => return None,
    })
}

/// `/^(-?\d*\.?\d+)([a-z]+)?$/i` on `token`: the number and the unit letters.
fn split_length(token: &str) -> Option<(&str, &str)> {
    let at = token.find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-')).unwrap_or(token.len());
    let (number, unit) = token.split_at(at);
    if !unit.chars().all(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    let digits = number.strip_prefix('-').unwrap_or(number);
    let valid = match digits.split_once('.') {
        Some((whole, fraction)) => !fraction.is_empty() && fraction.bytes().all(|b| b.is_ascii_digit()) && whole.bytes().all(|b| b.is_ascii_digit()),
        None => !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()),
    };
    valid.then_some((number, unit))
}

fn length_px(token: &str, what: &str) -> Result<f64, String> {
    let token = token.trim_matches(is_js_space);
    let not_a_length = || format!("@page {what} \"{token}\" is not a length; write it in mm, cm, in, pt, or px.");
    let (number, unit) = split_length(token).ok_or_else(not_a_length)?;
    let value: f64 = number.parse().map_err(|_| not_a_length())?;
    let unit = js_to_lowercase(unit);
    let unit = if unit.is_empty() && value == 0.0 { "px".to_string() } else { unit };
    let per_unit = px_per_unit(&unit).ok_or_else(not_a_length)?;
    Ok(value * per_unit)
}

/// A sheet in CSS px.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sheet {
    pub width: f64,
    pub height: f64,
}

/// The margins of the sheet in CSS px.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Margins {
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
    pub left: f64,
}

/// The printable area: the sheet, its margins and what lies between them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PrintableArea {
    pub sheet: Sheet,
    pub margin: Margins,
    pub width: f64,
    pub height: f64,
}

/// The printable area in CSS px from the `@page` size and margins the document declared (`{ size, margin: { top,
/// right, bottom, left } }`, as `readPageRule` reads them).
pub fn printable_area(rule: &Value) -> Result<PrintableArea, String> {
    let size = rule["size"].as_str().unwrap_or_default();
    let lowered = js_to_lowercase(size);
    let tokens: Vec<&str> = lowered.split(is_js_space).filter(|token| !token.is_empty()).collect();
    if tokens.is_empty() || tokens[0] == "auto" {
        return Err("The document declares no @page size; open the stylesheet with `@page { size: A4; margin: 18mm }` (or letter, A5 landscape, 148mm 210mm)."
            .to_string());
    }
    let mut landscape = false;
    let mut lengths = Vec::new();
    let mut named = None;
    for token in &tokens {
        if *token == "landscape" {
            landscape = true;
        } else if *token == "portrait" {
            landscape = false;
        } else if let Some((width, height)) = named_sheet_mm(token) {
            named = Some((width * (96.0 / 25.4), height * (96.0 / 25.4)));
        } else {
            lengths.push(length_px(token, "size")?);
        }
    }
    let (mut width, mut height) = match named {
        Some(sheet) => sheet,
        None => match lengths.first() {
            Some(first) => (*first, lengths.get(1).copied().unwrap_or(*first)),
            None => return Err(format!("@page size \"{size}\" names no sheet.")),
        },
    };
    if !(width > 0.0 && height > 0.0) {
        return Err(format!("@page size \"{size}\" names no sheet."));
    }
    if named.is_some() && landscape {
        std::mem::swap(&mut width, &mut height);
    }
    let side = |name: &str| -> Result<f64, String> {
        match rule["margin"][name].as_str() {
            Some(value) if !value.is_empty() => length_px(value, &format!("margin-{name}")),
            _ => Ok(0.0),
        }
    };
    let margin = Margins { top: side("top")?, right: side("right")?, bottom: side("bottom")?, left: side("left")? };
    Ok(PrintableArea { sheet: Sheet { width, height }, margin, width: width - margin.left - margin.right, height: height - margin.top - margin.bottom })
}

/// The unnamed `@page` rules that apply to print, later declarations winning: `{ size, margin }`.
pub async fn read_page_rule(page: &Page) -> Result<Value, String> {
    page.evaluate(&page_function(PRINT_SCRIPT, "readPageRule"), &[]).await
}

/// The printable area of the page the browser has loaded.
pub async fn read_printable_area(page: &Page) -> Result<PrintableArea, String> {
    printable_area(&read_page_rule(page).await?)
}

/// The canvas of a PDF's designed pages (the deck contract): the sheet the document declares, printed full-bleed, in
/// CSS px at 96 to the inch. Runs on the page the measure has loaded.
pub async fn frame_canvas(page: &Page) -> Result<Canvas, String> {
    page.emulate_media_type("print").await?;
    let area = read_printable_area(page).await?;
    let margins = area.margin;
    if [margins.top, margins.right, margins.bottom, margins.left].iter().any(|margin| *margin > 0.5) {
        return Err("Designed pages print full-bleed: declare `@page { size: A4; margin: 0 }` and give each section.slide \
            the whole sheet (width: 210mm; height: 297mm), with the margins inside it."
            .to_string());
    }
    // The viewport takes whole px; the working deck is sized from those same px so 1 px stays exactly 0.75 pt (A4's
    // 793.7 px rounded to 794 is 0.2 pt wider, and a 22 pt title stays 22 pt).
    let width = js_round(area.sheet.width);
    let height = js_round(area.sheet.height);
    Ok(Canvas { width: width as u32, height: height as u32, inch_width: width / 96.0, inch_height: height / 96.0 })
}

/// The viewport of the printable width: the sheet between its margins, in whole px.
pub fn printable_viewport(area: &PrintableArea, device_scale_factor: f64) -> Viewport {
    Viewport { width: js_round(area.width) as u32, height: js_round(area.height) as u32, device_scale_factor }
}

/// What `drawDataCharts` did: the charts drawn and the warnings of those it could not draw.
#[derive(Clone, Debug, PartialEq)]
pub struct Charts {
    pub drawn: u64,
    pub warnings: Vec<Value>,
}

/// Fills every `[data-chart]` element with its SVG, at the size print lays it out.
pub async fn draw_data_charts(page: &Page) -> Result<Charts, String> {
    let drawn = page.evaluate(&page_function(CHARTS_SCRIPT, "drawDataCharts"), &[]).await?;
    Ok(Charts { drawn: drawn["drawn"].as_u64().unwrap_or(0), warnings: drawn["warnings"].as_array().cloned().unwrap_or_default() })
}

/// Designed pages print one `section.slide` per sheet whatever the screen CSS does; speaker notes stay off the page.
const FRAME_PRINT_CSS: &str =
    "section.slide { break-after: page; break-inside: avoid; }\nsection.slide:last-of-type { break-after: auto; }\naside.notes { display: none !important; }";

/// The HTML as laid out, kept beside the PDF so relative `<img>` paths resolve and a re-author starts from it.
pub fn pdf_html_source_path(target: &Path) -> PathBuf {
    let mut name = target.as_os_str().to_os_string();
    name.push(".coy-source.html");
    PathBuf::from(name)
}

/// How a document is printed.
pub struct PrintOptions<'a> {
    /// Where the HTML is written before loading (beside the PDF, so relative `<img>` paths resolve).
    pub source_path: &'a Path,
    pub properties: DocumentProperties,
    /// Designed pages (`section.slide` on the sheet, already measured): one page per sheet, icons drawn.
    pub frame: bool,
    pub timeout: Duration,
    pub cancel: CancellationToken,
}

impl<'a> PrintOptions<'a> {
    /// The options of a plain document: no properties, the layout deadline and no cancellation.
    pub fn new(source_path: &'a Path) -> Self {
        Self { source_path, properties: DocumentProperties::default(), frame: false, timeout: LAYOUT_TIMEOUT, cancel: CancellationToken::new() }
    }
}

/// The print and the details that did not go into the page streams.
struct Printed {
    area: PrintableArea,
    text: Value,
    port: Option<u16>,
    charts: u64,
    warnings: Vec<Value>,
    pdf: PdfDocument,
}

/// The browser's work: `Err(findings)` is a layout the check refused.
async fn lay_out_and_print(browser: Arc<HtmlBrowser>, source_path: &Path, frame: bool, timeout: Duration) -> Result<Result<Printed, Vec<Value>>, String> {
    let started = Instant::now();
    let page = browser.new_page().await?;
    page.emulate_media_type("print").await?;
    page.goto(&file_url(source_path)?, WaitUntil::Load).await?;
    let margin = page.evaluate(&page_function(MARGINS, "marginBox"), &[json!(frame)]).await?;
    let area = read_printable_area(&page).await?;
    if frame {
        // The names the icon set does not have are left as they are; the print route does not report them.
        inject_icons(&page).await?;
        page.add_style_tag(FRAME_PRINT_CSS).await?;
    }
    page.set_viewport(printable_viewport(&area, 1.0)).await?;
    page.evaluate_expression("document.fonts.ready.then(() => true)").await?;
    // Charts are drawn at the size print lays them out, before the layout is read for what print would cut.
    let charts = draw_data_charts(&page).await?;
    let measured =
        page.evaluate(&page_function(PRINT_SCRIPT, "measurePrintLayout"), &[json!({ "width": area.width, "height": area.height }), json!(frame)]).await?;
    let findings = measured["findings"].as_array().cloned().unwrap_or_default();
    let (errors, rest): (Vec<Value>, Vec<Value>) = findings.into_iter().partition(|finding| finding["severity"] == "error");
    if !errors.is_empty() {
        return Ok(Err(errors));
    }
    let text = page.evaluate(&page_function(PRINT_TEXT, "printText"), &[]).await?;
    let columns = ((area.width / 4.0) as usize).max(1);
    page.evaluate(&page_function(PRINT_TEXT, "markHeadings"), &[json!(columns)]).await?;
    let options = PdfOptions { prefer_css_page_size: true, print_background: true, tagged: false, outline: false, ..PdfOptions::default() };
    let mut pdf = PdfDocument::load(page.pdf(&options).await?, &load_options()).map_err(|e| e.to_string())?;
    let mut warnings = charts.warnings;
    warnings.extend(rest);
    let letters = pdf.solve_gecko_letters(text["source"].as_str().unwrap_or_default(), &load_options()).map_err(|e| e.to_string())?;
    warn_about_text(&letters, text["shown"].as_str().unwrap_or_default(), &mut warnings);
    if !margin.is_null() {
        // Leave time to return the first print even if Gecko never finishes the second.
        let remaining = timeout.saturating_sub(started.elapsed() + Duration::from_millis(100));
        let work = print_margins(&page, &options, margin, area, &mut pdf);
        match mixdog_rt::time::timeout(remaining, work).await.unwrap_or_else(|_| Err("Gecko timed out.".into())) {
            Ok(letters) => warn_about_text(&letters, "", &mut warnings),
            Err(error) => warnings.push(json!({"code":"page_margins", "severity":"warning", "element":"@page",
                "message":format!("Could not add margin boxes: {error}")})),
        }
    }
    Ok(Ok(Printed { area, text, port: browser.port, charts: charts.drawn, warnings, pdf }))
}

async fn print_margins(page: &Page, options: &PdfOptions, rules: Value, area: PrintableArea, pdf: &mut PdfDocument) -> Result<Letters, String> {
    let pages = pdf.pages();
    let Margins { top, right, bottom, left } = area.margin;
    let margins = json!({"top":top,"right":right,"bottom":bottom,"left":left});
    let args = [rules, json!(pages.len()), json!(area.sheet.width), json!(area.sheet.height), margins];
    let source = page.evaluate(&page_function(MARGINS, "marginSheets"), &args).await?;
    let mut overlay = PdfDocument::load(page.pdf(options).await?, &load_options()).map_err(|e| e.to_string())?;
    let sheets = overlay.pages();
    if sheets.len() != pages.len() {
        return Err(format!("Gecko printed {} sheets for {} pages.", sheets.len(), pages.len()));
    }
    let letters = overlay.solve_gecko_margins(source.as_str().unwrap_or_default(), &load_options()).map_err(|e| e.to_string())?;
    pdf.overlay_pages(&overlay, sheets.into_iter().zip(pages), &load_options()).map_err(|e| e.to_string())?;
    Ok(letters)
}

/// `rm(path, { force: true })`: a file that is not there is not an error.
async fn remove_file(tokens: &LaneTokens, path: &Path) -> Result<(), String> {
    let target = path.to_path_buf();
    tokens
        .durability_io
        .submit_wait(&CancellationToken::new(), move |lane| match mixdog_fsio::remove_file(lane, &target) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(format!("{}: {error}", target.display())),
        })
        .await
        .map_err(|full| full.to_string())?
        .await
        .map_err(|dropped| dropped.to_string())?
}

fn warn_about_text(letters: &Letters, shown: &str, warnings: &mut Vec<Value>) {
    let advice = "use an installed font instead of a variable web font";
    let mut warn = |code: &str, problem: String| {
        warnings.push(json!({"code":code, "severity":"warning", "element":"body", "message":format!("{problem}; {advice}.")}));
    };
    let lost = letters.lost;
    if lost != 0 {
        let samples = letters.pages.iter().flat_map(|p| p.split_whitespace()).filter(|word| word.contains('�')).take(5).collect::<Vec<_>>();
        let noun = if lost == 1 { "character" } else { "characters" };
        warn("lost_letters", format!("{lost} printed {noun} cannot be copied ({})", samples.join(", ")));
    }
    let normalized = |s: &str| s.nfkc().flat_map(char::to_lowercase).filter(|c| !c.is_whitespace() && *c != '\u{ad}').collect::<String>();
    let mut ids = HashMap::new();
    let mut words = Vec::new();
    for word in shown.split_whitespace() {
        let key = normalized(word);
        if key.is_empty() {
            continue;
        }
        let next = ids.len();
        let id = *ids.entry(key).or_insert(next);
        words.push((word, id));
    }
    if words.is_empty() {
        return;
    }
    let mut patterns = Vec::new();
    let mut owners = Vec::new();
    for (word, &id) in &ids {
        if word.contains(|c| matches!(c, '\u{590}'..='\u{8ff}')) {
            patterns.push(word.chars().rev().collect::<String>());
            owners.push(id);
        }
        patterns.push(word.clone());
        owners.push(id);
    }
    let mut found = vec![false; ids.len()];
    let mut pages = letters.pages.iter().map(|p| normalized(p)).collect::<Vec<_>>();
    // Reverse the glyphs before normalization too: lam-alef is one glyph, not two.
    for page in &letters.pages {
        for run in page.split(|c| !matches!(c, '\u{590}'..='\u{8ff}' | '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{feff}')) {
            if run.contains(|c| matches!(c, '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{feff}')) {
                pages.push(normalized(&run.chars().rev().collect::<String>()));
            }
        }
    }
    if letters.pages.iter().any(|p| p.contains(['-', '‐'])) {
        pages.push(normalized(&letters.pages.join(" ").replace("- ", "").replace("‐ ", "")));
    }
    if let Ok(search) = AhoCorasick::new(&patterns) {
        for page in pages {
            for m in search.find_overlapping_iter(&page) {
                found[owners[m.pattern().as_usize()]] = true;
            }
        }
    } else {
        for (word, id) in patterns.iter().zip(owners) {
            found[id] |= pages.iter().any(|page| page.contains(word));
        }
    }
    let missing = words.into_iter().filter_map(|(word, id)| (!found[id]).then_some(word)).collect::<Vec<_>>();
    if !missing.is_empty() {
        let count = missing.len();
        let noun = if count == 1 { "word is" } else { "words are" };
        let samples = missing[..count.min(5)].join(", ");
        warn("missing_words", format!("{count} visible {noun} missing from the PDF text ({samples})"));
    }
}

fn load_options() -> LoadOptions {
    LoadOptions { ignore_encryption: false, filters: Arc::new(CodecFilters), guard: Guard::unbounded() }
}

/// Lays out and prints an HTML document to `output` (a staging file beside the target).
///
/// Answers `{ ok: true, output, bytes, pageCount, area, charts?, warnings, elapsedMs }`, or `{ ok: false, error }` when
/// the browser failed, or `{ ok: false, error, layout }` when the layout check refused the document; a cancellation
/// is the only error.
pub async fn print_html_pdf(
    endpoint: &dyn BrowserEndpoint,
    tokens: LaneTokens,
    html: &str,
    output: &Path,
    options: PrintOptions<'_>,
) -> Result<Value, RunError> {
    let PrintOptions { source_path, mut properties, frame, timeout, cancel } = options;
    let started_at = Instant::now();
    let lanes = AuthorLanes::new(tokens);
    lanes.write_file(source_path, html.as_bytes().to_vec()).await?;
    remove_file(&tokens, output).await?;
    let browser = match HtmlBrowser::launch(endpoint).await {
        Ok(browser) => browser,
        Err(message) => return Ok(html_failure(&message, started_at, None)),
    };
    let work = |browser: Arc<HtmlBrowser>| lay_out_and_print(browser, source_path, frame, timeout);
    let mut printed = match run_in_browser(browser, &cancel, timeout, work).await {
        Ok(Ok(printed)) => printed,
        Ok(Err(refused)) => {
            let mut extra = Map::new();
            extra.insert("layout".into(), Value::Array(refused));
            return Ok(html_failure("layout check refused the document", started_at, Some(extra)));
        }
        Err(RunError::Cancelled) => return Err(RunError::Cancelled),
        Err(RunError::Failed(message)) => return Ok(html_failure(&message, started_at, None)),
    };
    if let Err(error) = links::finish(&mut printed) {
        printed.warnings.push(json!({"code":"missing_bookmarks","severity":"warning","element":"h1–h3","message":error}));
    }
    let document = &mut printed.pdf;
    let text = &printed.text;
    if properties.title.is_none() {
        properties.title = text["title"].as_str().filter(|s| !s.is_empty()).map(str::to_owned);
    }
    document.apply_document_properties(&properties);
    if let Some(lang) = text["lang"].as_str().filter(|s| !s.is_empty())
        && let Some(root) = document.catalog_ref()
    {
        document.store_mut().modify_dict(root, |d| d.set("Lang", Obj::string(lang.as_bytes())));
    }
    let bytes = document.save(SaveOptions::default());
    lanes.write_file(output, bytes.clone()).await?;
    let mut result = Map::new();
    result.insert("ok".into(), json!(true));
    result.insert("output".into(), json!(output.display().to_string()));
    result.insert("bytes".into(), json!(bytes.len()));
    result.insert("pageCount".into(), json!(document.page_count()));
    result.insert("area".into(), json!({ "width": js_round(printed.area.width), "height": js_round(printed.area.height) }));
    if printed.charts != 0 {
        result.insert("charts".into(), json!(printed.charts));
    }
    result.insert("warnings".into(), Value::Array(printed.warnings));
    result.insert("elapsedMs".into(), json!((started_at.elapsed().as_secs_f64() * 1000.0).round() as u64));
    Ok(Value::Object(result))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_warnings_are_per_kind_not_per_page() {
        let letters = Letters { lost: 2, pages: vec!["OFF ICE a�".into(), "b�".into()] };
        let mut warnings = Vec::new();
        warn_about_text(&letters, "office oﬃce ICE one two three four five six 🙂", &mut warnings);
        assert_eq!(warnings.len(), 2);
        assert_eq!(warnings[0]["code"], "lost_letters");
        assert!(warnings[0]["message"].as_str().unwrap().contains("2 printed characters cannot be copied (a�, b�)"));
        assert_eq!(warnings[1]["code"], "missing_words");
        assert!(warnings[1]["message"].as_str().unwrap().contains("7 visible words are missing from the PDF text (one, two, three, four, five)"));
    }

    #[test]
    fn printed_words_survive_hyphens_spacing_case_and_either_direction() {
        let letters = Letters { lost: 0, pages: vec!["in‐ ter‐ national ver-".into(), "trag A B C םולש مﻼس 한국 日本 中文".into()] };
        let mut warnings = Vec::new();
        warn_about_text(&letters, "inter\u{ad}national vertrag abc שלום سلام 한국 日本 中文 absent", &mut warnings);
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0]["message"].as_str().unwrap().starts_with("1 visible word is missing from the PDF text (absent)"));
    }
}
