//! A person at the pages, who presses their buttons.
use super::*;
use coy_release::Progress;

fn pages(found: &Found, wish: Wish) -> (Pages, Act) {
    Pages::new(negotiate(["ko"]), "/apps/Coy".into(), Some("/home/me/.coy".into()), found, wish)
}

fn buttons(pages: &Pages) -> Vec<Button> {
    pages.view().buttons.iter().map(|(button, _)| *button).collect()
}

fn there() -> Found {
    Found::There(v("0.1.0-pre.2"))
}

#[test]
fn one_button_installs_coy() {
    let (mut pages, first) = pages(&Found::Nothing, Wish::Any);
    assert_eq!(first, Act::Nothing);
    let view = pages.view();
    assert_eq!((&*view.title, &*view.heading), ("Coy 설치", "Coy 설치"));
    assert!(view.text.contains("/apps/Coy") && view.text.contains("700 MB"), "{}", view.text);
    assert_eq!((buttons(&pages), view.default), (vec![Button::Install, Button::Cancel], Button::Install));
    assert_eq!(view.check, Some(("바탕 화면에 바로 가기 만들기".into(), true)));
    pages.check(false);
    assert_eq!(pages.press(Button::Install), Act::Begin(Job::Install { on_desktop: false }));
    assert_eq!((pages.view().bar, pages.view().leaves), (Some(Bar::Moving), true));
    let mut last = 0;
    for progress in [
        Progress::Downloading { done: 57_000_000, of: 201_000_000 },
        Progress::Downloading { done: 201_000_000, of: 201_000_000 },
        Progress::Checking { done: 100, of: 200 },
        Progress::Unpacking { done: 0, of: 674 },
        Progress::Unpacking { done: 674, of: 674 },
    ] {
        assert_eq!(pages.hear(Heard::Step(Step::Bringing(progress))), None, "the page stays");
        let Some(Bar::At(now)) = pages.view().bar else { panic!("{progress:?}") };
        assert!(now > last && now <= 1000, "{progress:?}: {now} after {last}");
        last = now;
    }
    assert_eq!(last, 1000);
    pages.hear(Heard::Step(Step::Bringing(Progress::Downloading { done: 57_000_000, of: 201_000_000 })));
    assert_eq!(pages.view().text, "다운로드 중: 57 MB / 201 MB");
    pages.hear(Heard::Step(Step::Finishing));
    assert!(!pages.view().leaves, "there is nothing left to cancel");
    assert_eq!(pages.leave(), Act::Nothing);
    assert_eq!(pages.hear(Heard::Installed), Some(Act::Nothing));
    assert_eq!((pages.view().heading, buttons(&pages)), ("Coy를 설치했습니다".into(), vec![Button::Start, Button::OpenFolder, Button::Close]));
    assert_eq!(pages.press(Button::OpenFolder), Act::OpenFolder);
    assert_eq!(pages.press(Button::Start), Act::Start, "the page stays when the folder is there");
    assert_eq!(pages.leave(), Act::End(Ending::Done));
}

#[test]
fn whoever_cancels_is_through() {
    let (mut pages, _) = pages(&Found::Unfinished, Wish::Any);
    assert_eq!(pages.press(Button::Cancel), Act::End(Ending::Cancelled));
    pages.press(Button::Install);
    assert_eq!(pages.press(Button::Cancel), Act::End(Ending::Cancelled));
    assert_eq!(pages.press(Button::Install), Act::Nothing, "a button of the page before is none");
}

#[test]
fn coy_that_is_there_is_started_repaired_or_removed() {
    let (mut pages, _) = pages(&there(), Wish::Any);
    let view = pages.view();
    assert!(view.text.contains("0.1.0-pre.2") && view.text.contains("/apps/Coy"), "{}", view.text);
    assert_eq!(buttons(&pages), [Button::Start, Button::Repair, Button::Remove]);
    assert_eq!(pages.leave(), Act::End(Ending::Done), "it can be closed without any of them");
    assert_eq!(pages.press(Button::Repair), Act::Look { repair: true });
    assert_eq!(pages.ask(true, None), Act::Begin(Job::Repair { end_work: false }), "nothing is to be closed, so nobody is asked");
    assert_eq!(pages.view().heading, "Coy 복구 중");
    // `--repair` presses that button. Where nothing is there it means to install.
    assert_eq!(self::pages(&there(), Wish::Repair).1, Act::Look { repair: true });
    assert_eq!(self::pages(&Found::Nothing, Wish::Repair).1, Act::Nothing);
}

