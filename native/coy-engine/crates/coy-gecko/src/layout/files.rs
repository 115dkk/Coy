//! The layout proxy answers locally. Only a trusted navigation names an HTML file.
use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use url::Url;

const ORIGIN: &str = "http://document.coy/";
const HEADER: usize = 64 * 1024;
const LIMIT: u64 = 64 * 1024 * 1024;

#[derive(Default)]
pub(crate) struct Documents(Mutex<HashMap<String, PathBuf>>);

impl Documents {
    // A blank page may get its HTML through document.write, with pictures but no source file.
    pub(super) fn blank(&self, key: &str) -> io::Result<()> {
        self.0.lock().map_err(|_| io::ErrorKind::Other)?.insert(key.to_owned(), PathBuf::new());
        Ok(())
    }

    pub(crate) fn register(&self, key: &str, file: &str) -> io::Result<String> {
        let bad = io::ErrorKind::InvalidInput;
        if key.len() != 64 || !key.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(bad.into());
        }
        let rest = local(file).filter(|s| !s.contains('\\') && !s.bytes().any(|b| b.is_ascii_control())).ok_or(bad)?;
        let url = Url::parse(&format!("{ORIGIN}{rest}")).map_err(|_| bad)?;
        let path = path_of(url.as_str()).ok_or(bad)?;
        self.0.lock().map_err(|_| io::ErrorKind::Other)?.insert(key.to_owned(), path);
        Ok(url.into())
    }

    pub(crate) fn remove(&self, key: &str) {
        if let Ok(mut files) = self.0.lock() {
            files.remove(key);
        }
    }

    pub(crate) fn serve(&self, mut reader: BufReader<TcpStream>, mut line: Vec<u8>) -> io::Result<()> {
        while !line.ends_with(b"\r\n\r\n") {
            if line.len() >= HEADER || !line.ends_with(b"\r\n") || reader.by_ref().take((HEADER - line.len()) as u64).read_until(b'\n', &mut line)? == 0 {
                return Ok(());
            }
        }
        let stream = reader.get_mut();
        let (status, mime, bytes) = match self.answer(&line) {
            Some((mime, bytes)) => ("200 OK", mime, bytes),
            None => ("403 Forbidden", "text/plain", Vec::new()),
        };
        write!(stream, "HTTP/1.1 {status}\r\nContent-Type: {mime}\r\nContent-Length: {}\r\n", bytes.len())?;
        stream.write_all(b"Cache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n")?;
        stream.write_all(&bytes)
    }

    fn answer(&self, head: &[u8]) -> Option<(&'static str, Vec<u8>)> {
        let (key, target) = request(head)?;
        let path = path_of(target)?;
        let source = self.0.lock().ok()?.get(key)?.clone();
        let document = source == path;
        let bytes = read_file(&path, source.parent())?;
        let (mime, body) = if document {
            ("text/html; charset=utf-8", rewrite(text(&bytes)?).into_bytes())
        } else if let Some(mime) = media(&bytes) {
            (mime, bytes)
        } else if path.extension()?.eq_ignore_ascii_case("css") {
            let sheet = text(&bytes)?;
            if sheet.trim_start_matches(['\u{feff}', ' ', '\t', '\r', '\n']).starts_with('<') {
                return None;
            }
            ("text/css; charset=utf-8", css(sheet).into_bytes())
        } else {
            return None;
        };
        (body.len() as u64 <= LIMIT).then_some((mime, body))
    }
}

fn request(head: &[u8]) -> Option<(&str, &str)> {
    let mut headers = [httparse::EMPTY_HEADER; 256];
    let mut req = httparse::Request::new(&mut headers);
    if head.len() > HEADER || !head.ends_with(b"\r\n\r\n") || head.split_inclusive(|&b| b == b'\n').any(|s| !s.ends_with(b"\r\n")) {
        return None;
    }
    if req.parse(head).ok()? != httparse::Status::Complete(head.len()) || req.version != Some(1) || req.method != Some("GET") {
        return None;
    }
    let target = req.path?;
    if !target.starts_with(ORIGIN) || target.contains(['#', '\\']) {
        return None;
    }
    let mut host = None;
    let mut key = None;
    for header in req.headers {
        match header.name.to_ascii_lowercase().as_str() {
            "host" if host.is_none() => host = Some(header.value),
            "x-coy-document" if key.is_none() => key = Some(std::str::from_utf8(header.value).ok()?),
            "host" | "x-coy-document" | "upgrade" | "range" | "if-range" | "transfer-encoding" | "content-length" | "expect" => return None,
            "connection" | "proxy-connection" => {
                if !header.value.eq_ignore_ascii_case(b"keep-alive") && !header.value.eq_ignore_ascii_case(b"close") {
                    return None;
                }
            }
            name if name.starts_with("sec-websocket-") => return None,
            _ => {}
        }
    }
    host?.eq_ignore_ascii_case(b"document.coy").then_some((key?, target))
}

