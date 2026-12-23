//! The prompts this window has sent, for as long as the core may still give one back: another device stopped its turn before
//! anything came of it, or it waited in the queue and cannot go to the model. The core then tells every window of the thread, by
//! the names the prompts went under and without what was attached to them (`thread/promptRestore`), so the window that sent one
//! knows it here and puts it back as it was, once. Of a prompt that an earlier run of the app sent, its words alone come back.

use std::collections::VecDeque;

use coy_presentation::HandedBack;
use mixdog_app_server_client::engine::new_op_id;

use crate::attachments::{self, Prompt};
use crate::connection::DEVICE;

/// The oldest prompt is forgotten when there are more, or when more is attached to them all.
const PROMPTS: usize = 128;
const ATTACHED_BYTES: usize = 64 * 1024 * 1024;

/// Each prompt under its name; `None` once it is back in the field, or on its way there, whoever sent it.
#[derive(Default)]
pub struct Outbox(VecDeque<(String, Option<Prompt>)>);

impl Outbox {
    /// Remembers a prompt that is about to go. The core is to know it by the name this answers (`clientSubmissionId`).
    pub fn send(&mut self, prompt: Prompt) -> String {
        let name = format!("coy-desktop-{}", new_op_id());
        self.0.push_back((name.clone(), Some(prompt)));
        while self.0.len() > PROMPTS || (self.0.len() > 1 && self.attached() > ATTACHED_BYTES) {
            self.0.pop_front();
        }
        name
    }

    fn attached(&self) -> usize {
        self.0.iter().filter_map(|(_, prompt)| prompt.as_ref()).flat_map(|prompt| &prompt.attachments).map(|it| it.size()).sum()
    }

    /// Takes a prompt out because this window asks the core for it, so that what the core tells of it to all is no news: not of one
    /// that this run did not send either.
    pub fn take(&mut self, name: &str) -> Option<Prompt> {
        if let Some((_, prompt)) = self.0.iter_mut().find(|(sent, _)| sent == name) {
            return prompt.take();
        }
        self.0.push_back((name.to_owned(), None));
        None
    }

    /// Remembers a prompt again that was asked for and did not come. One without its content is not known here any more.
    pub fn keep(&mut self, name: &str, prompt: Option<Prompt>) {
        match self.0.iter_mut().find(|(sent, _)| sent == name) {
            Some((_, sent)) if prompt.is_some() => *sent = prompt,
            _ => self.0.retain(|(sent, _)| sent != name),
        }
    }

    /// What to put into the field of what an answer gives back under these names: the prompt as this window sent it, where the core
    /// has its attachments in another order, or the answer for one of another window. `None` when it is back already.
    pub fn answered(&mut self, names: &[String], answer: Prompt) -> Option<Prompt> {
        if !self.0.iter().any(|(sent, _)| names.contains(sent)) {
            return Some(answer);
        }
        let (prompt, all) = self.mine(names)?;
        Some(if all { prompt } else { answer })
    }

    /// What the core gives back unasked, when this window sent it and does not have it back yet. The words are all there is of one
    /// that is for this device and not known here: an earlier run sent it, or it was forgotten.
    pub fn offered(&mut self, offer: &HandedBack) -> Option<Prompt> {
        if !self.0.iter().any(|(sent, _)| offer.ids.contains(sent)) {
            let words = Prompt { text: attachments::shown(&offer.text), attachments: Vec::new(), lost: false };
            return Some(words).filter(|words| offer.device == DEVICE && !words.is_empty());
        }
        let (mut prompt, all) = self.mine(&offer.ids)?;
        // Beside another window's prompts, whose words are in the offer alone.
        if !all {
            prompt.text = attachments::shown(&offer.text);
        }
        Some(prompt)
    }

