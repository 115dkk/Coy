//! What goes to the agent with a prompt besides its text: pictures, and documents that a model reads whole. The core keeps
//! each original and makes the smaller copy a provider needs, so the bytes go as they are. Any other file goes as its path,
//! which the agent opens on this computer. The limits are the core's own (`boundary/validate/prompt.rs`).
//!
//! A long text that is pasted is attached as well, as in Mixdog (paste-text-policy.mjs): the field lays out every line it holds,
//! and a log of two thousand lines kept it busy for most of a minute.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use coy_i18n::{Arg, Strings};
use gpui_kit::{App, Global, Image, ImageFormat, SharedString};
use serde_json::{Value, json};

use crate::connection::Core;

/// Pictures and documents each.
const MOST: usize = 8;
/// 16 million characters of base64.
const PICTURE_BYTES: usize = 12_000_000;
const PICTURES_BYTES: usize = 22_500_000;
/// 28 million characters of base64, for one as for all.
const DOCUMENTS_BYTES: usize = 20 * 1024 * 1024;
/// A pasted text with more characters is attached.
const FIELD_CHARS: usize = 1000;
/// One with more of them does not go back into the field.
const EDITABLE_CHARS: usize = 20_000;
/// Of all pasted texts: the prompt they become part of has a limit of a million.
const TEXTS_CHARS: usize = 850_000;

#[derive(Clone, Debug)]
pub struct Attachment {
    pub name: SharedString,
    pub content: Content,
}

#[derive(Clone, Debug)]
pub enum Content {
    Picture(Arc<Image>),
    Document {
        mime: &'static str,
        bytes: Arc<[u8]>,
    },
    /// A pasted text.
    Text(Arc<str>),
    /// A text file as Mixdog's composer attaches one. It comes with a message that is taken back: what is attached here goes as its path.
    TextFile {
        mime: String,
        text: Arc<str>,
    },
}

impl Attachment {
    /// How many bytes it holds.
    pub fn size(&self) -> usize {
        match &self.content {
            Content::Picture(picture) => picture.bytes.len(),
            Content::Document { bytes, .. } => bytes.len(),
            Content::Text(text) | Content::TextFile { text, .. } => text.len(),
        }
    }

    /// A pasted text that is short enough for the field.
    pub fn editable(&self) -> Option<Arc<str>> {
        if let Content::Text(text) = &self.content { Some(text.clone()).filter(|text| chars(text) <= EDITABLE_CHARS) } else { None }
    }
}

/// What a file becomes in the composer.
#[derive(Clone, Debug)]
pub enum Taken {
    Attached(Attachment),
    /// Its path is written into the text.
    Path(PathBuf),
}

/// Why something does not go with the prompt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    Empty(SharedString),
    Unreadable(SharedString),
    Picture(SharedString),
    Pictures,
    Document(SharedString),
    Documents,
    Texts,
    TooMany,
}

impl Refusal {
    pub fn text(&self, strings: &Strings) -> String {
        let named = |text: &str, name: &SharedString| strings.t_with(text, &[("name", Arg::Str(name))]);
        match self {
            Refusal::Empty(name) => named("{{name}}: the file is empty.", name),
            Refusal::Unreadable(name) => named("{{name}}: could not read file.", name),
            Refusal::Picture(name) => named("{{name}}: use PNG, JPEG, GIF, or WebP under 12 MB.", name),
            Refusal::Pictures => strings.t("Attached images are too large together. Remove one or use smaller files.").into_owned(),
            Refusal::Document(name) if name.to_ascii_lowercase().ends_with(".pdf") => named("{{name}}: PDFs must be under 20 MB.", name),
            Refusal::Document(name) => named("{{name}}: Office files must be under 20 MB.", name),
            Refusal::Documents => strings.t("Attached PDFs and Office files are too large together. Remove one or use smaller files.").into_owned(),
            Refusal::Texts => strings.t("Inline text attachments are too large together. Keep the total under 850 KB.").into_owned(),
            Refusal::TooMany => strings.t_with("Attach up to {{count}} items at a time.", &[("count", Arg::Int(MOST as i64))]),
        }
    }
}

