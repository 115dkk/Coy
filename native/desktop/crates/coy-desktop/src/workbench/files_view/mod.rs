//! The files of the folder in the side panel. This is the frame's stand-in: what lies right in the folder, as the core orders it. It shows
//! how a side view is written.

use gpui_kit::component::{Icon, IconName, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::document::{DocumentKey, Open};
use super::folder::{FilePath, Folder};
use super::fs::{Answer, Disk, Entry};
use super::side::{AnySideView, SideView, band, says};
use super::{DraggedFile, watch};
use crate::connection::Core;
use crate::strings::t;
use crate::theme::AppTheme;

pub fn make(folder: &Folder, core: Option<Core>, _window: &mut Window, cx: &mut App) -> AnySideView {
    AnySideView::new(cx.new(|cx| {
        // The one that the work pane shows is marked.
        cx.observe_global::<super::Here>(|_, cx| cx.notify()).detach();
        FilesView { folder: folder.clone(), core, entries: None, reading: None, watch: None, focus: cx.focus_handle() }
    }))
}

struct FilesView {
    folder: Folder,
    core: Option<Core>,
    entries: Option<Answer<Vec<Entry>>>,
    reading: Option<Task<()>>,
    /// While it is shown.
    watch: Option<(Entity<watch::Files>, Subscription)>,
    focus: FocusHandle,
}

impl FilesView {
    fn read(&mut self, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else { return };
        let read = Disk::new(core, self.folder.clone()).list(&FilePath::new(&self.folder, ""));
        self.reading = Some(cx.spawn(async move |this, cx| {
            let entries = read.await;
            let _ = this.update(cx, |this, cx| {
                this.entries = Some(entries);
                cx.notify();
            });
        }));
    }

    fn line(&self, entry: &Entry, shown: Option<&DocumentKey>, app: &AppTheme) -> AnyElement {
        let path = FilePath::new(&self.folder, &entry.name);
        let key = DocumentKey::file(path.clone());
        let selected = shown == Some(&key);
        let (folder, dragged, is_folder) = (self.folder.clone(), DraggedFile { folder: self.folder.id(), path }, entry.is_folder);
        h_flex()
            .id(SharedString::from(entry.name.clone()))
            .h(px(28.))
            .gap(px(6.))
            .px(px(8.))
            .rounded(app.radius_md)
            .cursor_pointer()
            .text_size(app.font_ui)
            .text_color(if selected { app.row_title_active } else { app.row_title })
            .when(selected, |line| line.bg(app.row_selected))
            .hover(|style| style.bg(if selected { app.row_selected } else { app.row_hover }))
            .child(Icon::new(if is_folder { IconName::Folder } else { IconName::File }).size(px(14.)).flex_none().text_color(app.icon_muted))
            .child(div().min_w_0().truncate().child(entry.name.clone()))
            .on_drag(dragged, |file, _, _, cx| cx.new(|_| file.clone()))
            .when(!is_folder, |line| {
                line.on_click(move |event, window, cx| {
                    let how = if event.click_count() > 1 { Open::keep(key.clone()) } else { Open::glance(key.clone()) };
                    super::open(&folder, how, window, cx);
                })
            })
            .into_any_element()
    }
}

impl Focusable for FilesView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl SideView for FilesView {
    fn shown(&mut self, shown: bool, _: &mut Window, cx: &mut Context<Self>) {
        self.watch = shown.then(|| {
            let files = watch::files(&self.folder, cx);
            let hears = cx.subscribe(&files, |this, _, change: &watch::Change, cx| {
                if change.lists_anew(&FilePath::new(&this.folder, "")) {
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
}

impl Render for FilesView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let shown = super::shown_document(cx);
        let list = match &self.entries {
            Some(Ok(entries)) if entries.is_empty() => says(t(cx, "Empty folder."), None, &app).into_any_element(),
            Some(Ok(entries)) => {
                let lines = entries.iter().map(|entry| self.line(entry, shown.as_ref(), &app));
                v_flex().id("files").flex_1().min_h_0().w_full().overflow_y_scroll().children(lines).into_any_element()
            }
            Some(Err(trouble)) => says(trouble.words(cx), None, &app).into_any_element(),
            None if self.core.is_none() => says(t(cx, "Not connected"), None, &app).into_any_element(),
            None => Empty.into_any_element(),
        };
        v_flex().track_focus(&self.focus).size_full().child(band(self.folder.name(cx), [], &app)).child(list)
    }
}
