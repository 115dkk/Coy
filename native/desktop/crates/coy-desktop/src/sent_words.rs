//! What a card says of the files that were sent to a phone, decided without a window. The phone's app says the same of the same case.

use coy_i18n::{Arg, Strings};
use coy_presentation::reading::ToolState;
use coy_presentation::{Door, FileAct, FileFailure, SentFile, Standing, WaitsFor};

use crate::strings::size;

const AGAIN: &str = "The file could not be sent. Ask the agent to send it again.";
const REMOVED: &str = "The phone was removed from this computer. Connect it again, then ask the agent to send the file again.";

/// Why a file was not offered, by the code of `files/send` or of the tool.
fn not_sent(why: &str) -> &'static str {
    match why {
        "noSuchFile" => "There is no such file.",
        "notAFile" => "This is not a file.",
        "folder" => "Folders cannot be sent. Ask the agent to pack it into an archive.",
        "unreadable" => "The file could not be read. Check its permissions, then ask the agent to send it again.",
        "refused" => "This session may not read the file, so it was not sent.",
        "declined" => "You did not allow it to be sent.",
        "nobodyToAsk" => "This file can hold passwords or keys, and nobody was there to allow it. Ask the agent to send it again.",
        "stopped" => "The agent was stopped before the file was sent.",
        "tooMany" => "Too many files are on their way to this phone. Ask the agent to send it again once some have arrived.",
        "noSuchPhone" => REMOVED,
        "storage" => "Coy could not save the transfer. Check that the disk has space, then ask the agent to send it again.",
        _ => AGAIN,
    }
}

fn failed(why: FileFailure) -> &'static str {
    match why {
        FileFailure::Changed => "The file was changed after it was sent. Ask the agent to send it again.",
        FileFailure::NoSpace => "The phone is low on storage. Free up some space there, then try again.",
        FileFailure::Unreadable => "The file could not be read. Check that it is still there, then try again.",
        FileFailure::Unwritable => "The phone could not save the file. Choose the folder again on the phone, under Settings › Receive files, then try again.",
        FileFailure::UnknownOffer => "The phone has no record of the file any more. Ask the agent to send it again.",
        FileFailure::PhoneRemoved => REMOVED,
        FileFailure::Protocol => "The transfer could not be finished. Check that Coy is up to date on the phone and on this computer, then try again.",
    }
}

/// `begun`: a part of the file is on the phone.
fn waits(what: WaitsFor, begun: bool) -> &'static str {
    match what {
        WaitsFor::Door(Door::Off) => "Access for phones is off",
        WaitsFor::Door(_) => "Phones cannot reach this computer",
        WaitsFor::Phone if begun => "Will go on when the phone connects",
        WaitsFor::Phone => "Will be sent when the phone connects",
        WaitsFor::Moment => "Waiting for the phone",
        WaitsFor::Answer => "On mobile data the phone asks first. Press [Receive] there.",
        WaitsFor::Network => "Waiting for the phone. If it is on mobile data, allow that there or connect it to Wi-Fi.",
        WaitsFor::Turn => "Waiting for its turn",
    }
}

fn stands(standing: Standing, begun: bool) -> Option<&'static str> {
    Some(match standing {
        Standing::NotSent(why) => not_sent(why),
        Standing::Unsaid | Standing::Moving => return None,
        Standing::Forgotten => "The outcome is no longer on record.",
        Standing::Waits(what) => waits(what, begun),
        Standing::Paused => "Paused",
        Standing::There => "Saved on the phone",
        Standing::Declined => "Declined on the phone",
        Standing::Cancelled => "Cancelled",
        Standing::Failed(why) => failed(why),
    })
}

/// Whether the file has a bar: it moves, or a part of it is there and it goes on behind that.
pub fn has_bar(file: &SentFile, standing: Standing) -> bool {
    standing == Standing::Moving || (matches!(standing, Standing::Paused | Standing::Waits(_)) || file.may(FileAct::Resume)) && file.held() > 0
}

