//! A `turn/start` prompt and its option tables. The desktop lends the composer contents; the phone lends one
//! bounded file at a time. Only the display name, never the path used to open a file, belongs in a part.

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Map, Value, json};

/// Per kind, not per prompt (core's `boundary/validate/prompt.rs`).
pub const MOST: usize = 8;
/// 16 million base64 characters for one picture, 30 million for all, including each one's padding.
pub const PICTURE_BYTES: usize = 12_000_000;
const PICTURES_BASE64: usize = 30_000_000;
/// A desktop bitmap can be several times its PNG before conversion.
pub const BITMAP_BYTES: usize = 8 * PICTURE_BYTES;
/// The composer stays within 28 million base64 characters for one document as for all.
pub const DOCUMENTS_BYTES: usize = 20 * 1024 * 1024;
/// Pasted texts and text files together, in UTF-16 units.
pub const TEXTS_CHARS: usize = 850_000;
/// Core's `prompt_submission` counts UTF-8 bytes after it expands text references.
const PROMPT_BYTES: usize = 1024 * 1024;

pub fn chars(text: &str) -> usize {
    text.encode_utf16().count()
}

pub fn lines(text: &str) -> usize {
    let text = text.trim_end_matches('\n');
    if text.is_empty() { 0 } else { text.split('\n').count() }
}

/// The formats every provider takes, by their first bytes: a name may say anything.
pub fn picture_mime(bytes: &[u8]) -> Option<&'static str> {
    match bytes {
        [0x89, b'P', b'N', b'G', ..] => Some("image/png"),
        [0xFF, 0xD8, 0xFF, ..] => Some("image/jpeg"),
        [b'G', b'I', b'F', b'8', ..] => Some("image/gif"),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some("image/webp"),
        _ => None,
    }
}

fn extension(path: &Path) -> String {
    path.extension().and_then(|extension| extension.to_str()).unwrap_or_default().to_ascii_lowercase()
}

