//! What the core and the process of the engine say to each other: one JSON value a line, over the process's standard streams.
//!
//! They take turns. The engine works until the script waits for its agents, says so, and hears one answer. The core believes
//! nothing it is told (`run.rs`): a script may have broken the process it runs in.

use std::io;
use std::io::BufRead;
use std::io::Read;

use serde::Deserialize;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::host::AgentCall;
use crate::run::Limits;
use crate::run::RunError;
use crate::script::Meta;
use crate::script::ScriptError;

/// The longest line the core reads. The longest there can be is a call: a prompt and options of [`Limits::MOST`] bytes each, of
/// which JSON makes six times as many when they are all control characters.
pub(crate) const LONGEST_LINE: u64 = 16 << 20;

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum ToEngine {
    /// The first message: a script to check, which is not run yet.
    Read {
        source: String,
        guard: Guard,
    },
    Begin(Begin),
    /// The script goes on. It answers [`FromEngine::Waits`].
    Answer(Heard),
    /// What an agent answered to a call with a schema. This comes at any time.
    Check {
        index: u32,
        text: String,
    },
}

/// What the process holds itself to.
#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Guard {
    /// Milliseconds of processor time without a word to the core.
    pub computing: u64,
    /// Bytes of memory, where the system has no bound for it.
    pub memory: u64,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Begin {
    pub args: Value,
    pub budget: Option<u64>,
    pub spent: u64,
    pub limits: Limits,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Heard {
    pub index: u32,
    pub reply: Reply,
    /// Tokens spent by now, which the script can ask for until it hears the next answer.
    pub spent: u64,
}

/// What a call gives the script.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Reply {
    Answered(Value),
    Nothing,
    Threw(String),
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum FromEngine {
    /// The answer to [`ToEngine::Read`].
    Script(Result<Meta, ScriptError>),
    Phase(String),
    Log(String),
    Ask(AgentCall),
    /// The value in an answer, or a complaint for the agent.
    Checked {
        index: u32,
        result: Result<Value, String>,
    },
    /// The script can do nothing more without an answer.
    Waits,
    /// The last message.
    Ended(Result<Value, RunError>),
}

pub(crate) fn line(message: &impl Serialize) -> io::Result<Vec<u8>> {
    let mut line = serde_json::to_vec(message)?;
    line.push(b'\n');
    Ok(line)
}

/// The next message, and `None` at the end of the stream, where the line it broke off in is none.
pub(crate) fn read<T: DeserializeOwned>(input: &mut impl BufRead, longest: u64) -> io::Result<Option<T>> {
    let mut line = Vec::new();
    input.by_ref().take(longest).read_until(b'\n', &mut line)?;
    if line.last() == Some(&b'\n') {
        return Ok(Some(serde_json::from_slice(&line)?));
    }
    if line.len() as u64 == longest { Err(io::Error::new(io::ErrorKind::InvalidData, format!("a line of more than {longest} bytes"))) } else { Ok(None) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_that_never_ends_and_one_that_breaks_off_are_no_messages() {
        let whole = line(&FromEngine::Log("one\ntwo".to_owned())).unwrap();
        assert_eq!(whole.iter().filter(|byte| **byte == b'\n').count(), 1);
        let mut input = &whole[..];
        assert!(matches!(read(&mut input, 100), Ok(Some(FromEngine::Log(text))) if text == "one\ntwo"));
        assert!(matches!(read::<FromEngine>(&mut input, 100), Ok(None)));
        assert!(matches!(read::<FromEngine>(&mut &whole[..whole.len() - 1], 100), Ok(None)));
        assert!(read::<FromEngine>(&mut &whole[..], 10).is_err());
        assert!(read::<FromEngine>(&mut &b"{\"other\":1}\n"[..], 100).is_err());
    }
}
