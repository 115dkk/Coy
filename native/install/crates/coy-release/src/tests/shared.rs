//! A home that all accounts share: whoever uses Coy downloads into a folder of their own, and the setup takes it from there. That nobody else can
//! write to the home is the system's part of it, and here all belongs to one account.
use super::*;
use crate::{Archive, Progress, SETUP};
use std::path::{Path, PathBuf};

/// A home with 0.1.0 and 0.2.0, a person who uses it, and a GitHub that has 0.3.0.
struct Shared {
    trial: Trial,
    sigstore: Sigstore,
    released: Released,
    server: Server,
}

/// As every archive has to be packed for a shared home: with the setup beside the desktop.
fn with_setup(version: &str) -> Vec<u8> {
    let mut entries = contents(version, HERE);
    entries.push(program(&format!("{}/{SETUP}", HERE.folder(&v(version))), format!("the setup of {version}").as_bytes()));
    pack(HERE, &entries)
}

impl Shared {
    fn new() -> Self {
        Self::with(with_setup("0.3.0"))
    }

    fn with(archive: Vec<u8>) -> Self {
        let sigstore = Sigstore::new();
        let released = Released::of(&sigstore, "0.3.0", HERE, archive);
        let server = Server::with({
            let released = released.clone();
            move |question| released.answer(question)
        });
        let trial = Trial::new();
        for version in ["0.1.0", "0.2.0"] {
            std::fs::create_dir_all(trial.0.version(&v(version))).unwrap();
            std::fs::write(trial.0.program(&v(version)), b"").unwrap();
            let mut held = Home::for_all_at(trial.0.root()).hold(Duration::from_secs(5)).unwrap();
            held.state.switch_to(&v(version), None);
            held.keep().unwrap();
        }
        Self { trial, sigstore, released, server }
    }

    fn person(&self) -> Home {
        self.trial.0.clone().with_part(self.trial.0.root().join("of a person"))
    }

    fn for_all(&self) -> Home {
        Home::for_all_at(self.trial.0.root())
    }

    fn work(&self, home: &Home) -> Work {
        work(home, &self.server.here, &self.sigstore)
    }

    /// The person's Coy brings 0.3.0.
    fn fetch(&self) -> PathBuf {
        take(&self.work(&self.person()), &self.released.release).unwrap();
        self.person().downloads()
    }

    fn take_from(&self, folder: &Path) -> Result<Option<Version>, Error> {
        self.work(&self.for_all()).take_from(folder, &Stop::new(), &mut |_| ())
    }

    /// What is in the home besides the person's part.
    fn home(&self) -> Vec<String> {
        names(self.trial.0.root()).into_iter().filter(|name| name != "of a person" && !name.ends_with(".lock")).collect()
    }

    #[track_caller]
    fn assert_untouched(&self) {
        assert_eq!(self.for_all().state().unwrap().current(), Some(v("0.2.0")));
        assert_eq!((self.trial.versions(), names(&self.for_all().downloads())), (vec!["0.1.0".into(), "0.2.0".into()], vec![]));
    }
}

#[test]
fn a_person_only_downloads_and_the_setup_puts_it_in() {
    let shared = Shared::new();
    let person = shared.person();
    assert_eq!(Work::waiting(&person), None);
    let folder = shared.fetch();
    let archive = shared.released.release.archive.name.clone();
    assert_eq!(names(&folder), [archive.clone(), shared.released.release.proof.name.clone()]);
    assert_eq!(shared.home(), ["state.json", "versions"], "nothing was written there");
    shared.assert_untouched();
    // The names are those of this system everywhere but where a test of another one runs.
    if HERE == System::HERE {
        assert_eq!(Work::waiting(&person), Some(v("0.3.0")));
    }
    // Looked at once more it is not downloaded again.
    shared.server.paths();
    shared.fetch();
    assert_eq!(shared.server.paths(), [""; 0]);

    let mut seen = Vec::new();
    let taken = shared.work(&shared.for_all()).take_from(&folder, &Stop::new(), &mut |progress| seen.push(progress));
    assert_eq!(taken, Ok(Some(v("0.3.0"))));
    let state = shared.for_all().state().unwrap();
    assert_eq!((state.current(), state.previous()), (Some(v("0.3.0")), Some(v("0.2.0"))));
    assert_eq!(std::fs::read(shared.for_all().setup(&v("0.3.0"))).unwrap(), b"the setup of 0.3.0");
    assert_eq!(names(&shared.for_all().downloads()), [""; 0], "no copy is left");
    let size = shared.released.archive.len() as u64;
    assert!(seen.contains(&Progress::Copying { done: size, of: size }) && seen.contains(&Progress::Checking { done: size, of: size }), "{seen:?}");
    // For the person it is the version now, and what they have downloaded is of no use any more.
    assert_eq!((person.state().unwrap().current(), Work::waiting(&person)), (Some(v("0.3.0")), None));
    assert_eq!(names(&folder).len(), 2);
    assert_eq!(shared.work(&person).tidy(), Ok(vec![]));
    assert_eq!((names(&folder), shared.trial.versions().len()), (vec![], 3), "the versions are not theirs to tidy");
}

