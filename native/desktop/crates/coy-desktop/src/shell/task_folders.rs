//! What the window does for tasks with a folder of their own (`task_folder.rs`): it starts them, looks whether their folders are still there,
//! and asks what becomes of the folder when a session is archived or deleted.
//!
//! The settings, the changes and the button over the message field ask for these things by the functions here, which need no reference to
//! the window's own view. What they do happens once the caller is done.

use super::*;
use crate::confirm::{self, Choice, Question};
use crate::task_folder::calls::{self, Answer, Worker};
use crate::task_folder::clearing::{self, Target};
use crate::task_folder::refusal::Refusal;
use crate::task_folder::rules::{Holds, Own, Wanted};
use crate::widgets::{self, Look};

fn later(window: &mut Window, cx: &mut App, act: impl FnOnce(&mut Shell, &mut Window, &mut Context<Shell>) + 'static) {
    window.defer(cx, move |window, cx| {
        if let Some(shell) = windows::shell(cx) {
            shell.update(cx, |shell, cx| act(shell, window, cx));
        }
    });
}

/// Asks before the folder of a session is deleted. The session goes on in the project's folder.
pub fn delete_task_folder(thread: String, window: &mut Window, cx: &mut App) {
    later(window, cx, move |shell, window, cx| shell.ask_to_delete_folder(&thread, window, cx));
}

pub fn open_session(thread: String, window: &mut Window, cx: &mut App) {
    later(window, cx, move |shell, window, cx| {
        shell.show_page(Page::Sessions, cx);
        shell.show_session(thread, window, cx);
        shell.focus_message(window, cx);
    });
}

/// The same for a session that no list may have: that of a sub-agent, or one that was deleted since.
pub fn open_worked_session(thread: String, window: &mut Window, cx: &mut App) {
    later(window, cx, move |shell, window, cx| {
        shell.show_page(Page::Sessions, cx);
        shell.show_agents_session(thread, window, cx);
        shell.focus_message(window, cx);
    });
}

/// Begins a task that goes on with a branch, in the folder that has it.
pub fn go_on_with(project: String, branch: String, window: &mut Window, cx: &mut App) {
    later(window, cx, move |shell, window, cx| {
        shell.show_page(Page::Sessions, cx);
        shell.task_in(project, window, cx);
        if let Some(choice) = shell.tabs.get(shell.active).map(|tab| tab.composer.read(cx).folder_choice().clone()) {
            choice.update(cx, |choice, cx| choice.go_on_with(branch, cx));
        }
    });
}

/// The new tasks that are open already begin as the settings say now, too.
pub fn folder_settings_changed(cx: &mut App) {
    let shells = windows::all(cx).into_iter().map(|(_, shell)| shell);
    let choices: Vec<_> =
        shells.flat_map(|shell| shell.read(cx).tabs.iter().map(|tab| tab.composer.read(cx).folder_choice().clone()).collect::<Vec<_>>()).collect();
    for choice in choices {
        choice.update(cx, |choice, cx| choice.read_again(cx));
    }
}

/// Shows the changes of a project's folder, for which a new task is opened in it.
pub fn look_at_project(project: String, window: &mut Window, cx: &mut App) {
    later(window, cx, move |shell, window, cx| shell.task_in(project, window, cx));
}

/// The session that works in the folder of this name.
pub fn session_in(entry: &str, cx: &App) -> Option<String> {
    let shell = windows::shell(cx)?;
    let shell = shell.read(cx);
    let works = |thread: &&ThreadSummary| Own::of(thread).is_some_and(|own| own.entry == entry);
    shell.sessions.listed().into_iter().chain(shell.sessions.archived()).find(works).map(|thread| thread.id.0.clone())
}

/// What the person sees as its title.
pub fn title_of_folder(entry: &str, cx: &App) -> Option<String> {
    let thread = session_in(entry, cx)?;
    windows::shell(cx)?.read(cx).title_known(&thread)
}

/// The owner of a folder, when the folder can be deleted by way of its session: it works there, or has gone back to the project.
pub fn worker_of(owner: &str, entry: &str, cx: &App) -> Option<Worker> {
    let shell = windows::shell(cx)?;
    let workspace = shell.read(cx).sessions.get(owner)?.workspace.clone()?;
    let there = workspace["worktreeId"].as_str().is_none_or(|own| own == entry);
    let branch = workspace["branch"].as_str().filter(|_| there)?;
    Some(Worker { thread: owner.to_owned(), branch: branch.to_owned() })
}

