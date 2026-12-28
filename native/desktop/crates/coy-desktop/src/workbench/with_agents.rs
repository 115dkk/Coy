//! The tabs of a window follow the pages that the agents of its conversation have open (docs/adr/0055).
//!
//! Nobody has asked for these tabs, so they take nothing from the person: neither the keys, nor the document that is being read, nor the conversation.
//! The pane opens for the first of them if there is room for it beside the conversation. One that the person has hidden stays hidden.

use gpui_kit::{Context, Entity, Window};

use super::page::agents::{Agents, is_agents, key, tab_of};
use super::pane::Pane;
use super::{DocumentKey, Folder, Workbench};

impl Workbench {
    pub(super) fn follow_agents(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A window that goes tells its documents so, and gets none in their place.
        if super::goes(window, cx) {
            return;
        }
        let agents = Agents::shared(cx);
        for pane in self.panes.values().cloned().collect::<Vec<_>>() {
            let gone = |key: &DocumentKey, cx: &gpui_kit::App| match key {
                DocumentKey::Page { id } => tab_of(id).is_some_and(|tab| agents.read(cx).is_gone(tab)),
                _ => false,
            };
            pane.update(cx, |pane, cx| pane.without(|key, cx| gone(key, cx), window, cx));
        }
        let Some(folder) = self.here.clone() else { return };
        let Some(thread) = folder.thread() else { return };
        for tab in agents.read(cx).nowhere_shown(thread) {
            agents.update(cx, |agents, _| agents.is_shown(&tab, self.window));
            self.lay_behind(&folder, key(&tab), window, cx);
        }
    }

    fn lay_behind(&mut self, folder: &Folder, key: DocumentKey, window: &mut Window, cx: &mut Context<Self>) {
        let pane = self.pane_of(folder, window, cx);
        let first = pane.read(cx).is_empty();
        pane.update(cx, |pane, cx| pane.comes(key, window, cx));
        if first && !pane.read(cx).open {
            self.open_beside(&pane, cx);
        }
        self.settle(window, cx);
    }

    /// Opens the pane, unless it would stand in the place of the conversation.
    fn open_beside(&self, pane: &Entity<Pane>, cx: &mut Context<Self>) {
        pane.update(cx, |pane, _| pane.open = true);
        if !self.lay_out(self.width, cx).conversation {
            pane.update(cx, |pane, _| pane.open = false);
        }
    }
}

/// Whether a page of an agent that has just come is shown at once. It is where nothing is, or where another page of an agent is that nobody is
/// in: who has just begun to sign in there is not to go on in another one.
pub(super) fn gives_way(shown: Option<&DocumentKey>, has_keys: bool) -> bool {
    shown.is_none_or(|key| is_agents(key) && !has_keys)
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn the_tabs_are_the_pages_of_the_agents_and_leave_the_person_where_they_are() {
        use std::cell::Cell;
        use std::rc::Rc;

        use gpui_kit::*;
        use serde_json::json;

        use super::super::{FilePath, Open};
        use crate::{prefs::Prefs, strings};

        let done = Rc::new(Cell::new(false));
        let said = done.clone();
        Application::with_platform(platform::current_platform(true)).run(move |cx| {
            gpui_kit::init(cx);
            cx.set_global(Prefs::for_this_run(Default::default()));
            strings::install(coy_i18n::Locale::negotiate(["en"]), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(point(px(0.), px(0.)), size(px(1280.), px(800.))))),
                ..Default::default()
            };
            let field = cx.focus_handle();
            let bench = Rc::new(std::cell::RefCell::new(None));
            let opening = cx.open_window(options, {
                let (field, bench) = (field.clone(), bench.clone());
                move |window, cx| {
                    let made = cx.new(|cx| Workbench::new(window, cx));
                    field.focus(window, cx);
                    made.update(cx, |bench, cx| bench.set_folder(Some(Folder::new("/w/demo", Some("t"))), None, true, window, cx));
                    *bench.borrow_mut() = Some(made);
                    cx.new(|_| Empty)
                }
            });
            // The pages as the core tells them: the name of each and the conversation that it belongs to.
            let told = |pages: &[(&str, &str)], cx: &mut App| {
                let pages = pages.iter().map(|(page, thread)| {
                    json!({
                        "tabId": page, "pageId": format!("{page}-1"), "engine": "agent", "threadId": thread, "leadThreadId": thread,
                        "url": "https://example.org/", "title": page, "active": false, "working": false,
                    })
                });
                let told = serde_json::from_value(json!({ "pages": pages.collect::<Vec<_>>() })).unwrap();
                Agents::shared(cx).update(cx, |agents, cx| agents.takes(told, cx));
            };
            cx.spawn(async move |cx| {
                let window = opening.await.unwrap();
                let bench: Entity<Workbench> = bench.borrow().clone().unwrap();
                let at = |cx: &mut AsyncApp| {
                    let pane = bench.read_with(cx, |bench, _| bench.pane_here());
                    pane.map(|pane| pane.read_with(cx, |pane, cx| (pane.open, pane.shown(cx), pane.keys(cx).len()))).unwrap_or_default()
                };
                let file = DocumentKey::file(FilePath::new(&Folder::new("/w/demo", None), "a.rs"));

                cx.update(|cx| told(&[("one", "t"), ("other", "u")], cx));
                assert_eq!(at(cx), (true, Some(key("one")), 1), "the pane was empty, and the other page is of another conversation");
                window.update(cx, |_, window, _| assert!(field.is_focused(window))).unwrap();

                window
                    .update(cx, |_, window, cx| bench.update(cx, |bench, cx| bench.open(&bench.here.clone().unwrap(), Open::glance(file.clone()), window, cx)))
                    .unwrap();
                cx.update(|cx| told(&[("one", "t"), ("two", "t")], cx));
                assert_eq!(at(cx), (true, Some(file.clone()), 3), "the file is being read");

                cx.update(|cx| told(&[("two", "t")], cx));
                assert_eq!(at(cx), (true, Some(file.clone()), 2), "the agent has closed the first one");

                window.update(cx, |_, window, cx| bench.update(cx, |bench, cx| bench.toggle_pane(window, cx))).unwrap();
                cx.update(|cx| told(&[("two", "t"), ("three", "t")], cx));
                assert_eq!((at(cx).0, at(cx).2), (false, 3), "the person has hidden the pane");

                // The person closes a tab, and the page goes with it.
                let close = |page: &str, window: &mut Window, cx: &mut App| {
                    let pane = bench.read(cx).pane_here().unwrap();
                    pane.update(cx, |pane, cx| pane.without(|known, _| *known == key(page), window, cx));
                };
                window.update(cx, |_, window, cx| close("two", window, cx)).unwrap();
                assert!(cx.update(|cx| Agents::shared(cx).read(cx).is_gone("two")));
                assert_eq!(at(cx).2, 2);

                // The window goes, and the agent works on.
                window.update(cx, |_, window, cx| super::super::end(window, cx)).unwrap();
                assert!(!cx.update(|cx| Agents::shared(cx).read(cx).is_gone("three")));
                said.set(true);
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
        assert!(done.get());
    }

    #[test]
    fn an_agents_page_takes_the_place_of_another_and_of_nothing_that_the_person_has_opened() {
        assert!(gives_way(None, false));
        assert!(gives_way(Some(&key("p1")), false));
        assert!(!gives_way(Some(&key("p1")), true), "the person is in it");
        for theirs in [DocumentKey::Page { id: "page-1".into() }, DocumentKey::Pull { number: 1 }] {
            assert!(!gives_way(Some(&theirs), false), "{theirs:?}");
        }
    }
}