#[test]
fn a_repair_asks_before_it_closes_coy() {
    let (mut pages, _) = pages(&there(), Wish::Any);
    pages.press(Button::Repair);
    assert_eq!(pages.ask(true, Some(0)), Act::Nothing);
    let view = pages.view();
    assert_eq!((&*view.heading, &*view.text, view.check), ("Coy를 닫고 복구할까요?", "열려 있는 Coy 창은 닫힙니다.", None));
    assert_eq!(pages.press(Button::Repair), Act::Begin(Job::Repair { end_work: false }));
    // A task has begun meanwhile, so it asks again.
    pages.hear(Heard::Failed(Failure::Working(2)));
    assert!(pages.view().text.contains("작업 2개는 중단됩니다"), "{}", pages.view().text);
    assert_eq!(pages.press(Button::Repair), Act::Begin(Job::Repair { end_work: true }));
}

#[test]
fn removing_asks_once_and_keeps_the_conversations() {
    let (mut pages, first) = pages(&there(), Wish::Remove);
    assert_eq!(first, Act::Look { repair: false });
    pages.ask(false, Some(1));
    let view = pages.view();
    assert_eq!((&*view.title, &*view.heading), ("Coy 제거", "Coy를 제거할까요?"));
    assert_eq!(view.check, Some(("/home/me/.coy에 있는 대화, 설정, 프로젝트 없이 만든 파일도 지우기 (되돌릴 수 없음)".into(), false)));
    assert_eq!((view.default, view.tone), (Button::Cancel, Tone::Warning), "Return alone removes nothing");
    assert!(view.text.contains("작업 1개는 중단됩니다") && view.text.contains("/home/me/.coy에 남습니다"), "{}", view.text);
    assert_eq!(pages.press(Button::Remove), Act::Begin(Job::Remove { with_data: false, end_work: true }));
    assert!(!pages.view().leaves, "it is brought to its end");
    let left = Left { folder: Some("/apps/Coy".into()), data: Some("/home/me/.coy".into()), data_gone: false };
    pages.hear(Heard::Removed(left));
    let view = pages.view();
    assert_eq!((view.heading, buttons(&pages)), ("Coy를 제거했습니다".into(), vec![Button::Close]));
    assert!(view.text.contains("/home/me/.coy에 남아 있습니다") && view.text.contains("/apps/Coy 폴더에는"), "{}", view.text);
    assert_eq!(pages.press(Button::Close), Act::End(Ending::Done));
}

#[test]
fn conversations_go_only_with_the_box() {
    let (mut pages, _) = pages(&there(), Wish::Remove);
    // The box for the shortcut was ticked on the first page. This is another one.
    pages.ask(false, None);
    assert_eq!(pages.view().check.map(|(_, checked)| checked), Some(false));
    pages.check(true);
    assert_eq!(pages.press(Button::Remove), Act::Begin(Job::Remove { with_data: true, end_work: false }));
    // Nobody has any yet.
    let (mut pages, _) = Pages::new(negotiate(["ko"]), "/apps/Coy".into(), None, &there(), Wish::Remove);
    pages.ask(false, None);
    pages.check(true);
    assert_eq!(pages.view().check, None);
    assert_eq!(pages.view().text, "프로그램과 바로 가기를 지웁니다.");
    assert_eq!(pages.press(Button::Remove), Act::Begin(Job::Remove { with_data: false, end_work: false }));
}