#[test]
fn a_person_changes_nothing_but_their_own_part() {
    let shared = Shared::new();
    let person = shared.person();
    let not_theirs = |done: Result<(), Error>| matches!(done, Err(Error::NotWritable { why: std::io::ErrorKind::PermissionDenied, .. }));
    let proven = Checker::with(&shared.sigstore.roots()).check_for(&shared.released.proof, &v("0.3.0"), HERE).unwrap();
    let folder = shared.fetch();
    let file = std::fs::File::open(folder.join(&shared.released.release.archive.name)).unwrap();
    let archive = Archive::compare(proven, file, &Stop::new(), &mut |_| ()).unwrap();
    assert!(not_theirs(shared.work(&person).put_in(archive, &Stop::new(), &mut |_| ())));
    assert!(not_theirs(shared.work(&person).take_from(&folder, &Stop::new(), &mut |_| ()).map(drop)));
    assert!(not_theirs(shared.work(&person).take_away()));
    shared.assert_untouched();
    // Going back is a matter of their own, and so is who works in their part.
    let work = shared.work(&person);
    assert_eq!(work.go_back(), Ok(Some(v("0.1.0"))));
    assert_eq!(person.state().unwrap().current(), Some(v("0.1.0")));
    shared.assert_untouched();
    Work::begin(&shared.for_all()).unwrap();
    assert_eq!(Work::begin(&person).err(), Some(Error::Busy));
}

/// Somebody who went back is not offered what lies between: nothing older than what all accounts have ever gets there.
#[test]
fn what_comes_next_follows_on_what_all_accounts_have() {
    let shared = Shared::new();
    let list = |version: &str| Released::new(&shared.sigstore, version).release;
    let releases = [list("0.1.5")];
    let server = Server::with(move |question| {
        let listed: Vec<_> = releases
            .iter()
            .map(|release| {
                let asset = |asset: &Asset| serde_json::json!({ "name": asset.name, "size": asset.size, "state": "uploaded" });
                let assets = [asset(&release.archive), asset(&release.proof)];
                serde_json::json!({ "tag_name": format!("v{}", release.version), "draft": false, "prerelease": true, "assets": assets })
            })
            .collect();
        if question.path.ends_with("/releases?per_page=30") { ok(serde_json::json!(listed).to_string()) } else { status(404) }
    });
    let mut github = GitHub::new();
    github.wire = wire(&server.here);
    let person = shared.person();
    shared.work(&person).go_back().unwrap();
    assert_eq!(github.ask(&person, &v("0.1.0")).answer, crate::Answer::Newest, "0.1.5 is newer than what runs, and older than 0.2.0");
}

#[test]
fn an_older_version_is_not_taken_whatever_its_proof_says() {
    let shared = Shared::new();
    let folder = shared.trial.0.root().join("of a person").join("another folder");
    std::fs::create_dir_all(&folder).unwrap();
    for version in ["0.1.5", "0.2.0"] {
        let old = Released::of(&shared.sigstore, version, HERE, with_setup(version));
        std::fs::write(folder.join(&old.release.archive.name), &old.archive).unwrap();
        std::fs::write(folder.join(&old.release.proof.name), &old.proof).unwrap();
        assert_eq!(shared.take_from(&folder), Ok(None), "{version}");
    }
    // Neither is one whose name alone says that it is new.
    let old = Released::of(&shared.sigstore, "0.1.5", HERE, with_setup("0.1.5"));
    std::fs::write(folder.join(HERE.archive(&v("0.9.0"))), &old.archive).unwrap();
    std::fs::write(folder.join(releases::proof(&v("0.9.0"))), &old.proof).unwrap();
    assert_eq!(shared.take_from(&folder), Err(Error::Unproven));
    shared.assert_untouched();
    assert_eq!(shared.take_from(&folder.join("not there")), Ok(None));
    // A virus scanner took the program out of the current one. It can come anew, and an older one still cannot.
    std::fs::remove_file(folder.join(HERE.archive(&v("0.9.0")))).unwrap();
    std::fs::remove_file(shared.trial.0.program(&v("0.2.0"))).unwrap();
    assert_eq!(shared.take_from(&folder), Ok(Some(v("0.2.0"))));
    std::fs::remove_file(shared.trial.0.program(&v("0.2.0"))).unwrap();
    std::fs::remove_file(folder.join(HERE.archive(&v("0.2.0")))).unwrap();
    assert_eq!(shared.take_from(&folder), Ok(None));
}

