//! A file as a document. This is the frame's stand-in: the text, read-only, with its line numbers. It shows how a document is written:
//! it holds the watch while it is shown, reads anew when the watch or the frame says so, and drops an answer that is late.

use std::sync::Arc;

use gpui_kit::component::{Icon, IconName, h_flex};
use gpui_kit::*;

use super::document::{AnyDocument, Document, DocumentEvent, DocumentKey, Spot};
use super::folder::{FilePath, Folder};
use super::fs::{Content, Disk, Trouble};
use super::{side, watch};
use crate::connection::Core;
use crate::fonts::CodeText;
use crate::strings::t;
use crate::theme::AppTheme;

pub fn open(folder: &Folder, path: FilePath, at: Option<Spot>, core: Option<Core>, _window: &mut Window, cx: &mut App) -> AnyDocument {
    AnyDocument::new(cx.new(|cx| FileDocument {
        folder: folder.clone(),
        path,
        core,
        says: Says::Reading,
        at,
        reading: None,
        watch: None,
        scroll: UniformListScrollHandle::new(),
        focus: cx.focus_handle(),
    }))
}

enum Says {
    Reading,
    Lines(Arc<[SharedString]>),
    Binary,
    TooLarge,
    Failed(Trouble),
}

struct FileDocument {
    folder: Folder,
    path: FilePath,
    core: Option<Core>,
    says: Says,
    /// Where to go once it is read.
    at: Option<Spot>,
    /// The newest read. One that it takes the place of is dropped with its answer.
    reading: Option<Task<()>>,
    /// While it is shown.
    watch: Option<(Entity<watch::Files>, Subscription)>,
    scroll: UniformListScrollHandle,
    focus: FocusHandle,
}

impl FileDocument {
    fn read(&mut self, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else { return };
        let read = Disk::new(core, self.folder.clone()).read(&self.path);
        self.reading = Some(cx.spawn(async move |this, cx| {
            let answer = read.await;
            // Nothing that grows with the file is done where the window is drawn.
            let says = cx
                .background_spawn(async move {
                    match answer {
                        Ok(Content::Text(text)) => Says::Lines(text.text.lines().map(|line| SharedString::from(line.to_owned())).collect()),
                        Ok(Content::Binary) => Says::Binary,
                        Ok(Content::TooLarge) => Says::TooLarge,
                        Err(trouble) => Says::Failed(trouble),
                    }
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.says = says;
                this.go(cx);
            });
        }));
    }

    fn go(&mut self, cx: &mut Context<Self>) {
        if let (Says::Lines(lines), Some(at)) = (&self.says, self.at.take()) {
            self.scroll.scroll_to_item(at.line.min(lines.len()).saturating_sub(1), ScrollStrategy::Center);
        }
        cx.notify();
    }
}

impl EventEmitter<DocumentEvent> for FileDocument {}

impl Focusable for FileDocument {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Document for FileDocument {
    fn title(&self, _: &App) -> SharedString {
        self.path.name().to_owned().into()
    }

    fn icon(&self, _: &App) -> Icon {
        Icon::new(IconName::File)
    }

    fn tooltip(&self, _: &App) -> Option<SharedString> {
        Some(self.path.on_disk(&self.folder).into())
    }

    fn shown(&mut self, shown: bool, _: &mut Window, cx: &mut Context<Self>) {
        self.watch = shown.then(|| {
            let files = watch::files_with(&self.folder, &self.path, cx);
            let hears = cx.subscribe(&files, |this, _, change: &watch::Change, cx| {
                if change.touches(&this.path) {
                    this.read(cx);
                }
            });
            (files, hears)
        });
        if shown {
            self.read(cx);
        }
    }

    fn set_core(&mut self, core: Option<Core>, _: &mut Window, cx: &mut Context<Self>) {
        self.core = core;
        if self.watch.is_some() {
            self.read(cx);
        }
    }

    fn reopened(&mut self, at: Option<Spot>, _: &mut Window, cx: &mut Context<Self>) {
        self.at = at;
        self.go(cx);
    }

    fn renamed(&mut self, key: &DocumentKey, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(path) = key.path() {
            self.path = path.clone();
            let shown = self.watch.is_some();
            self.shown(shown, window, cx);
        }
    }
}

impl Render for FileDocument {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let frame = div().track_focus(&self.focus).size_full();
        let words = match &self.says {
            Says::Lines(lines) => {
                let (lines, ink, digits) = (lines.clone(), app.text_muted, lines.len().to_string().len());
                let count = lines.len();
                let list = uniform_list("lines", count, move |range, _, cx| {
                    let line = |at: usize| {
                        let number = div().flex_none().w(px(digits as f32 * 8. + 24.)).pr(px(16.)).text_right().text_color(ink).child((at + 1).to_string());
                        h_flex().h(px(20.)).code_font(cx).child(number).child(div().whitespace_nowrap().child(lines[at].clone())).into_any_element()
                    };
                    range.map(line).collect()
                });
                let list = list.track_scroll(&self.scroll).size_full().with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained);
                return frame.text_size(app.font_code).text_color(app.code_ink).child(list);
            }
            Says::Reading if self.core.is_none() => t(cx, "Not connected"),
            Says::Reading => SharedString::default(),
            Says::Binary => t(cx, "Binary file — in-app editing is unavailable."),
            Says::TooLarge => t(cx, "This file is too large to display here."),
            Says::Failed(trouble) => trouble.words(cx),
        };
        frame.px(px(18.)).child(side::says(words, None, &app))
    }
}
