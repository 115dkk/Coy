//! What is said of newer versions, in one or two sentences each: what is so, and what the person can do about it.

use coy_i18n::{Arg, Locale, Strings};
use coy_release::{Error, Version};

use super::WaitsFor;
use super::state::{Choice, Doing, Kind, Mark, NotPutIn, Seen, Trouble};
use crate::strings::moment;
use crate::widgets::Weight;

/// The state of things, under the version that runs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Words {
    pub line: String,
    pub more: Option<String>,
}

/// Something went wrong that the person can do something about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub weight: Weight,
    pub text: String,
    /// The page where this version can be had by hand.
    pub page: Option<Version>,
}

/// Where a person reads what is new in a version, and gets it by hand.
pub fn page_of(version: &Version) -> String {
    format!("https://github.com/115dkk/Coy/releases/tag/v{version}")
}

pub fn words_of(seen: &Seen, strings: &Strings, now_ms: i64) -> Words {
    let line = |key: &str| Words { line: strings.t(key).into_owned(), more: None };
    let named = |key: &str, version: &Version| Words { line: strings.t_with(key, &[("version", Arg::Str(&version.to_string()))]), more: None };
    let at = |time: Option<i64>| time.and_then(|time| moment(strings, time, now_ms));
    let timed = |key: &str, time: Option<i64>| at(time).map(|time| strings.t_with(key, &[("time", Arg::Str(&time))]));
    if seen.kind == Kind::NoRelease {
        return line("This is not a release, so Coy does not look for new versions.");
    }
    match (seen.doing, &seen.newer) {
        // What was found the last time stays, so that nothing below it moves for the second that this takes.
        (Doing::Looking, _) => {
            let more = seen.again.as_ref().map(|_| strings.t(AGAIN).into_owned());
            return Words { more: more.or(timed("Checked at {{time}}.", seen.looked_at)), ..line("Checking for a new version…") };
        }
        (Doing::Downloading(percent), Some(newer)) => {
            let args = [("version", Arg::Str(&newer.to_string())), ("percent", Arg::Int(percent.into()))];
            let more = seen.again.as_ref().map(|_| strings.t(AGAIN).into_owned());
            return Words { line: strings.t_with("Downloading {{version}}… {{percent}}%", &args), more };
        }
        // In a shared home nothing is unpacked here.
        (Doing::Installing, Some(newer)) if seen.kind == Kind::Shared => return named("Checking the download of {{version}}…", newer),
        (Doing::Installing, Some(newer)) => return named("Installing {{version}}…", newer),
        _ => {}
    }
    let trouble = seen.trouble.as_ref().and_then(|trouble| passing(trouble, strings)).map(|line| Words {
        line,
        // Another window is at it, and nothing here waits for a time.
        more: seen.trouble.as_ref().filter(|trouble| trouble.error != Error::Busy).and_then(|_| timed("Coy tries again at {{time}}.", seen.again_at)),
    });
    if let Some(ready) = &seen.ready {
        let newer = seen.newer.as_ref().map(|newer| named("{{version}} is out as well.", newer).line);
        return Words { more: newer, ..named("{{version}} is ready. The next start of Coy changes to it.", ready) };
    }
    if let Some(waiting) = &seen.waiting {
        let more = Some(strings.t(installing(seen)).into_owned());
        return match trouble {
            _ if seen.putting_in => Words { more, ..named("Installing {{version}}…", waiting) },
            Some(busy) if seen.is_busy() => busy,
            _ if seen.not_put_in.is_some() => named("{{version}} could not be installed.", waiting),
            _ => Words { more, ..named("{{version}} is ready.", waiting) },
        };
    }
    if let Some(NotPutIn { version, .. }) = &seen.not_put_in {
        return named("{{version}} could not be installed.", version);
    }
    if let Some(trouble) = trouble {
        return trouble;
    }
    if let Some(Trouble { version: Some(version), .. }) = &seen.trouble {
        return named("{{version}} could not be installed.", version);
    }
    if let Some(newer) = &seen.newer {
        let more = if seen.kind == Kind::Unpacked {
            Some(strings.t("Coy was started from an unpacked archive and cannot update itself. Unpack the new version into a folder of its own.").into_owned())
        } else {
            timed("Coy downloads one version a day by itself. This one comes after {{time}}.", seen.by_itself_at)
        };
        return Words { more, ..named("{{version}} is out.", newer) };
    }
    if seen.choice == Choice::Never {
        return line("Coy does not check for new versions.");
    }
    match seen.looked_at {
        Some(_) => Words { more: timed("Checked at {{time}}.", seen.looked_at), ..line("This is the newest version.") },
        None => line("Not checked yet."),
    }
}