fn every_failure() -> Vec<Failure> {
    let folder = || PathBuf::from("/apps/Coy");
    let mut all: Vec<Failure> = [
        Error::Unreachable,
        Error::TooManyQuestions,
        Error::Clock,
        Error::NoRoom { folder: folder(), missing: 1_230_000_000 },
        Error::NotWritable { path: folder(), why: std::io::ErrorKind::PermissionDenied },
        Error::Busy,
        Error::Damaged,
        Error::Unproven,
        Error::Unfit,
    ]
    .map(Failure::from)
    .into();
    all.extend([Failure::NoVersion, Failure::NotOurs(folder()), Failure::StillOpen, Failure::NotDeleted(folder()), Failure::NotStarted, Failure::NoStarter]);
    all.extend([Failure::NoRights, Failure::InUse]);
    all
}

#[test]
fn every_failure_says_what_to_do_and_offers_it() {
    for failure in every_failure() {
        let (mut pages, _) = pages(&Found::Nothing, Wish::Any);
        pages.press(Button::Install);
        assert_eq!(pages.hear(Heard::Failed(failure.clone())), Some(Act::Nothing));
        let view = pages.view();
        assert!(view.heading.chars().count() < 60 && view.text.contains("세요") || failure == Failure::NoStarter, "{failure:?}: {view:?}");
        assert!(!view.heading.contains('{') && !view.text.contains('{'), "{view:?}");
        let there = buttons(&pages);
        assert_eq!(there.last(), Some(&Button::Close));
        match there[0] {
            Button::Retry => assert_eq!(pages.press(Button::Retry), Act::Begin(Job::Install { on_desktop: true }), "{failure:?}"),
            Button::OpenPage => {
                assert!(failure.needs_page());
                assert_eq!(pages.press(Button::OpenPage), Act::OpenPage);
                assert_eq!(pages.failure(), Some(&failure), "it stays, so that somebody can read on");
            }
            Button::Close => assert_eq!(failure, Failure::NotStarted),
            other => panic!("{failure:?}: {other:?}"),
        }
    }
    let mut codes: Vec<_> = every_failure().iter().map(Failure::code).chain([Failure::Working(1).code()]).collect();
    codes.sort_unstable();
    assert_eq!(codes, (10..=27).collect::<Vec<_>>(), "each has a number of its own");
}

#[test]
fn a_program_that_is_not_proven_is_the_grave_one() {
    let grave: Vec<_> = every_failure().into_iter().filter(Failure::is_grave).collect();
    assert_eq!(grave, [Failure::Getting(Error::Unproven)]);
    let (mut pages, _) = pages(&Found::Nothing, Wish::Any);
    pages.press(Button::Install);
    pages.hear(Heard::Failed(grave[0].clone()));
    let view = pages.view();
    assert_eq!(view.tone, Tone::Grave);
    assert!(view.text.contains("설치하지 않았습니다"), "{}", view.text);
    assert_eq!(buttons(&pages), [Button::OpenPage, Button::Close], "to try the same again leads nowhere");
}

#[test]
fn after_a_failure_the_question_comes_again_where_there_was_one() {
    let (mut pages, _) = pages(&there(), Wish::Remove);
    pages.ask(false, None);
    pages.check(true);
    pages.press(Button::Remove);
    pages.hear(Heard::Failed(Failure::StillOpen));
    assert_eq!(pages.view().title, "Coy 제거");
    assert_eq!(pages.press(Button::Retry), Act::Look { repair: false });
    pages.ask(false, Some(0));
    assert_eq!(pages.view().check.map(|(_, checked)| checked), Some(false), "what cannot be undone is ticked each time");
}

#[test]
fn a_folder_with_other_files_is_said_at_once() {
    let (pages, first) = pages(&Found::SomebodyElses, Wish::Any);
    assert_eq!((first, buttons(&pages)), (Act::Nothing, vec![Button::Retry, Button::Close]));
    assert!(pages.view().text.contains("/apps/Coy"));
}

#[test]
fn a_switch_that_is_not_known_does_nothing() {
    let read = |given: &[&str]| Arguments::read(given.iter().map(Into::into));
    assert_eq!(read(&[]), Ok(Arguments::default()));
    assert_eq!(read(&["--uninstall", "--quiet"]), Ok(Arguments { uninstall: true, quiet: true, ..Default::default() }));
    for wrong in [&["--unistall"][..], &["uninstall"], &["--repair", "--uninstall"], &["--with-data"], &["--quiet=yes"]] {
        assert!(read(wrong).is_err(), "{wrong:?}");
    }
}