// Never treat an authority, even localhost, as a file name. Leave the path escaped until the last step.
fn local(value: &str) -> Option<&str> {
    if !value.get(..6)?.eq_ignore_ascii_case("file:/") {
        return None;
    }
    let rest = &value[6..];
    let rest = rest.strip_prefix("//").unwrap_or(rest);
    (!rest.starts_with(['/', '\\'])).then_some(rest)
}

fn path_of(target: &str) -> Option<PathBuf> {
    let rest = target.strip_prefix(ORIGIN)?;
    let name = rest.split(['?', '#']).next()?;
    if name.starts_with('/') || name.ends_with('/') || name.contains('\\') || name.bytes().any(|b| b.is_ascii_control()) {
        return None;
    }
    for (i, _) in name.match_indices('%') {
        let hex = name.get(i + 1..i + 3)?;
        if !hex.bytes().all(|b| b.is_ascii_hexdigit()) || matches!(u8::from_str_radix(hex, 16).ok()?, 0 | b'/' | b'\\') {
            return None;
        }
    }
    let url = Url::parse(&format!("file:///{name}")).ok()?;
    if url.host().is_some() || url.path().starts_with("//") || (cfg!(windows) && !url.path()[1..].contains('/')) {
        return None;
    }
    let path = url.to_file_path().ok()?;
    path.is_absolute().then_some(path)
}

#[cfg(windows)]
fn local_path(path: &Path, trusted: Option<&Path>, remaining: u8) -> Option<()> {
    use std::path::{Component, Prefix};

    // Check parents first, before asking Windows for anything through a link to a share.
    let mut prefix = PathBuf::new();
    let mut parts = path.components();
    while let Some(part) = parts.next() {
        prefix.push(part);
        match part {
            Component::Prefix(drive) if matches!(drive.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)) => continue,
            Component::RootDir | Component::CurDir | Component::ParentDir => continue,
            Component::Normal(name) if !name.as_encoded_bytes().contains(&b':') => {}
            _ => return None,
        }
        if trusted.is_some_and(|folder| folder.starts_with(&prefix)) {
            continue;
        }
        // On Windows is_symlink tests IsReparseTagNameSurrogate. Cloud placeholders are not links.
        if fs::symlink_metadata(&prefix).ok()?.is_symlink() {
            let target = fs::read_link(&prefix).ok()?;
            let target = prefix.parent()?.join(target);
            return local_path(&target.join(parts.as_path()), trusted, remaining.checked_sub(1)?);
        }
    }
    Some(())
}

fn read_file(path: &Path, _trusted: Option<&Path>) -> Option<Vec<u8>> {
    #[cfg(windows)]
    local_path(path, _trusted, 32)?;
    if !fs::metadata(path).ok()?.is_file() {
        return None;
    }
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // A FIFO substituted between the check and open must not block a worker.
        options.custom_flags(libc::O_NONBLOCK | libc::O_NOCTTY);
    }
    let file = options.open(path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() > LIMIT {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(LIMIT + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= LIMIT).then_some(bytes)
}

fn text(bytes: &[u8]) -> Option<&str> {
    let s = std::str::from_utf8(bytes).ok()?;
    (!s.bytes().any(|b| b.is_ascii_control() && !b.is_ascii_whitespace())).then_some(s)
}

fn media(bytes: &[u8]) -> Option<&'static str> {
    Some(match bytes {
        [0x89, b'P', b'N', b'G', 13, 10, 26, 10, ..] => "image/png",
        [0xff, 0xd8, 0xff, ..] => "image/jpeg",
        [b'G', b'I', b'F', b'8', b'7' | b'9', b'a', ..] => "image/gif",
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => "image/webp",
        [0, 1, 0, 0, ..] | [b't', b'r', b'u', b'e', 0, 1..=255, ..] => "font/ttf",
        [b'O', b'T', b'T', b'O', ..] => "font/otf",
        [b't', b't', b'c', b'f', ..] => "font/collection",
        [b'w', b'O', b'F', b'F', ..] => "font/woff",
        [b'w', b'O', b'F', b'2', ..] => "font/woff2",
        _ if svg(bytes) => "image/svg+xml",
        _ => return None,
    })
}

