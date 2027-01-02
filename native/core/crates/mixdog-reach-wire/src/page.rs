//! One line from each end before a page's bytes (ADR 0066). The caller owns the stream and its deadline.

use std::num::NonZeroU16;

use serde::Deserialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum No {
    Nobody,
    Own,
    Failed,
}

pub fn request(port: u16) -> Option<String> {
    NonZeroU16::new(port).map(|port| format!("{{\"port\":{port}}}\n"))
}

pub fn answer(result: Result<(), No>) -> &'static str {
    match result {
        Ok(()) => "{\"ok\":true}\n",
        Err(No::Nobody) => "{\"no\":\"nobody\"}\n",
        Err(No::Own) => "{\"no\":\"own\"}\n",
        Err(No::Failed) => "{\"no\":\"failed\"}\n",
    }
}

#[derive(Default)]
pub struct Line(Vec<u8>);

impl Line {
    /// Stop at the first line feed, even when the same TLS record holds the start of the page.
    /// `None` means that no more will fit, not even the line feed.
    pub fn push(&mut self, byte: u8) -> Option<bool> {
        self.0.push(byte);
        let done = byte == b'\n';
        (self.0.len() < 64 || (self.0.len() == 64 && done)).then_some(done)
    }

    pub fn port(&self) -> Option<u16> {
        #[derive(Deserialize)]
        struct Request {
            port: NonZeroU16,
        }
        // Serde also reads a struct from a JSON array.
        if self.0.trim_ascii_start().first() != Some(&b'{') {
            return None;
        }
        Some(serde_json::from_slice::<Request>(&self.0).ok()?.port.get())
    }

    pub fn answer(&self) -> Option<Result<(), No>> {
        #[derive(Deserialize)]
        #[serde(rename_all = "lowercase")]
        enum Answer {
            Ok(bool),
            No(No),
        }
        match serde_json::from_slice(&self.0).ok()? {
            Answer::Ok(true) => Some(Ok(())),
            Answer::Ok(false) => None,
            Answer::No(no) => Some(Err(no)),
        }
    }
}
