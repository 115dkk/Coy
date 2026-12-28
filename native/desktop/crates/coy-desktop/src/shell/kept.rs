//! The prompts that were begun and not sent yet, between the fields of the tabs and the disk (`drafts.rs`): each is kept a moment after it
//! was typed, when its tab or its window is closed and when the program ends, and comes back into the field of its session, or of the next new task in its
//! folder. A prompt that waits for its task to begin counts as not sent.

use gpui_kit::{App, AppContext, Context, Entity, Task, Window};

use super::{First, Shell, windows};
use crate::attachments::Prompt;
use crate::composer::Composer;
use crate::drafts::{Drafts, Owner, SOON};
use crate::project::Place;

/// What a tab knows of it.
#[derive(Default)]
pub struct KeptPrompt {
    /// The name that it is kept under.
    id: Option<String>,
    /// It is written soon.
    soon: Option<Task<()>>,
    /// What is attached to it is still being read. Until then the field does not have all of it, and it is not written over.
    comes: Option<Task<()>>,
    /// Where a new task was to work when it was looked whether there is one.
    looked: Option<Place>,
    /// The session was deleted, and nobody can send it any more.
    done: bool,
}

impl Shell {
    pub(super) fn keep_prompt_soon(&mut self, composer: &Entity<Composer>, cx: &mut Context<Self>) {
        // The first letter sets the time, or whoever types without a pause would have nothing kept.
        let Some(tab) = self.tabs.iter_mut().find(|tab| &tab.composer == composer && tab.kept.soon.is_none()) else { return };
        let composer = composer.downgrade();
        tab.kept.soon = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SOON).await;
            let _ = this.update(cx, |shell, cx| {
                if let Some(composer) = composer.upgrade() {
                    shell.keep_prompt(&composer, cx);
                }
            });
        }));
    }

    pub(super) fn keep_prompt(&mut self, composer: &Entity<Composer>, cx: &mut App) {
        if let Some(index) = self.tabs.iter().position(|tab| &tab.composer == composer) {
            self.keep_prompt_of(index, cx);
        }
    }

    fn keep_prompt_of(&mut self, index: usize, cx: &mut App) {
        let tab = &mut self.tabs[index];
        tab.kept.soon = None;
        if tab.kept.comes.is_some() || tab.kept.done {
            return;
        }
        let here = tab.composer.read(cx).unsent(cx);
        let prompt = if let Some(First::Waits(first) | First::Starts(first)) = &tab.first { first.clone().before(here) } else { here };
        let owner = tab.thread_id.clone().map_or_else(|| Owner::new_task(tab.place.place.as_ref()), Owner::Session);
        let drafts = cx.default_global::<Drafts>();
        match (tab.kept.id.take(), prompt.is_empty()) {
            (Some(id), true) => drafts.forget(&id),
            (None, true) => {}
            (id, false) => tab.kept.id = drafts.keep(id, owner, prompt),
        }
    }

    /// The same for a field that goes. When what is attached to its prompt is still being read, that prompt stays as it is on the disk, and what
    /// was typed since is one of its own.
    fn keep_last(&mut self, index: usize, cx: &mut App) {
        let kept = &mut self.tabs[index].kept;
        if kept.comes.take().is_some()
            && let Some(id) = kept.id.take()
        {
            cx.default_global::<Drafts>().let_go(&id);
        }
        self.keep_prompt_of(index, cx);
    }

    /// The program ends: whatever was typed in the last moment goes to the disk.
    pub(super) fn keep_prompts(&mut self, cx: &mut App) {
        for index in 0..self.tabs.len() {
            self.keep_last(index, cx);
        }
        cx.default_global::<Drafts>().flush();
    }

    /// The window has gone, and the program may go on, with another one or with none. What was typed here is for whoever asks for it next, and the
    /// core need not tell any more what happens in these sessions.
    pub(super) fn go(&mut self, cx: &mut App) {
        for index in 0..self.tabs.len() {
            self.let_prompt_go(index, cx);
        }
        let threads: Vec<String> = self.tabs.iter().filter_map(|tab| tab.thread_id.clone()).collect();
        if let Some(core) = self.core.take() {
            let model = core.model.clone();
            drop(core.spawn(async move {
                for thread in threads {
                    if let Err(error) = model.close(&thread).await {
                        log::info!("a session of a closed window is still followed: {error}");
                    }
                }
            }));
        }
        let window = self.window;
        self.program.update(cx, |program, cx| program.looks_no_more(window, cx));
        windows::closed(window, self.as_it_is(cx), cx);
    }

    /// The tab goes, and the prompt stays for whoever opens the session again.
    pub(super) fn let_prompt_go(&mut self, index: usize, cx: &mut App) {
        self.keep_last(index, cx);
        if let Some(id) = self.tabs[index].kept.id.take() {
            cx.default_global::<Drafts>().let_go(&id);
        }
    }

    /// The session was deleted.
    pub(super) fn forget_prompt(&mut self, thread: &str, cx: &mut App) {
        for tab in self.tabs.iter_mut().filter(|tab| tab.thread_id.as_deref() == Some(thread)) {
            tab.kept = KeptPrompt { done: true, ..KeptPrompt::default() };
        }
        cx.default_global::<Drafts>().forget_session(thread);
    }

    /// The session of a tab has nothing in it and is a new task again: what stands in its field belongs to that now.
    pub(super) fn keep_as_new_task(&mut self, composer: &Entity<Composer>, thread: &str, cx: &mut App) {
        let Some(index) = self.tabs.iter().position(|tab| &tab.composer == composer) else { return };
        let tab = &mut self.tabs[index];
        // The draft goes on under its name, for its new owner. Whatever else was kept for the session has nobody any more.
        tab.kept.looked = tab.place.place.clone();
        self.keep_prompt_of(index, cx);
        cx.default_global::<Drafts>().forget_session(thread);
    }

    /// Puts the prompt that `owner` had begun into a field, above what was typed there since. It leaves the keys where they are.
    pub(super) fn bring_prompt(&mut self, owner: &Owner, composer: &Entity<Composer>, window: &mut Window, cx: &mut Context<Self>) -> KeptPrompt {
        let Some(found) = cx.default_global::<Drafts>().take(owner) else { return KeptPrompt::default() };
        let id = Some(found.id.clone());
        if !found.has_attachments() {
            let prompt = Prompt { text: found.text.clone(), ..Prompt::default() };
            composer.update(cx, |composer, cx| composer.take_back(prompt, window, cx));
            return KeptPrompt { id, ..KeptPrompt::default() };
        }
        let (reading, composer) = (cx.background_spawn(async move { found.prompt() }), composer.downgrade());
        let comes = cx.spawn_in(window, async move |this, cx| {
            let prompt = reading.await;
            let _ = this.update_in(cx, |shell, window, cx| {
                let Some(composer) = composer.upgrade() else { return };
                if let Some(tab) = shell.tabs.iter_mut().find(|tab| tab.composer == composer) {
                    tab.kept.comes = None;
                }
                composer.update(cx, |composer, cx| composer.take_back(prompt, window, cx));
            });
        });
        KeptPrompt { id, comes: Some(comes), ..KeptPrompt::default() }
    }

    /// Looks for a prompt for each new task whose place is known now, or is another one. What stands in the field goes along to the new place.
    pub(super) fn bring_new_prompts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for index in 0..self.tabs.len() {
            let tab = &mut self.tabs[index];
            if tab.thread_id.is_some() || tab.place.place.is_none() || tab.kept.looked == tab.place.place {
                continue;
            }
            tab.kept.looked = tab.place.place.clone();
            let (looked, composer) = (tab.kept.looked.clone(), tab.composer.clone());
            if tab.kept.id.is_some() || tab.first.is_some() || !composer.read(cx).is_empty(cx) {
                self.keep_prompt_of(index, cx);
                continue;
            }
            let kept = self.bring_prompt(&Owner::new_task(looked.as_ref()), &composer, window, cx);
            self.tabs[index].kept = KeptPrompt { looked, ..kept };
        }
    }
}