const AGAIN: &str = "The downloaded file could not be used, so it is downloaded again.";

/// What it takes to put the version in for all accounts that waits: what the system is about to ask, and why.
fn installing(seen: &Seen) -> &'static str {
    match (seen.putting_in, seen.windows) {
        (true, true) => "When Windows asks for permission, choose Yes. If you do not see the question, look for it in the taskbar.",
        (true, false) => "When your system asks for an administrator’s password, enter it.",
        _ if seen.without_rights => "Somebody who knows an administrator’s password has to install it.",
        // Nothing is signed. Whoever has read this does not take the question for a warning about something else.
        (_, true) => {
            "Installing needs administrator rights, so Windows asks for permission. It calls the publisher unknown, because Coy has no paid signing \
             certificate."
        }
        (_, false) => "Installing needs administrator rights, so your system asks for an administrator’s password.",
    }
}

/// Why the setup did not put the version in, and what the person can do; and whether they may need the page with the releases for that. The setup
/// ends with the same number for the same thing in every version (`native/install/README.md`), and has said more itself where it has a window.
fn why_not_put_in(code: Option<i32>) -> (&'static str, bool) {
    match code {
        Some(12) => ("The clock of this computer is wrong, so GitHub’s answer cannot be checked. Set the date and the time, then try again.", false),
        Some(13) => ("The disk with Coy’s program folder has too little room for the update. Free some space, then try again.", false),
        Some(14) => ("Coy’s program folder cannot be written to. If a security program has blocked Coy, allow it, then try again.", false),
        Some(_) => {
            ("{{version}} could not be installed for all accounts (error code {{code}}). Try again, or get the setup program from the download page.", true)
        }
        None => ("Coy’s setup program did not finish, so {{version}} was not installed. Get the setup program from the download page and run it.", true),
    }
}

/// What will pass by itself, so that there is nothing to do.
fn passing(trouble: &Trouble, strings: &Strings) -> Option<String> {
    Some(match (&trouble.error, &trouble.version) {
        (Error::Busy, _) => strings.t(BUSY).into_owned(),
        (Error::Unreachable, Some(version)) => {
            strings.t_with("The download of {{version}} broke off. It goes on from where it stopped.", &[("version", Arg::Str(&version.to_string()))])
        }
        (Error::Unreachable, None) => strings.t("GitHub cannot be reached.").into_owned(),
        (Error::TooManyQuestions, _) => strings.t("GitHub takes no more requests from this network for now. There is nothing you need to do.").into_owned(),
        _ => return None,
    })
}

const BUSY: &str = "Another window or the installer is updating Coy. The new version appears here when that is done.";

