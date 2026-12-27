//! The commands that wait for the person, in the window: a card for each of them, and the answers on their way (ADR 0045).

use std::sync::Arc;

use coy_presentation::asking::{self, CommandReply, ShellPrompt, ShellPromptOutcome};
use gpui_kit::*;

use super::Shell;
use crate::command_card::CommandCard;
use crate::connection::{Core, LinkStatus};
use crate::strings::t;

impl Shell {
    /// Gives each command that waits its card, and takes away those of the commands that wait no more, with whatever was typed there.
    pub(super) fn follow_commands(&mut self, core: &Core, window: &mut Window, cx: &mut Context<Self>) {
        let asking = core.model.asking();
        let waits = |id: &str| asking.iter().any(|prompt| prompt.prompt_id == id);
        self.commands.retain(|id, _| waits(id));
        self.replying.retain(|id| waits(id));
        for prompt in asking {
            if !self.commands.get(&prompt.prompt_id).is_some_and(|card| card.read(cx).is_of(&prompt)) {
                self.show_command(core, prompt, window, cx);
            }
        }
    }

    fn show_command(&mut self, core: &Core, prompt: Arc<ShellPrompt>, window: &mut Window, cx: &mut Context<Self>) {
        let card = cx.new(|cx| CommandCard::new(prompt.clone(), window, cx));
        let id = prompt.prompt_id.clone();
        cx.subscribe(&card, {
            let id = id.clone();
            move |this, _, reply: &CommandReply, cx| this.reply_to_command(&id, reply.clone(), cx)
        })
        .detach();
        // Who writes a message is not interrupted. Otherwise the answer can be typed at once.
        let is_seen = self.tabs[self.active].thread_id.as_deref().is_some_and(|thread| asking::is_asked_in(&prompt, thread));
        if is_seen && window.is_window_active() && !self.is_written_in() {
            card.update(cx, |card, cx| card.take_keys(window, cx));
        }
        self.commands.insert(id.clone(), card);
        let client = core.client.clone();
        let reading = core.spawn(async move { asking::lines_before(&*client, &prompt).await });
        cx.spawn(async move |this, cx| {
            let Some(before) = reading.await else { return };
            let _ = this.update(cx, |shell, cx| {
                if let Some(card) = shell.commands.get(&id) {
                    card.update(cx, |card, cx| card.set_before(before, cx));
                }
            });
        })
        .detach();
    }

    /// The card of the command that waits the longest in the conversation, and how many wait there.
    pub(super) fn command_card(&self, thread: &str) -> Option<&Entity<CommandCard>> {
        let asking = self.core.as_ref()?.model.asking();
        asking.iter().filter(|prompt| asking::is_asked_in(prompt, thread)).find_map(|prompt| self.commands.get(&prompt.prompt_id))
    }

    /// Tells the cards whether they take an answer, and in how long a row they stand.
    pub(super) fn sync_commands(&self, cx: &mut Context<Self>) {
        let asking = self.core.as_ref().map(|core| core.model.asking()).unwrap_or_default();
        for prompt in &asking {
            if let Some(card) = self.commands.get(&prompt.prompt_id) {
                let open = self.state.status == LinkStatus::Ready && !self.replying.contains(&prompt.prompt_id);
                let waiting = asking.iter().filter(|other| other.thread_id == prompt.thread_id).count();
                card.update(cx, |card, cx| card.set_open(open, waiting, cx));
            }
        }
    }

    fn reply_to_command(&mut self, id: &str, reply: CommandReply, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else { return };
        if !self.replying.insert(id.to_owned()) {
            return;
        }
        if let Some(card) = self.commands.get(id) {
            card.update(cx, |card, cx| card.set_failed(false, cx));
        }
        let (model, id) = (core.model.clone(), id.to_owned());
        let replying = core.spawn({
            let id = id.clone();
            async move { model.reply_to_command(&id, &reply).await }
        });
        cx.spawn(async move |this, cx| {
            let answer = replying.await;
            let _ = this.update(cx, |shell, cx| {
                match answer {
                    Some(Ok(answer)) if answer.outcome == ShellPromptOutcome::Accepted => {}
                    // The command had gone on or was answered on another device: its card goes by itself.
                    Some(Ok(_)) => shell.notice = Some(t(cx, "Input was not sent.")),
                    Some(Err(error)) => {
                        // The error is of the connection or the core. What was typed is in none of them.
                        log::warn!("a command did not get its answer: {error}");
                        shell.replying.remove(&id);
                        if let Some(card) = shell.commands.get(&id) {
                            card.update(cx, |card, cx| card.set_failed(true, cx));
                        }
                    }
                    None => {}
                }
                shell.sync_commands(cx);
                cx.notify();
            });
        })
        .detach();
        self.sync_commands(cx);
    }
}