/// The line under a file's name: how large it is or how much of it is there, and how it stands. Empty while nothing is known.
pub fn line(strings: &Strings, file: &SentFile, standing: Standing) -> String {
    let whole = file.size().map(size);
    let amount = match &whole {
        Some(whole) if has_bar(file, standing) => {
            Some(strings.t_with("{{held}} of {{size}}", &[("held", Arg::Str(&size(file.held()))), ("size", Arg::Str(whole))]))
        }
        _ => whole,
    };
    let words = stands(standing, file.held() > 0).map(|words| strings.t(words).into_owned());
    [amount, words].into_iter().flatten().collect::<Vec<_>>().join(" \u{b7} ")
}

/// What the person can do where phones cannot connect, below the files.
pub fn shut(door: Door) -> &'static str {
    match door {
        Door::Off => "The files are sent once “Let phones connect” is on in the settings.",
        Door::Open | Door::Broken => "The settings say why phones cannot connect.",
    }
}

/// What is wrong with a file that the person did not decide themselves. It is only a warning where the file goes on once somebody has seen to
/// it, as with a phone that is full.
pub fn trouble(standing: Standing) -> Option<ToolState> {
    use FileFailure::*;
    match standing {
        Standing::NotSent("declined" | "stopped") => None,
        Standing::Failed(NoSpace | Unreadable | Unwritable | Protocol) => Some(ToolState::Warned),
        Standing::NotSent(_) | Standing::Failed(_) => Some(ToolState::Failed),
        _ => None,
    }
}

/// The mark of the whole card. None while its files only wait, and for files whose end was somebody's wish or is not known.
pub fn overall(stands: &[Standing]) -> Option<ToolState> {
    if stands.contains(&Standing::Moving) {
        return Some(ToolState::Running);
    }
    let trouble: Vec<_> = stands.iter().map(|standing| trouble(*standing)).collect();
    if trouble.iter().all(|trouble| *trouble == Some(ToolState::Failed)) {
        return Some(ToolState::Failed);
    }
    if trouble.iter().any(Option::is_some) {
        return Some(ToolState::Warned);
    }
    stands.iter().all(|standing| *standing == Standing::There).then_some(ToolState::Done)
}