/// What needs the person.
pub fn notice_of(seen: &Seen, strings: &Strings) -> Option<Notice> {
    if let Some(NotPutIn { version, code }) = &seen.not_put_in {
        let (key, by_hand) = why_not_put_in(*code);
        let args = [("version", Arg::Str(&version.to_string())), ("code", Arg::Int(code.unwrap_or_default().into()))];
        return Some(Notice { weight: Weight::Warning, text: strings.t_with(key, &args), page: by_hand.then(|| version.clone()) });
    }
    let Trouble { version, error } = seen.trouble.as_ref()?;
    let warning = |text: String, page: Option<&Version>| Some(Notice { weight: Weight::Warning, text, page: page.cloned() });
    let name = version.as_ref().map(Version::to_string).unwrap_or_default();
    let named = [("version", Arg::Str(&name))];
    match error {
        Error::NoRoom { folder, missing } => {
            let (size, folder) = (size(strings, *missing), folder.display().to_string());
            let args = [("size", Arg::Str(&size)), ("folder", Arg::Str(&folder))];
            warning(strings.t_with("The disk has too little room for the update. Free {{size}} on the disk of {{folder}}, then try again.", &args), None)
        }
        Error::NotWritable { path, .. } => {
            let path = path.display().to_string();
            let key = "Coy cannot write to {{path}}. Check the permissions of the folder, or download the new version by hand.";
            warning(strings.t_with(key, &[("path", Arg::Str(&path))]), version.as_ref())
        }
        Error::Clock => {
            let key = "The clock of this computer is wrong, so GitHub’s answer cannot be checked. Set the date and the time, then try again.";
            warning(strings.t(key).into_owned(), None)
        }
        Error::Damaged => {
            let key = "{{version}} arrived damaged several times. A security program or the network may be changing the file. Download it by hand.";
            warning(strings.t_with(key, &named), version.as_ref())
        }
        Error::Unfit => warning(strings.t_with("This version of Coy cannot install {{version}}. Download it by hand.", &named), version.as_ref()),
        Error::Unproven => Some(Notice {
            weight: Weight::Grave,
            text: strings.t_with(
                "There is no proof that the file of {{version}} comes from Coy’s release, so nothing was installed. Get Coy by hand from the download page.",
                &named,
            ),
            page: version.clone(),
        }),
        Error::Busy | Error::Stopped | Error::Unreachable | Error::TooManyQuestions => None,
    }
}

/// So much has to be freed, rounded up: with a little more it works, and with a little less it does not.
fn size(strings: &Strings, bytes: u64) -> String {
    const MB: u64 = 1_000_000;
    if bytes < 1_000 * MB {
        return format!("{} MB", bytes.div_ceil(MB));
    }
    let tenths = bytes.div_ceil(100 * MB);
    let comma = matches!(strings.locale(), Locale::De | Locale::Es | Locale::Fr | Locale::It | Locale::PtBr | Locale::Ru | Locale::Vi);
    let point = if comma { ',' } else { '.' };
    format!("{}{point}{} GB", tenths / 10, tenths % 10)
}

/// What the mark in the rail stands for, as its title and in a sentence.
pub fn title(mark: &Mark, running: &Version) -> &'static str {
    match mark {
        Mark::Ready(version) if version < running => "The version before is ready",
        Mark::Ready(_) | Mark::Waiting(_) | Mark::WithoutRights(_) => "A new version is ready",
        Mark::Offered(_) | Mark::ByHand(_) | Mark::Again(_) => "There is a new version",
        Mark::Unproven(_) => "A new version could not be verified",
    }
}

pub fn about(mark: &Mark, seen: &Seen) -> &'static str {
    match mark {
        Mark::Ready(_) => "If you do not restart now, Coy changes to it the next time it starts.",
        Mark::Waiting(_) if seen.is_busy() => BUSY,
        Mark::Waiting(_) if seen.not_put_in.is_some() => "Coy could not install it. The reason is in Settings, under About.",
        Mark::Waiting(_) => installing(seen),
        Mark::WithoutRights(_) => "Somebody who knows an administrator’s password has to install it. The button for it is in Settings, under About.",
        Mark::Again(_) => AGAIN,
        Mark::Offered(_) if seen.kind == Kind::Shared => "It is downloaded in the background. Installing it then needs administrator rights.",
        Mark::Offered(_) => "It is downloaded in the background. The next start of Coy changes to it.",
        Mark::ByHand(_) if seen.kind == Kind::Unpacked => {
            "Coy was started from an unpacked archive and cannot update itself. Unpack the new version into a folder of its own."
        }
        Mark::ByHand(_) => "Coy could not install it. The reason is in Settings, under About.",
        Mark::Unproven(_) => "There is no proof that the file comes from Coy’s release, so nothing was installed. Get Coy by hand from the download page.",
    }
}