/// The formats every provider takes, by their first bytes: a name may say anything.
fn picture_format(bytes: &[u8]) -> Option<ImageFormat> {
    match bytes {
        [0x89, b'P', b'N', b'G', ..] => Some(ImageFormat::Png),
        [0xFF, 0xD8, 0xFF, ..] => Some(ImageFormat::Jpeg),
        [b'G', b'I', b'F', b'8', ..] => Some(ImageFormat::Gif),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some(ImageFormat::Webp),
        _ => None,
    }
}

/// The documents that the core reads for the model.
fn document_mime(name: &str) -> Option<&'static str> {
    let extension = Path::new(name).extension()?.to_str()?.to_ascii_lowercase();
    Some(match extension.as_str() {
        "pdf" => "application/pdf",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "xlsm" => "application/vnd.ms-excel.sheet.macroEnabled.12",
        "doc" => "application/msword",
        "ppt" => "application/vnd.ms-powerpoint",
        "xls" => "application/vnd.ms-excel",
        _ => return None,
    })
}

/// A picture in one of those formats. A screenshot comes from the Windows clipboard as a bitmap, which becomes a PNG.
fn picture(name: SharedString, bytes: Vec<u8>) -> Result<Attachment, Refusal> {
    let bytes = if picture_format(&bytes).is_some() { Some(bytes) } else { as_png(&bytes) };
    let taken = bytes.filter(|bytes| bytes.len() <= PICTURE_BYTES).and_then(|bytes| Some((picture_format(&bytes)?, bytes)));
    let Some((format, bytes)) = taken else { return Err(Refusal::Picture(name)) };
    Ok(Attachment { name, content: Content::Picture(Arc::new(Image::from_bytes(format, bytes))) })
}

fn as_png(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut png = Vec::new();
    image::load_from_memory(bytes).ok()?.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).ok()?;
    Some(png)
}

/// A picture off the clipboard. It has no name of its own.
pub fn pasted(picture_bytes: Vec<u8>, name: SharedString) -> Result<Attachment, Refusal> {
    picture(name, picture_bytes)
}

