//! A new task whose only prompt was given back before anything came of it. The core is left with a conversation that has nothing in it: it lists
//! that nowhere (`thread/unlisted`), and the model lets go of its lane. The person has stopped a prompt and wants to have it in front of them, so
//! the tab is again the new task that it was, where it stands.
//!
//! The prompt comes back by one of three ways, each of them before the lane goes or after it: with the answer to the stop, with that to the start,
//! or told to every window (`promptRestore`). The outbox gives each prompt out once, so it does not matter who is first.
//!
//! With a goal the core gives nothing back: the session keeps it, paused, and has a title from the start. So its tab stays a session.

use mixdog_app_server_client::ClientError;
use mixdog_app_server_client::engine::Client;
use tokio::sync::oneshot;

use super::*;
use crate::task_folder::choice::Picks;
use crate::task_folder::{Own, calls};

/// What a session's tab still knows of the new task that it was.
pub(super) struct Begun {
    /// The name that its first prompt went under, until the person has gone on from there.
    prompt: Option<String>,
    /// That prompt was this goal.
    goal: Option<(String, goals::FirstGoal)>,
    /// What was chosen about its folder.
    folder: Picks,
    /// The folder that was made for it. One that was there before is not its own to take away.
    made: Option<Own>,
}

/// The folder of a task that is new again is being taken away. It answers the branch when it stays, because something is in it.
pub(super) type Clears = oneshot::Receiver<Option<String>>;

/// What becomes of a tab whose session is gone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Then {
    Closes,
    IsNewAgain,
}

/// `begun_here`: the session began as a new task in this tab. `empty`: it went because nothing is left in it. `parted`: the person has deleted it
/// or put it away in the same moment.
pub(super) fn then(begun_here: bool, empty: bool, parted: bool) -> Then {
    if begun_here && empty && !parted { Then::IsNewAgain } else { Then::Closes }
}

impl Begun {
    pub(super) fn new(prompt: String, goal: Option<(String, goals::FirstGoal)>, folder: Picks, own: Option<Own>) -> Begun {
        let made = own.filter(|_| !folder.goes_on());
        Begun { prompt: Some(prompt), goal, folder, made }
    }

    /// The person has sent another prompt: the first is not to come back by itself any more.
    fn went_on(&mut self) {
        self.prompt = None;
    }

    /// The first prompt, unless it is back already.
    fn give_back(&mut self, outbox: &mut Outbox) -> Option<Prompt> {
        outbox.take(&self.prompt.take()?)
    }
}

impl Shell {
    pub(super) fn went_on(&mut self, thread: &str) {
        for tab in self.tabs.iter_mut().filter(|tab| tab.thread_id.as_deref() == Some(thread)) {
            tab.begun.iter_mut().for_each(Begun::went_on);
        }
    }

    /// The person takes messages back there. What comes of that is told of the session, also when nothing is left in it.
    pub(super) fn stays_a_session(&mut self, thread: &str) {
        for tab in self.tabs.iter_mut().filter(|tab| tab.thread_id.as_deref() == Some(thread)) {
            tab.begun = None;
        }
    }

    /// Lets the tabs follow the model's lanes: one whose lane went is closed, or is the new task again that it was.
    pub(super) fn follow_lanes(&mut self, core: &Core, window: &mut Window, cx: &mut Context<Self>) {
        let open: HashSet<String> = core.model.lanes().into_iter().map(|lane| lane.thread_id).collect();
        for index in (0..self.tabs.len()).rev() {
            let tab = &mut self.tabs[index];
            let Some(thread) = tab.thread_id.clone() else { continue };
            let here = open.contains(&thread);
            tab.opened |= here;
            // It may have come and gone since this was last asked.
            let empty = !here && core.model.take_unlisted(&thread);
            if here || !(tab.opened || empty) {
                continue;
            }
            match then(tab.begun.is_some(), empty, self.parted.contains(&thread)) {
                Then::Closes => self.remove_tab(index, false, window, cx),
                Then::IsNewAgain => self.begin_again(index, thread, window, cx),
            }
        }
    }

    fn begin_again(&mut self, index: usize, thread: String, window: &mut Window, cx: &mut Context<Self>) {
        let tab = &mut self.tabs[index];
        let Some(mut begun) = tab.begun.take() else { return };
        let composer = tab.composer.clone();
        (tab.thread_id, tab.transcript, tab.first, tab.opened, tab.works_for) = (None, None, None, false, None);
        tab.on_its_way = None;
        // It stays where it is, wherever the next new tasks work.
        if let Some(place) = tab.place.place.clone() {
            tab.place = Chosen::by_hand(place);
        }
        tab.goal_again = begun.goal.take();
        self.stopping.remove(&thread);
        self.picked.remove(&thread);
        let prompt = begun.give_back(&mut self.outbox);
        // Only then the field knows the project that the choice is about.
        self.sync_composers(cx);
        let choice = composer.read(cx).folder_choice().clone();
        choice.update(cx, |choice, cx| choice.pick_again(begun.folder, window, cx));
        self.give_back(&composer, prompt.unwrap_or_default(), window, cx);
        if self.shows_tab(&composer) {
            composer.update(cx, |composer, cx| composer.focus(window, cx));
        }
        self.keep_as_new_task(&composer, &thread, cx);
        if let Some(own) = begun.made {
            self.take_folder_away(composer, thread, own, window, cx);
        }
        cx.notify();
    }

