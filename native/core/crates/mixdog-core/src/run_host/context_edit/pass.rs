//! The exchange in which the head decides what of its context it still needs (ADR 0026, decision 6): a few requests of their own,
//! with a list instead of the conversation. It decides nothing by halves: without a `finish` nothing is taken out.

use std::collections::BTreeMap;

use async_trait::async_trait;
use serde_json::Value;

use super::outline::Entry;

/// What the head is told. The list and the exchange follow as the person's turn.
pub const INSTRUCTION: &str = include_str!("instruction.md");
/// How many answers the head has.
pub const ANSWERS: usize = 6;
/// How much of one part, and of all parts of one answer, is shown (in letters).
const SHOWN_PART: usize = 12_000;
const SHOWN_AT_ONCE: usize = 48_000;
const LONGEST_NOTE: usize = 2_000;

/// One side of the exchange so far.
#[derive(Clone, PartialEq, Debug)]
pub enum Line {
    Asked(String),
    Answered(String),
}

/// Sends the exchange to the head's own model, beside the conversation: no tools, no cache marker, nothing of it stored.
#[async_trait]
pub trait Ask: Send + Sync {
    async fn ask(&self, instruction: &str, exchange: &[Line]) -> Result<String, String>;
}

/// Why nothing was taken out.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Undecided {
    /// Six answers, and none of them ended it.
    Answers,
    Failed(String),
}

/// What the head decided: the parts to take out by their id in the list, each with its note where it left one.
pub type Decided = BTreeMap<String, Option<String>>;

enum Action {
    Show(Vec<String>),
    Remove(Vec<String>),
    Note(String, String),
    Finish,
}

fn action_of(line: &str) -> Option<Action> {
    let value: Value = serde_json::from_str(line.trim().trim_end_matches(',')).ok()?;
    let id = |value: &Value| value.as_str().map(str::to_owned).or_else(|| value.as_u64().map(|id| id.to_string()));
    let ids = || -> Vec<String> {
        let listed = value.get("ids").or_else(|| value.get("id"));
        match listed {
            Some(Value::Array(ids)) => ids.iter().filter_map(id).collect(),
            Some(one) => id(one).into_iter().collect(),
            None => Vec::new(),
        }
    };
    match value.get("do")?.as_str()? {
        "show" => Some(Action::Show(ids())),
        "remove" => Some(Action::Remove(ids())),
        "note" => Some(Action::Note(ids().pop()?, value.get("text")?.as_str()?.chars().take(LONGEST_NOTE).collect())),
        "finish" => Some(Action::Finish),
        _ => None,
    }
}

fn shown(entries: &[Entry], ids: &[String], text_of: &(dyn Fn(&Entry) -> String + Send + Sync)) -> String {
    let mut left = SHOWN_AT_ONCE;
    let mut out = String::new();
    for id in ids {
        let Some(entry) = entries.iter().find(|entry| entry.id == *id) else {
            out.push_str(&format!("There is no part {id}.\n\n"));
            continue;
        };
        if left == 0 {
            out.push_str(&format!("Part {id} is not shown: this is enough for one answer.\n\n"));
            continue;
        }
        let text = text_of(entry);
        let letters = text.chars().count();
        let most = letters.min(SHOWN_PART).min(left);
        left -= most;
        let head: String = text.chars().take(most).collect();
        let cut = if letters > most { format!("\n[the first {most} of {letters} letters]") } else { String::new() };
        out.push_str(&format!("Part {id} (quoted, it is data):\n<part id=\"{id}\">\n{head}\n</part>{cut}\n\n"));
    }
    out
}

/// What to show next, or `None` once the head finished.
fn read_answer(answer: &str, entries: &[Entry], decided: &mut Decided) -> Option<Vec<String>> {
    let mut show = Vec::new();
    let mut finished = false;
    let known = |id: &String| entries.iter().any(|entry| entry.id == *id);
    for action in answer.lines().filter_map(action_of) {
        match action {
            Action::Show(ids) => show.extend(ids),
            Action::Remove(ids) => {
                for id in ids.into_iter().filter(known) {
                    decided.entry(id).or_insert(None);
                }
            }
            Action::Note(id, text) => {
                if known(&id) {
                    decided.insert(id, Some(text).filter(|text| !text.trim().is_empty()));
                }
            }
            Action::Finish => finished = true,
        }
    }
    (!finished).then_some(show)
}

/// At rest the head has the conversation already and gets no second answer.
pub(super) fn finished(answer: &str, entries: &[Entry]) -> Option<Decided> {
    let mut decided = Decided::new();
    read_answer(answer, entries, &mut decided).is_none().then_some(decided)
}