/// What the next start would wait for, for somebody who has asked for one.
pub fn waiting(waits: WaitsFor) -> &'static str {
    match waits {
        WaitsFor::Core => "Coy restarts when its core can be reached again.",
        WaitsFor::Tasks => "Coy restarts when the running tasks are done.",
        WaitsFor::Answer => "An agent waits for your answer. Coy restarts when that task is done.",
        WaitsFor::Commands => "Coy restarts when the commands in the background have ended.",
        WaitsFor::Windows => "Coy restarts when its other windows are closed.",
        WaitsFor::Keys => "Coy restarts when you have finished typing.",
    }
}

/// The button that has Coy started again, as long as something is in the way or not.
pub fn restart(in_the_way: Option<WaitsFor>) -> &'static str {
    match in_the_way {
        None | Some(WaitsFor::Keys) => "Restart",
        Some(WaitsFor::Windows) => "Restart when the other windows are closed",
        Some(WaitsFor::Core | WaitsFor::Tasks | WaitsFor::Answer | WaitsFor::Commands) => "Restart when the work is done",
    }
}

/// What can be chosen, and what it means where this Coy lies.
pub fn choice(choice: Choice, kind: Kind) -> (&'static str, &'static str) {
    match choice {
        Choice::ByItself if kind == Kind::Shared => (
            "Update automatically",
            "New versions are downloaded in the background, one a day at most. You start the installation yourself, and it needs administrator rights.",
        ),
        Choice::ByItself => {
            ("Update automatically", "New versions are downloaded in the background, one a day at most. The next start of Coy changes to them.")
        }
        Choice::Tell => ("Only tell me", "A mark at the lower left says that there is a new version. You decide when it is downloaded."),
        Choice::Never => ("Do not check", "Coy does not ask GitHub for new versions."),
    }
}

/// How long the version before is there, beside the way back to it.
pub fn before(kind: Kind) -> &'static str {
    if kind == Kind::Shared {
        // Nobody knows whether the new one has worked for everybody.
        "Going back applies to your account only. The version before is kept until the next update."
    } else {
        "It is kept until the version that runs now has worked for a day."
    }
}

/// What follows on going back.
pub fn after_going_back(kind: Kind) -> &'static str {
    if kind == Kind::Shared {
        "This applies to your account only. When the next version is installed for all accounts, Coy changes to it here as well."
    } else {
        "After that {{from}} is not installed again by itself. Other new versions still are, as chosen under New versions."
    }
}

/// For whom Coy is installed, in the words of the setup. Nobody has installed one that was unpacked.
pub fn for_whom(kind: Kind) -> Option<&'static str> {
    match kind {
        Kind::Shared => Some("For all accounts of this computer"),
        Kind::Installed => Some("Only for me"),
        Kind::Unpacked | Kind::NoRelease => None,
    }
}

#[cfg(test)]
mod tests {
    use coy_release::version;

    use super::*;

    fn seen() -> Seen {
        Seen::new(Kind::Installed, version("0.1.0-pre.23").unwrap(), Choice::ByItself)
    }

    fn v(text: &str) -> Option<Version> {
        version(text)
    }

    const NOW: i64 = 1_798_000_320_000;

    fn said(seen: &Seen, locale: Locale) -> Words {
        words_of(seen, &Strings::new(locale), NOW)
    }