pub fn picture_path(path: &Path) -> bool {
    matches!(extension(path).as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp")
}

/// The documents that the core reads for the model.
pub fn document_mime(name: &str) -> Option<&'static str> {
    Some(match extension(Path::new(name)).as_str() {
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

#[derive(Clone, Copy)]
pub struct Part<'a> {
    pub name: &'a str,
    pub content: Content<'a>,
}

#[derive(Clone, Copy)]
pub enum Content<'a> {
    Picture { mime: &'a str, bytes: &'a [u8] },
    Document { mime: &'a str, bytes: &'a [u8] },
    Text(&'a str),
    TextFile { mime: &'a str, text: &'a str },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Excess {
    Pictures,
    Documents,
    Texts,
    TooMany,
}

#[derive(Default)]
struct Total {
    count: usize,
    size: usize,
}

impl Total {
    fn add(&mut self, size: usize, limit: usize, excess: Excess) -> Result<(), Excess> {
        if self.count >= MOST {
            return Err(Excess::TooMany);
        }
        if size > limit - self.size {
            return Err(excess);
        }
        self.count += 1;
        self.size += size;
        Ok(())
    }
}

#[derive(Default)]
struct Totals {
    pictures: Total,
    documents: Total,
    texts: Total,
}

impl Totals {
    fn add(&mut self, content: Content<'_>) -> Result<(), Excess> {
        match content {
            Content::Picture { bytes, .. } if bytes.len() > PICTURE_BYTES => Err(Excess::Pictures),
            Content::Picture { bytes, .. } => self.pictures.add(bytes.len().div_ceil(3) * 4, PICTURES_BASE64, Excess::Pictures),
            Content::Document { bytes, .. } => self.documents.add(bytes.len(), DOCUMENTS_BYTES, Excess::Documents),
            Content::Text(text) | Content::TextFile { text, .. } => self.texts.add(chars(text), TEXTS_CHARS, Excess::Texts),
        }
    }
}

/// The first limit crossed, including when two drafts are joined.
pub fn admit<'a>(parts: impl IntoIterator<Item = Part<'a>>) -> Result<(), Excess> {
    let mut totals = Totals::default();
    parts.into_iter().try_for_each(|part| totals.add(part.content))
}

/// Text references stand where the core will expand them. Other parts need names only without typed words.
fn append_name(words: &mut String, wordless: bool, id: usize, part: Part<'_>) {
    let name = match part.content {
        Content::Text(text) => format!("[Pasted text #{id} +{} lines]", lines(text)),
        Content::TextFile { .. } => format!("[File #{id}: {}]", part.name),
        Content::Picture { .. } if wordless => format!("[Image #{id}]"),
        Content::Document { .. } if wordless => format!("[File #{id}: {}]", part.name),
        _ => return,
    };
    if wordless && id == 1 {
        words.clear();
    } else {
        words.push('\n');
    }
    words.push_str(&name);
}

pub fn words<'a>(text: &str, parts: impl IntoIterator<Item = Part<'a>>) -> String {
    let wordless = text.trim().is_empty();
    let mut words = text.to_owned();
    for (at, part) in parts.into_iter().enumerate() {
        append_name(&mut words, wordless, at + 1, part);
    }
    words
}

/// The text of a message as a person reads it, without the core's or the composer's attachment labels.
pub fn shown(text: &str) -> String {
    let names = |line: &&str| ["[Image #", "[Image: ", "[File #", "[Pasted text #"].iter().any(|start| line.starts_with(start)) && line.ends_with(']');
    text.lines().filter(|line| !names(line)).collect::<Vec<_>>().join("\n").trim().to_owned()
}

/// Remove inline tokens only for texts that came back, or the next submission would attach them twice.
/// A file leaves its name in the sentence, as in the desktop composer.
pub fn returned_text(text: &str, texts: &Value) -> String {
    let shown = shown(text);
    let (mut words, mut rest) = (String::new(), shown.as_str());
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

pub type Input = (Value, Map<String, Value>);

struct Builder {
    words: String,
    wordless: bool,
    parts: Vec<Value>,
    pictures: Map<String, Value>,
    texts: Map<String, Value>,
}

impl Builder {
    fn new(text: &str) -> Self {
        Self { words: text.to_owned(), wordless: text.trim().is_empty(), parts: Vec::new(), pictures: Map::new(), texts: Map::new() }
    }

    fn push(&mut self, id: usize, part: Part<'_>) {
        append_name(&mut self.words, self.wordless, id, part);
        let name = part.name;
        match part.content {
            Content::Picture { mime, bytes } => {
                let mut image = json!({ "type": "image", "mimeType": mime, "filename": name, "pasteId": id });
                image["data"] = Value::String(STANDARD.encode(bytes));
                self.parts.push(image);
                let entry = json!({ "id": id, "type": "image", "mediaType": mime, "filename": name, "sizeBytes": bytes.len() });
                self.pictures.insert(id.to_string(), entry);
            }
            Content::Document { mime, bytes } => {
                let mut file = json!({ "type": "file", "mimeType": mime, "filename": name });
                file["data"] = Value::String(STANDARD.encode(bytes));
                self.parts.push(file);
            }
            Content::Text(text) => {
                let entry = json!({ "id": id, "text": text, "filename": name, "mimeType": "text/plain", "source": "paste" });
                self.texts.insert(id.to_string(), entry);
            }
            Content::TextFile { mime, text } => {
                let entry = json!({ "id": id, "text": text, "filename": name, "mimeType": mime, "source": "file" });
                self.texts.insert(id.to_string(), entry);
            }
        }
    }

    fn finish(mut self) -> Input {
        let prompt = if self.parts.is_empty() {
            Value::String(self.words)
        } else {
            self.parts.insert(0, json!({ "type": "text", "text": self.words }));
            Value::Array(self.parts)
        };
        let tables = [("pastedImages", self.pictures), ("pastedTexts", self.texts)].into_iter().filter(|(_, table)| !table.is_empty());
        (prompt, tables.map(|(key, table)| (key.to_owned(), Value::Object(table))).collect())
    }
}

pub fn input<'a>(text: &str, parts: impl IntoIterator<Item = Part<'a>>) -> Input {
    let mut builder = Builder::new(text);
    for (at, part) in parts.into_iter().enumerate() {
        builder.push(at + 1, part);
    }
    builder.finish()
}

/// A phone picker has copied the file to an app-private path. Its display name and MIME come from the picker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PromptFile {
    pub path: String,
    pub name: String,
    pub mime: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileRefusal {
    Missing,
    Unreadable,
    TooLarge,
    TooMany,
    Unsupported,
    Invalid,
}

fn io_refusal(error: io::Error) -> FileRefusal {
    if error.kind() == io::ErrorKind::NotFound { FileRefusal::Missing } else { FileRefusal::Unreadable }
}

/// Bound the read itself, even if a file grows after the size check.
pub fn read_bounded(path: &Path, limit: usize) -> Result<Vec<u8>, FileRefusal> {
    let metadata = path.metadata().map_err(io_refusal)?;
    if !metadata.is_file() {
        return Err(FileRefusal::Unreadable);
    }
    if metadata.len() > limit as u64 {
        return Err(FileRefusal::TooLarge);
    }
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    File::open(path).map_err(io_refusal)?.take((limit as u64).saturating_add(1)).read_to_end(&mut bytes).map_err(io_refusal)?;
    match bytes.len() {
        0 => Err(FileRefusal::Invalid),
        size if size > limit => Err(FileRefusal::TooLarge),
        _ => Ok(bytes),
    }
}

/// Unlike the desktop, the phone cannot give the agent a local path or convert an unsupported image.
enum Kind {
    Picture,
    Pdf,
    Text(String),
}

impl PromptFile {
    fn kind(&self) -> Result<Kind, FileRefusal> {
        if self.name.trim().is_empty() || self.name.contains(['/', '\\']) || self.name.contains(char::is_control) {
            return Err(FileRefusal::Invalid);
        }
        let mime = self.mime.split(';').next().unwrap_or_default().trim().to_ascii_lowercase();
        let ext = extension(Path::new(&self.name));
        if matches!(ext.as_str(), "heic" | "heif" | "avif" | "bmp" | "tiff" | "tif" | "svg") {
            return Err(FileRefusal::Unsupported);
        }
        match mime.as_str() {
            "image/png" | "image/jpeg" | "image/jpg" | "image/webp" | "image/gif" => Ok(Kind::Picture),
            "application/pdf" => Ok(Kind::Pdf),
            "application/json" | "application/xml" => Ok(Kind::Text(mime)),
            _ if mime
                .strip_prefix("text/")
                .is_some_and(|subtype| !subtype.is_empty() && subtype.bytes().all(|b| b.is_ascii_alphanumeric() || b".-_+".contains(&b))) =>
            {
                Ok(Kind::Text(mime))
            }
            "" | "application/octet-stream" => match ext.as_str() {
                "png" | "jpg" | "jpeg" | "webp" | "gif" => Ok(Kind::Picture),
                "pdf" => Ok(Kind::Pdf),
                "txt" | "log" => Ok(Kind::Text("text/plain".into())),
                "md" | "markdown" => Ok(Kind::Text("text/markdown".into())),
                "csv" => Ok(Kind::Text("text/csv".into())),
                "json" => Ok(Kind::Text("application/json".into())),
                "xml" => Ok(Kind::Text("application/xml".into())),
                _ => Err(FileRefusal::Unsupported),
            },
            _ => Err(FileRefusal::Unsupported),
        }
    }
}

impl Kind {
    fn content<'a>(&'a self, bytes: &'a [u8]) -> Result<Content<'a>, FileRefusal> {
        Ok(match self {
            Kind::Picture => Content::Picture { mime: picture_mime(bytes).ok_or(FileRefusal::Invalid)?, bytes },
            Kind::Pdf if bytes.starts_with(b"%PDF-") => Content::Document { mime: "application/pdf", bytes },
            Kind::Pdf => return Err(FileRefusal::Invalid),
            Kind::Text(mime) => {
                let text = std::str::from_utf8(bytes).ok().filter(|text| !text.contains('\0')).ok_or(FileRefusal::Invalid)?;
                Content::TextFile { mime, text }
            }
        })
    }
}

/// Whether a file that came back can be attached again on the phone, before counting the others in the field.
pub fn can_send(name: &str, mime: &str, bytes: &[u8]) -> bool {
    let file = PromptFile { name: name.into(), mime: mime.into(), path: String::new() };
    let Ok(kind) = file.kind() else { return false };
    let Ok(content) = kind.content(bytes) else { return false };
    (!matches!(kind, Kind::Text(_)) || bytes.len() <= PROMPT_BYTES) && Totals::default().add(content).is_ok()
}

/// Synchronous: call off the UI thread. A refusal discards the whole submission, naming the item that failed.
pub fn read_files(files: &[PromptFile], text: &str) -> Result<Input, (String, FileRefusal)> {
    let mut builder = Builder::new(text);
    let mut totals = Totals::default();
    let mut expanded = if builder.wordless { 0 } else { text.len() };
    for (at, file) in files.iter().enumerate() {
        let named = |why| (file.name.clone(), why);
        let kind = file.kind().map_err(named)?;
        let (count, limit) = match kind {
            Kind::Picture => (totals.pictures.count, PICTURE_BYTES.min((PICTURES_BASE64 - totals.pictures.size) / 4 * 3)),
            Kind::Pdf => (totals.documents.count, DOCUMENTS_BYTES - totals.documents.size),
            Kind::Text(_) => (totals.texts.count, PROMPT_BYTES.saturating_sub(expanded)),
        };
        if count >= MOST {
            return Err(named(FileRefusal::TooMany));
        }
        let bytes = read_bounded(Path::new(&file.path), limit).map_err(named)?;
        let content = kind.content(&bytes).map_err(named)?;
        totals.add(content).map_err(|excess| named(if excess == Excess::TooMany { FileRefusal::TooMany } else { FileRefusal::TooLarge }))?;
        let previous = builder.words.len();
        builder.push(at + 1, Part { name: &file.name, content });
        expanded += match content {
            Content::TextFile { .. } => bytes.len() + usize::from(at != 0 || !builder.wordless),
            _ => builder.words.len().saturating_sub(if at == 0 && builder.wordless { 0 } else { previous }),
        };
        if expanded > PROMPT_BYTES || chars(&builder.words) > 1_000_000 {
            return Err(named(FileRefusal::TooLarge));
        }
    }
    Ok(builder.finish())
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";
    const PDF: &[u8] = b"%PDF-1.7";

    fn picture(bytes: &[u8]) -> Part<'_> {
        Part { name: "shot.png", content: Content::Picture { mime: "image/png", bytes } }
    }

    fn document(bytes: &[u8]) -> Part<'_> {
        Part { name: "a.pdf", content: Content::Document { mime: "application/pdf", bytes } }
    }

    #[test]
    fn parts_share_their_numbers_with_the_names_and_tables() {
        assert_eq!(input("hi", []), (json!("hi"), Map::new()));
        let paste = Part { name: "Pasted text · 2 lines", content: Content::Text("one\ntwo\n\n") };
        let file = Part { name: "notes.md", content: Content::TextFile { mime: "text/markdown", text: "42" } };
        let parts = [document(PDF), picture(PNG), paste, file];
        let (prompt, tables) = input(" ", parts);
        assert_eq!(
            prompt,
            json!([
                { "type": "text", "text": "[File #1: a.pdf]\n[Image #2]\n[Pasted text #3 +2 lines]\n[File #4: notes.md]" },
                { "type": "file", "mimeType": "application/pdf", "data": STANDARD.encode(PDF), "filename": "a.pdf" },
                { "type": "image", "mimeType": "image/png", "data": STANDARD.encode(PNG), "filename": "shot.png", "pasteId": 2 }
            ])
        );
        assert_eq!(
            tables["pastedImages"],
            json!({ "2": { "id": 2, "type": "image", "mediaType": "image/png", "filename": "shot.png", "sizeBytes": PNG.len() } })
        );
        assert_eq!(
            tables["pastedTexts"],
            json!({
                "3": { "id": 3, "text": "one\ntwo\n\n", "filename": paste.name, "mimeType": "text/plain", "source": "paste" },
                "4": { "id": 4, "text": "42", "filename": file.name, "mimeType": "text/markdown", "source": "file" }
            })
        );
        assert_eq!(words("why?", parts), "why?\n[Pasted text #3 +2 lines]\n[File #4: notes.md]");
        assert_eq!(shown("look at this\n[Image: image/png]"), "look at this");
        assert_eq!(shown(&words(" ", parts)), "");
        let (text, tables) = input("why?", [file]);
        assert_eq!(text, "why?\n[File #1: notes.md]");
        assert!(!tables.contains_key("pastedImages"));
    }

    #[test]
    fn limits_apply_per_kind_in_the_units_core_counts() {
        let pictures = [picture(PNG); MOST];
        assert_eq!(admit(pictures), Ok(()));
        assert_eq!(admit(pictures.into_iter().chain([picture(PNG)])), Err(Excess::TooMany));
        assert_eq!(admit(pictures.into_iter().chain([document(PDF); MOST])), Ok(()));
        let bytes = vec![0; DOCUMENTS_BYTES];
        assert_eq!(admit([document(&bytes)]), Ok(()));
        assert_eq!(admit([document(&bytes), document(PDF)]), Err(Excess::Documents));
        let image = |size| picture(&bytes[..size]);
        assert_eq!(admit([image(PICTURE_BYTES + 1)]), Err(Excess::Pictures));
        assert_eq!(admit([image(PICTURE_BYTES), image(10_500_000)]), Ok(()));
        assert_eq!(admit([image(PICTURE_BYTES - 1), image(10_500_001)]), Err(Excess::Pictures), "each has padding");
        let text = "😀".repeat(TEXTS_CHARS / 2);
        let paste = Part { name: "paste", content: Content::Text(&text) };
        let file = Part { name: "a.txt", content: Content::TextFile { mime: "text/plain", text: "!" } };
        assert_eq!(admit([paste]), Ok(()));
        assert_eq!(admit([paste, file]), Err(Excess::Texts));
    }

    #[test]
    fn the_bytes_identify_supported_images_and_the_extension_identifies_desktop_documents() {
        assert_eq!(picture_mime(PNG), Some("image/png"));
        assert_eq!(picture_mime(b"\xff\xd8\xff\xe0"), Some("image/jpeg"));
        assert_eq!(picture_mime(b"GIF89a"), Some("image/gif"));
        assert_eq!(picture_mime(b"RIFF....WEBP"), Some("image/webp"));
        assert_eq!(picture_mime(b"....ftypheic"), None);
        assert_eq!(document_mime("a.PDF"), Some("application/pdf"));
        assert_eq!(document_mime("a.xlsm"), Some("application/vnd.ms-excel.sheet.macroEnabled.12"));
        assert_eq!(document_mime("a.txt"), None);
    }

    struct Folder(std::path::PathBuf);

    impl Folder {
        fn new() -> Self {
            let id = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
            let path = std::env::temp_dir().join(format!("coy-prompt-{}-{id}", std::process::id()));
            std::fs::create_dir(&path).unwrap();
            Self(path)
        }

        fn file(&self, name: &str, mime: &str, bytes: &[u8]) -> PromptFile {
            let path = self.0.join(format!("private-{name}"));
            std::fs::write(&path, bytes).unwrap();
            PromptFile { path: path.to_str().unwrap().into(), name: name.into(), mime: mime.into() }
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn phone_files_go_as_the_same_parts_without_private_paths() {
        let folder = Folder::new();
        let files = [
            folder.file("a.pdf", "application/pdf", PDF),
            folder.file("notes.md", "text/markdown; charset=utf-8", b"42"),
            folder.file("shot.png", "application/octet-stream", PNG),
        ];
        let file = Part { name: "notes.md", content: Content::TextFile { mime: "text/markdown", text: "42" } };
        assert_eq!(read_files(&files, "").unwrap(), input("", [document(PDF), file, picture(PNG)]));
        assert_eq!(read_files(&files[1..2], "why?").unwrap(), input("why?", [file]));
        assert_eq!(read_files(&[], "hi").unwrap(), input("hi", []));
    }

    #[test]
    fn the_first_refused_file_is_named_and_no_partial_prompt_goes() {
        let folder = Folder::new();
        let first = folder.file("notes.txt", "text/plain", b"one");
        let refused = |file: PromptFile, why| {
            let name = file.name.clone();
            assert_eq!(read_files(&[first.clone(), file], "read"), Err((name, why)));
        };
        let missing = folder.file("gone.txt", "", b"gone");
        std::fs::remove_file(&missing.path).unwrap();
        refused(missing, FileRefusal::Missing);
        refused(PromptFile { path: folder.0.to_str().unwrap().into(), ..first.clone() }, FileRefusal::Unreadable);
        refused(folder.file("a.HEIC", "image/heic", b"....ftypheic"), FileRefusal::Unsupported);
        refused(folder.file("a.docx", "", b"PK"), FileRefusal::Unsupported);
        refused(folder.file("empty.png", "image/png", b""), FileRefusal::Invalid);
        refused(folder.file("bad.png", "image/png", b"not a picture"), FileRefusal::Invalid);
        refused(folder.file("bad.pdf", "application/pdf", b"not a PDF"), FileRefusal::Invalid);
        refused(folder.file("bad.txt", "text/plain", b"\xff"), FileRefusal::Invalid);
        refused(folder.file("binary.txt", "text/plain", b"abc\0def"), FileRefusal::Invalid);
        refused(PromptFile { name: first.path.clone(), ..first.clone() }, FileRefusal::Invalid);
        let large = folder.file("large.pdf", "application/pdf", PDF);
        File::options().write(true).open(&large.path).unwrap().set_len(DOCUMENTS_BYTES as u64 + 1).unwrap();
        refused(large, FileRefusal::TooLarge);
        let mut many = vec![first; MOST];
        many.push(folder.file("last.md", "", b"last"));
        assert_eq!(read_files(&many, ""), Err(("last.md".into(), FileRefusal::TooMany)));
        let wide = folder.file("wide.txt", "", "가".repeat(PROMPT_BYTES / 3).as_bytes());
        assert_eq!(read_files(&[wide], "hi"), Err(("wide.txt".into(), FileRefusal::TooLarge)));
    }
}
