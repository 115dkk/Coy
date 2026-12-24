//! The files that a page wants (`<input type=file>`). The person picks them in the system's own dialog, and the page gets those and no other.

use std::path::PathBuf;

use coy_page_link::{Files, ToEngine};
use gpui_kit::*;

use super::PageDocument;
use crate::strings::t;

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

impl PageDocument {
    /// Lets the person pick files in the system's own dialog. It stands beside the window, which goes on, and so does the page.
    pub(super) fn pick_files(&mut self, files: Files, window: &mut Window, cx: &mut Context<Self>) {
        let id = files.id;
        // The dialog cannot be closed from here. One that was forgotten has to go before there is another.
        if self.dialog_is_open || !self.is_theirs(window) {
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
            let _ = this.update(cx, |this, _| this.picked(id, paths));
        })
        .detach();
    }

    fn picked(&mut self, id: u64, paths: Vec<PathBuf>) {
        self.dialog_is_open = false;
        // The page that wanted them has gone.
        if self.picking.take_if(|picking| *picking == id).is_none() {
            return;
        }
        let paths: Vec<String> = paths.into_iter().filter_map(|path| path.into_os_string().into_string().ok()).collect();
        self.hand.acts();
        self.say(if paths.is_empty() { ToEngine::Leave { id } } else { ToEngine::Picked { id, paths } });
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