    #[test]
    fn it_says_what_is_so_and_when_it_looks_again() {
        let en = |seen: &Seen| said(seen, Locale::En);
        assert_eq!(en(&seen()), Words { line: "Not checked yet.".into(), more: None });
        let checked = Seen { looked_at: Some(NOW), ..seen() };
        assert_eq!(en(&checked).line, "This is the newest version.");
        assert!(en(&checked).more.unwrap().starts_with("Checked at "));
        let loading = Seen { doing: Doing::Downloading(42), newer: v("0.1.0-pre.24"), ..seen() };
        assert_eq!(en(&loading).line, "Downloading 0.1.0-pre.24… 42%");
        let gone = Seen { trouble: Some(Trouble { version: None, error: Error::Unreachable }), again_at: Some(NOW), looked_at: Some(NOW), ..seen() };
        assert_eq!(en(&gone).line, "GitHub cannot be reached.");
        assert!(en(&gone).more.unwrap().starts_with("Coy tries again at "));
        let limited = Seen { newer: v("0.1.0-pre.25"), by_itself_at: Some(NOW), ..seen() };
        assert_eq!(en(&limited).line, "0.1.0-pre.25 is out.");
        assert!(en(&limited).more.unwrap().contains("one version a day"));
        let refused = Seen { trouble: Some(Trouble { version: v("0.1.0-pre.25"), error: Error::Unproven }), ..limited.clone() };
        assert_eq!(en(&refused), Words { line: "0.1.0-pre.25 could not be installed.".into(), more: None });
        // What is ready counts for more than what broke off since.
        let ready = Seen { ready: v("0.1.0-pre.24"), newer: v("0.1.0-pre.25"), ..gone };
        let words = en(&ready);
        assert_eq!(
            (words.line.as_str(), words.more.as_deref()),
            ("0.1.0-pre.24 is ready. The next start of Coy changes to it.", Some("0.1.0-pre.25 is out as well."))
        );
        assert_eq!(en(&Seen { choice: Choice::Never, ..checked }).line, "Coy does not check for new versions.");
        assert!(en(&Seen { kind: Kind::NoRelease, ..seen() }).line.contains("not a release"));
        assert!(en(&Seen { kind: Kind::Unpacked, ..limited }).more.unwrap().contains("unpacked archive"));
    }

    #[test]
    fn what_needs_the_person_says_what_to_do_and_the_rest_is_no_notice() {
        let notice = |error: Error| {
            let seen = Seen { trouble: Some(Trouble { version: v("0.1.0-pre.24"), error }), newer: v("0.1.0-pre.24"), ..seen() };
            notice_of(&seen, &Strings::new(Locale::Ko))
        };
        let room = notice(Error::NoRoom { folder: "/home/a/coy".into(), missing: 1_234_000_000 }).unwrap();
        assert!(room.text.contains("1.3 GB를") && room.text.contains("/home/a/coy") && room.page.is_none(), "{}", room.text);
        let unproven = notice(Error::Unproven).unwrap();
        assert_eq!((unproven.weight, unproven.page), (Weight::Grave, v("0.1.0-pre.24")));
        let others = [
            notice(Error::NotWritable { path: "/opt/coy".into(), why: std::io::ErrorKind::PermissionDenied }),
            notice(Error::Clock),
            notice(Error::Damaged),
            notice(Error::Unfit),
        ];
        assert_eq!(others.map(|notice| notice.unwrap().weight), [Weight::Warning; 4]);
        for passes in [Error::Busy, Error::Stopped, Error::Unreachable, Error::TooManyQuestions] {
            assert_eq!(notice(passes), None);
        }
    }

    /// One that all accounts share, on Windows, with a version that waits.
    fn shared() -> Seen {
        Seen { waiting: v("0.1.0-pre.24"), looked_at: Some(NOW), windows: true, ..Seen::new(Kind::Shared, v("0.1.0-pre.23").unwrap(), Choice::ByItself) }
    }