#[test]
fn a_folder_is_taken_for_all_accounts_and_from_this_computer_only() {
    let read = |given: &[&str]| Arguments::read(given.iter().map(Into::into));
    let folder = if cfg!(windows) { r"C:\Users\a person\AppData\Local\Coy\downloads" } else { "/home/a person/.local/state/coy/downloads" };
    let taking = Arguments { all_accounts: true, take: Some(folder.into()), ..Default::default() };
    assert_eq!(read(&["--all-accounts", "--take", folder]), Ok(taking));
    // What Coy starts it with is what it understands.
    let home = Home::at(std::env::temp_dir().join("coy-no-home"));
    std::fs::create_dir_all(home.root()).unwrap();
    std::fs::write(home.root().join(COPY), b"").unwrap();
    let given = home.put_in_for_all(&v("0.1.0")).unwrap();
    assert_eq!(Arguments::read(given.get_args().map(Into::into)).unwrap().take, Some(home.downloads()));
    std::fs::remove_dir_all(home.root()).unwrap();
    for wrong in [&["--take", folder][..], &["--all-accounts", "--take"], &["--all-accounts", "--take", "downloads"], &["--computers-part"]] {
        assert!(read(wrong).is_err(), "{wrong:?}");
    }
    assert!(read(&["--all-accounts", "--take", folder, "--uninstall"]).is_err());
    if cfg!(windows) {
        // Another computer would be told the name of the administrator, and more.
        for elsewhere in [r"\\elsewhere\share", r"\\?\UNC\elsewhere\share", r"\\.\pipe\coy", r"\\?\GLOBALROOT\Device", r"\downloads", r"C:downloads"] {
            assert!(read(&["--all-accounts", "--take", elsewhere]).is_err(), "{elsewhere}");
        }
    }
}

// ── for all accounts ──

fn known(folder: &str, found: &Found) -> Known {
    Known { folder: folder.into(), found: found.clone() }
}

/// The pages of a person without an administrator's rights, with what is there for them alone and for all accounts.
fn both(own: &Found, all: &Found, wish: Wish, for_all: bool) -> (Pages, Act) {
    let all = (known("/everybody/Coy", all), true);
    Pages::with_choice(negotiate(["ko"]), known("/apps/Coy", own), Some(all), Some("/home/me/.coy".into()), wish, for_all)
}

fn for_all(change: Change, end_work: bool) -> Act {
    Act::Begin(Job::ForAll { change, end_work })
}

#[test]
fn the_first_page_says_what_each_choice_means() {
    let (mut pages, first) = both(&Found::Nothing, &Found::Nothing, Wish::Any, false);
    assert_eq!((first, pages.is_for_all()), (Act::Nothing, false), "for this account is what nobody has to think about");
    let names = ["나만 사용".to_owned(), "이 컴퓨터의 모든 계정".to_owned()];
    let view = pages.view();
    assert_eq!((view.choice, view.shields), (Some((names.clone(), false)), vec![]));
    assert!(view.text.contains("/apps/Coy") && view.text.contains("관리자 권한이 필요하지 않습니다"), "{}", view.text);
    pages.check(false);
    pages.choose(true);
    let view = pages.view();
    assert_eq!((view.choice, view.shields), (Some((names, true)), vec![Button::Install]));
    assert!(view.text.contains("/everybody/Coy") && view.text.contains("관리자 권한이 필요합니다"), "{}", view.text);
    assert!(!view.text.contains("제거됩니다"), "there is nothing to take away: {}", view.text);
    assert_eq!(view.check.map(|(_, checked)| checked), Some(false), "the box stays as it was");
    assert_eq!(pages.press(Button::Install), for_all(Change::Install { on_desktop: false }, false));
    // The other window has the bar and the button to cancel.
    let view = pages.view();
    assert_eq!((view.bar, view.leaves), (Some(Bar::Moving), false));
    assert!(view.text.contains("새 창"), "{}", view.text);
    pages.choose(false);
    assert!(pages.is_for_all(), "a click that comes late changes nothing");
    pages.hear(Heard::Installed);
    assert_eq!(buttons(&pages), [Button::Start, Button::OpenFolder, Button::Close]);
}

