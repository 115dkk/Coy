//! Whether a session works with ultracode (ADR 0022): what the switch beside the model shows, and what becomes of a press. A new task
//! has what the setting for new tasks says until the person presses, and is started with what was shown. In an open session the core
//! has the switch: the word in a message turns it on there, and another window may move it.

use mixdog_app_server_client::CallOptions;
use serde_json::json;

use super::*;
use crate::ultracode_settings::SECTION;

/// What was pressed in the open sessions and the core has not answered yet, by session.
#[derive(Default)]
pub(super) struct Switches(HashMap<String, Pressed>);

/// One change of a session is on its way at a time: two that go together may arrive the other way round, and the first press would
/// be the one that holds.
struct Pressed {
    sent: bool,
    wanted: bool,
}

impl Switches {
    /// The person wants the switch `on`. Answers what is to be sent now.
    fn press(&mut self, thread: &str, on: bool) -> Option<bool> {
        match self.0.get_mut(thread) {
            Some(pressed) => {
                pressed.wanted = on;
                None
            }
            None => {
                self.0.insert(thread.to_owned(), Pressed { sent: on, wanted: on });
                Some(on)
            }
        }
    }

    /// The core has answered what was sent, and `took` it or not. Answers what is to be sent next. After a refusal what the core has
    /// stands, and the person is told.
    fn answered(&mut self, thread: &str, took: bool) -> Option<bool> {
        let pressed = self.0.get_mut(thread).filter(|pressed| took && pressed.wanted != pressed.sent);
        let next = pressed.map(|pressed| {
            pressed.sent = pressed.wanted;
            pressed.wanted
        });
        if next.is_none() {
            self.0.remove(thread);
        }
        next
    }

    fn shown(&self, thread: &str) -> Option<bool> {
        self.0.get(thread).map(|pressed| pressed.wanted)
    }

    /// A new link knows nothing of what was on its way on the last one.
    pub(super) fn forget(&mut self) {
        self.0.clear();
    }
}

impl Core {
    /// `thread/setUltracode`: the session's next turn is the first that has it, or has it no more.
    async fn set_ultracode(client: Arc<Client>, thread: String, on: bool) -> Result<(), ClientError> {
        client.call_raw("thread/setUltracode", json!({ "threadId": thread, "on": on }), CallOptions::default()).await.map(drop)
    }
}

impl Shell {
    /// Whether ultracode is on in an open session, `None` for one that cannot have it.
    pub(super) fn ultracode_in(&self, thread: &str) -> Option<bool> {
        let held = self.core.as_ref()?.model.ultracode(thread)?;
        Some(self.switches.shown(thread).unwrap_or(held))
    }

    /// What a new task is started with: what was pressed for it, else the setting, as soon as the core has told it.
    pub(super) fn ultracode_of_new(&self, tab: &Tab) -> Option<bool> {
        let setting = || self.core.as_ref()?.section(SectionName::Config, Some(SECTION)).map(|section| section["newTasks"] == true);
        tab.ultracode.or_else(setting)
    }

    /// What the switch of a tab shows; without a value it has none.
    pub(super) fn ultracode_of(&self, tab: &Tab) -> Option<bool> {
        match &tab.thread_id {
            // The session of a new task is there before the core has said how it stands.
            Some(thread) => self.ultracode_in(thread).or_else(|| tab.first.is_some().then(|| self.ultracode_of_new(tab))?),
            None => Some(self.ultracode_of_new(tab).unwrap_or(false)),
        }
    }

    pub(super) fn switch_ultracode(&mut self, composer: &Entity<Composer>, cx: &mut Context<Self>) {
        let Some(index) = self.tabs.iter().position(|tab| &tab.composer == composer) else { return };
        let Some(on) = self.ultracode_of(&self.tabs[index]).map(|on| !on) else { return };
        // A session keeps it as well: its tab may be the new task again that it was.
        self.tabs[index].ultracode = Some(on);
        match self.tabs[index].thread_id.clone() {
            None => {}
            Some(thread) => {
                if let Some(on) = self.switches.press(&thread, on) {
                    self.send_ultracode(thread, on, cx);
                }
            }
        }
        self.sync_composers(cx);
    }

    fn send_ultracode(&mut self, thread: String, on: bool, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else { return self.switches.forget() };
        let link = self.state.generation();
        let setting = core.spawn(Core::set_ultracode(core.client.clone(), thread.clone(), on));
        cx.spawn(async move |this, cx| {
            let result = setting.await;
            let _ = this.update(cx, |shell, cx| {
                if shell.state.generation() != link {
                    return;
                }
                if let Some(next) = shell.switches.answered(&thread, matches!(result, Some(Ok(())))) {
                    shell.send_ultracode(thread, next, cx);
                }
                shell.sync_composers(cx);
                shell.report(result, cx);
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::Switches;

    #[test]
    fn the_last_press_is_the_one_that_holds() {
        let mut switches = Switches::default();
        assert_eq!(switches.shown("a"), None, "what the core has is shown");
        assert_eq!(switches.press("a", true), Some(true));
        assert_eq!(switches.press("a", false), None, "it waits for the answer to the first");
        assert_eq!((switches.shown("a"), switches.shown("b")), (Some(false), None));
        assert_eq!(switches.answered("a", true), Some(false), "then it goes");
        assert_eq!(switches.press("a", true), None);
        assert_eq!(switches.press("a", false), None);
        assert_eq!(switches.answered("a", true), None, "back to what was sent last");
        assert_eq!(switches.shown("a"), None);
    }

    #[test]
    fn after_a_refusal_the_switch_goes_back() {
        let mut switches = Switches::default();
        switches.press("a", true);
        switches.press("b", true);
        assert_eq!(switches.answered("a", false), None);
        assert_eq!((switches.shown("a"), switches.shown("b")), (None, Some(true)));
        switches.press("b", false);
        assert_eq!(switches.answered("b", false), None, "what the person went back to is what the core has");
        assert_eq!(switches.shown("b"), None);
    }
}