    #[test]
    fn for_all_accounts_it_says_what_the_system_asks_and_why() {
        let en = |seen: &Seen| said(seen, Locale::En);
        let beside = |seen: &Seen| about(&seen.answer().or(seen.mark()).unwrap(), seen);
        let ready = shared();
        assert_eq!(en(&ready).line, "0.1.0-pre.24 is ready.");
        let asks = en(&ready).more.unwrap();
        assert!(asks.contains("administrator rights") && asks.contains("Windows asks") && asks.contains("publisher unknown"), "{asks}");
        assert_eq!(beside(&ready), asks);
        // Nobody else calls the publisher anything.
        let elsewhere = Seen { windows: false, ..shared() };
        let asks = en(&elsewhere).more.unwrap();
        assert!(asks.contains("your system asks") && !asks.contains("Windows") && !asks.contains("publisher"), "{asks}");

        let goes = Seen { putting_in: true, without_rights: true, ..shared() };
        assert_eq!(en(&goes).line, "Installing 0.1.0-pre.24…");
        assert!(en(&goes).more.unwrap().contains("choose Yes") && beside(&goes).contains("choose Yes"));
        assert!(en(&Seen { windows: false, ..goes }).more.unwrap().contains("password, enter it"));

        let without = Seen { without_rights: true, ..shared() };
        assert_eq!((en(&without).line.as_str(), notice_of(&without, &Strings::new(Locale::En))), ("0.1.0-pre.24 is ready.", None), "it is no trouble");
        assert!(en(&without).more.unwrap().starts_with("Somebody who knows an administrator’s password"));
        assert!(beside(&without).contains("in Settings, under About"));

        let busy = Seen { trouble: Some(Trouble { version: v("0.1.0-pre.24"), error: Error::Busy }), ..shared() };
        assert!(en(&busy).line.starts_with("Another window or the installer") && beside(&busy) == BUSY);
        // Another account was faster: the usual words, and no system asks for anything.
        let faster = Seen { ready: v("0.1.0-pre.24"), waiting: None, ..shared() };
        assert_eq!(en(&faster), Words { line: "0.1.0-pre.24 is ready. The next start of Coy changes to it.".into(), more: None });
    }

    #[test]
    fn a_download_for_all_accounts_is_not_called_an_installation() {
        let en = |seen: &Seen| said(seen, Locale::En);
        let checks = Seen { waiting: None, newer: v("0.1.0-pre.24"), doing: Doing::Installing, ..shared() };
        assert_eq!(en(&checks).line, "Checking the download of 0.1.0-pre.24…");
        assert_eq!(en(&Seen { kind: Kind::Installed, ..checks.clone() }).line, "Installing 0.1.0-pre.24…");
        // The setup could do nothing with the first one, and it is said why it comes again.
        let again = Seen { again: v("0.1.0-pre.24"), ..checks };
        for doing in [Doing::Looking, Doing::Downloading(7)] {
            assert_eq!(en(&Seen { doing, ..again.clone() }).more.as_deref(), Some(AGAIN));
        }
        assert_eq!(about(&again.answer().unwrap(), &again), AGAIN);
        // Nothing comes by itself there.
        for of in [Choice::ByItself, Choice::Tell] {
            assert!(!choice(of, Kind::Shared).1.contains("The next start"), "{of:?}");
        }
        assert!(!about(&Mark::Offered(v("0.1.0-pre.24").unwrap()), &shared()).contains("The next start"));
        assert!(!before(Kind::Shared).contains("a day") && after_going_back(Kind::Shared).contains("your account only"));
    }

    #[test]
    fn why_the_setup_did_not_put_it_in_is_told_with_its_number_or_what_to_do() {
        let of = |code| Seen { not_put_in: Some(NotPutIn { version: v("0.1.0-pre.24").unwrap(), code }), ..shared() };
        let told = |code| notice_of(&of(code), &Strings::new(Locale::Ko)).unwrap();
        assert_eq!(said(&of(Some(14)), Locale::En), Words { line: "0.1.0-pre.24 could not be installed.".into(), more: None });
        assert!(about(&Mark::Waiting(v("0.1.0-pre.24").unwrap()), &of(Some(14))).contains("The reason is in Settings"));
        for code in [Some(12), Some(13), Some(14)] {
            assert_eq!((told(code).weight, told(code).page), (Weight::Warning, None), "{code:?}");
        }
        let other = told(Some(23));
        assert!(other.text.contains("23") && other.text.contains("0.1.0-pre.24") && other.page == v("0.1.0-pre.24"), "{}", other.text);
        assert!(told(None).page.is_some() && !told(None).text.contains("{{"));
        // It is told also when what was downloaded is gone.
        assert_eq!(said(&Seen { waiting: None, ..of(None) }, Locale::En).line, "0.1.0-pre.24 could not be installed.");
    }

