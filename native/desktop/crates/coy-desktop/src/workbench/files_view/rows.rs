//! How the tree is drawn.

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::input::{Escape, Input};
use gpui_kit::component::menu::{ContextMenuExt, ShowContextMenu};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, IconName, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;

use super::tree::{Row, Single};
use super::*;
use crate::strings::t;
use crate::theme::AppTheme;
use crate::widgets::{self, fact};
use crate::workbench::file::file_icon;
use crate::workbench::side::{band_button, band_of, says, trouble};
use crate::workbench::{DraggedFile, Open, with_keys};

/// How far a folder's files stand further in than the folder.
const STEP: f32 = 12.;

impl FilesView {
    fn row(&self, at: usize, focused: bool, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let Some(row) = self.tree.row(at) else { return Empty.into_any_element() };
        let line = |depth: usize| h_flex().w_full().h(px(ROW)).pl(px(4. + depth as f32 * STEP)).pr(px(8.)).gap(px(5.)).text_size(app.font_ui);
        let (path, name, depth, is_folder, is_link, ignored, open) = match row {
            Row::Name { path, name, depth, is_folder, is_link, ignored, open } => (path, name, depth, is_folder, is_link, ignored, open),
            Row::Single { what, depth } => {
                let words = match &what {
                    Single::Field(_) => return self.field(line(depth), app, cx),
                    Single::Empty(_) => t(cx, "Empty folder."),
                    Single::Failed(_, trouble) => trouble.words(cx),
                };
                let (folder, this) = (what.folder().clone(), cx.entity());
                let row = line(depth).id(at).child(div().pl(px(19.)).min_w_0().truncate().text_color(app.text_muted).child(words));
                return row.context_menu(move |menu, _, cx| this.update(cx, |this, cx| this.menu(None, folder.clone(), menu, cx))).into_any_element();
            }
        };
        if self.naming.as_ref().is_some_and(|naming| naming.of.as_ref() == Some(&path)) {
            return self.field(line(depth), app, cx);
        }
        let mark = if is_folder { self.marks.folder(&path) } else { self.marks.file(&path) };
        let (is_shown, is_selected) = (self.shown.as_ref() == Some(&path), self.selected.as_ref() == Some(&path));
        let ink = match mark {
            _ if ignored => app.text_muted,
            Some(mark) => mark.ink(app),
            None if is_shown => app.row_title_active,
            None => app.row_title,
        };
        let chevron = is_folder.then(|| Icon::new(if open { IconName::ChevronDown } else { IconName::ChevronRight }).size(px(14.)).text_color(app.icon_muted));
        let icon = match (is_folder, open) {
            (true, true) => Icon::new(IconName::FolderOpen),
            (true, false) => Icon::new(IconName::Folder),
            _ => file_icon(&name),
        };
        let link = is_link.then(|| {
            let words = t(cx, "Symbolic link");
            let mark = Icon::new(Lucide::CornerUpRight).size(px(12.)).text_color(app.icon_muted);
            div().id(("link", at)).flex_none().child(mark).tooltip(move |window, cx| Tooltip::new(words.clone()).build(window, cx))
        });
        let end = mark.map(|mark| {
            match is_folder {
                // Something in it, whatever its letter is.
                true => div().flex_none().size(px(6.)).mx(px(3.)).rounded_full().bg(mark.ink(app)).into_any_element(),
                false => mark.mark(("mark", at), app, cx).into_any_element(),
            }
        });
        // The folder that something would be moved into, with all that is in it.
        let is_target = self.target.as_ref().is_some_and(|(into, _)| path == *into || path.is_within(into));
        let (dragged, this) = (DraggedFile { folder: self.folder.id(), path: path.clone() }, cx.entity());
        let row = line(depth)
            .id(at)
            .rounded(app.radius_md)
            .border_1()
            .border_color(if is_selected && focused { app.border_strong } else { transparent_black() })
            .cursor_pointer()
            .text_color(ink)
            .when(ignored, |row| row.opacity(0.75))
            .when(is_shown, |row| row.bg(app.row_selected))
            .when(is_target, |row| row.bg(app.pressed))
            .hover(|style| style.bg(if is_shown { app.row_selected } else { app.row_hover }))
            .child(div().size(px(14.)).flex_none().children(chevron))
            .child(icon.size(px(14.)).flex_none().text_color(app.icon_muted))
            .child(div().flex_1().min_w_0().truncate().child(name))
            .children(link)
            .children(end)
            .on_drag(dragged, |file, _, _, cx| cx.new(|_| file.clone()))
            .on_mouse_down(MouseButton::Right, {
                let path = path.clone();
                cx.listener(move |this, _, _, cx| this.select(path.clone(), cx))
            })
            .on_click({
                let path = path.clone();
                cx.listener(move |this, event: &ClickEvent, window, cx| {
                    this.focus.focus(window, cx);
                    this.select(path.clone(), cx);
                    match (is_folder, event.click_count()) {
                        (true, 1) => this.set_open(&path, !this.tree.is_open(&path), cx),
                        (true, _) => {}
                        (false, 1) => this.open(&path, Open::glance, window, cx),
                        (false, _) => this.open(&path, Open::keep, window, cx),
                    }
                })
            });
        row.context_menu(move |menu, _, cx| this.update(cx, |this, cx| this.menu(Some(path.clone()), path.clone(), menu, cx))).into_any_element()
    }