/// What becomes of a session that has a folder.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Parting {
    Archive,
    Delete,
}

impl Shell {
    pub(super) fn own_folder(&self, thread: &str) -> Option<Own> {
        Own::of(self.sessions.get(thread)?)
    }

    /// The own folders of the open tabs' tasks: what a session's news may change without a word from its lane.
    pub(super) fn folders_of_tabs(&self) -> Vec<Option<Own>> {
        self.tabs.iter().map(|tab| self.own_folder(tab.thread_id.as_deref()?)).collect()
    }

    fn say_refusal(&mut self, refusal: &Refusal, cx: &mut Context<Self>) {
        let (words, detail) = refusal.words(&cx.global::<I18n>().0);
        let files = refusal.files().iter().take(5).cloned().collect::<Vec<_>>().join(", ");
        let more = detail.map(|detail| detail.to_string()).into_iter().chain((!files.is_empty()).then_some(files));
        self.notice = Some(std::iter::once(words.to_string()).chain(more).collect::<Vec<_>>().join(" ").into());
        cx.notify();
    }

    /// Opens a new task in this project.
    fn task_in(&mut self, project: String, window: &mut Window, cx: &mut Context<Self>) {
        self.new_task(window, cx);
        let composer = self.tabs[self.active].composer.clone();
        self.set_place(&composer, Place::Folder(project), window, cx);
        self.sync_composers(cx);
    }

    // ── a new task ──

    /// Starts the task whose first prompt this is in a folder of its own. When it does not come to it, the prompt goes back to its field.
    pub(super) fn begin_in_folder(
        &mut self,
        composer: Entity<Composer>,
        prompt: Prompt,
        wanted: Wanted,
        (folder, route, ultracode): (String, Option<serde_json::Value>, Option<bool>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(core) = self.core.clone() else { return };
        let (client, message) = (core.client.clone(), prompt.words());
        let clears = self.tabs.iter_mut().find(|tab| tab.composer == composer).and_then(|tab| tab.clears.take());
        let starting = core.spawn(async move {
            // The folder that this task had before goes first. When it stays, the task goes on there.
            let stays = if let Some(clears) = clears { clears.await.ok().flatten() } else { None };
            let wanted = if stays.is_some() { Wanted { name: None, carry: false, branch: stays, ..wanted } } else { wanted };
            let params = Core::task_params(&client, Some(folder.clone()), route, ultracode).await;
            calls::start(client, params, folder, wanted, message).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let started = starting.await;
            let _ = this.update_in(cx, |shell, window, cx| match started {
                Some(Err(refusal)) => shell.not_begun(composer, refusal, prompt, window, cx),
                started => shell.thread_started(composer, started.and_then(Result::ok).map(Ok), prompt, window, cx),
            });
        })
        .detach();
    }

    fn not_begun(&mut self, composer: Entity<Composer>, refusal: Refusal, prompt: Prompt, window: &mut Window, cx: &mut Context<Self>) {
        let goal = self.tabs.iter().find(|tab| tab.composer == composer).and_then(|tab| tab.goal).map(|minutes| (prompt.text.clone(), minutes));
        self.sent(&composer, None, None, prompt, window, cx);
        if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.composer == composer) {
            tab.goal_again = goal;
        }
        let choice = composer.read(cx).folder_choice().clone();
        match refusal {
            Refusal::Large(_) => {
                let about = refusal.words(&cx.global::<I18n>().0).0;
                let question = Question { title: t(cx, "Make a large folder"), about, confirm: t(cx, "Create"), look: ButtonVariant::Primary };
                confirm::ask(question, window, cx, move |window, cx| {
                    choice.update(cx, |choice, _| choice.allow_large());
                    composer.update(cx, |composer, cx| composer.send_typed(window, cx));
                });
            }
            refusal => {
                self.say_refusal(&refusal, cx);
                // It can be put right there.
                if matches!(refusal, Refusal::NameTaken(_) | Refusal::BadName | Refusal::Stays(_)) {
                    window.defer(cx, move |window, cx| choice.update(cx, |choice, cx| choice.set_open(true, window, cx)));
                }
            }
        }
    }

    // ── a folder that is gone ──

    /// Looks whether the folders of the open tasks are still there. Nobody tells of one that was deleted by hand.
    pub(super) fn look_at_task_folders(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let own = self.tabs.iter().filter_map(|tab| self.own_folder(tab.thread_id.as_deref()?));
        let folders: Vec<String> = own.map(|own| own.folder).collect();
        if !folders.is_empty() {
            self.ask_folders(folders, window, cx);
        }
    }