    #[test]
    fn a_size_is_rounded_up_and_written_as_the_language_does() {
        let (en, de) = (Strings::new(Locale::En), Strings::new(Locale::De));
        assert_eq!([size(&en, 1), size(&en, 999_000_001), size(&en, 1_000_000_001)], ["1 MB", "1000 MB", "1.1 GB"]);
        assert_eq!(size(&de, 2_449_000_000), "2,5 GB");
    }

    /// The page is the one that `coy-release` knows, which has the file.
    #[test]
    fn the_page_of_a_version_is_its_releases() {
        use coy_release::{Asset, Release};
        let asset = || Asset { name: String::new(), size: 0 };
        let release = Release { version: v("0.1.0-pre.24").unwrap(), trial: true, archive: asset(), proof: asset() };
        assert_eq!(page_of(&release.version), release.page());
    }

    /// The words that do not stand in a call of `t`, for which `coy-i18n` looks through the sources.
    #[test]
    fn the_words_are_in_the_catalogs() {
        let (older, running, newer) = (v("0.1.0-pre.22").unwrap(), v("0.1.0-pre.23").unwrap(), v("0.1.0-pre.24").unwrap());
        let of_newer = [Mark::Ready, Mark::Waiting, Mark::WithoutRights, Mark::Again, Mark::Offered, Mark::ByHand, Mark::Unproven];
        let marks: Vec<_> = of_newer.map(|mark| mark(newer.clone())).into_iter().chain([Mark::Ready(older)]).collect();
        let ways = [WaitsFor::Core, WaitsFor::Tasks, WaitsFor::Answer, WaitsFor::Commands, WaitsFor::Windows, WaitsFor::Keys];
        let of = |kind: Kind| Seen::new(kind, running.clone(), Choice::ByItself);
        let kinds = [Kind::Installed, Kind::Shared, Kind::Unpacked];
        let marked = marks.iter().flat_map(|mark| kinds.map(|kind| about(mark, &of(kind))).into_iter().chain([title(mark, &running)]));
        let waits = ways.into_iter().flat_map(|way| [waiting(way), restart(Some(way))]);
        let choices = [Choice::ByItself, Choice::Tell, Choice::Never].into_iter();
        let choices = choices.flat_map(|of| kinds.into_iter().flat_map(move |kind| <[_; 2]>::from(choice(of, kind))));
        let places = kinds.into_iter().flat_map(|kind| [before(kind), after_going_back(kind)].into_iter().chain(for_whom(kind)));
        // What waits for an administrator, in each state and on each system.
        let states = [false, true].into_iter().flat_map(|a| [false, true].into_iter().flat_map(move |b| [false, true].map(|c| (a, b, c))));
        let asked = states.map(|(putting_in, without_rights, windows)| installing(&Seen { putting_in, without_rights, windows, ..of(Kind::Shared) }));
        let alone = [
            "The disk has too little room for the update. Free {{size}} on the disk of {{folder}}, then try again.",
            "Restart",
            "Install for all accounts",
            "Installing…",
            "Close",
            "Check now",
            "Cancel",
            "Download now",
            "Open the download page",
        ];
        let failed = [Some(12), Some(13), Some(14), Some(22), None].map(|code| why_not_put_in(code).0);
        let all: Vec<_> = marked.chain(waits).chain(choices).chain(places).chain(asked).chain(failed).chain([AGAIN, BUSY]).chain(alone).collect();
        assert_eq!(crate::strings::tests::untranslated(all), [""; 0]);
    }
}
