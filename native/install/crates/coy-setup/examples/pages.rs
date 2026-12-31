//! Shows every page of the setup's dialog, one after the other and without anybody at the mouse, and saves a picture of each.
//!
//! ```sh
//! cargo run --example pages -- <folder for the pictures> [language ...]
//! ```
#![allow(clippy::print_stdout, reason = "a program for the command line")]

#[cfg(windows)]
mod picture;
#[cfg(windows)]
mod stand_in;

#[cfg(not(windows))]
fn main() {
    eprintln!("the dialog is one of Windows");
}

#[cfg(windows)]
fn main() {
    walk::main();
}

#[cfg(windows)]
mod walk {
    use super::picture;
    use super::stand_in::{Paper, Shelf, places, places_for_all, v};
    use coy_release::Error;
    use coy_setup::{Act, Button, Dialog, Ending, Failure, Found, Heard, Job, Known, Pages, Program, Setup, View, Wish, choose, negotiate, press};
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    /// Until a page is drawn, and its bar has moved to where it is.
    const DRAWN: Duration = Duration::from_millis(700);

    /// The person: looks at a page, and then presses what comes next.
    struct Person<'a> {
        folder: &'a Path,
        language: &'a str,
        presses: Vec<Button>,
        /// Wants it for all accounts, where there is a choice.
        chooses: bool,
        /// How many pictures there are.
        taken: usize,
        page: Option<(String, Instant)>,
    }

    impl Person<'_> {
        fn looks(&mut self, window: isize, view: &View) {
            // The words of what goes on without its numbers, and the heading. Two pages with one heading have other buttons or another choice.
            let text = if view.bar.is_some() { view.text.split([':', '：']).next().unwrap_or_default() } else { "" };
            let name = format!("{} {text} {} {}", view.heading, view.buttons.len(), view.choice.as_ref().is_some_and(|(_, for_all)| *for_all));
            match &self.page {
                Some((page, _)) if *page != name => self.page = Some((name, Instant::now())),
                None => self.page = Some((name, Instant::now())),
                Some((_, since)) if since.elapsed() < DRAWN => {}
                Some((page, _)) if !page.is_empty() && self.taken < usize::MAX => {
                    let path = self.folder.join(format!("{}-{:02}.png", self.language, self.taken + 1));
                    picture::save(window, &path);
                    println!("{}: {}", path.display(), view.heading);
                    self.taken += 1;
                    // Not again before the page is another one, and that is far away.
                    self.page = Some((name, Instant::now() + Duration::from_secs(3600)));
                    // While something goes on nothing is pressed.
                    if self.chooses && view.choice.as_ref().is_some_and(|(_, for_all)| !for_all) {
                        choose(window, true);
                    } else if view.bar.is_none() {
                        press(window, if self.presses.is_empty() { Button::Close } else { self.presses.remove(0) });
                    }
                }
                Some(_) => {}
            }
        }
    }

    pub fn main() {
        let mut arguments = std::env::args().skip(1);
        let folder = PathBuf::from(arguments.next().expect("usage: pages <folder> [language ...]"));
        std::fs::create_dir_all(&folder).expect("the folder can be written to");
        let languages: Vec<_> = arguments.collect();
        let languages = if languages.is_empty() { vec!["ko".to_owned(), "en".into(), "de".into()] } else { languages };
        for language in &languages {
            let root = std::env::temp_dir().join(format!("coy-pages-{}-{language}", std::process::id()));
            // One that somebody ended in the middle had the same number.
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(root.join("person").join(".coy").join("data")).expect("the folder can be written to");
            let mut person = Person { folder: &folder, language, presses: Vec::new(), chooses: false, taken: 0, page: None };
            // It is installed, and somebody comes back and repairs it, and then removes it.
            show(&root, language, &mut person, Wish::Any, &[Button::Install, Button::Close], None);
            show(&root, language, &mut person, Wish::Any, &[Button::Repair, Button::Close], None);
            show(&root, language, &mut person, Wish::Remove, &[Button::Remove, Button::Close], None);
            for_all(&root, language, &mut person);
            // The failures one by one. Whoever has a dialog on the screen has seen that the pages change; these are for the eyes.
            for failure in failures() {
                show(&root, language, &mut person, Wish::Any, &[], Some(failure));
            }
            let _ = std::fs::remove_dir_all(&root);
        }
    }

    fn show(root: &Path, language: &str, person: &mut Person<'_>, wish: Wish, presses: &[Button], failure: Option<Failure>) {
        let paper = Paper::new(root);
        let home = places(root, "pages").home.program(&v("0.1.0-pre.2"));
        if wish == Wish::Remove {
            // Coy is open, and works on two tasks.
            let mut runs = paper.runs.lock().expect("nobody else has it");
            let core = home.with_file_name("core").join("coyd.exe");
            runs.programs = vec![Program { id: 1, path: home }, Program { id: 2, path: core }];
            runs.working = 2;
        }
        let setup = Setup {
            version: v("0.1.0-pre.2"),
            starter: b"the starter"[..].into(),
            terminal: b"the terminal"[..].into(),
            program: std::env::current_exe().expect("it lies somewhere"),
            places: places(root, "pages"),
            for_all: None,
            source: Arc::new(Shelf { takes: Duration::from_millis(400), ..Shelf::with("0.1.0-pre.2") }),
            system: Arc::new(paper),
            words: negotiate([language]),
        };
        // What a person sees is where things go on their computer, not in the folder of this test.
        let (shown, data) = (PathBuf::from(r"C:\Users\user\AppData\Local\Programs\Coy"), PathBuf::from(r"C:\Users\user\.coy"));
        let found = if failure.is_some() { Found::Nothing } else { setup.found() };
        let (mut pages, mut first) = Pages::new(setup.words, shown, Some(data), &found, wish);
        let fails = failure.is_some();
        if let Some(failure) = failure {
            pages.press(Button::Install);
            pages.hear(Heard::Failed(failure));
            first = Act::Nothing;
        }
        looks_at(person, Dialog::new(Arc::new(setup), pages, first), presses, (!fails).then_some(Ending::Done));
    }

    /// Somebody without an administrator's rights has Coy for themselves, and then for all accounts. The second program is there for a moment, as
    /// long as somebody needs who looks at the page that waits for it.
    fn for_all(root: &Path, language: &str, person: &mut Person<'_>) {
        let paper = Paper::new(root);
        let shelf = |takes| Shelf { setup: Some(b"the setup".to_vec()), takes: Duration::from_millis(takes), ..Shelf::with("0.1.0-pre.2") };
        let setup = Setup {
            version: v("0.1.0-pre.2"),
            starter: b"the starter"[..].into(),
            terminal: b"the terminal"[..].into(),
            program: std::env::current_exe().expect("it lies somewhere"),
            places: places(root, "pages"),
            for_all: Some(places_for_all(root, "pages")),
            source: Arc::new(shelf(50)),
            system: Arc::new(paper.clone()),
            words: negotiate([language]),
        };
        let computer = setup.for_the_computer().expect("there is a place for it");
        let walk = |person: &mut Person<'_>, wish: Wish, begins_with_all: bool, presses: &[Button], done: Option<Job>| {
            let ends = if presses.last() == Some(&Button::Cancel) { Ending::Cancelled } else { Ending::Done };
            let mut runs = paper.runs.lock().expect("nobody else has it");
            runs.is_nobody = true;
            runs.answers.clear();
            let (second, runs_too) = (computer.clone(), paper.runs.clone());
            // Without a job somebody says no to Windows, after a while.
            runs.answers.push(Box::new(move |_| {
                std::thread::sleep(DRAWN * 2);
                let job = done?;
                runs_too.lock().expect("nobody else has it").is_nobody = false;
                let mut failed = false;
                second.work(&job, &coy_release::Stop::new(), &mut |heard| failed |= matches!(heard, Heard::Failed(_)));
                runs_too.lock().expect("nobody else has it").is_nobody = true;
                Some(u8::from(failed))
            }));
            drop(runs);
            let own = Known { folder: r"C:\Users\user\AppData\Local\Programs\Coy".into(), found: setup.found() };
            let all = Known { folder: r"C:\Program Files\Coy".into(), found: computer.found() };
            let data = Some(PathBuf::from(r"C:\Users\user\.coy"));
            let (pages, first) = Pages::with_choice(setup.words, own, Some((all, true)), data, wish, begins_with_all);
            looks_at(person, Dialog::new(Arc::new(setup.clone()), pages, first), presses, Some(ends));
        };
        // No to Windows' question, and back to the first page.
        person.chooses = true;
        walk(person, Wish::Any, false, &[Button::Install, Button::Cancel], None);
        // One for this account alone is there, and gives way.
        let _ = setup.install(Some(true), &coy_release::Stop::new(), &mut |_| ());
        walk(person, Wish::Any, false, &[Button::ForAll, Button::Install, Button::Close], Some(Job::Install { on_desktop: true }));
        // Beside the one for all accounts there is one for this account again.
        let _ = setup.install(Some(true), &coy_release::Stop::new(), &mut |_| ());
        walk(person, Wish::Any, true, &[Button::GiveWay, Button::Start], None);
        walk(person, Wish::Remove, true, &[Button::Remove, Button::Close], Some(Job::Remove { with_data: false, end_work: false }));
        person.chooses = false;
        // The window of the second program ends by itself.
        paper.runs.lock().expect("nobody else has it").is_nobody = false;
        let slowly = Setup { source: Arc::new(shelf(400)), ..computer.clone() };
        let (pages, first) = Pages::of_the_second(setup.words, r"C:\Program Files\Coy".into(), Job::Install { on_desktop: true });
        looks_at(person, Dialog::new(Arc::new(slowly), pages, first), &[], Some(Ending::Done));
        let _ = computer.remove(false, false, &mut |_| ());
    }

    /// `ends` is how the dialog has to end, or nothing if its last page is about a failure.
    fn looks_at(person: &mut Person<'_>, dialog: Dialog, presses: &[Button], ends: Option<Ending>) {
        person.presses = presses.to_vec();
        person.page = None;
        let before = person.taken;
        let ended = dialog.show(Some(&mut |window, view| person.looks(window, view)));
        assert!(ended.as_ref().ok() == ends.as_ref() && person.presses.is_empty(), "{ended:?}, and {:?} was never pressed", person.presses);
        assert!(person.taken > before, "nobody has seen anything");
    }

    fn failures() -> Vec<Failure> {
        let folder = || PathBuf::from(r"C:\Users\user\AppData\Local\Programs\Coy");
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
        all.extend([Failure::NoVersion, Failure::NotOurs(folder()), Failure::StillOpen, Failure::NotDeleted(folder()), Failure::NotStarted]);
        all.extend([Failure::NoRights, Failure::InUse]);
        all
    }
}