    /// Sends a prompt to a session once its folder is known to be there. Without it the agent would work nowhere.
    pub(super) fn send_to_folder(
        &mut self,
        folder: String,
        thread: String,
        composer: Entity<Composer>,
        prompt: Prompt,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut answers = project::look(vec![folder.clone()]);
        cx.spawn_in(window, async move |this, cx| {
            let there = answers.recv().await.is_none_or(|(_, there)| there);
            let _ = this.update_in(cx, |shell, window, cx| {
                shell.folders.answer(&folder, there);
                if there {
                    shell.send_turn(thread, composer, prompt, window, cx);
                } else {
                    composer.update(cx, |composer, cx| composer.take_back(prompt, window, cx));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Over the message field of a task whose folder is gone: that it is, and the two ways on.
    pub(super) fn gone_band(&self, thread: &str, app: &AppTheme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let own = self.own_folder(thread).filter(|own| self.folders.gone(&own.folder))?;
        let free = self.blocked_reason(cx).is_none();
        let button = |id: &'static str, label: SharedString, look: Look, again: bool, cx: &mut Context<Self>| {
            let (own, thread) = (own.clone(), thread.to_owned());
            widgets::button(id, label, look, free, app)
                .max_w_full()
                .when(free, |button| button.on_click(cx.listener(move |this, _, window, cx| this.go_on_without(thread.clone(), &own, again, window, cx))))
        };
        let again = own.branch.as_ref().map(|branch| {
            let label = t_with(cx, "Make it again from {{branch}}", &[("branch", Arg::Str(branch))]);
            button("folder-again", label, Look::Primary, true, cx)
        });
        let project = button("folder-project", t(cx, "Go on in the project folder"), Look::Plain, false, cx);
        let words = t(cx, "The folder of this task is gone, and with it what was in no commit. Its commits are still there.");
        let buttons = h_flex().flex_wrap().gap(px(8.)).children(again).child(project);
        let plate = widgets::notice("folder-gone", widgets::Weight::Warning, words, [buttons.into_any_element()], app);
        Some(div().w_full().pt(px(8.)).child(plate).into_any_element())
    }

    fn go_on_without(&mut self, thread: String, own: &Own, again: bool, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(core), Some(worker)) = (self.core.clone(), Worker::of(&thread, own)) else { return };
        let going = core.spawn(calls::go_on(core.client.clone(), worker, own.clone(), again));
        cx.spawn_in(window, async move |this, cx| {
            let answer = going.await;
            let _ = this.update_in(cx, |shell, window, cx| {
                shell.notice = None;
                if let Some(Err(refusal)) = &answer {
                    shell.say_refusal(refusal, cx);
                }
                shell.look_at_task_folders(window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    // ── a folder that is to go ──

    fn ask_to_delete_folder(&mut self, thread: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(core), Some(own)) = (self.core.clone(), self.own_folder(thread)) else { return };
        let target = Target { entry: own.entry.clone(), folder: own.folder.clone(), branch: own.branch.clone(), worker: Worker::of(thread, &own) };
        let shell = cx.weak_entity();
        let done = move |deleted: Answer<()>, _: &mut Window, cx: &mut App| {
            let _ = shell.update(cx, |shell, cx| {
                shell.notice = None;
                if let Err(refusal) = &deleted {
                    shell.say_refusal(refusal, cx);
                }
                cx.notify();
            });
        };
        clearing::ask(core, target, Rc::new(done), window, cx);
    }

    /// Archives or deletes a session that has a folder, once it is clear what becomes of that. `false` when it has none.
    pub(super) fn archive_with_folder(&mut self, thread: &str, title: &SharedString, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.part_with(Parting::Archive, thread, title, window, cx)
    }

    pub(super) fn delete_with_folder(&mut self, thread: &str, title: &SharedString, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.part_with(Parting::Delete, thread, title, window, cx)
    }

    fn part_with(&mut self, parting: Parting, thread: &str, title: &SharedString, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let (Some(core), Some(own)) = (self.core.clone(), self.own_folder(thread)) else { return false };
        let looking = core.spawn(calls::look_up(core.client.clone(), own.entry.clone()));
        let (thread, title) = (thread.to_owned(), title.clone());
        cx.spawn_in(window, async move |this, cx| {
            let Some(looked) = looking.await else { return };
            let _ = this.update_in(cx, |shell, window, cx| match looked {
                Ok((_, holds)) => shell.ask_what_becomes(parting, thread, title, own, holds, window, cx),
                // The core knows of no such folder any more, so nothing can become of it.
                Err(Refusal::FolderGone) => shell.part(parting, thread, None, cx),
                Err(refusal) => shell.say_refusal(&refusal, cx),
            });
        })
        .detach();
        true
    }

    #[expect(clippy::too_many_arguments, reason = "what was read before the question")]
    fn ask_what_becomes(&mut self, parting: Parting, thread: String, title: SharedString, own: Own, holds: Holds, window: &mut Window, cx: &mut Context<Self>) {
        let target = Target { entry: own.entry.clone(), folder: own.folder.clone(), branch: own.branch.clone(), worker: Worker::of(&thread, &own) };
        let mut told = clearing::told(&holds, &target, cx);
        let done_with = holds.is_done_with() && told.len() < 2;
        if done_with && parting == Parting::Archive {
            // Nothing is in it that is not in the project, so nobody has to be asked.
            return self.part(parting, thread, Some((own, Some(holds))), cx);
        }
        let (about, ways) = match parting {
            Parting::Delete if done_with => {
                told = vec![(t(cx, "The folder of the task is deleted, too. All of its work is in the project.").to_string(), Default::default())];
                (t_with(cx, "Delete {{name}} permanently? This cannot be undone.", &[("name", Arg::Str(&title))]), vec![("Delete", ButtonVariant::Danger)])
            }
            Parting::Delete => (
                t_with(cx, "Delete {{name}} permanently? This cannot be undone.", &[("name", Arg::Str(&title))]),
                vec![("Delete, and keep the folder", ButtonVariant::Default), ("Delete with the folder", ButtonVariant::Danger)],
            ),
            Parting::Archive => (
                t(cx, "This task has a folder of its own. Choose whether to keep it."),
                vec![("Archive, and keep the folder", ButtonVariant::Primary), ("Archive, and delete the folder", ButtonVariant::Danger)],
            ),
        };
        let heading = (!done_with).then(|| (t(cx, "When the folder is deleted:").to_string(), Default::default()));
        let choice = Choice {
            title: t(cx, if parting == Parting::Delete { "Delete" } else { "Archive" }),
            about,
            more: Some(clearing::drawn(heading.into_iter().chain(told).collect())),
            ways: ways.iter().map(|(label, look)| (t(cx, label), *look)).collect(),
        };
        let shell = cx.weak_entity();
        confirm::ask_which(choice, window, cx, move |way, _, cx| {
            let goes = done_with || way == 1;
            let _ = shell.update(cx, |shell, cx| shell.part(parting, thread, Some((own, goes.then_some(holds))), cx));
        });
    }

    /// Does it. The folder goes first when it is to go, as it was `seen`: the core holds it for a session that is deleted. A session that
    /// is deleted without it leaves it before, so that another task can have it.
    fn part(&mut self, parting: Parting, thread: String, folder: Option<(Own, Option<Holds>)>, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else { return };
        let client = core.client.clone();
        let of = thread.clone();
        self.parted.insert(of.clone());
        let parting = core.spawn(async move {
            match folder {
                Some((own, Some(seen))) => {
                    let gone = calls::delete(client.clone(), own.entry.clone(), Worker::of(&thread, &own), seen).await;
                    // What goes by itself may stay. What the person has chosen is told when it did not come to it.
                    gone?;
                }
                Some((own, None)) if parting == Parting::Delete => match calls::leave(client.clone(), thread.clone(), own.project).await {
                    // It is held until the core is started again, and stays in the list.
                    Err(Refusal::NoBranch) => {}
                    left => left?,
                },
                _ => {}
            }
            let parted = match parting {
                Parting::Archive => Core::archive(client, thread, true).await,
                Parting::Delete => Core::delete(client, thread).await,
            };
            parted.map_err(|error| Refusal::of(&error))
        });
        cx.spawn(async move |this, cx| {
            let answer = parting.await;
            let _ = this.update(cx, |shell, cx| {
                shell.notice = None;
                shell.stays_or_goes(&of, matches!(answer, Some(Ok(()))));
                if let Some(Err(refusal)) = &answer {
                    shell.say_refusal(refusal, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use crate::strings::tests::untranslated;

    #[test]
    fn the_ways_are_in_the_catalogs() {
        let ways =
            ["Delete, and keep the folder", "Delete with the folder", "Archive, and keep the folder", "Archive, and delete the folder", "Delete", "Archive"];
        let missing = untranslated(ways);
        assert!(missing.is_empty(), "{missing:#?}");
    }
}
