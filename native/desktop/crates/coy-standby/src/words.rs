//! What a later start and the Coy that runs say to each other: a line of JSON for each thing. The two can be of versions that are years apart, so
//! what one does not know it passes over, and nothing that is here changes its meaning.
//!
//! ```json
//! {"arguments": ["--fell-back-from", "0.2.0"], "token": "…"}
//! {"is": "starting"}
//! {"is": "open"}
//! {"is": "taken"}
//! ```
use std::ffi::{OsStr, OsString};
use std::io::{self, BufRead, Read, Write};

use serde_json::{Value, json};

/// No system starts a program with arguments that would be longer than this.
const LONGEST: u64 = 16 * 1024 * 1024;

/// What a start was given, by whoever started it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Given {
    pub arguments: Vec<OsString>,
    /// By this a desktop on Linux knows that the person has just started the program, and lets its window come to the front.
    pub token: Option<String>,
    /// The folder that it was started in, where the person can have meant that. Whoever starts it says so.
    pub folder: Option<OsString>,
}

impl Given {
    pub fn of_this_start() -> Self {
        let token = ["XDG_ACTIVATION_TOKEN", "DESKTOP_STARTUP_ID"].into_iter().find_map(|name| std::env::var(name).ok().filter(|token| !token.is_empty()));
        Self { arguments: std::env::args_os().skip(1).collect(), token, folder: None }
    }

    pub(crate) fn say(&self, to: &mut impl Write) -> io::Result<()> {
        let arguments: Vec<_> = self.arguments.iter().map(|argument| write_argument(argument)).collect();
        say(to, &json!({ "arguments": arguments, "token": self.token, "folder": self.folder.as_deref().map(write_argument) }))
    }

    pub(crate) fn hear(from: &mut impl BufRead) -> io::Result<Self> {
        let said = hear(from)?.ok_or(io::ErrorKind::UnexpectedEof)?;
        let arguments = said["arguments"].as_array().into_iter().flatten().filter_map(read_argument).collect();
        Ok(Self { arguments, token: said["token"].as_str().map(str::to_owned), folder: read_argument(&said["folder"]) })
    }
}

/// What the Coy that runs says to a later start, some time after the other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Word {
    /// It is there, and has got no further yet.
    Starting,
    /// It can take over from now on.
    Open,
    /// It has taken over: the later start is not needed any more.
    Taken,
    /// It does not take over, because it ends. It is gone when the line is.
    Ending,
}

impl Word {
    const ALL: [(Word, &str); 4] = [(Word::Starting, "starting"), (Word::Open, "open"), (Word::Taken, "taken"), (Word::Ending, "ending")];

    pub(crate) fn say(self, to: &mut impl Write) -> io::Result<()> {
        let name = Self::ALL.iter().find(|(word, _)| *word == self).map(|(_, name)| name);
        say(to, &json!({ "is": name }))
    }

    /// The next one that this version knows. `None` when nothing follows.
    pub(crate) fn hear(from: &mut impl BufRead) -> Option<Self> {
        loop {
            let said = hear(from).ok()??;
            if let Some((word, _)) = Self::ALL.iter().find(|(_, name)| said["is"] == **name) {
                return Some(*word);
            }
        }
    }
}

fn say(to: &mut impl Write, what: &Value) -> io::Result<()> {
    to.write_all(format!("{what}\n").as_bytes())?;
    to.flush()
}

fn hear(from: &mut impl BufRead) -> io::Result<Option<Value>> {
    let mut line = Vec::new();
    if from.take(LONGEST).read_until(b'\n', &mut line)? == 0 {
        return Ok(None);
    }
    Ok(Some(serde_json::from_slice(&line)?))
}

/// A text, or where it is none its units: the bytes on Linux, and what stands for UTF-16 on Windows.
fn write_argument(argument: &OsStr) -> Value {
    argument.to_str().map_or_else(|| json!(units(argument)), Value::from)
}

fn read_argument(argument: &Value) -> Option<OsString> {
    if let Some(text) = argument.as_str() {
        return Some(text.into());
    }
    from_units(argument.as_array()?.iter().map(|unit| unit.as_u64()?.try_into().ok()).collect::<Option<_>>()?)
}

#[cfg(unix)]
fn units(argument: &OsStr) -> &[u8] {
    std::os::unix::ffi::OsStrExt::as_bytes(argument)
}

#[cfg(unix)]
fn from_units(units: Vec<u8>) -> Option<OsString> {
    Some(std::os::unix::ffi::OsStringExt::from_vec(units))
}

#[cfg(windows)]
fn units(argument: &OsStr) -> Vec<u16> {
    std::os::windows::ffi::OsStrExt::encode_wide(argument).collect()
}

#[cfg(windows)]
fn from_units(units: Vec<u16>) -> Option<OsString> {
    Some(std::os::windows::ffi::OsStringExt::from_wide(&units))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_start_was_given_comes_over_as_it_was() {
        #[cfg(unix)]
        let odd = from_units(vec![b'a', 0xff, b'\n']).unwrap();
        #[cfg(windows)]
        let odd = from_units(vec![0x61, 0xd800]).unwrap();
        for given in [
            Given::default(),
            Given {
                arguments: ["", "--open", r#"C:\a "b"\"#, "한글\n", " "].map(OsString::from).into(),
                token: Some("a_TIME17".into()),
                folder: Some("/home/a/내 프로젝트".into()),
            },
            Given { arguments: vec![odd.clone()], token: None, folder: Some(odd) },
        ] {
            let mut line = Vec::new();
            given.say(&mut line).unwrap();
            assert_eq!(line.iter().filter(|byte| **byte == b'\n').count(), 1, "one line, whatever is in it");
            assert_eq!(Given::hear(&mut &line[..]).unwrap(), given);
        }
    }

    #[test]
    fn what_a_later_version_adds_is_passed_over() {
        let given = Given::hear(&mut &br#"{"arguments": ["a", {"of": 2031}, "b"], "windows": 2}"#[..]).unwrap();
        assert_eq!(given, Given { arguments: vec!["a".into(), "b".into()], token: None, folder: None });
        let mut said = &b"{\"is\": \"thinking\"}\n{\"at\": 7}\n{\"is\": \"open\", \"since\": 1}\n"[..];
        assert_eq!([Word::hear(&mut said), Word::hear(&mut said)], [Some(Word::Open), None]);
        assert!(Given::hear(&mut &b""[..]).is_err() && Given::hear(&mut &b"GET / HTTP/1.1\n"[..]).is_err());
    }

    /// The words of version 1, which every later version has to understand.
    #[test]
    fn the_words_are_these() {
        let mut said = Vec::new();
        Word::ALL.iter().for_each(|(word, _)| word.say(&mut said).unwrap());
        assert_eq!(String::from_utf8(said).unwrap(), "{\"is\":\"starting\"}\n{\"is\":\"open\"}\n{\"is\":\"taken\"}\n{\"is\":\"ending\"}\n");
    }
}