    /// The field for a name, in the place of the row.
    fn field(&self, line: Div, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let Some(naming) = &self.naming else { return Empty.into_any_element() };
        let icon = if naming.is_folder { Icon::new(IconName::Folder) } else { file_icon(naming.name.read(cx).value().as_ref()) };
        let input = Input::new(&naming.name).appearance(false).bordered(false).h(px(ROW - 6.)).py(px(0.)).px(px(4.)).text_size(app.font_ui);
        let edge = if naming.problem.is_some() { app.danger } else { app.border_strong };
        line.child(div().size(px(14.)).flex_none())
            .child(icon.size(px(14.)).flex_none().text_color(app.icon_muted))
            .child(h_flex().flex_1().min_w_0().h(px(ROW - 2.)).rounded(app.radius_sm).border_1().border_color(edge).bg(app.bg_base).child(input))
            .relative()
            .children(naming.problem.map(|problem| {
                // Over the row below, right under what it is about.
                let words = div().occlude().absolute().top(px(ROW + 2.)).left(px(24.)).right(px(4.)).px(px(8.)).py(px(6.)).rounded(app.radius_md);
                let words = words.bg(app.popup_bg).border_1().border_color(app.danger).shadow_md().text_size(app.font_meta).line_height(app.line_meta);
                deferred(words.text_color(app.text).child(t(cx, problem)))
            }))
            .on_action(cx.listener(|this, _: &Escape, window, cx| drop(this.stop_naming(true, window, cx))))
            .into_any_element()
    }

    /// What did not work, at the foot of the view.
    fn foot(&self, app: &AppTheme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let close = cx.listener(|this, _: &ClickEvent, _, cx| {
            this.trouble = None;
            cx.notify();
        });
        let (words, detail) = self.trouble.clone()?;
        Some(trouble(words, detail, None, close, app, cx).mt(px(6.)).into_any_element())
    }

