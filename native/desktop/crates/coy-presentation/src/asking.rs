//! The running commands that wait for a person: what each of them asks, and what the person answers (the core's section
//! `shellPrompts`, ADR 0045). Such a question lives and ends with its command, whether or not a turn goes on.

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use mixdog_app_protocol::v2::shell_prompt::{ShellPromptReplyResponse, ShellPrompts};
use mixdog_app_protocol::v2::thread::ThreadBackgroundTerminalOutputResponse;
use mixdog_app_server_client::{ClientError, FoldStore, ProtocolClient, ProtocolClientExt};
use mixdog_protocol::SectionName;
use serde::Deserialize;
use serde_json::json;

pub use mixdog_app_protocol::v2::shell_prompt::{ShellPrompt, ShellPromptAction, ShellPromptCertainty, ShellPromptKind, ShellPromptOutcome};

/// What the person says to a command that waits.
#[derive(Clone, PartialEq, Eq)]
pub enum CommandReply {
    /// One line, as if it were typed. An empty one is Enter alone.
    Answer(String),
    /// The same for a password or a code: the core keeps it out of everything but the command.
    Secret(String),
    Act(ShellPromptAction),
}

/// A question may ask for a secret that nobody took for one.
impl fmt::Debug for CommandReply {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Answer(_) => f.write_str("Answer(…)"),
            Self::Secret(_) => f.write_str("Secret(…)"),
            Self::Act(action) => f.debug_tuple("Act").field(action).finish(),
        }
    }
}

/// Whether what is typed for it must not be seen.
pub fn is_secret(kind: ShellPromptKind) -> bool {
    matches!(kind, ShellPromptKind::Password | ShellPromptKind::Code)
}

/// Whether the conversation of `thread` shows the question: the one that the person talks to, and that of the agent whose command it is.
pub fn is_asked_in(prompt: &ShellPrompt, thread: &str) -> bool {
    prompt.thread_id.as_str() == thread || prompt.origin_thread_id.as_ref().is_some_and(|origin| origin.as_str() == thread)
}

/// The two words that a question names in its brackets, as it spells them (`[Y/n]`, `(yes/no)`): what each button types.
pub fn yes_and_no(question: &str) -> Option<(&str, &str)> {
    let word = |text: &str, first: char| text.chars().next().is_some_and(|c| c.eq_ignore_ascii_case(&first)) && text.chars().all(char::is_alphanumeric);
    question.match_indices(['[', '(']).find_map(|(at, _)| {
        let inside = &question[at + 1..];
        let inside = &inside[..inside.find([']', ')'])?];
        let (yes, no) = inside.split_once(['/', ',', '|'])?;
        let (yes, no) = (yes.trim(), no.trim());
        (word(yes, 'y') && word(no, 'n')).then_some((yes, no))
    })
}

/// What waits now, in the order it was asked.
pub fn read(store: &dyn FoldStore) -> Vec<Arc<ShellPrompt>> {
    let section = store.section(SectionName::ShellPrompts, None);
    let prompts = section.and_then(|entry| ShellPrompts::deserialize(entry.value).ok()).map(|section| section.prompts);
    prompts.unwrap_or_default().into_iter().map(Arc::new).collect()
}

pub async fn reply(client: &dyn ProtocolClient, prompt: &str, reply: &CommandReply) -> Result<ShellPromptReplyResponse, ClientError> {
    let (method, params) = match reply {
        CommandReply::Answer(text) => ("shell/prompt/answer", json!({ "promptId": prompt, "text": text })),
        CommandReply::Secret(secret) => ("shell/prompt/provideSecret", json!({ "promptId": prompt, "secret": secret })),
        CommandReply::Act(action) => ("shell/prompt/act", json!({ "promptId": prompt, "action": action })),
    };
    client.call_typed(method, &params, Default::default()).await
}

