//! Compare components in the computer's spelling. Android's Path would see a drive as a relative path.

use coy_presentation::file_links::{self, PictureFormat};

use super::{Connection, Place, SeenFailure, SeenFile, SeenKind, Stat};
use SeenFailure::Outside;

fn drive(path: &str) -> bool {
    matches!(path.as_bytes(), [letter, b':', b'/', ..] if letter.is_ascii_alphabetic())
}

fn absolute(path: &str) -> bool {
    path.starts_with('/') || drive(path)
}

/// The rest of `path`, which has slashes, where it lies in the folder `root`.
pub(in crate::connection) fn inside<'a>(root: &str, path: &'a str) -> Option<&'a str> {
    let root = root.replace('\\', "/");
    if !absolute(&root) || root.starts_with("//") != path.starts_with("//") {
        return None;
    }
    let windows = drive(&root) || root.starts_with("//");
    let mut rest = path;
    for part in root.trim_end_matches('/').split('/') {
        let (name, after) = rest.split_once('/').unwrap_or((rest, ""));
        if part != name && !(windows && part.to_lowercase() == name.to_lowercase()) {
            return None;
        }
        rest = after;
    }
    Some(rest)
}

/// Git and an agent may name a file from the root of a repository, and the project be a folder in it: `packages/app/a.md` in
/// `/repo/packages/app` is `a.md`.
pub(super) fn below_repository<'a>(root: &str, rel: &'a str) -> Option<&'a str> {
    let slashed = root.replace('\\', "/");
    let ends = slashed.trim_end_matches('/');
    let lengths = rel.match_indices('/').map(|(at, _)| at);
    let same = |at: usize| {
        let (head, windows) = (&rel[..at], drive(ends) || ends.starts_with("//"));
        let before = ends.len().checked_sub(at).filter(|before| ends.is_char_boundary(*before) && ends[..*before].ends_with('/'));
        before.is_some_and(|before| ends[before..] == *head || windows && ends[before..].to_lowercase() == head.to_lowercase())
    };
    lengths.rev().find(|at| same(*at)).map(|at| &rel[at + 1..])
}

fn relative(path: &str) -> Result<String, SeenFailure> {
    let mut parts = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => (),
            ".." => {
                parts.pop().ok_or(Outside)?;
            }
            _ if part.contains([':', '\0']) => return Err(Outside),
            _ => parts.push(part),
        }
    }
    if parts.is_empty() {
        return Err(SeenFailure::NotAFile);
    }
    Ok(parts.join("/"))
}

impl Connection {
    pub(super) async fn locate(&self, place: &Place, path: &str) -> Result<(String, String), SeenFailure> {
        let uri = path.strip_prefix("file://");
        let path = uri.map_or_else(|| path.to_owned(), file_links::unescaped).replace('\\', "/");
        let path = if uri.is_some() && path.starts_with("localhost/") { &path["localhost".len()..] } else { &path };
        let path = path.strip_prefix('/').filter(|path| drive(path)).unwrap_or(path);
        if uri.is_some() && !absolute(path) {
            return Err(Outside);
        }
        let folder = place.project(&self.inner).await?;
        if !absolute(path) {
            return Ok((folder.ok_or(Outside)?, relative(path)?));
        }
        if let Some(root) = folder
            && let Some(rel) = inside(&root, path)
        {
            return Ok((root, relative(rel)?));
        }
        let (root, rel) = self
            .projects()
            .await?
            .into_iter()
            .filter_map(|p| inside(&p.path, path).map(|rel| (p.path, rel)))
            .min_by_key(|(_, rel)| rel.len())
            .ok_or(Outside)?;
        Ok((root, relative(rel)?))
    }
}

fn kind(name: &str) -> SeenKind {
    if file_links::has_pages(name) {
        return SeenKind::Document;
    }
    // Android has no drawing of an icon file.
    if file_links::is_picture(name) && file_links::picture_format(name) != Some(PictureFormat::Ico) {
        return SeenKind::Picture;
    }
    let ending = name.rsplit_once('.').map_or(String::new(), |(_, part)| part.to_ascii_lowercase());
    match ending.as_str() {
        "md" | "markdown" | "mdx" | "mdc" => SeenKind::Markdown,
        "ico" | "zip" | "gz" | "7z" | "tar" | "exe" | "dll" | "bin" | "mp3" | "mp4" | "wav" | "mov" => SeenKind::Other,
        _ => SeenKind::Text,
    }
}

pub(super) fn file(root: String, rel: String, stat: Stat) -> SeenFile {
    let sep = if root.contains('\\') { '\\' } else { '/' };
    let base = root.trim_end_matches(['/', '\\']);
    let path = format!("{base}{sep}{}", rel.replace('/', &sep.to_string()));
    let (parent, name) = path.rsplit_once(sep).expect("a separator before the relative path");
    let folder = if rel.contains('/') { parent.to_owned() } else { root.clone() };
    let changed = Some(stat.mtime_ms as i64);
    SeenFile { kind: kind(name), name: name.to_owned(), path, folder, root, rel, size: stat.size, changed }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_is_a_prefix_of_whole_components_only() {
        assert_eq!(inside(r"C:\Users\김\", "c:/users/김/Doc.MD"), Some("Doc.MD"));
        assert_eq!(inside(r"\\HOST\share", "//host/SHARE/a"), Some("a"));
        assert_eq!(inside("/home/me", "/home/Me/a"), None);
        assert_eq!(inside("/home/me", "/home/men/a"), None);
        assert_eq!(inside("/", "/a"), Some("a"));
        assert_eq!(inside("/", "//host/share"), None);
        assert_eq!(below_repository("/repo/packages/app", "packages/app/src/a.md"), Some("src/a.md"));
        assert_eq!(below_repository(r"C:\repo\App\", "app/a.md"), Some("a.md"));
        for (root, rel) in [("/repo/app", "ap/a.md"), ("/repo/my-app", "app/a.md"), ("/repo/app", "app.md"), ("/repo/앱", "b/a.md")] {
            assert_eq!(below_repository(root, rel), None, "{root} {rel}");
        }
        assert_eq!(relative("a/./b/../c"), Ok("a/c".into()));
        for path in ["..", "a/../../c", "a/D:/c", "../inside/a"] {
            assert_eq!(relative(path), Err(Outside));
        }
    }
}
