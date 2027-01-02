//! What the window does for the chat beside a conversation (`workbench/side_chat/`): `/btw` in the message field asks it something, and an answer
//! of it goes into that field when the person says so. It never sends.

use super::*;

fn later(window: &mut Window, cx: &mut App, act: impl FnOnce(&mut Shell, &mut Window, &mut Context<Shell>) + 'static) {
    window.defer(cx, move |window, cx| {
        if let Some(shell) = windows::shell(cx) {
            shell.update(cx, |shell, cx| act(shell, window, cx));
        }
    });
}

/// What a conversation is called, as on its tab.
pub fn conversation_title(thread: &str, cx: &App) -> SharedString {
    windows::shell(cx).map_or_else(|| t(cx, "Untitled session"), |shell| shell.read(cx).title_of(thread, cx))
}

/// Puts words behind what stands in the message field of a conversation, which is shown for that when another one is.
pub fn put_into_message(thread: String, words: String, window: &mut Window, cx: &mut App) {
    later(window, cx, move |shell, window, cx| shell.put_into_message(thread, words, window, cx));
}

/// Shows where a person signs in to a provider.
pub fn show_providers(window: &mut Window, cx: &mut App) {
    later(window, cx, |shell, _, cx| shell.show_settings(Category::Providers, cx));
}

/// Shows the skills, where LibreOffice has its line.
pub fn show_extensions(window: &mut Window, cx: &mut App) {
    later(window, cx, |shell, _, cx| shell.show_settings(Category::Extensions, cx));
}

impl Shell {
    /// Shows the chat beside the conversation of this field. A question for it is on its way then, whatever becomes of the tab.
    pub(super) fn ask_beside(&mut self, composer: &Entity<Composer>, question: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let thread = self.tabs.iter().find(|tab| &tab.composer == composer).and_then(|tab| tab.thread_id.as_ref());
        if let (Some(thread), Some(core), Some(question)) = (thread, &self.core, question) {
            drop(core.spawn(core.model.ask_beside(thread, question)));
        }
        workbench::open_side_chat(window, cx);
    }

    fn put_into_message(&mut self, thread: String, words: String, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((other, shell)) = windows::with_session(&thread, Some(cx.entity_id()), cx) {
            return cx.defer(move |cx| {
                windows::show_session(&thread, None, cx);
                let _ = other.update(cx, |_, window, cx| shell.update(cx, |shell, cx| shell.put_into_message(thread, words, window, cx)));
            });
        }
        self.show_page(Page::Sessions, cx);
        if self.active_thread() != Some(thread.as_str()) {
            self.show_session(thread.clone(), window, cx);
        }
        // One from the archive comes back first, and that takes a while. The answer is still there to be put in once it has.
        let Some(tab) = self.tabs.get(self.active).filter(|tab| tab.thread_id.as_ref() == Some(&thread)) else { return };
        tab.composer.update(cx, |composer, cx| {
            composer.add_lines(&words, window, cx);
            composer.focus(window, cx);
        });
        workbench::reveal_conversation(window, cx);
    }
}
