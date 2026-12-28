//! The tabs come back that the last window had (`last_window.rs`), each with its session or as the new task that it was. What was typed there and
//! not sent comes with them, as into any tab (`kept.rs`).

use super::*;
use crate::last_window::{LastTab, LastWindow};

impl Shell {
    /// Makes the tabs of the last window, or one for a new task.
    pub(super) fn open_as_it_was(&mut self, last: LastWindow, window: &mut Window, cx: &mut Context<Self>) {
        self.bench.update(cx, |bench, _| bench.bring_back(last.panes));
        // One that another window has by now stays there.
        let is_there = |tab: &&LastTab| matches!(tab, LastTab::Session { id, .. } if windows::with_session(id, Some(cx.entity_id()), cx).is_some());
        for tab in last.tabs.iter().filter(|tab| !is_there(tab)).collect::<Vec<_>>() {
            let made = match tab {
                LastTab::Session { id, title } => {
                    self.came_back.insert(id.clone(), title.clone());
                    self.make_tab(Some(id.clone()), window, cx)
                }
                LastTab::NewTask { .. } => {
                    let place = tab.place().or_else(|| self.place.clone());
                    Tab { place: Chosen::default(place), ..self.make_tab(None, window, cx) }
                }
            };
            self.tabs.push(made);
        }
        if self.tabs.is_empty() {
            return self.new_task(window, cx);
        }
        self.active = last.active.min(self.tabs.len() - 1);
        self.tabs[self.active].composer.update(cx, |composer, cx| composer.focus(window, cx));
        self.bring_new_prompts(window, cx);
    }

    /// What another window needs to be as this one is.
    pub fn as_it_is(&self, cx: &App) -> LastWindow {
        let tabs = self.tabs.iter().map(|tab| match &tab.thread_id {
            Some(thread) => LastTab::Session { id: thread.clone(), title: self.title_known(thread).unwrap_or_default() },
            None => LastTab::new_task(tab.place.place.as_ref()),
        });
        LastWindow { tabs: tabs.collect(), active: self.active, stood: self.stood, panes: self.bench.read(cx).as_they_are(cx) }
    }

    /// A tab that came back was opened, or its session is gone: then the tab goes too, and nothing is said of it. Whoever deleted the session knows.
    /// Gives back whether that was so.
    pub(super) fn gone_since(&mut self, thread: &str, result: &Result<(), ClientError>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let gone = matches!(result, Err(error) if error.reason().as_deref() == Some("threadNotFound"));
        if result.is_err() && !gone {
            return false;
        }
        let came_back = self.came_back.remove(thread).is_some();
        let tab = self.tabs.iter().position(|tab| tab.thread_id.as_deref() == Some(thread)).filter(|_| gone && came_back);
        if let Some(index) = tab {
            self.remove_tab(index, false, window, cx);
        }
        tab.is_some()
    }
}
