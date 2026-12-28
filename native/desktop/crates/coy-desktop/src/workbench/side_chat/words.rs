//! What the side chat says to a person about what went wrong. The core has its sentences in English and no codes; the kinds that
//! `coy_presentation::side_chat` tells apart get a sentence here, and only where a kind says no more than that it failed, the core's own words
//! stand below it.

use coy_presentation::side_chat::{SideTrouble, SideWhy};
use gpui_kit::{App, SharedString};

use crate::strings::t;

/// What was asked of the core.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Asked {
    /// To answer a question, which is back in the field.
    Question,
    /// What there is.
    Reading,
    /// To stop, to clear, or to have another model answer.
    Change,
    /// The question was taken, and its answer has failed.
    Answer,
}

/// The catalog's sentence.
fn sentence(why: SideWhy, asked: Asked) -> &'static str {
    match (why, asked) {
        (SideWhy::NoConversation, _) => "The session is no longer available.",
        (SideWhy::NoModel, _) => NO_MODEL,
        (SideWhy::Busy, _) => "An answer is still on its way. Wait for it or stop it, then send the question again.",
        (SideWhy::TooLong, _) => "The question is too long for this model. Shorten it, or choose another model.",
        (SideWhy::OtherVersion, _) => "This side chat was written by a newer version of Coy. Update Coy to read it.",
        (SideWhy::CutOff, _) => "The answer was too long and was cut off.",
        (SideWhy::NoWords, _) => "The model gave no answer.",
        (SideWhy::Unreachable, Asked::Question) => "The connection was lost. Send the question again.",
        (SideWhy::Unreachable, _) => "Not connected",
        (SideWhy::Other, Asked::Question) => "The question could not be sent.",
        (SideWhy::Other, Asked::Reading) => "The side chat could not be loaded.",
        (SideWhy::Other, Asked::Change) => "The side chat could not be changed.",
        (SideWhy::Other, Asked::Answer) => "The model could not answer.",
    }
}

pub(super) const NO_MODEL: &str = "No model can answer at the moment. Sign in to a provider, or choose another model.";

/// The sentence, and below it the core's own words where there are some.
pub(super) fn words(trouble: &SideTrouble, asked: Asked, cx: &App) -> (SharedString, Option<SharedString>) {
    (t(cx, sentence(trouble.why, asked)), trouble.detail.clone().map(SharedString::from))
}

#[cfg(test)]
mod tests {
    use coy_i18n::{Locale, Strings};

    use super::*;

    #[test]
    fn every_kind_has_its_sentence_in_the_catalogs() {
        let ko = Strings::new(Locale::Ko);
        let kinds = [
            SideWhy::NoConversation,
            SideWhy::NoModel,
            SideWhy::Busy,
            SideWhy::TooLong,
            SideWhy::OtherVersion,
            SideWhy::Unreachable,
            SideWhy::CutOff,
            SideWhy::NoWords,
            SideWhy::Other,
        ];
        for why in kinds {
            for asked in [Asked::Question, Asked::Reading, Asked::Change, Asked::Answer] {
                let key = sentence(why, asked);
                assert_ne!(ko.t(key), key);
            }
        }
        for key in [super::super::OPEN, super::super::menu::BY_COY] {
            assert_ne!(ko.t(key), key);
        }
    }
}