#[test]
fn whoever_says_no_comes_back_to_the_first_page() {
    let (mut pages, _) = both(&Found::Nothing, &Found::Nothing, Wish::Any, false);
    pages.check(false);
    pages.choose(true);
    pages.press(Button::Install);
    assert_eq!(pages.hear(Heard::Back { code: 3, own: Found::Nothing, all: Found::Nothing }), Some(Act::Nothing));
    let view = pages.view();
    assert_eq!((buttons(&pages), view.choice.map(|(_, chosen)| chosen)), (vec![Button::Install, Button::Cancel], Some(true)));
    assert_eq!(view.check.map(|(_, checked)| checked), Some(false), "with what was chosen");
    pages.choose(false);
    assert_eq!(pages.press(Button::Install), Act::Begin(Job::Install { on_desktop: false }));
    // The second window got far enough before it was closed.
    let (mut pages, _) = both(&Found::Nothing, &Found::Unfinished, Wish::Any, true);
    pages.press(Button::Install);
    pages.hear(Heard::Back { code: 14, own: Found::Nothing, all: there() });
    assert_eq!(buttons(&pages), [Button::Start, Button::Repair, Button::Remove]);
}

#[test]
fn the_coy_for_one_account_gives_way_and_the_page_says_so_before() {
    let (mut pages, _) = both(&there(), &Found::Nothing, Wish::Any, false);
    assert_eq!(buttons(&pages), [Button::Start, Button::Repair, Button::Remove, Button::ForAll]);
    pages.press(Button::ForAll);
    let view = pages.view();
    assert!(view.text.contains("지금 계정에만 설치된 Coy는 제거됩니다. 대화와 설정은 그대로 남습니다."), "{}", view.text);
    assert_eq!(view.choice.map(|(_, chosen)| chosen), Some(true));
    assert_eq!(pages.press(Button::Install), Act::LookAtOwn);
    pages.ask_to_give_way(Some(2));
    let view = pages.view();
    assert_eq!((view.tone, view.default, view.check), (Tone::Warning, Button::Cancel, None));
    assert!(view.text.contains("작업 2개는 중단됩니다"), "{}", view.text);
    assert_eq!(pages.press(Button::Install), for_all(Change::Install { on_desktop: true }, true));
    // It is not open, so nobody is asked a second time.
    let (mut pages, _) = both(&there(), &Found::Nothing, Wish::Any, true);
    pages.press(Button::Install);
    assert_eq!(pages.ask_to_give_way(None), for_all(Change::Install { on_desktop: true }, false));
    // A task has begun meanwhile. The Coy for all accounts is there by now.
    pages.hear(Heard::Failed(Failure::Working(1)));
    assert!(pages.view().text.contains("작업 1개는"), "{}", pages.view().text);
    assert_eq!(pages.press(Button::Install), for_all(Change::Install { on_desktop: true }, true));
}

#[test]
fn where_coy_is_there_for_all_accounts_the_setup_is_about_that_one() {
    let (mut pages, _) = both(&Found::Nothing, &there(), Wish::Any, true);
    let view = pages.view();
    assert!(view.text.contains("/everybody/Coy") && view.text.contains("모든 계정에서 쓸 수 있게"), "{}", view.text);
    assert_eq!((buttons(&pages), view.shields), (vec![Button::Start, Button::Repair, Button::Remove], vec![Button::Repair]));
    assert_eq!(pages.press(Button::Repair), Act::Look { repair: true });
    assert_eq!(pages.ask(true, None), for_all(Change::Repair, false));
    // Beside one that this account has for itself.
    let (mut pages, _) = both(&there(), &there(), Wish::Any, true);
    assert_eq!(buttons(&pages), [Button::Start, Button::Repair, Button::Remove, Button::GiveWay]);
    assert!(pages.view().text.contains("지금 계정에만 설치된 Coy가 따로 있습니다"), "{}", pages.view().text);
    assert_eq!(pages.press(Button::GiveWay), Act::LookAtOwn);
    pages.ask_to_give_way(Some(0));
    assert_eq!(buttons(&pages), [Button::GiveWay, Button::Cancel]);
    assert_eq!(pages.press(Button::GiveWay), for_all(Change::Install { on_desktop: true }, false));
    assert_eq!((&*pages.view().heading, &*pages.view().text), ("Coy 제거 중", "Coy를 닫는 중"), "nothing is asked of Windows for this");
    assert_eq!(pages.hear(Heard::Installed), Some(Act::Nothing));
    assert_eq!(buttons(&pages), [Button::Start, Button::Repair, Button::Remove], "there is one Coy now");
}