fn svg(bytes: &[u8]) -> bool {
    let Ok(s) = std::str::from_utf8(bytes) else { return false };
    let mut s = s.trim_start_matches('\u{feff}').trim_start();
    loop {
        let end = if s.starts_with("<?xml ") {
            "?>"
        } else if s.starts_with("<!--") {
            "-->"
        } else if s.starts_with("<!DOCTYPE svg") {
            ">"
        } else {
            return s.strip_prefix("<svg").is_some_and(|rest| rest.starts_with([' ', '\t', '\r', '\n', '/', '>']));
        };
        let Some((_, rest)) = s.split_once(end) else { return false };
        s = rest.trim_start();
    }
}

// Copy the source verbatim between replacements. Offsets are always at ASCII delimiters.
struct Output<'a> {
    input: &'a str,
    copied: usize,
    out: String,
}

impl<'a> Output<'a> {
    fn new(input: &'a str) -> Self {
        Self { input, copied: 0, out: String::new() }
    }

    fn address(&mut self, i: usize, end: usize) {
        if let Some(rest) = local(&self.input[i..end]) {
            self.out.push_str(&self.input[self.copied..i]);
            self.out.push_str(ORIGIN);
            self.copied = end - rest.len();
        }
    }

    fn finish(mut self) -> String {
        self.out.push_str(&self.input[self.copied..]);
        self.out
    }

    fn stylesheet(&mut self, mut i: usize, end: usize) {
        let b = &self.input.as_bytes()[..end];
        while i < end {
            match b[i] {
                b'/' if b.get(i + 1) == Some(&b'*') => {
                    let Some(n) = self.input[i + 2..end].find("*/") else { break };
                    i += n + 4;
                }
                q @ (b'\'' | b'"') => {
                    i += 1;
                    while i < end && b[i] != q {
                        i += if b[i] == b'\\' { 2 } else { 1 };
                    }
                    i += 1;
                }
                b'u' | b'U'
                    if b[i..].get(..4).is_some_and(|s| s.eq_ignore_ascii_case(b"url("))
                        && (i == 0 || !(b[i - 1].is_ascii_alphanumeric() || matches!(b[i - 1], b'_' | b'-'))) =>
                {
                    i = space(b, i + 4);
                    let start = i + usize::from(matches!(b.get(i), Some(b'\'' | b'"')));
                    self.address(start, end);
                }
                _ => i += 1,
            }
        }
    }

    fn attribute(&mut self, name: &str, start: usize, end: usize) {
        let b = &self.input.as_bytes()[..end];
        let mut i = space(b, start);
        if name.eq_ignore_ascii_case("src") || name.eq_ignore_ascii_case("href") {
            self.address(i, end);
        } else if name.eq_ignore_ascii_case("style") {
            self.stylesheet(i, end);
        } else if name.eq_ignore_ascii_case("srcset") {
            while i < end {
                if b[i] == b',' {
                    i = space(b, i + 1);
                    continue;
                }
                self.address(i, end);
                // A data URL can itself contain commas. Skip its whole URL token first.
                while i < end && !b[i].is_ascii_whitespace() {
                    i += 1;
                }
                if b[i - 1] != b',' {
                    while i < end && b[i] != b',' {
                        i += 1;
                    }
                }
                i = space(b, i);
            }
        }
    }
}

fn space(b: &[u8], mut i: usize) -> usize {
    while i < b.len() && b[i].is_ascii_whitespace() {
        i += 1;
    }
    i
}

fn css(sheet: &str) -> String {
    let mut out = Output::new(sheet);
    out.stylesheet(0, sheet.len());
    out.finish()
}

