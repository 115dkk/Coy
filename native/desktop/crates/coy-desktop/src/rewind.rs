//! The desktop supplies its way of starting a task, reads attachments into the composer and translates the shared answers.
use std::sync::Arc;

use coy_i18n::{Arg, Strings};
use coy_presentation::rewind as shared;
use coy_presentation::settings::Say;
use mixdog_app_protocol::v2::thread::{ThreadContextEditUndoResponse, UndoPromptOffer};
use mixdog_app_server_client::{CallOptions, ClientError, ProtocolClientExt, engine::Client};
use mixdog_protocol::ThreadSummary;
use serde_json::{Value, json};

use crate::attachments::{self, Prompt};
use crate::connection::Core;
pub use shared::{Back, Latest, Outlook, Point, RENAMED, Way, Went, change_turn, go_back, goes_on, outlook, point, settle_undo, unfinished};

pub type Told = shared::Told<String>;
pub type Asked = shared::Asked<String>;
pub type About = shared::About<String>;
pub type Left = shared::Left<String>;

fn say(strings: &Strings, words: Say) -> String {
    if words.own {
        return words.text;
    }
    let args = words
        .given
        .iter()
        .map(|(name, value)| {
            let arg = match name.as_str() {
                "count" => Arg::Int(value.parse().unwrap_or_default()),
                _ => Arg::Str(value),
            };
            (name.as_str(), arg)
        })
        .collect::<Vec<_>>();
    if args.is_empty() { strings.t(&words.text).into_owned() } else { strings.t_with(&words.text, &args) }
}

fn about(strings: &Strings, items: Vec<shared::About>) -> Vec<About> {
    items.into_iter().map(|item| About { name: say(strings, item.name), tag: item.tag.map(|tag| say(strings, tag)) }).collect()
}

pub fn told(strings: &Strings, it: shared::Told) -> Told {
    Told { line: say(strings, it.line), why: it.why.map(|why| say(strings, why)), about: about(strings, it.about) }
}

pub fn asked(strings: &Strings, it: shared::Asked) -> Asked {
    Asked {
        files: about(strings, it.files),
        ends: about(strings, it.ends),
        notes: it.notes.into_iter().map(|note| say(strings, note)).collect(),
        ways: it.ways,
    }
}

pub fn left(strings: &Strings, it: shared::Left) -> Left {
    match it {
        shared::Left::Stuck(line) => Left::Stuck(told(strings, line)),
        shared::Left::Over(line) => Left::Over(told(strings, line)),
    }
}

pub fn prompt_of(offer: &UndoPromptOffer) -> Prompt {
    attachments::returned(&shared::prompt_of(offer), "text")
}

impl Core {
    /// `thread/contextEdit/undo`: whether what the head took out of its context is in it again. It is not where a compaction took
    /// the place of that context.
    pub async fn undo_context_edit(client: Arc<Client>, thread: String, edit: String) -> Result<ThreadContextEditUndoResponse, ClientError> {
        client.call_typed("thread/contextEdit/undo", &json!({ "threadId": thread, "itemId": edit }), CallOptions::default()).await
    }

    pub async fn branch_off(
        client: Arc<Client>,
        thread: String,
        position: String,
        folder: Option<String>,
        route: Option<Value>,
        ultracode: Option<bool>,
    ) -> Result<(ThreadSummary, Prompt), shared::NoBranch> {
        let start = Core::start_thread(client.clone(), folder, route, ultracode);
        let failed = |error| log::warn!("an unfinished copy of a session stays: {error}");
        let (summary, answer) = shared::branch_off(client, thread, position, start, failed).await?;
        Ok((summary, attachments::returned(&answer, "text")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use coy_i18n::Locale;

    #[test]
    fn a_prompt_comes_back_from_an_undo_with_its_documents() {
        let part = json!({ "type": "file", "data": "JVBERi0=", "mimeType": "application/pdf", "filename": "plan.pdf" });
        let offer = json!({ "opId": "o", "device": "Coy", "text": "read this", "attachments": [part] });
        let prompt = prompt_of(&serde_json::from_value(offer).unwrap());
        assert_eq!((prompt.text.as_str(), prompt.attachments.len()), ("read this", 1));
        assert_eq!(prompt.attachments[0].name.as_ref(), "plan.pdf");
    }

    #[test]
    fn a_prompt_comes_back_from_an_undo_with_its_text_files_and_says_what_is_gone() {
        // The core's own answer over a message that Mixdog's composer sent, whose picture the store no longer had.
        let file = json!({
            "id": 1, "text": "The number is 42.\n", "attachmentRef": "3096", "sizeBytes": 18,
            "filename": "notes.md", "mimeType": "text/markdown", "source": "file"
        });
        let notice = "1 attachment was no longer available and dropped.";
        let offer = json!({
            "opId": "o", "device": "Coy", "text": "Compare them.\n\n[File #1: notes.md]\n[Image: image/png]", "pastedTexts": { "1": file }, "notice": notice
        });
        let prompt = prompt_of(&serde_json::from_value(offer).unwrap());
        assert_eq!((prompt.text.as_str(), prompt.attachments.len(), prompt.lost), ("Compare them.", 1, true));
        assert_eq!(prompt.attachments[0].name.as_ref(), "notes.md");
    }

    #[test]
    fn every_reason_is_in_the_catalogs() {
        let ko = Strings::new(Locale::Ko);
        for &key in shared::words::ALL {
            let words = Say { text: key.into(), given: vec![("count".into(), "2".into())], own: false };
            assert_ne!(say(&ko, words), key, "{key}");
        }
    }

    #[test]
    fn counts_are_numbers_and_a_files_name_is_not_a_key() {
        let result = json!({"status":"unchanged", "outcomes":[{"path":"Queued", "status":"left_untouched_changed_after_turn"}]});
        let answer = Ok(serde_json::from_value(json!({"undoResult":result})).unwrap());
        let line = shared::turn_told(true, &answer).unwrap();
        let en = told(&Strings::new(Locale::En), line.clone());
        assert_eq!(en.short(), "Nothing was reapplied, and 1 file was left as it is: Queued (changed after the undo)");
        assert_eq!(told(&Strings::new(Locale::Ko), line).about[0].name, "Queued");
    }
}
