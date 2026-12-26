//! The files that a page wants (`<input type=file>`). The person picks them in the system's own dialog, and the page gets those and no other: they
//! are brought to where the engine can read them (`picked.rs`), and only then does the page hear of them.

use std::path::PathBuf;

use coy_page_link::{Files, LONGEST_LINE, ToEngine};
use gpui_kit::*;

use super::picked::{Bringing, Brought, NotBrought, bring};
use super::{Line, PageDocument, folders};
use crate::strings::t;
use crate::workbench::document::DocumentEvent;

/// The kinds of files that a page asks for, by the endings that can be one, and every file as the other choice.
fn kinds(endings: &[String], every: SharedString) -> Vec<PathPromptKind> {
    let is_ending = |ending: &&String| !ending.is_empty() && ending.chars().all(|letter| letter.is_alphanumeric() || "-_+.".contains(letter));
    let endings: Vec<SharedString> = endings.iter().filter(is_ending).map(|ending| ending.clone().into()).collect();
    if endings.is_empty() {
        return Vec::new();
    }
    let mut name = endings.iter().take(4).map(|ending| ending.to_uppercase()).collect::<Vec<_>>().join(", ");
    if endings.len() > 4 {
        name.push('…');
    }
    vec![PathPromptKind { name: name.into(), extensions: endings }, PathPromptKind { name: every, extensions: Vec::new() }]
}

/// What was picked for a page and is not there yet. Dropped, it stops.
pub(super) struct Coming {
    id: u64,
    _files: Bringing,
    _task: Task<()>,
}

impl PageDocument {
    /// Lets the person pick files in the system's own dialog. It stands beside the window, which goes on, and so does the page.
    pub(super) fn pick_files(&mut self, files: Files, window: &mut Window, cx: &mut Context<Self>) {
        let id = files.id;
        // The dialog cannot be closed from here. One that was forgotten has to go before there is another.
        if self.dialog_is_open || self.bringing.is_some() || !self.is_theirs(window) {
            return self.say(ToEngine::Leave { id });
        }
        let options = PathPromptOptions { files: !files.folder, directories: files.folder, multiple: files.multiple, prompt: None };
        let picked = cx.prompt_for_paths_of(options, kinds(&files.kinds, t(cx, "All files")));
        (self.picking, self.dialog_is_open) = (Some(id), true);
        cx.spawn(async move |this, cx| {
            let paths = match picked.await {
                Ok(Ok(paths)) => paths.unwrap_or_default(),
                Ok(Err(error)) => {
                    log::warn!("no files can be picked: {error:#}");
                    Vec::new()
                }
                // The window has gone, and the dialog with it.
                Err(_) => Vec::new(),
            };
            let _ = this.update(cx, |this, cx| this.picked(id, paths, cx));
        })
        .detach();
    }

    fn picked(&mut self, id: u64, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        self.dialog_is_open = false;
        // The page that wanted them has gone.
        if self.picking != Some(id) {
            return;
        }
        if paths.is_empty() {
            return self.gets(id, None, cx);
        }
        let folders = self.link.as_ref().and_then(|link| folders(link.engine));
        let begun = folders.ok_or_else(|| std::io::Error::other("nobody knows Coy's folder")).and_then(|folders| bring(folders.picked(), paths));
        let (files, told) = match begun {
            Ok(begun) => begun,
            Err(error) => return self.brought(id, Err(NotBrought::Failed(error)), cx),
        };
        let task = cx.spawn(async move |this, cx| {
            let brought = told.await.unwrap_or(Err(NotBrought::Left));
            let _ = this.update(cx, |this, cx| this.brought(id, brought, cx));
        });
        self.bringing = Some(Coming { id, _files: files, _task: task });
        // Its tab shows that something is on its way.
        cx.emit(DocumentEvent::Changed);
    }

    fn brought(&mut self, id: u64, brought: Result<Brought, NotBrought>, cx: &mut Context<Self>) {
        let files = match brought {
            Ok(files) => files,
            Err(why) => {
                match why {
                    NotBrought::Full => self.tell(Line::DiskFull, cx),
                    NotBrought::Left => {}
                    NotBrought::Failed(error) => log::warn!("what was picked for a page could not be brought to it: {error}"),
                }
                return self.gets(id, None, cx);
            }
        };
        if let Some(name) = files.unread.clone() {
            self.tell(Line::Unread(name.into()), cx);
        }
        self.gets(id, Some(files), cx);
    }

    /// The page hears of its files, or that there are none.
    fn gets(&mut self, id: u64, files: Option<Brought>, cx: &mut Context<Self>) {
        self.bringing = None;
        cx.emit(DocumentEvent::Changed);
        if self.picking.take_if(|picking| *picking == id).is_none() {
            return;
        }
        self.hand.acts();
        let paths = files.iter().flat_map(|files| &files.paths).filter_map(|path| path.to_str().map(str::to_owned)).collect::<Vec<_>>();
        // Thousands of files that were picked one by one. A folder is one, however much is in it.
        let is_short = paths.iter().map(|path| path.len() + 16).sum::<usize>() < LONGEST_LINE;
        if !is_short {
            log::warn!("a page gets none of {} files, for their names are more than its link takes", paths.len());
        }
        if paths.is_empty() || !is_short {
            return self.say(ToEngine::Leave { id });
        }
        self.brought.extend(files);
        self.say(ToEngine::Picked { id, paths });
    }

    /// The page does not want its files any more, or is no more.
    pub(super) fn forget_picking(&mut self, id: Option<u64>) {
        self.picking.take_if(|picking| id.is_none_or(|id| *picking == id));
        self.bringing.take_if(|coming| id.is_none_or(|id| coming.id == id));
    }
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

    use super::*;

    #[test]
    fn the_kinds_of_files_are_endings_and_every_file_is_there_too() {
        let kinds = |endings: &[&str]| kinds(&endings.iter().map(|&ending| ending.to_owned()).collect::<Vec<_>>(), "All".into());
        assert!(kinds(&[]).is_empty());
        assert!(kinds(&["*", "a;b", "", "[a]"]).is_empty());
        let some = kinds(&["png", "tar.gz", "*"]);
        assert_eq!((some[0].name.as_ref(), some[0].extensions.len()), ("PNG, TAR.GZ", 2));
        assert_eq!((some[1].name.as_ref(), some[1].extensions.len()), ("All", 0));
        assert_eq!(kinds(&["a", "b", "c", "d", "e"])[0].name.as_ref(), "A, B, C, D…");
    }
}