pub(super) fn rewrite(html: &str) -> String {
    let mut out = Output::new(html);
    let b = html.as_bytes();
    let mut i = 0;
    while let Some(n) = html[i..].find('<') {
        i += n + 1;
        if html[i..].starts_with("!--") {
            let Some(n) = html[i + 3..].find("-->") else { break };
            i += n + 6;
            continue;
        }
        if !b.get(i).is_some_and(u8::is_ascii_alphabetic) {
            continue;
        }
        let start = i;
        while i < b.len() && !b[i].is_ascii_whitespace() && !matches!(b[i], b'/' | b'>') {
            i += 1;
        }
        let tag = &html[start..i];
        while i < b.len() && b[i] != b'>' {
            if b[i].is_ascii_whitespace() || matches!(b[i], b'/' | b'=') {
                i += 1;
                continue;
            }
            let start = i;
            while i < b.len() && !b[i].is_ascii_whitespace() && !matches!(b[i], b'=' | b'/' | b'>') {
                i += 1;
            }
            let name = &html[start..i];
            i = space(b, i);
            if b.get(i) != Some(&b'=') {
                continue;
            }
            i = space(b, i + 1);
            if let Some(quote @ (b'\'' | b'"')) = b.get(i).copied() {
                i += 1;
                let Some(n) = html[i..].find(quote as char) else { return out.finish() };
                out.attribute(name, i, i + n);
                i += n + 1;
            } else {
                let start = i;
                while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'>' {
                    i += 1;
                }
                out.attribute(name, start, i);
            }
        }
        if i == b.len() {
            break;
        }
        i += 1;
        if ["script", "style", "textarea", "title", "xmp", "iframe"].iter().any(|name| tag.eq_ignore_ascii_case(name)) {
            let end = html[i..]
                .match_indices("</")
                .map(|(n, _)| i + n)
                .find(|&at| {
                    let after = at + 2 + tag.len();
                    b.get(at + 2..after).is_some_and(|s| s.eq_ignore_ascii_case(tag.as_bytes()))
                        && b.get(after).is_some_and(|c| c.is_ascii_whitespace() || matches!(c, b'>' | b'/'))
                })
                .unwrap_or(b.len());
            if tag.eq_ignore_ascii_case("style") {
                out.stylesheet(i, end);
            }
            i = end;
        }
    }
    out.finish()
}