    /// Takes the prompts of these names out, as one, and says whether they were all here.
    fn mine(&mut self, names: &[String]) -> Option<(Prompt, bool)> {
        let mine: Vec<Prompt> = self.0.iter_mut().filter(|(sent, _)| names.contains(sent)).filter_map(|(_, prompt)| prompt.take()).collect();
        let all = mine.len() == names.len();
        Some((mine.into_iter().rev().reduce(|after, before| before.before(after))?, all))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prompt(text: &str) -> Prompt {
        Prompt { text: text.into(), attachments: attachments::long_text(&"x".repeat(2000)).into_iter().collect(), lost: false }
    }

    fn offer(ids: &[&String], text: &str) -> HandedBack {
        HandedBack { id: "restore-1".into(), ids: ids.iter().map(|id| id.to_string()).collect(), text: text.into(), device: "Phone".into() }
    }

    fn for_this_device(ids: &[&String], text: &str) -> HandedBack {
        HandedBack { device: DEVICE.into(), ..offer(ids, text) }
    }

    #[test]
    fn a_prompt_comes_back_once_and_with_what_was_attached() {
        let mut outbox = Outbox::default();
        let (one, two) = (outbox.send(prompt("one")), outbox.send(prompt("two")));
        assert_ne!(one, two);
        assert!(outbox.offered(&offer(&[&"of-another-window".into()], "hello")).is_none());
        let back = outbox.offered(&offer(&[&one, &two], "one\n[Pasted text #1 +1 lines]\ntwo\n[Pasted text #1 +1 lines]")).unwrap();
        assert_eq!((back.text.as_str(), back.attachments.len()), ("one\ntwo", 2));
        assert!(outbox.offered(&offer(&[&one, &two], "one")).is_none(), "every snapshot repeats the offer");
        assert!(outbox.answered(&[one], prompt("one")).is_none(), "nor does an answer bring it again");

        let mine = outbox.send(prompt("mine"));
        let beside = outbox.offered(&offer(&[&"of-another-window".into(), &mine], "theirs\nmine\n[Pasted text #1 +1 lines]")).unwrap();
        assert_eq!((beside.text.as_str(), beside.attachments.len()), ("theirs\nmine", 1), "no words are lost");
    }

    #[test]
    fn the_words_of_a_prompt_from_an_earlier_run_come_back() {
        let (mut outbox, earlier) = (Outbox::default(), "coy-desktop-earlier".to_owned());
        let back = outbox.offered(&for_this_device(&[&earlier], "look at this\n[Pasted text #1 +1 lines]")).unwrap();
        assert_eq!((back.text.as_str(), back.attachments.len()), ("look at this", 0));
        assert!(outbox.offered(&offer(&[&earlier], "look at this")).is_none(), "it is for another device");
        assert!(outbox.offered(&for_this_device(&[&earlier], "[Image #1]")).is_none(), "nothing is left of it");

        // Its own button takes it out of the queue, and the core tells that to all, this device among them.
        assert!(outbox.take(&earlier).is_none(), "the answer brings it");
        assert!(outbox.offered(&for_this_device(&[&earlier], "look at this")).is_none(), "and nothing else");
        // It had left the queue. Another device may still stop its turn.
        outbox.keep(&earlier, None);
        assert!(outbox.offered(&for_this_device(&[&earlier], "look at this")).is_some());

        let mine = outbox.send(prompt("mine"));
        assert_eq!(outbox.offered(&for_this_device(&[&mine], "mine")).unwrap().attachments.len(), 1, "this run has all of it");
        assert!(outbox.offered(&for_this_device(&[&mine], "mine")).is_none(), "once");
    }

    #[test]
    fn what_this_window_asks_for_is_not_offered_to_it_as_well() {
        let mut outbox = Outbox::default();
        let stopped = outbox.send(prompt("stopped"));
        let answer = || Prompt { text: "as the core has it".into(), attachments: Vec::new(), lost: false };
        let back = outbox.answered(std::slice::from_ref(&stopped), answer()).unwrap();
        assert_eq!((back.text.as_str(), back.attachments.len()), ("stopped", 1), "as it was sent");
        assert!(outbox.offered(&offer(&[&stopped], "stopped")).is_none());
        let theirs = outbox.answered(&["of-another-window".into()], answer());
        assert_eq!(theirs.unwrap().text, "as the core has it", "it is asked for here, so it comes here");

        let waiting = outbox.send(prompt("waiting"));
        let asked = outbox.take(&waiting);
        assert!(asked.is_some() && outbox.offered(&offer(&[&waiting], "waiting")).is_none());
        // It had left the queue: another device may still stop its turn.
        outbox.keep(&waiting, asked);
        assert_eq!(outbox.offered(&offer(&[&waiting], "waiting")).unwrap().text, "waiting");
    }

    #[test]
    fn old_prompts_are_forgotten() {
        let mut outbox = Outbox::default();
        let first = outbox.send(prompt("first"));
        for _ in 0..PROMPTS {
            outbox.send(prompt("later"));
        }
        assert_eq!(outbox.0.len(), PROMPTS);
        assert!(outbox.offered(&offer(&[&first], "first")).is_none());
        let large =
            || Prompt { text: String::new(), attachments: attachments::long_text(&"x".repeat(ATTACHED_BYTES / 2 + 1)).into_iter().collect(), lost: false };
        outbox.send(large());
        outbox.send(large());
        assert_eq!(outbox.0.len(), 1, "what is attached takes memory");
    }
}
