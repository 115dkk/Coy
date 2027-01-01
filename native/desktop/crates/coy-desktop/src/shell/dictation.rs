//! What the window does for dictation (`dictation.rs`): it knows which field a take is for, puts the words into it when they come, also where the person
//! is in another conversation by then or has closed it, and shows the settings where dictation is switched off.

use super::*;
use crate::dictation::{Dictation, Field, spaced};
use crate::drafts::Found;

/// The shortcut, and its line in the palette: begins to listen for the field of the open conversation, or ends the take that goes on.
pub fn dictate(window: &mut Window, cx: &mut App) {
    window.defer(cx, |window, cx| {
        let Some(shell) = windows::shell(cx) else { return };
        if !Dictation::is_on(cx) {
            return shell.update(cx, |shell, cx| shell.show_dictation(cx));
        }
        let dictation = Dictation::shared(cx);
        if !dictation.read(cx).rests() {
            return dictation.update(cx, Dictation::end);
        }
        let composer = shell.update(cx, |shell, cx| {
            shell.show_conversation(window, cx);
            shell.tabs.get(shell.active).map(|tab| tab.composer.downgrade())
        });
        if let Some(composer) = composer {
            dictate_into(composer, window, cx);
        }
    });
}

/// The button of a field. Whatever it begins is for that one.
pub fn dictate_into(composer: WeakEntity<Composer>, window: &mut Window, cx: &mut App) {
    window.defer(cx, move |window, cx| {
        let Some(shell) = windows::shell(cx) else { return };
        let Some(field) = shell.read(cx).field_of(&composer).filter(|_| shell.read(cx).blocked_reason(cx).is_none()) else { return };
        // Whoever speaks goes on in the field: Enter ends the take there.
        let _ = composer.update(cx, |composer, cx| composer.focus(window, cx));
        Dictation::shared(cx).update(cx, |dictation, cx| dictation.press(field, cx));
    });
}

/// What the conversation is called whose field this is. A new task has its name once it has begun, and one that was closed keeps its own.
pub fn name_of_field(field: &Field, cx: &App) -> SharedString {
    let windows = windows::all(cx);
    let thread = windows.iter().find_map(|(_, shell)| Some(shell.read(cx).tab_of(&field.composer)?.thread_id.clone()));
    let thread = thread.unwrap_or_else(|| if let Owner::Session(thread) = &field.owner { Some(thread.clone()) } else { None });
    let (Some(thread), Some((_, shell))) = (thread, windows.last()) else { return t(cx, "New task") };
    shell.read(cx).title_of(&thread, cx)
}

/// The words of a take have come. They go into the field in which it began, or where its conversation is open now. With both closed, they wait in
/// the draft for whoever opens it again.
pub fn take_spoken(field: Field, words: String, cx: &mut App) {
    let windows = windows::all(cx);
    let same = windows.iter().find_map(|(window, shell)| Some((*window, shell.read(cx).tab_of(&field.composer)?.composer.clone())));
    let again = || {
        let Owner::Session(thread) = &field.owner else { return None };
        windows.iter().find_map(|(window, shell)| {
            let tab = shell.read(cx).tabs.iter().find(|tab| tab.thread_id.as_ref() == Some(thread))?;
            Some((*window, tab.composer.clone()))
        })
    };
    if let Some((window, composer)) = same.or_else(again) {
        let _ = window.update(cx, |_, window, cx| composer.update(cx, |composer, cx| composer.take_spoken(words, window, cx)));
        return;
    }
    let found = cx.default_global::<Drafts>().take(&field.owner);
    let id = found.as_ref().map(|found| found.id.clone());
    // What is attached to it is read, which is work for beside the window.
    let reading = cx.background_spawn(async move { found.map(Found::prompt).unwrap_or_default() });
    cx.spawn(async move |cx| {
        let mut prompt = reading.await;
        prompt.text += &spaced(&prompt.text, &words, "");
        cx.update(|cx| {
            let drafts = cx.default_global::<Drafts>();
            if let Some(id) = drafts.keep(id, field.owner, prompt) {
                drafts.let_go(&id);
            }
        });
    })
    .detach();
}

impl Shell {
    fn tab_of(&self, composer: &WeakEntity<Composer>) -> Option<&Tab> {
        self.tabs.iter().find(|tab| tab.composer.downgrade() == *composer)
    }

    fn field_of(&self, composer: &WeakEntity<Composer>) -> Option<Field> {
        let tab = self.tab_of(composer)?;
        let owner = tab.thread_id.clone().map_or_else(|| Owner::new_task(tab.place.place.as_ref()), Owner::Session);
        let project = tab.place.place.as_ref().and_then(Place::folder).map(str::to_owned);
        Some(Field { composer: composer.clone(), owner, project })
    }

    /// The part of the settings about it.
    pub(super) fn show_dictation(&mut self, cx: &mut Context<Self>) {
        self.show_page(Page::Settings, cx);
        if let Some(settings) = &self.settings {
            settings.update(cx, |settings, cx| settings.show_dictation(cx));
        }
    }
}