#[test]
fn removing_for_all_accounts_asks_about_ones_own_conversations_only() {
    let (mut pages, first) = both(&Found::Nothing, &there(), Wish::Remove, true);
    assert_eq!(first, Act::Look { repair: false });
    pages.ask(false, Some(0));
    let view = pages.view();
    assert!(view.text.contains("모든 계정에서 프로그램과 바로 가기를 지웁니다") && view.text.contains("다른 계정의 대화와 설정은 남습니다"), "{}", view.text);
    assert_eq!((view.shields, view.check.map(|(_, checked)| checked)), (vec![Button::Install, Button::Repair, Button::Remove], Some(false)));
    pages.check(true);
    assert_eq!(pages.press(Button::Remove), for_all(Change::Remove { with_data: true }, false));
    assert_eq!(pages.view().heading, "Coy 제거 중");
    pages.hear(Heard::Failed(Failure::NotDeleted("/apps".into())));
    assert_eq!((pages.view().title, pages.press(Button::Retry)), ("Coy 제거".into(), Act::Look { repair: false }));
}

/// The window with an administrator's rights: the first one has asked everything, and waits for it.
#[test]
fn the_second_window_begins_at_once_and_closes_itself() {
    let second = |job: Job| Pages::of_the_second(negotiate(["ko"]), "/everybody/Coy".into(), job);
    let take = Job::Take("/home/me/downloads".into());
    let (mut pages, first) = second(take.clone());
    assert_eq!(first, Act::Begin(take.clone()));
    assert!(pages.view().leaves && pages.view().choice.is_none());
    assert_eq!(pages.view().text, "다운로드한 파일을 확인하는 중", "GitHub is not asked for this");
    pages.hear(Heard::Step(Step::Bringing(Progress::Copying { done: 100, of: 200 })));
    assert_eq!((pages.view().text, pages.view().bar), ("다운로드한 파일을 확인하는 중".into(), Some(Bar::At(350))));
    assert_eq!(pages.hear(Heard::Installed), Some(Act::End(Ending::Done)));
    let remove = Job::Remove { with_data: false, end_work: false };
    let (mut pages, _) = second(remove.clone());
    // What went wrong is said here, and tried again from here.
    pages.hear(Heard::Failed(Failure::InUse));
    assert_eq!(pages.view().heading, "다른 계정에서 Coy를 사용 중입니다");
    assert_eq!(pages.press(Button::Retry), Act::Begin(remove));
    assert_eq!(pages.hear(Heard::Removed(Left::default())), Some(Act::End(Ending::Done)));
    let (mut pages, _) = second(take.clone());
    assert_eq!(pages.press(Button::Cancel), Act::End(Ending::Cancelled));
    let (mut pages, _) = second(take);
    pages.hear(Heard::Failed(Failure::Getting(Error::Damaged)));
    assert_eq!(buttons(&pages), [Button::Close], "the same file would be damaged once more");
}

/// Somebody starts every program as an administrator. Nothing is asked, and there is one window for all of it.
#[test]
fn whoever_has_the_rights_already_sees_no_shield() {
    let all = (known("/everybody/Coy", &Found::Nothing), false);
    let (mut pages, _) = Pages::with_choice(negotiate(["ko"]), known("/apps/Coy", &Found::Nothing), Some(all), None, Wish::Any, true);
    assert_eq!(pages.view().shields, []);
    pages.press(Button::Install);
    assert!(pages.view().leaves);
    pages.hear(Heard::Step(Step::Bringing(Progress::Downloading { done: 57_000_000, of: 201_000_000 })));
    assert_eq!(pages.view().text, "다운로드 중: 57 MB / 201 MB");
}