pub(super) fn restore(text: &str) -> String {
    text.replace(ORIGIN, "file:///").replace(r"http:\/\/document.coy\/", r"file:\/\/\/")
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    fn get(target: &str, key: &str) -> String {
        format!("GET {target} HTTP/1.1\r\nHost: document.coy\r\nX-Coy-Document: {key}\r\n\r\n")
    }

    #[test]
    fn the_proxy_accepts_one_local_get_and_one_key() {
        let good = get("http://document.coy/C:/a%20b.html?q=1", KEY);
        assert_eq!(request(good.as_bytes()), Some((KEY, "http://document.coy/C:/a%20b.html?q=1")));
        for bad in ["CONNECT localhost:443", "GET http://127.0.0.1/", "GET http://document.coy@localhost/", "GET /", "GET ws://document.coy/"] {
            assert!(request(good.replace("GET http://document.coy/C:/a%20b.html?q=1", bad).as_bytes()).is_none());
        }
        for extra in [
            "Range: bytes=0-",
            "Upgrade: websocket",
            "Sec-WebSocket-Key: k",
            "Connection: upgrade",
            "Host: document.coy",
            "X-Coy-Document: k",
            "Transfer-Encoding: chunked",
            "Content-Length: 1",
            "bad header",
        ] {
            assert!(request(good.replace("\r\n\r\n", &format!("\r\n{extra}\r\n\r\n")).as_bytes()).is_none(), "{extra}");
        }
        for bad in [good.replace("Host: document.coy", "Host: localhost"), good.replace("X-Coy-Document", "X-Other"), good.replace("\r\n", "\n")] {
            assert!(request(bad.as_bytes()).is_none());
        }
    }

    #[test]
    fn file_names_are_decoded_only_when_opened() {
        let docs = Documents::default();
        let file = "file:///C:/a%2520b%23c.html?q=%25#part";
        let url = docs.register(KEY, file).unwrap();
        assert_eq!(url, "http://document.coy/C:/a%2520b%23c.html?q=%25#part");
        assert!(path_of(&url).unwrap().ends_with("a%20b#c.html"));
        assert_eq!(restore(&url), file);
        assert_eq!(restore(r#"["url(\"http://document.coy/a%25\")","http:\/\/document.coy\/b%20c"]"#), r#"["url(\"file:///a%25\")","file:\/\/\/b%20c"]"#);
        for bad in ["file://localhost/a", "file://server/share", "file:////server/share", "file:///C:/%00", "file:///C:/%5c", "file:///C:/%2F", "file:///C:/%x"]
        {
            assert!(docs.register(KEY, bad).is_err(), "{bad}");
        }
        assert!(docs.register("short", file).is_err());
    }

    #[test]
    fn only_html_and_css_addresses_change() {
        let html = r#"<IMG SRC = 'file:///a%20b' srcset="data:image/png,xyz 1x, file:///c 2x, file:///d 3x">
<a href=file:///C:/a?x=1#x style="background:URL( 'file:///p' )">한글</a>
<style>@font-face{src:url(file:///f)} a{background:url("file:///g")}</style>"#;
        assert_eq!(rewrite(html), html.replace("file:///", ORIGIN));
        let unchanged = r#"file:///a url(file:///b) <!-- <img src=file:///c> -->
<script>const s = '<img src="file:///x">';</script><textarea><img src=file:///y></textarea>
<p title="src=file:///q" data-src=file:///z><img src="file://server/a">
<style>/* url(file:///comment) */ a{content:'url(file:///text)'}</style>"#;
        assert_eq!(rewrite(unchanged), unchanged);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn links_to_pictures_work_but_links_to_devices_do_not() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let picture = dir.path().join("picture");
        let device = dir.path().join("device");
        fs::write(dir.path().join("original"), b"GIF89a").unwrap();
        symlink("original", &picture).unwrap();
        symlink("/dev/null", &device).unwrap();
        assert_eq!(read_file(&picture, None).unwrap(), b"GIF89a");
        assert!(read_file(&device, None).is_none());
    }

    #[cfg(windows)]
    #[test]
    fn local_links_work_but_shares_and_alternate_streams_do_not() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("picture");
        fs::write(&file, b"GIF89a").unwrap();
        assert!(local_path(Path::new(r"\\host\share\p"), None, 32).is_none());
        assert!(local_path(Path::new(r"\\?\UNC\host\share\p"), None, 32).is_none());
        assert!(local_path(&dir.path().join("picture:other"), Some(dir.path()), 32).is_none());
        let link = dir.path().join("link");
        // Making a symlink needs developer mode or a privilege on Windows.
        if std::os::windows::fs::symlink_file(&file, &link).is_ok() {
            assert_eq!(read_file(&link, Some(dir.path())).unwrap(), b"GIF89a");
        }
    }

    #[test]
    fn media_needs_a_signature() {
        for (bytes, mime) in [
            (&b"\x89PNG\r\n\x1a\n"[..], "image/png"),
            (b"\xff\xd8\xff", "image/jpeg"),
            (b"GIF89a", "image/gif"),
            (b"RIFF1234WEBP", "image/webp"),
            (b"<?xml version='1.0'?>\n<!--x--><svg/>", "image/svg+xml"),
            (b"\0\x01\0\0", "font/ttf"),
            (b"OTTO", "font/otf"),
            (b"ttcf", "font/collection"),
            (b"wOFF", "font/woff"),
            (b"wOF2", "font/woff2"),
        ] {
            assert_eq!(media(bytes), Some(mime));
        }
        for bad in ["<html><svg/>", "<svgx>", "true", "RIFF1234WAVE", "secret"] {
            assert_eq!(media(bad.as_bytes()), None);
        }
    }

    #[test]
    fn replacing_and_removing_a_document_affects_only_its_container() {
        let docs = Documents::default();
        let other = "a".repeat(64);
        let mut nonce = [0u8; 8];
        getrandom::fill(&mut nonce).unwrap();
        let dir = std::env::temp_dir().join(format!("coy-doc-{}", u64::from_ne_bytes(nonce)));
        fs::create_dir(&dir).unwrap();
        let file = |name: &str, bytes: &[u8]| {
            let path = dir.join(name);
            fs::write(&path, bytes).unwrap();
            Url::from_file_path(path).unwrap().to_string()
        };
        let first = file("a #%.html", b"<img src=file:///pic>");
        let second = file("b.html", b"<p>two");
        let a = docs.register(KEY, &first).unwrap();
        let b = docs.register(&other, &second).unwrap();
        let load = |url: &str, key: &str| docs.answer(get(url, key).as_bytes());
        assert_eq!(load(&a, KEY).unwrap().1, b"<img src=http://document.coy/pic>");
        assert!(load(&b, KEY).is_none());
        docs.register(KEY, &second).unwrap();
        assert!(load(&a, KEY).is_none());
        let asset = |name: &str, data: &[u8]| file(name, data).replacen("file:///", ORIGIN, 1);
        let picture = asset("p.dat", b"GIF87a");
        assert_eq!(load(&picture, KEY).unwrap().0, "image/gif");
        assert!(load(&asset("not.png", b"plain text"), KEY).is_none());
        assert!(load(&asset("bad.css", b"\0binary"), KEY).is_none());
        assert_eq!(load(&asset("font.CSS", b"src:url(file:///f)"), KEY).unwrap().1, b"src:url(http://document.coy/f)");
        assert!(read_file(&dir, None).is_none());
        #[cfg(target_os = "linux")]
        assert!(read_file(Path::new("/dev/null"), None).is_none());
        docs.remove(KEY);
        assert!(load(&picture, KEY).is_none());
        assert!(load(&b, KEY).is_none());
        assert_eq!(load(&b, &other).unwrap().1, b"<p>two");
        fs::remove_dir_all(&dir).unwrap();
    }
}
