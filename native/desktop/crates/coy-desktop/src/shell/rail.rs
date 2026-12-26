//! The activity rail (06-activity-rail.css): what the side panel can show, and the settings at its foot; and what the shell does for the
//! workbench that stands beside it.

use super::*;
use crate::workbench::{Folder, ForPrompt, WorkbenchEvent, with_keys};
use gpui_kit::assets::IconName as Lucide;

impl Shell {
    pub(super) fn rail(&self, app: &AppTheme, cx: &mut Context<Self>) -> impl IntoElement {
        let cell = |id: &'static str, active: bool, icon: Icon, label: SharedString| {
            div()
                .id(id)
                .relative()
                .w(px(47.))
                .h(px(44.))
                .flex()
                .items_center()
                .justify_center()
                .flex_none()
                .cursor_pointer()
                .when(active, |cell| {
                    cell.text_color(app.text)
                        .child(div().absolute().top(px(4.)).bottom(px(4.)).left(px(6.)).right(px(6.)).rounded(app.radius_md).bg(app.rail_tile_active))
                })
                // The active one has this too: without it an icon forgets to look whether the pointer has left, and stays bright.
                .hover(|style| style.text_color(app.text))
                .child(icon)
                .tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx))
        };
        let bench = self.bench.read(cx);
        let shown = bench.side().filter(|_| self.page == Page::Sessions);
        let sides = [
            (Side::Sessions, "rail-sessions", Icon::new(Lucide::MessageSquare), t(cx, "Sessions")),
            (Side::Files, "rail-files", Icon::new(IconName::Folder), with_keys(t(cx, "Files"), "Show files")),
            (Side::Search, "rail-search", Icon::new(IconName::Search), with_keys(t(cx, "Search"), "Search files")),
            (Side::Changes, "rail-changes", Icon::new(Lucide::GitFork), with_keys(t(cx, "Changes"), "Show changes")),
            (Side::Pulls, "rail-pulls", Icon::new(Lucide::GitPullRequest), with_keys(t(cx, "Pull requests"), "Show pull requests")),
        ];
        let sides = sides.into_iter().filter(|(side, ..)| bench.has(*side, cx)).map(|(side, id, icon, label)| {
            let count = bench.count(side, cx).map(|count| {
                let words = if count > 99 { "99+".to_owned() } else { count.to_string() };
                let plate = div().absolute().top(px(6.)).right(px(5.)).h(px(15.)).min_w(px(15.)).px(px(4.)).rounded_full().bg(app.accent_bg);
                plate.flex().items_center().justify_center().text_color(app.accent_fg).text_size(px(9.5)).font_weight(fonts::TITLE).child(words)
            });
            cell(id, shown == Some(side), icon.size(px(20.)), label).children(count).on_click(cx.listener(move |this, _, window, cx| {
                this.bench.update(cx, |bench, cx| bench.press(side, window, cx));
            }))
        });
        let page = self.page == Page::Automations;
        let trouble = (self.automations.read(cx).troubles(cx) > 0)
            .then(|| div().absolute().top(px(8.)).right(px(9.)).size(px(7.)).rounded_full().bg(app.warning).border_1().border_color(app.window_band));
        let automations = cell("rail-automations", page, Icon::new(Lucide::CalendarClock).size(px(20.)), t(cx, "Automations")).children(trouble);
        let automations = automations.on_click(cx.listener(|this, _, window, cx| this.show_automations(None, window, cx)));
        // Both are of the person's tasks, and what comes below them is of a folder.
        let mut sides: Vec<AnyElement> = sides.map(IntoElement::into_any_element).collect();
        sides.insert(1, automations.into_any_element());
        v_flex()
            .w(px(48.))
            .h_full()
            .flex_none()
            .border_r_1()
            .border_color(app.border_structure)
            .bg(app.window_band)
            .text_color(app.rail_ink)
            .children(sides)
            .child(div().flex_1())
            .children(self.update_mark(app, cx))
            .child(
                cell("rail-settings", self.page == Page::Settings, Icon::new(IconName::Settings).size(px(22.)), t(cx, "Settings"))
                    .on_click(cx.listener(|this, _, _, cx| this.show_page(Page::Settings, cx))),
            )
    }

    /// Follows what the workbench asks for.
    pub(super) fn follow_bench(bench: &Entity<Workbench>, window: &mut Window, cx: &mut Context<Self>) -> Vec<Subscription> {
        let handle = window.window_handle();
        let asked = cx.subscribe_in(bench, window, |this, _, event: &WorkbenchEvent, window, cx| {
            let composer = this.tabs.get(this.active).map(|tab| tab.composer.clone());
            match (event, composer) {
                (WorkbenchEvent::Prompt(words), Some(composer)) => composer.update(cx, |composer, cx| {
                    match words {
                        ForPrompt::Files(paths) => composer.write_files(paths.iter().map(|path| path.as_str()), window, cx),
                        ForPrompt::Lines(lines) => composer.write_lines(lines, window, cx),
                    }
                    composer.focus(window, cx);
                }),
                (WorkbenchEvent::Conversation, Some(composer)) => composer.update(cx, |composer, cx| composer.focus(window, cx)),
                (WorkbenchEvent::PickFolder, Some(composer)) => {
                    // Where a session works was decided when it began.
                    if this.active_thread().is_some() {
                        this.new_task(window, cx);
                    }
                    let composer = this.tabs.get(this.active).map_or(composer, |tab| tab.composer.clone());
                    this.pick_folder(composer, window, cx);
                }
                (WorkbenchEvent::Come, _) => this.show_page(Page::Sessions, cx),
                (_, None) => {}
            }
        });
        // It follows the tab that is shown, whatever has changed that.
        let told = cx.observe_self(move |this, cx| {
            let field = this.tabs.get(this.active).map(|tab| tab.composer.entity_id());
            let (folder, visible) = (this.folder_shown(), this.page == Page::Sessions && this.gate.is_none() && this.wizard.is_none());
            let bench = this.bench.clone();
            cx.defer(move |cx| {
                let _ = handle.update(cx, |_, window, cx| {
                    bench.update(cx, |bench, cx| {
                        bench.set_folder(folder, field, window, cx);
                        bench.set_visible(visible, window, cx);
                    });
                });
            });
        });
        vec![asked, told, cx.observe(bench, |_, _, cx| cx.notify())]
    }

    /// Where the session that is shown works, or the new task will; `None` when it is in no folder that is known.
    fn folder_shown(&self) -> Option<Folder> {
        let tab = self.tabs.get(self.active)?;
        match &tab.thread_id {
            Some(thread) => Folder::of(self.sessions.get(thread)?),
            None => Some(Folder::new(tab.place.place.as_ref()?.folder()?.to_owned(), None)),
        }
    }
}