    fn shows_tab(&self, composer: &Entity<Composer>) -> bool {
        self.page == Page::Sessions && self.tabs.get(self.active).is_some_and(|tab| &tab.composer == composer)
    }

    /// Nothing was done in the folder that was made for the task, so it goes. The next prompt waits for that, or its branch would still be there.
    fn take_folder_away(&mut self, composer: Entity<Composer>, thread: String, own: Own, window: &mut Window, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else { return };
        let Some(tab) = self.tabs.iter_mut().find(|tab| tab.composer == composer) else { return };
        // The calls come to their end also when the tab is closed meanwhile.
        let taking = core.spawn(calls::take_away(core.client.clone(), thread, own));
        let (tell, clears) = oneshot::channel();
        tab.clears = Some(clears);
        let choice = composer.read(cx).folder_choice().downgrade();
        cx.spawn_in(window, async move |_, cx| {
            let stays = taking.await.flatten();
            if let Some(branch) = stays.clone() {
                let _ = choice.update(cx, |choice, cx| {
                    if choice.is_own(cx) {
                        choice.go_on_with(branch, cx);
                    }
                });
            }
            let _ = tell.send(stays);
        })
        .detach();
    }

    /// The core has answered the first prompt of a task. The tab may be a new task again by then, and have sent another one.
    #[expect(clippy::too_many_arguments, reason = "what `sent` is told, and of which session")]
    pub(super) fn first_sent(
        &mut self,
        thread: &str,
        composer: &Entity<Composer>,
        result: Option<Result<(), ClientError>>,
        name: String,
        prompt: Prompt,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.tabs.iter().any(|tab| &tab.composer == composer && tab.thread_id.as_deref() == Some(thread)) {
            return self.sent(composer, result, Some(name), prompt, window, cx);
        }
        if !matches!(result, Some(Ok(())))
            && let Some(prompt) = self.outbox.answered(&[name], prompt)
        {
            composer.update(cx, |composer, cx| composer.take_back(prompt, window, cx));
        }
    }

    /// Deletes a session or puts it away, because the person said so: its tab closes then, whatever else happens to it.
    pub(super) fn part_from<F>(&mut self, thread: String, end: impl FnOnce(Arc<Client>, String) -> F, cx: &mut Context<Self>)
    where
        F: Future<Output = Result<(), ClientError>> + Send + 'static,
    {
        let Some(core) = &self.core else { return };
        let ending = core.spawn(end(core.client.clone(), thread.clone()));
        self.parted.insert(thread.clone());
        cx.spawn(async move |this, cx| {
            let result = ending.await;
            let _ = this.update(cx, |shell, cx| {
                shell.stays_or_goes(&thread, matches!(result, Some(Ok(()))));
                shell.report(result, cx);
            });
        })
        .detach();
    }

    /// One that did not go is like any other again.
    pub(super) fn stays_or_goes(&mut self, thread: &str, goes: bool) {
        if !goes {
            self.parted.remove(thread);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

    use super::*;

    fn prompt(text: &str) -> Prompt {
        Prompt { text: text.into(), attachments: attachments::long_text(&"x".repeat(2000)).into_iter().collect(), lost: false }
    }

    fn begun(outbox: &mut Outbox) -> (Begun, String) {
        let name = outbox.send(prompt("add the discount"));
        (Begun::new(name.clone(), None, Picks::default(), None), name)
    }

    #[test]
    fn only_a_task_that_began_here_and_has_nothing_in_it_is_new_again() {
        assert_eq!(then(true, true, false), Then::IsNewAgain);
        assert_eq!(then(true, true, true), Then::Closes, "the person deleted it while it stopped");
        assert_eq!(then(true, false, false), Then::Closes, "another device deleted it, or its feed was lost");
        assert_eq!(then(false, true, false), Then::Closes, "it was opened from the list, and nobody here knows how it began");
    }

    #[test]
    fn the_prompt_is_back_once_whatever_comes_first() {
        // The lane goes, and then the stop is answered, and the start.
        let mut outbox = Outbox::default();
        let (mut task, name) = begun(&mut outbox);
        let back = task.give_back(&mut outbox).expect("nobody else has it");
        assert_eq!((back.text.as_str(), back.attachments.len()), ("add the discount", 1), "with what was pasted");
        assert!(outbox.answered(std::slice::from_ref(&name), prompt("add the discount")).is_none(), "the answer brings no second one");
        assert!(outbox.answered(&[name], prompt("add the discount")).is_none());
        // The stop is answered, and then the lane goes.
        let (mut task, name) = begun(&mut outbox);
        assert!(outbox.answered(&[name], prompt("add the discount")).is_some());
        assert!(task.give_back(&mut outbox).is_none(), "it is in the field already");
    }

    #[test]
    fn the_first_prompt_stays_where_it_is_once_the_person_went_on() {
        let mut outbox = Outbox::default();
        let (mut task, _) = begun(&mut outbox);
        task.went_on();
        assert!(task.give_back(&mut outbox).is_none());
    }

    #[test]
    fn a_folder_that_was_there_before_the_task_is_not_taken_away() {
        let own = || Some(Own { entry: "fix".into(), folder: "/w".into(), branch: Some("fix".into()), from: Some("main".into()), project: "/p".into() });
        assert!(Begun::new("a".into(), None, Picks::default(), own()).made.is_some());
        assert!(Begun::new("a".into(), None, Picks::on("fix"), own()).made.is_none());
    }
}
