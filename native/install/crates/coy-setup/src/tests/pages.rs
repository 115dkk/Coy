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
    assert_eq!((pages.view().heading, buttons(&pages)), ("Coy를 설치했습니다".into(), vec![Button::Start, Button::Close]));
    assert_eq!(pages.press(Button::Start), Act::Start);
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
    assert_eq!(codes, (10..=25).collect::<Vec<_>>(), "each has a number of its own");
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