    fn head(&self, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let ready = self.core.is_some() && self.tree.is_listed(&self.tree.top());
        let button = |id: &'static str, icon: Icon, label: &str, act: fn(&mut Self, &mut Window, &mut Context<Self>)| {
            band_button(id, icon, t(cx, label), app).on_click(cx.listener(move |this, _, window, cx| act(this, window, cx)))
        };
        let (eye, label) = if self.all { (IconName::Eye, "Leave out hidden and ignored files") } else { (IconName::EyeOff, "Show hidden and ignored files") };
        let mut buttons = Vec::new();
        let go_to = band_button("go-to-file", Icon::new(Lucide::FileSearch), with_keys(t(cx, "Go to File…"), "Go to File…"), app);
        buttons.push(go_to.on_click(|_, window, cx| crate::quick_open::open(window, cx)));
        if ready {
            buttons.push(button("new-file", Icon::new(Lucide::FilePlus), "New file", |this, window, cx| this.make_new(false, None, window, cx)));
            buttons.push(button("new-folder", Icon::new(Lucide::FolderPlus), "New folder", |this, window, cx| this.make_new(true, None, window, cx)));
        }
        buttons.push(button("hidden", Icon::new(eye), label, |this, _, cx| this.show_all(!this.all, cx)));
        if self.tree.has_open() {
            buttons.push(button("close-all", Icon::new(Lucide::ListCollapse), "Collapse all folders", |this, _, cx| this.changed(cx, Tree::close_all)));
        }
        let branch = self.folder.branch().map(|branch| fact(branch.to_owned()).gives_way().ink(app.text_muted));
        let title = widgets::facts([fact(self.folder.name(cx))].into_iter().chain(branch));
        band_of(title, buttons.into_iter().map(IntoElement::into_any_element), app)
    }
}

impl Render for FilesView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let say = |words: SharedString| says(words, None, &app).into_any_element();
        let top = self.tree.top();
        let list = match self.tree.trouble() {
            Some(trouble) => say(trouble.words(cx)),
            None if !self.tree.is_listed(&top) && self.core.is_none() => say(t(cx, "Not connected")),
            None if !self.tree.is_listed(&top) => Empty.into_any_element(),
            None => {
                let focused = self.focus.is_focused(window);
                // Without a mark nobody would see that the tree has the keys.
                if focused && self.revealing.is_none() && self.selected.as_ref().is_none_or(|path| self.tree.find(path).is_none()) {
                    self.selected = self.tree.step(0, 0).and_then(|at| self.tree.row(at)?.path().cloned());
                }
                uniform_list(
                    "files",
                    self.tree.len(),
                    cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                        let app = AppTheme::global(cx).clone();
                        range.map(|at| this.row(at, focused, &app, cx)).collect()
                    }),
                )
                .track_scroll(&self.scroll)
                .size_full()
                .into_any_element()
            }
        };
        let (this, focus) = (cx.entity(), self.focus.clone());
        let around = this.clone();
        let is_target = self.target.as_ref().is_some_and(|(into, _)| *into == top);
        let area = div()
            .id("tree")
            .flex_1()
            .min_h_0()
            .w_full()
            .rounded(app.radius_md)
            .when(is_target, |area| area.bg(app.hover))
            .child(list)
            // It takes text as a field does, for the names that are typed.
            .child(
                canvas(|_, _, _| {}, move |bounds, (), window, cx| window.handle_input(&focus, ElementInputHandler::new(bounds, this), cx))
                    .absolute()
                    .inset_0(),
            )
            .on_drag_move(cx.listener(|this, event: &DragMoveEvent<DraggedFile>, _, cx| {
                let (at, bounds) = (event.event.position, event.bounds);
                let file = event.drag(cx).clone();
                this.hold(&file, bounds.contains(&at).then(|| at.y - bounds.top()), cx);
            }))
            .on_drop(cx.listener(|this, file: &DraggedFile, window, cx| this.drop_file(file, window, cx)))
            .context_menu(move |menu, _, cx| around.update(cx, |this, cx| this.menu(None, top.clone(), menu, cx)));
        v_flex()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .on_action(cx.listener(|this, _: &ShowContextMenu, window, cx| this.menu_by_key(window, cx)))
            .size_full()
            .child(self.head(&app, cx))
            .child(area)
            .children(self.foot(&app, cx))
    }
}
