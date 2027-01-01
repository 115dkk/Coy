//! What the line under the message field says when there are no words, or not all.

use super::microphone::Trouble;
use super::stage::Told;

pub const NOT_ALLOWED: &str = "Microphone access is blocked.";

/// `None` for what the person has done.
pub fn words(told: &Told) -> Option<&'static str> {
    Some(match told {
        Told::Microphone(Trouble::NoMicrophone) => "No microphone was detected. Connect one and try again.",
        Told::Microphone(Trouble::NotAllowed) => NOT_ALLOWED,
        Told::Microphone(Trouble::Busy) => "The microphone is busy in another app. Close it and try again.",
        Told::Microphone(Trouble::NoSoundSystem) => "No sound system is running on this computer.",
        Told::Microphone(Trouble::Other(_)) => "The microphone could not be started. Try again.",
        Told::CutOff => "The microphone was disconnected. Only what was said before that is written down.",
        Told::NothingHeard => "No speech was detected.",
        Told::NotReady => "Dictation could not be started. Try again.",
        Told::Core(None) => "Connection lost during transcription. Try again.",
        Told::Core(Some(code)) => match code.as_str() {
            "VOICE_CANCELLED" => return None,
            "VOICE_TRANSCRIPTION_TIMED_OUT" => "Transcription timed out. Try again.",
            "VOICE_RECORDING_TOO_LONG" => "The recording is too long to transcribe.",
            "VOICE_RECORDING_TOO_LARGE" => "The recording is too large to transcribe.",
            _ => "Transcription failed. Try again.",
        },
    })
}

#[cfg(test)]
mod tests {
    use coy_i18n::{Locale, Strings};

    use super::super::microphone::Trouble;
    use super::super::stage::Told;
    use super::words;

    #[test]
    fn every_trouble_has_a_sentence_of_its_own() {
        let troubles = [Trouble::NoMicrophone, Trouble::NotAllowed, Trouble::Busy, Trouble::NoSoundSystem, Trouble::Other("0x8889".into())];
        let codes = ["VOICE_TRANSCRIPTION_TIMED_OUT", "VOICE_RECORDING_TOO_LONG", "VOICE_RECORDING_TOO_LARGE", "VOICE_CONVERSION_FAILED"];
        let of_core = codes.map(|code| Told::Core(Some(code.into())));
        let rest = [Told::CutOff, Told::NothingHeard, Told::NotReady, Told::Core(None)];
        let all: Vec<_> = troubles.map(Told::Microphone).into_iter().chain(of_core).chain(rest).collect();
        let (ko, mut said) = (Strings::new(Locale::Ko), Vec::new());
        for told in &all {
            let words = words(told).unwrap();
            assert!(!said.contains(&words), "{words}");
            assert_ne!(ko.t(words), words);
            assert!(!words.contains("0x8889"), "the raw words are for the log");
            said.push(words);
        }
        assert_eq!(words(&Told::Core(Some("VOICE_CANCELLED".into()))), None);
    }
}
