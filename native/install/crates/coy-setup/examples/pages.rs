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
    use super::stand_in::{Paper, Shelf, places, v};
    use coy_release::Error;
    use coy_setup::{Act, Button, Dialog, Ending, Failure, Found, Heard, Pages, Program, Setup, View, Wish, negotiate, press};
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
        /// How many pictures there are.
        taken: usize,
        page: Option<(String, Instant)>,
    }

    impl Person<'_> {
        fn looks(&mut self, window: isize, view: &View) {
            // The words of what goes on without its numbers, and the heading.
            let name = format!("{} {}", view.heading, if view.bar.is_some() { view.text.split([':', '：']).next().unwrap_or_default() } else { "" });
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
                    if view.bar.is_none() {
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
            std::fs::create_dir_all(root.join("person").join(".coy").join("data")).expect("the folder can be written to");
            let mut person = Person { folder: &folder, language, presses: Vec::new(), taken: 0, page: None };
            // It is installed, and somebody comes back and repairs it, and then removes it.
            show(&root, language, &mut person, Wish::Any, &[Button::Install, Button::Close], None);
            show(&root, language, &mut person, Wish::Any, &[Button::Repair, Button::Close], None);
            show(&root, language, &mut person, Wish::Remove, &[Button::Remove, Button::Close], None);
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
            program: std::env::current_exe().expect("it lies somewhere"),
            places: places(root, "pages"),
            source: Box::new(Shelf { takes: Duration::from_millis(400), ..Shelf::with("0.1.0-pre.2") }),
            system: Box::new(paper),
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
        person.presses = presses.to_vec();
        person.page = None;
        let before = person.taken;
        let ended = Dialog::new(Arc::new(setup), pages, first).show(Some(&mut |window, view| person.looks(window, view)));
        assert!(if fails { ended.is_err() } else { ended == Ok(Ending::Done) }, "{ended:?}");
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
        all
    }
}