/// A program of the person changes the archive after it was compared, before the setup comes and while it copies.
#[test]
fn what_is_changed_in_the_persons_folder_is_not_put_in() {
    let shared = Shared::new();
    let folder = shared.fetch();
    let archive = folder.join(&shared.released.release.archive.name);
    let mut bytes = shared.released.archive.clone();
    bytes[1000] ^= 1;
    std::fs::write(&archive, &bytes).unwrap();
    assert_eq!(shared.take_from(&folder), Err(Error::Damaged));
    shared.assert_untouched();
    // The person's Coy finds that out as well, and brings it anew.
    assert_eq!(take(&shared.work(&shared.person()), &shared.released.release), Err(Error::Damaged));
    assert_eq!(names(&folder), [""; 0]);
    shared.fetch();

    let other = with_setup("0.4.0");
    let swap = |progress: Progress| {
        if matches!(progress, Progress::Copying { .. }) {
            std::fs::write(&archive, &other).unwrap();
        }
    };
    let taken = shared.work(&shared.for_all()).take_from(&folder, &Stop::new(), &mut |progress| swap(progress));
    assert_eq!(taken, Err(Error::Damaged), "some of one and some of the other");
    shared.assert_untouched();

    // What comes after the copy changes nothing any more.
    std::fs::write(&archive, &shared.released.archive).unwrap();
    let swap = |progress: Progress| {
        if matches!(progress, Progress::Checking { .. }) {
            std::fs::write(&archive, &other).unwrap();
        }
    };
    let taken = shared.work(&shared.for_all()).take_from(&folder, &Stop::new(), &mut |progress| swap(progress));
    assert_eq!(taken, Ok(Some(v("0.3.0"))));
    assert_eq!(std::fs::read(shared.trial.0.program(&v("0.3.0"))).unwrap(), b"the desktop of 0.3.0");
}

#[test]
fn a_version_without_its_setup_is_nothing_for_all_accounts() {
    let shared = Shared::with(pack(HERE, &contents("0.3.0", HERE)));
    let folder = shared.fetch();
    assert_eq!(shared.take_from(&folder), Err(Error::Unfit));
    shared.assert_untouched();
    assert_eq!(take(&shared.work(&shared.for_all()), &shared.released.release), Err(Error::Unfit));
    assert_eq!(shared.for_all().state().unwrap().current(), Some(v("0.2.0")));
    // The home of one account needs none.
    let own = Trial::with(&["0.2.0"]);
    take(&work(&own.0, &shared.server.here, &shared.sigstore), &shared.released.release).unwrap();
    assert_taken(&own, "0.3.0");
}

/// The setup could be made to read files that the person may not, and to leave them where everybody can.
#[cfg(unix)]
#[test]
fn a_name_that_leads_elsewhere_is_not_followed() {
    use std::os::unix::fs::{PermissionsExt as _, symlink};
    let shared = Shared::new();
    let folder = shared.fetch();
    let archive = folder.join(&shared.released.release.archive.name);
    let elsewhere = folder.join("elsewhere");
    std::fs::rename(&archive, &elsewhere).unwrap();
    symlink(&elsewhere, &archive).unwrap();
    assert_eq!(shared.take_from(&folder), Err(Error::Damaged), "the very archive, behind a link");
    std::fs::remove_file(&archive).unwrap();
    // Nobody ever writes into this pipe.
    let pipe = std::ffi::CString::new(archive.to_str().unwrap()).unwrap();
    // SAFETY: the path ends with a zero.
    assert_eq!(unsafe { libc::mkfifo(pipe.as_ptr(), 0o600) }, 0);
    assert_eq!(shared.take_from(&folder), Err(Error::Damaged));
    std::fs::remove_file(&archive).unwrap();
    std::fs::rename(&elsewhere, &archive).unwrap();
    // As long as it is not proven, nobody else can read it.
    let copy = shared.for_all().downloads().join(releases::part(&shared.released.release.archive.name));
    let mut modes = Vec::new();
    let taken = shared.work(&shared.for_all()).take_from(&folder, &Stop::new(), &mut |progress| {
        if matches!(progress, Progress::Copying { .. }) {
            modes.push(std::fs::metadata(&copy).unwrap().permissions().mode() & 0o777);
        }
    });
    assert_eq!(taken, Ok(Some(v("0.3.0"))));
    assert!(!modes.is_empty() && modes.iter().all(|mode| *mode == 0o600), "{modes:?}");
}

/// Programs of other accounts may run from any version. The one before stays, however long the new one works.
#[test]
fn the_version_before_stays_until_the_next_one_comes() {
    let shared = Shared::new();
    let folder = shared.fetch();
    let mut core = tidy::runs_in(&shared.trial.0.version(&v("0.1.0")));
    shared.take_from(&folder).unwrap();
    let tidy = || shared.work(&shared.for_all()).tidy().unwrap();
    assert_eq!(tidy(), [shared.trial.0.version(&v("0.1.0"))], "it is in use");
    assert_eq!(shared.trial.versions(), ["0.1.0", "0.2.0", "0.3.0"]);
    core.kill().unwrap();
    core.wait().unwrap();
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while !tidy().is_empty() && std::time::Instant::now() < until {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(shared.trial.versions(), ["0.2.0", "0.3.0"]);
    // Whatever a person says of it.
    shared.person().arrived(&v("0.3.0")).unwrap();
    tidy();
    assert_eq!(shared.for_all().state().unwrap().previous(), Some(v("0.2.0")));
    assert_eq!(shared.trial.versions(), ["0.2.0", "0.3.0"]);
}