/// A text off the clipboard with `\n` alone at the ends of its lines: Windows writes `\r\n`.
pub fn one_line_end(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

fn chars(text: &str) -> usize {
    text.encode_utf16().count()
}

/// A long text off the clipboard; `None` when the field takes it.
pub fn long_text(text: &str) -> Option<Attachment> {
    (chars(text) > FIELD_CHARS).then(|| pasted_text(text))
}

/// A pasted text by the name that tells the core how many lines it has. Line ends at its end are not lines.
fn pasted_text(text: &str) -> Attachment {
    let text = one_line_end(text);
    let name = format!("Pasted text · {} lines", lines(&text)).into();
    Attachment { name, content: Content::Text(text.into()) }
}

fn lines(text: &str) -> usize {
    let text = text.trim_end_matches('\n');
    if text.is_empty() { 0 } else { text.split('\n').count() }
}

/// An attachment's name as a person reads it: that of a pasted text is Coy's own.
pub fn label(name: &str, strings: &Strings) -> SharedString {
    let count = name.strip_prefix("Pasted text · ").and_then(|rest| rest.strip_suffix(" lines")).and_then(|count| count.parse().ok());
    match count {
        Some(count) => strings.t_with("Pasted text · {{count}} lines", &[("count", Arg::Int(count))]).into(),
        None => name.to_owned().into(),
    }
}

/// Reads a dropped or picked file. Slow: not for the thread that draws.
pub fn read(path: &Path) -> Result<Taken, Refusal> {
    let name: SharedString = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned().into();
    let extension = path.extension().and_then(|extension| extension.to_str()).unwrap_or_default().to_ascii_lowercase();
    let is_picture = ["png", "jpg", "jpeg", "gif", "webp", "bmp"].contains(&extension.as_str());
    let document = document_mime(&name);
    if path.is_dir() || (!is_picture && document.is_none()) {
        return Ok(Taken::Path(path.to_owned()));
    }
    let size = std::fs::metadata(path).map_err(|_| Refusal::Unreadable(name.clone()))?.len();
    match document {
        _ if size == 0 => return Err(Refusal::Empty(name)),
        Some(_) if size > DOCUMENTS_BYTES as u64 => return Err(Refusal::Document(name)),
        // A bitmap is several times its PNG.
        None if size > 8 * PICTURE_BYTES as u64 => return Err(Refusal::Picture(name)),
        _ => {}
    }
    let bytes = std::fs::read(path).map_err(|_| Refusal::Unreadable(name.clone()))?;
    Ok(Taken::Attached(match document {
        Some(mime) => Attachment { name, content: Content::Document { mime, bytes: bytes.into() } },
        None => picture(name, bytes)?,
    }))
}

/// Whether `new` fits beside what is there.
pub fn admit(held: &[Attachment], new: &Attachment) -> Result<(), Refusal> {
    let pictures = || held.iter().filter_map(|it| if let Content::Picture(picture) = &it.content { Some(picture.bytes.len()) } else { None });
    let documents = || held.iter().filter_map(|it| if let Content::Document { bytes, .. } = &it.content { Some(bytes.len()) } else { None });
    let texts = || held.iter().filter_map(|it| if let Content::Text(text) | Content::TextFile { text, .. } = &it.content { Some(chars(text)) } else { None });
    let (count, total, most, refusal) = match &new.content {
        Content::Picture(picture) => (pictures().count(), pictures().sum::<usize>() + picture.bytes.len(), PICTURES_BYTES, Refusal::Pictures),
        Content::Document { bytes, .. } => (documents().count(), documents().sum::<usize>() + bytes.len(), DOCUMENTS_BYTES, Refusal::Documents),
        Content::Text(text) | Content::TextFile { text, .. } => (texts().count(), texts().sum::<usize>() + chars(text), TEXTS_CHARS, Refusal::Texts),
    };
    match () {
        _ if count >= MOST => Err(Refusal::TooMany),
        _ if total > most => Err(refusal),
        _ => Ok(()),
    }
}

/// Why attachments that have come together cannot go with one prompt, if they cannot.
pub fn excess(held: &[Attachment]) -> Option<Refusal> {
    (0..held.len()).find_map(|at| admit(&held[..at], &held[at]).err())
}

/// What the composer sends.
#[derive(Clone, Debug, Default)]
pub struct Prompt {
    pub text: String,
    pub attachments: Vec<Attachment>,
    /// It came back, and something that was attached to it did not.
    pub lost: bool,
}

/// What the person is told of a prompt that came back without all that was attached to it.
pub const LOST: &str = "Some attachments could not be brought back. Attach them again.";

impl Prompt {
    /// Nothing is in it, and nothing is to be said of it.
    pub fn is_empty(&self) -> bool {
        self.text.trim().is_empty() && self.attachments.is_empty() && !self.lost
    }

    /// This prompt and, below it, `later`: what was typed and attached since it went.
    pub fn before(self, later: Prompt) -> Prompt {
        let texts = [self.text, later.text].into_iter().filter(|text| !text.trim().is_empty());
        let text = texts.collect::<Vec<_>>().join("\n");
        Prompt { text, attachments: self.attachments.into_iter().chain(later.attachments).collect(), lost: self.lost || later.lost }
    }

    /// The text as the core takes it, as Mixdog's composer writes it: a pasted text or a text file goes where its name stands, and
    /// since the core refuses a prompt without words, other attachments are named as well when there is no text. [`shown`] leaves
    /// the names out again.
    pub fn words(&self) -> String {
        let wordless = self.text.trim().is_empty();
        let names = self.attachments.iter().enumerate().filter_map(|(at, it)| match &it.content {
            Content::Text(text) => Some(format!("[Pasted text #{} +{} lines]", at + 1, lines(text))),
            Content::TextFile { .. } => Some(format!("[File #{}: {}]", at + 1, it.name)),
            Content::Picture(_) if wordless => Some(format!("[Image #{}]", at + 1)),
            Content::Document { .. } if wordless => Some(format!("[File #{}: {}]", at + 1, it.name)),
            _ => None,
        });
        let text = (!wordless || self.attachments.is_empty()).then(|| self.text.clone());
        text.into_iter().chain(names).collect::<Vec<_>>().join("\n")
    }

    /// The `prompt` of a `turn/start`, the text alone or its parts, and the tables among its options: `pastedImages` has the
    /// names of the pictures, which their parts refer to, and `pastedTexts` the texts that [`Prompt::words`] names.
    pub fn input(&self) -> (Value, serde_json::Map<String, Value>) {
        let mut parts = vec![json!({ "type": "text", "text": self.words() })];
        let (mut pictures, mut texts) = (serde_json::Map::new(), serde_json::Map::new());
        for (at, attachment) in self.attachments.iter().enumerate() {
            let (id, name) = (at + 1, attachment.name.as_ref());
            match &attachment.content {
                Content::Picture(picture) => {
                    let (mime, data) = (picture.format.mime_type(), STANDARD.encode(&picture.bytes));
                    parts.push(json!({ "type": "image", "mimeType": mime, "data": data, "filename": name, "pasteId": id }));
                    let entry = json!({ "id": id, "type": "image", "mediaType": mime, "filename": name, "sizeBytes": picture.bytes.len() });
                    pictures.insert(id.to_string(), entry);
                }
                Content::Document { mime, bytes } => {
                    parts.push(json!({ "type": "file", "mimeType": mime, "data": STANDARD.encode(bytes), "filename": name }));
                }
                Content::Text(text) => {
                    let entry = json!({ "id": id, "text": &**text, "filename": name, "mimeType": "text/plain", "source": "paste" });
                    texts.insert(id.to_string(), entry);
                }
                Content::TextFile { mime, text } => {
                    let entry = json!({ "id": id, "text": &**text, "filename": name, "mimeType": mime, "source": "file" });
                    texts.insert(id.to_string(), entry);
                }
            }
        }
        let prompt = if parts.len() == 1 { json!(self.words()) } else { json!(parts) };
        let tables = [("pastedImages", pictures), ("pastedTexts", texts)].into_iter().filter(|(_, table)| !table.is_empty());
        (prompt, tables.map(|(key, table)| (key.to_owned(), Value::Object(table))).collect())
    }
}

/// The text of a message with attachments as a person reads it: without the lines that name them, the core's own
/// (`[Image: image/png]`) and those of [`Prompt::words`].
pub fn shown(text: &str) -> String {
    let names = |line: &&str| ["[Image #", "[Image: ", "[File #", "[Pasted text #"].iter().any(|start| line.starts_with(start)) && line.ends_with(']');
    text.lines().filter(|line| !names(line)).collect::<Vec<_>>().join("\n").trim().to_owned()
}

/// The words of a prompt that comes back, when a name of [`Prompt::words`] stands in the middle of a line: Mixdog's composer writes it
/// where the text or the file was put in. A name that stayed would send the text once more. A file leaves its own name behind.
fn unnamed(text: &str, texts: &Value) -> String {
    let (mut words, mut rest) = (String::new(), text);
    while let Some(at) = rest.find('[') {
        words.push_str(&rest[..at]);
        rest = &rest[at..];
        let named = ["[Pasted text #", "[File #"].iter().find_map(|start| rest.strip_prefix(start)).and_then(|name| {
            let (name, after) = name.split_once(']').filter(|(name, _)| !name.contains('\n'))?;
            let id = name.split(|c: char| !c.is_ascii_digit()).next()?;
            Some((texts.get(id)?, after))
        });
        match named {
            Some((entry, after)) => {
                let file = if entry["source"] == "file" { entry["filename"].as_str().unwrap_or_default() } else { "" };
                words.push_str(file);
                rest = if file.is_empty() && words.ends_with(' ') { after.strip_prefix(' ').unwrap_or(after) } else { after };
            }
            None => {
                words.push('[');
                rest = &rest[1..];
            }
        }
    }
    words + rest
}

/// The prompt that the core hands back under `text` to the window that asks for it, its attachments with it.
pub fn returned(answer: &Value, text: &str) -> Prompt {
    let (text, (attachments, lost)) = (answer[text].as_str().unwrap_or_default(), handed_back(answer));
    let text = if attachments.is_empty() && !lost { text.to_owned() } else { unnamed(&shown(text), &answer["pastedTexts"]) };
    Prompt { text, attachments, lost }
}

/// The attachments of a prompt that the core hands back (`thread/undo`, `thread/rewind`, `turn/interrupt`, `thread/queue/delete`), in
/// the order they were sent, and whether any did not come: the core says so in a `notice` when it could not read one.
fn handed_back(answer: &Value) -> (Vec<Attachment>, bool) {
    let bytes = |value: &Value| value.as_str().and_then(|data| STANDARD.decode(data).ok());
    let name = |value: &Value| SharedString::from(value["filename"].as_str().unwrap_or("image").to_owned());
    let mut pictures: Vec<&Value> = answer["pastedImages"].as_object().into_iter().flat_map(|table| table.values()).collect();
    pictures.sort_by_key(|entry| (entry["order"].as_u64(), entry["id"].as_u64()));
    let pictures = pictures.into_iter().map(|entry| picture(name(entry), bytes(&entry["content"])?).ok());
    let documents = answer["content"].as_array().into_iter().flatten().filter(|part| part["type"] == "file").map(|part| {
        let mime = document_mime(part["filename"].as_str()?)?;
        Some(Attachment { name: name(part), content: Content::Document { mime, bytes: bytes(&part["data"])?.into() } })
    });
    let mut texts: Vec<&Value> = answer["pastedTexts"].as_object().into_iter().flat_map(|table| table.values()).collect();
    texts.sort_by_key(|entry| entry["id"].as_u64());
    let texts = texts.into_iter().map(|entry| {
        let text = entry["text"].as_str()?;
        if entry["source"] != "file" || !entry["filename"].is_string() {
            return Some(pasted_text(text));
        }
        let mime = entry["mimeType"].as_str().unwrap_or("text/plain").to_owned();
        Some(Attachment { name: name(entry), content: Content::TextFile { mime, text: text.into() } })
    });
    let all: Vec<Option<Attachment>> = pictures.chain(documents).chain(texts).collect();
    let lost = answer["notice"].is_string() || all.iter().any(Option::is_none);
    (all.into_iter().flatten().collect(), lost)
}

/// The picture of a `data:` URL.
pub fn from_data_url(url: &str) -> Option<Arc<Image>> {
    let bytes = STANDARD.decode(url.strip_prefix("data:")?.split_once(";base64,")?.1).ok()?;
    Some(Arc::new(Image::from_bytes(picture_format(&bytes)?, bytes)))
}

/// The small copies of the pictures in the transcripts, which the core makes: `None` while one is asked for or when there is
/// none.
#[derive(Default)]
pub struct Thumbnails {
    core: Option<Core>,
    held: HashMap<String, Option<Arc<Image>>>,
}

impl Global for Thumbnails {}

impl Thumbnails {
    /// The core to ask from now on. What an earlier one did not answer is asked anew.
    pub fn set_core(core: Option<Core>, cx: &mut App) {
        let thumbnails = cx.default_global::<Thumbnails>();
        thumbnails.core = core;
        thumbnails.held.retain(|_, picture| picture.is_some());
    }

    /// The small copy of a stored picture. The first look asks for it, and its answer draws the windows anew.
    pub fn get(reference: &str, cx: &mut App) -> Option<Arc<Image>> {
        let thumbnails = cx.default_global::<Thumbnails>();
        if let Some(picture) = thumbnails.held.get(reference) {
            return picture.clone();
        }
        let core = thumbnails.core.clone()?;
        let reference = reference.to_owned();
        thumbnails.held.insert(reference.clone(), None);
        let asked = core.spawn(Core::thumbnail(core.client.clone(), reference.clone()));
        cx.spawn(async move |cx| {
            if let Some(Some(picture)) = asked.await {
                cx.update(|cx| {
                    cx.default_global::<Thumbnails>().held.insert(reference, Some(picture));
                    cx.refresh_windows();
                });
            }
        })
        .detach();
        None
    }
}

/// Whether the system shows a file of this name and does not run it: a session may hold a script that was attached as text.
pub fn only_shown(path: &Path) -> bool {
    let extension = path.extension().and_then(|extension| extension.to_str()).unwrap_or_default().to_ascii_lowercase();
    let shown = ["png", "jpg", "jpeg", "gif", "webp", "bmp", "txt", "md", "log", "csv", "json"];
    shown.contains(&extension.as_str()) || document_mime(&format!("a.{extension}")).is_some()
}

/// Paths that are too many for the field, a line each.
pub fn lines_of(paths: &[PathBuf]) -> String {
    paths.iter().map(|path| path.display().to_string()).collect::<Vec<_>>().join("\n")
}

/// A path as it is written into a prompt: in quotes when it has a space.
pub fn written(path: &Path) -> String {
    let path = path.display().to_string();
    if path.contains(char::is_whitespace) { format!("\"{path}\"") } else { path }
}

#[cfg(test)]
mod tests {
    use coy_i18n::{Locale, Strings};

    use super::*;

    const PNG: &[u8] = &[0x89, b'P', b'N', b'G', 13, 10, 26, 10];

    fn of_size(name: &'static str, size: usize) -> Attachment {
        let mut bytes = PNG.to_vec();
        bytes.resize(size, 0);
        picture(name.into(), bytes).unwrap()
    }

    fn bitmap() -> Vec<u8> {
        let mut bytes = Vec::new();
        image::RgbImage::from_pixel(3, 2, image::Rgb([200, 10, 10])).write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Bmp).unwrap();
        bytes
    }

    #[test]
    fn a_file_is_attached_when_a_model_reads_it_whole_and_goes_as_its_path_otherwise() {
        let folder = tempfile::tempdir().unwrap();
        let file = |name: &str, bytes: &[u8]| {
            let path = folder.path().join(name);
            std::fs::write(&path, bytes).unwrap();
            read(&path)
        };
        let format = |taken: Result<Taken, Refusal>| match taken.unwrap() {
            Taken::Attached(Attachment { content: Content::Picture(picture), .. }) => picture.format,
            other => panic!("{other:?}"),
        };
        assert_eq!(format(file("shot.png", PNG)), ImageFormat::Png);
        assert_eq!(format(file("named wrong.png", &[0xFF, 0xD8, 0xFF, 0xE0])), ImageFormat::Jpeg, "the bytes tell");
        assert_eq!(format(file("old.bmp", &bitmap())), ImageFormat::Png, "a bitmap becomes a PNG");
        assert!(matches!(file("a.pdf", b"%PDF-1.7"), Ok(Taken::Attached(Attachment { content: Content::Document { mime: "application/pdf", .. }, .. }))));
        assert!(matches!(file("main.rs", b"fn main() {}"), Ok(Taken::Path(_))));
        assert!(matches!(read(folder.path()), Ok(Taken::Path(_))), "a folder");
        assert!(matches!(file("empty.png", b""), Err(Refusal::Empty(_))));
        assert!(matches!(file("text.png", b"not a picture"), Err(Refusal::Picture(_))));
        assert!(matches!(read(&folder.path().join("gone.png")), Err(Refusal::Unreadable(_))));
    }

    #[test]
    fn the_cores_limits_are_told_before_the_prompt_goes() {
        let mut large = PNG.to_vec();
        large.resize(PICTURE_BYTES + 1, 0);
        assert_eq!(picture("large".into(), large).unwrap_err(), Refusal::Picture("large".into()));
        let one = of_size("one", 1000);
        assert_eq!(admit(&vec![one.clone(); MOST - 1], &one), Ok(()));
        assert_eq!(admit(&vec![one.clone(); MOST], &one), Err(Refusal::TooMany));
        assert_eq!(admit(&[of_size("a", PICTURE_BYTES)], &of_size("b", PICTURE_BYTES)), Err(Refusal::Pictures));
        let document = Attachment { name: "a.pdf".into(), content: Content::Document { mime: "application/pdf", bytes: vec![0; 1000].into() } };
        assert_eq!(admit(&vec![one; MOST], &document), Ok(()), "documents are counted on their own");
    }

    #[test]
    fn a_prompt_goes_as_its_parts_and_comes_back_as_it_was() {
        let alone = Prompt { text: "hi".into(), attachments: Vec::new(), lost: false };
        assert_eq!(alone.input(), (json!("hi"), Default::default()));
        let document = Attachment { name: "a.pdf".into(), content: Content::Document { mime: "application/pdf", bytes: b"%PDF"[..].into() } };
        let prompt = Prompt { text: " ".into(), attachments: vec![document, of_size("shot.png", 9)], lost: false };
        assert!(!prompt.is_empty());
        let (parts, tables) = prompt.input();
        assert_eq!(parts[0], json!({ "type": "text", "text": "[File #1: a.pdf]\n[Image #2]" }), "the core takes no prompt without words");
        assert_eq!((&parts[2]["pasteId"], &tables["pastedImages"]["2"]["filename"]), (&json!(2), &json!("shot.png")));
        assert_eq!(shown("look at this\n[Image: image/png]"), "look at this");
        assert_eq!(shown(&prompt.words()), "");

        let picture = |order: u64, name: &str| json!({ "content": STANDARD.encode(PNG), "filename": name, "order": order });
        let table = json!({ "1": picture(1, "second.png"), "2": picture(0, "first.png") });
        let back = returned(&json!({ "restoreText": "a\n[Image: image/png]", "pastedImages": table, "content": [parts[1]] }), "restoreText");
        assert_eq!(back.text, "a");
        assert_eq!(back.attachments.iter().map(|it| it.name.as_ref()).collect::<Vec<_>>(), ["first.png", "second.png", "a.pdf"]);
        let plain = returned(&json!({ "restoreText": "[Image #1]", "pastedImages": null }), "restoreText");
        assert_eq!((plain.text.as_str(), plain.attachments.len()), ("[Image #1]", 0), "what a person typed stays");
        let url = format!("data:image/png;base64,{}", STANDARD.encode(PNG));
        assert_eq!(from_data_url(&url).map(|picture| picture.format), Some(ImageFormat::Png));
    }

    #[test]
    fn a_prompt_that_comes_back_stands_above_what_was_typed_since() {
        let prompt = |text: &str, attachments: Vec<Attachment>| Prompt { text: text.into(), attachments, lost: false };
        let merged = prompt("first", vec![of_size("a.png", 9)]).before(prompt("second\n", vec![of_size("b.png", 9)]));
        assert_eq!(merged.text, "first\nsecond\n");
        assert_eq!(merged.attachments.iter().map(|it| it.name.as_ref()).collect::<Vec<_>>(), ["a.png", "b.png"]);
        assert_eq!(prompt("first", Vec::new()).before(prompt(" \n", Vec::new())).text, "first");
        assert_eq!(prompt("", Vec::new()).before(prompt("second", Vec::new())).text, "second");

        let full = vec![of_size("a", 9); MOST];
        assert_eq!(excess(&full), None);
        let both = prompt("", full.clone()).before(prompt("", full)).attachments;
        assert_eq!((both.len(), excess(&both)), (2 * MOST, Some(Refusal::TooMany)), "nothing is dropped, and it is said");
    }

    #[test]
    fn a_long_text_goes_beside_the_prompt_and_comes_back() {
        assert!(long_text(&"가".repeat(FIELD_CHARS)).is_none(), "the field takes it");
        assert_eq!(one_line_end("a\r\nb\rc\n"), "a\nb\nc\n");
        let log = "a line of a log\r\n".repeat(100);
        let pasted = long_text(&log).unwrap();
        assert_eq!(pasted.name, "Pasted text · 100 lines");
        assert_eq!(label(&pasted.name, &Strings::new(Locale::Ko)), "붙여넣은 텍스트 · 100줄");
        assert_eq!(label("Pasted text · of mine", &Strings::new(Locale::Ko)), "Pasted text · of mine");

        let prompt = Prompt { text: "why?".into(), attachments: vec![pasted.clone()], lost: false };
        let (words, tables) = prompt.input();
        assert_eq!(words, json!("why?\n[Pasted text #1 +100 lines]"));
        let sent = &tables["pastedTexts"]["1"];
        assert_eq!((sent["text"].as_str(), &sent["source"]), (Some("a line of a log\n".repeat(100).as_str()), &json!("paste")));
        let back = returned(&json!({ "restoreText": words, "pastedTexts": tables["pastedTexts"] }), "restoreText");
        assert_eq!((back.text.as_str(), back.attachments[0].name.clone()), ("why?", pasted.name.clone()));

        let mixed = Prompt { text: String::new(), attachments: vec![of_size("shot.png", 9), pasted.clone()], lost: false };
        assert_eq!(mixed.input().0[0]["text"], "[Image #1]\n[Pasted text #2 +100 lines]");
        let large = long_text(&"x".repeat(TEXTS_CHARS)).unwrap();
        assert_eq!((admit(&[], &large), admit(&[pasted], &large)), (Ok(()), Err(Refusal::Texts)));
    }

    /// What the core answered an undo of a message with that Mixdog's composer had attached a file of 18 bytes to.
    fn with_a_file(words: &str) -> Value {
        let file = json!({ "id": 1, "text": "The number is 42.\n", "sizeBytes": 18, "filename": "notes.md", "mimeType": "text/markdown", "source": "file" });
        json!({ "text": words, "pastedTexts": { "1": file } })
    }

    #[test]
    fn a_text_file_comes_back_as_a_file_however_short_it_is() {
        let back = returned(&with_a_file("Read \n[File #1: notes.md]\n and tell me the number."), "text");
        assert_eq!((back.text.as_str(), back.attachments.len()), ("Read \n and tell me the number.", 1));
        assert_eq!(back.attachments[0].name.as_ref(), "notes.md");
        let (words, tables) = back.input();
        assert_eq!(words, json!("Read \n and tell me the number.\n[File #1: notes.md]"));
        let file = &tables["pastedTexts"]["1"];
        assert_eq!((&file["text"], &file["source"], &file["filename"]), (&json!("The number is 42.\n"), &json!("file"), &json!("notes.md")));

        // A prompt that still waited in the queue has the name among its words. One that stayed there would go as the file once more.
        let queued = returned(&with_a_file("Read [File #1: notes.md] and [File #2: other.md]."), "text");
        assert_eq!((queued.text.as_str(), queued.attachments.len()), ("Read notes.md and [File #2: other.md].", 1));
        let short = json!({ "text": "[Pasted text #1 +1 lines]", "pastedTexts": { "1": { "id": 1, "text": "a line", "source": "paste" } } });
        assert_eq!(returned(&short, "text").attachments[0].name.as_ref(), "Pasted text · 1 lines");
        let inline = json!({ "text": "Why [Pasted text #1 +1 lines] here [1]?", "pastedTexts": short["pastedTexts"] });
        assert_eq!(returned(&inline, "text").text, "Why here [1]?");
    }

    #[test]
    fn an_attachment_that_does_not_come_back_is_told() {
        let whole = with_a_file("Compare them.\n\n[File #1: notes.md]\n[Image: image/png]");
        assert!(!returned(&whole, "text").lost);
        let mut answer = whole.clone();
        answer["notice"] = json!("1 attachment was no longer available and dropped.");
        let back = returned(&answer, "text");
        assert_eq!((back.text.as_str(), back.attachments.len(), back.lost), ("Compare them.", 1, true));
        assert!(Prompt::default().before(back).lost, "also under what was typed since");

        let alone = returned(&json!({ "text": "[Image: image/png]", "notice": answer["notice"] }), "text");
        assert_eq!((alone.text.as_str(), alone.is_empty()), ("", false), "nothing is left of it but the word that it is gone");
        // One that the core has and this window cannot read.
        let odd = json!({ "text": "a", "pastedImages": { "1": { "id": 1, "content": STANDARD.encode("no picture") } } });
        assert!(returned(&odd, "text").lost);
        assert_ne!(Strings::new(Locale::Ko).t(LOST), LOST);
    }

    #[test]
    fn every_refusal_is_in_the_catalogs() {
        let (ko, name) = (Strings::new(Locale::Ko), SharedString::from("a"));
        let named = [Refusal::Empty, Refusal::Unreadable, Refusal::Picture, Refusal::Document].map(|refusal| refusal(name.clone()));
        for refusal in named.into_iter().chain([Refusal::Pictures, Refusal::Documents, Refusal::Texts, Refusal::TooMany]) {
            assert_ne!(refusal.text(&ko), refusal.text(&Strings::new(Locale::En)));
        }
    }

    #[test]
    fn what_the_system_would_run_is_not_opened() {
        for name in ["shot.PNG", "a.pdf", "table.xlsx", "Pasted text · 20 lines.txt"] {
            assert!(only_shown(Path::new(name)), "{name}");
        }
        for name in ["run.bat", "a.js", "a.desktop", "a.sh", "a.html", "a.txt.exe", "noextension", ""] {
            assert!(!only_shown(Path::new(name)), "{name}");
        }
    }

    #[test]
    fn a_path_with_a_space_is_in_quotes() {
        assert_eq!(written(Path::new("/a/b.txt")), "/a/b.txt");
        assert_eq!(written(Path::new("/a b/c.txt")), "\"/a b/c.txt\"");
        let paths = |count| lines_of(&vec!["/a b/a file of many.txt".into(); count]);
        assert!(long_text(&paths(10)).is_none(), "they go into the field");
        assert_eq!(long_text(&paths(300)).unwrap().name, "Pasted text · 300 lines");
    }
}