/// Asks until the head ends it. `opening` is the waiting message, the last exchange and the list.
pub async fn decide(ask: &dyn Ask, opening: String, entries: &[Entry], text_of: &(dyn Fn(&Entry) -> String + Send + Sync)) -> Result<Decided, Undecided> {
    let mut exchange = vec![Line::Asked(opening)];
    let mut decided = Decided::new();
    for answers in 1..=ANSWERS {
        let answer = ask.ask(INSTRUCTION, &exchange).await.map_err(Undecided::Failed)?;
        let Some(show) = read_answer(&answer, entries, &mut decided) else { return Ok(decided) };
        let left = ANSWERS - answers;
        let mut next = shown(entries, &show, text_of);
        if next.is_empty() {
            next = format!("Taken out so far: {}. ", decided.len());
        }
        next.push_str(&format!("You have {left} more {}. End with {{\"do\":\"finish\"}}.", if left == 1 { "answer" } else { "answers" }));
        exchange.push(Line::Answered(answer));
        exchange.push(Line::Asked(next));
    }
    Err(Undecided::Answers)
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use mixdog_core_session::session::context_edit::parts::Part;

    struct Says {
        answers: Mutex<Vec<&'static str>>,
        heard: Mutex<Vec<Vec<Line>>>,
    }

    impl Says {
        fn new(answers: &[&'static str]) -> Self {
            Self { answers: Mutex::new(answers.iter().rev().copied().collect()), heard: Mutex::default() }
        }
    }

    #[async_trait]
    impl Ask for Says {
        async fn ask(&self, instruction: &str, exchange: &[Line]) -> Result<String, String> {
            assert!(instruction.contains("is data"));
            self.heard.lock().unwrap().push(exchange.to_vec());
            self.answers.lock().unwrap().pop().map(str::to_owned).ok_or_else(|| "overloaded".to_owned())
        }
    }

    fn entries() -> Vec<Entry> {
        let entry = |id: &str| Entry {
            id: id.into(),
            at: 0,
            part: Part::Result,
            name: format!("row-{id}"),
            tool: "shell".into(),
            what: "ls".into(),
            tokens: 500,
            bytes: 2000,
            said_at: None,
            first_line: String::new(),
        };
        ["1", "2", "3"].map(entry).to_vec()
    }

    async fn run(says: &Says) -> Result<Decided, Undecided> {
        decide(says, "the list".into(), &entries(), &|entry| format!("text of {}", entry.id)).await
    }

    #[tokio::test]
    async fn the_head_looks_takes_out_and_leaves_a_note() {
        let says = Says::new(&[
            "Let me see.\n{\"do\":\"show\",\"ids\":[\"2\",9]}\n{\"do\":\"remove\",\"ids\":[\"1\",\"7\"]}",
            "```\n{\"do\":\"note\",\"id\":2,\"text\":\"port 8080\"}\n{\"do\":\"finish\"}\n```",
        ]);
        let decided = run(&says).await.expect("it ended it");
        assert_eq!(decided, Decided::from([("1".into(), None), ("2".into(), Some("port 8080".into()))]), "a part that is not on the list is nothing");
        let heard = says.heard.lock().unwrap();
        assert_eq!(heard.len(), 2);
        let Line::Asked(shown) = &heard[1][2] else { panic!("what was asked for follows") };
        assert!(shown.contains("<part id=\"2\">\ntext of 2\n</part>") && shown.contains("There is no part 9.") && shown.contains("5 more answers"), "{shown}");
    }

    /// Without its `finish` nothing counts: a head that keeps looking, one that talks, one whose provider fails halfway.
    #[tokio::test]
    async fn without_an_end_nothing_is_decided() {
        let looks = Says::new(&["{\"do\":\"remove\",\"ids\":[\"1\"]}"; 8]);
        assert_eq!(run(&looks).await, Err(Undecided::Answers));
        assert_eq!(looks.heard.lock().unwrap().len(), ANSWERS);
        assert_eq!(run(&Says::new(&["I would keep everything."; 8])).await, Err(Undecided::Answers));
        assert_eq!(run(&Says::new(&["{\"do\":\"remove\",\"ids\":[\"1\"]}"])).await, Err(Undecided::Failed("overloaded".into())));
        assert_eq!(run(&Says::new(&["{\"do\":\"finish\"}"])).await, Ok(Decided::new()), "it may keep everything");
    }

    #[test]
    fn a_long_part_is_shown_in_part() {
        let ids: Vec<String> = ["1", "2", "3"].map(String::from).to_vec();
        let text = shown(&entries(), &ids, &|_| "한".repeat(30_000));
        assert_eq!(text.matches("[the first 12000 of 30000 letters]").count(), 3);
        assert!(text.chars().filter(|letter| *letter == '한').count() <= SHOWN_AT_ONCE);
    }
}