/// How many lines stand over a question, and how much of the output is read for them.
const LINES: usize = 5;
const TAIL: u64 = 4_096;
/// Past the end of any output. The core answers such a request with where the output ends.
const PAST_THE_END: u64 = (1 << 53) - 1;

/// The question is told before what was written ahead of it can be read: half a second later, as a rule.
const LOOKS: usize = 10;
const BETWEEN: Duration = Duration::from_millis(250);

/// The last lines that the command wrote before it asked: often they say what the question is about. Without them it is what the command
/// said to the last answer.
pub async fn lines_before(client: &dyn ProtocolClient, prompt: &ShellPrompt) -> Vec<String> {
    for look in 0..LOOKS {
        if look > 0 {
            tokio::time::sleep(BETWEEN).await;
        }
        let Some(lines) = read_lines(client, prompt).await else { break };
        // While what the command said to the last answer is not among them, they are older than that.
        let is_whole = prompt.reply.as_deref().is_none_or(|reply| lines.iter().any(|line| line.contains(reply.trim())));
        if !lines.is_empty() && is_whole {
            return lines;
        }
    }
    prompt.reply.iter().cloned().collect()
}

/// The end of the output as it can be read now; `None` when the core has none of the command.
async fn read_lines(client: &dyn ProtocolClient, prompt: &ShellPrompt) -> Option<Vec<String>> {
    let owner = prompt.origin_thread_id.as_ref().unwrap_or(&prompt.thread_id);
    let from = async |offset: u64| {
        let params = json!({ "threadId": owner, "taskId": prompt.task_id, "offset": offset });
        let answer: Result<ThreadBackgroundTerminalOutputResponse, _> =
            client.call_typed("thread/backgroundTerminals/output", &params, Default::default()).await;
        answer.ok().filter(|answer| answer.found)
    };
    // The whole of it can be half a megabyte.
    let end = from(PAST_THE_END).await?.next_offset;
    if end == 0 {
        return Some(Vec::new());
    }
    Some(last_lines(&from(end.saturating_sub(TAIL)).await?.text, &prompt.question))
}

fn last_lines(text: &str, question: &str) -> Vec<String> {
    let plain = mixdog_termtext::strip::strip_ansi(text);
    // What a program writes over in its line is gone.
    let lines = plain.split('\n').map(|line| line.trim_end().rsplit('\r').next().unwrap_or_default().trim_end());
    let mut lines: Vec<&str> = lines.filter(|line| !line.is_empty()).collect();
    if lines.last().is_some_and(|line| line.ends_with(question.trim_end())) {
        lines.pop();
    }
    lines[lines.len().saturating_sub(LINES)..].iter().map(|line| (*line).to_owned()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_buttons_type_what_the_question_spells() {
        assert_eq!(yes_and_no("Do you want to continue? [Y/n]"), Some(("Y", "n")));
        assert_eq!(yes_and_no("Overwrite (1 file)? ( yes | no )"), Some(("yes", "no")));
        assert_eq!(yes_and_no("Continue connecting (yes/no/[fingerprint])?"), None, "that has a third answer");
        for question in ["Name (your own): ", "Sure? [", "Pick [a/b]", "Password:"] {
            assert_eq!(yes_and_no(question), None, "{question}");
        }
    }

    #[test]
    fn the_lines_before_a_question_are_what_a_person_would_see() {
        let text = "one\r\n\u{1b}[32mtwo\u{1b}[0m\n\n10 %\r55 %\r100 %\nthree\nfour\nfive\nDo it? [y/N] ";
        assert_eq!(last_lines(text, "Do it? [y/N]"), ["two", "100 %", "three", "four", "five"]);
        assert_eq!(last_lines("Password:", "Password:"), [""; 0]);
    }

    #[test]
    fn a_reply_does_not_show_in_a_log() {
        assert_eq!(format!("{:?}", [CommandReply::Answer("hunter2".into()), CommandReply::Secret("hunter2".into())]), "[Answer(…), Secret(…)]");
    }
}