#[allow(clippy::disallowed_methods, reason = "a test may wait")]
#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use coy_i18n::Locale;
    use coy_presentation::Row;
    use serde_json::json;

    use super::*;
    use crate::strings::tests::untranslated;

    /// The codes that a file can come with: those of the core's `files/send`, and those of the tool.
    fn codes() -> BTreeSet<String> {
        let read = |file: &str| std::fs::read_to_string(format!("{}/../../../core/crates/{file}", env!("CARGO_MANIFEST_DIR"))).unwrap();
        let quoted = |text: &str| text.split('"').nth(1).map(str::to_owned);
        let (core, tool) = (read("mixdog-app-server-daemon/src/files.rs"), read("mixdog-tools/src/orch/send_to_phone.rs"));
        let of_core = core.lines().filter(|line| line.trim_start().starts_with("BookError::") && line.contains(" => \"")).filter_map(quoted);
        let of_tool = tool.split("NotSent::new(").skip(1).filter(|rest| rest.starts_with('"')).filter_map(quoted);
        of_core.chain(of_tool).collect()
    }

    #[test]
    fn every_case_has_words_in_every_language() {
        let codes = codes();
        for known in ["noSuchFile", "tooMany", "storage", "folder", "refused", "declined", "nobodyToAsk", "stopped"] {
            assert!(codes.contains(known), "{known} is not among {codes:?}");
        }
        // What a phone's own offer is refused for never comes to a file that is sent.
        let other = ["invalid", "noSuchTransfer", "idTaken", "noSuchSession", "sessionArchived", "noDownloads", "noSpace", "unwritable", "stopping"];
        for code in codes.iter().filter(|code| !other.contains(&code.as_str())) {
            assert_ne!(not_sent(code), AGAIN, "{code} has no words of its own");
        }
        use FileFailure::*;
        let failures = [Changed, NoSpace, Unreadable, Unwritable, UnknownOffer, PhoneRemoved, Protocol].map(failed);
        let door = [Door::Off, Door::Broken];
        let what = [WaitsFor::Phone, WaitsFor::Moment, WaitsFor::Answer, WaitsFor::Network, WaitsFor::Turn].into_iter().chain(door.map(WaitsFor::Door));
        let waiting = what.flat_map(|what| [waits(what, false), waits(what, true)]);
        let ends = [Standing::Forgotten, Standing::Paused, Standing::There, Standing::Declined, Standing::Cancelled];
        let ends = ends.into_iter().filter_map(|standing| stands(standing, false));
        let all: Vec<_> = codes.iter().map(|code| not_sent(code)).chain(failures).chain(waiting).chain(ends).chain(door.map(shut)).collect();
        assert_eq!(untranslated(all), [""; 0]);
    }

    #[test]
    fn a_card_has_one_mark_for_all_of_its_files() {
        use Standing::*;
        let folder = NotSent("folder");
        assert_eq!(overall(&[There, Moving, folder]), Some(ToolState::Running));
        assert_eq!(overall(&[There, There]), Some(ToolState::Done));
        assert_eq!(overall(&[There, folder]), Some(ToolState::Warned));
        assert_eq!(overall(&[folder, Failed(FileFailure::Changed)]), Some(ToolState::Failed));
        assert_eq!(overall(&[folder, Failed(FileFailure::NoSpace)]), Some(ToolState::Warned), "one of them goes on when there is room");
        for quiet in [Waits(WaitsFor::Phone), Paused, Declined, Cancelled, Forgotten, Unsaid, NotSent("declined"), NotSent("stopped")] {
            assert_eq!(overall(&[There, quiet]), None, "{quiet:?}");
        }
    }

    /// The lines of a card with a file of 1.2 GB for each of these states, whose phone is not connected.
    fn lines(locale: Locale, states: &[(&str, u64)]) -> Vec<String> {
        let files: Vec<_> = (0..states.len()).map(|at| json!({ "name": "film.mp4", "transfer": at.to_string() })).collect();
        let meta = json!({ "code": "send-to-phone", "missing": [], "phone": "ph1", "files": files });
        let row = Row::read(&json!({ "type": "toolCall", "id": "c", "name": "send_to_phone", "input": {}, "run": { "toolMeta": meta, "result": "" } }));
        let transfers = states.iter().enumerate().map(|(at, (state, held))| {
            json!({ "id": at.to_string(), "phone": "ph1", "way": "toPhone", "name": "film.mp4", "size": 1_200_000_000_u64, "from": { "kind": "person" },
                "state": state, "held": held, "at": 1, "changedAt": 1 })
        });
        let transfers = transfers.map(|transfer| serde_json::from_value(transfer).unwrap()).collect();
        let reach = json!({ "enabled": true, "port": 1, "listener": { "state": "listening", "addresses": [] }, "phones": [] });
        let card = row.unwrap().sent().unwrap().clone().told(transfers, serde_json::from_value(reach).unwrap());
        card.files.iter().map(|file| line(&Strings::new(locale), file, card.standing(file, 1_000_000))).collect()
    }

    #[test]
    fn a_line_says_how_much_is_there_and_how_it_stands() {
        const PART: u64 = 340_000_000;
        let all = [("moving", PART), ("paused", PART), ("done", 1_200_000_000), ("offered", 0), ("waiting", PART), ("moving", 0)];
        assert_eq!(
            lines(Locale::En, &all),
            [
                "340 MB of 1.2 GB",
                "340 MB of 1.2 GB \u{b7} Paused",
                "1.2 GB \u{b7} Saved on the phone",
                "1.2 GB \u{b7} Will be sent when the phone connects",
                "340 MB of 1.2 GB \u{b7} Will go on when the phone connects",
                "0 B of 1.2 GB",
            ]
        );
        assert_eq!(lines(Locale::Ko, &all)[..3], ["1.2 GB 중 340 MB", "1.2 GB 중 340 MB \u{b7} 일시 중지됨", "1.2 GB \u{b7} 휴대폰에 저장됨"]);
    }
}
