//! A home that all accounts of a computer share, with two people who use it. Each has a folder of their own, and here all of it belongs to one
//! account: that nobody but the setup writes to the home is seen by what is in it afterwards.
use super::*;

struct Shared(Trial);

impl Shared {
    /// The last of these versions is the current one.
    fn with(versions: &[&str]) -> Self {
        let shared = Self(Trial::with(versions));
        versions.iter().for_each(|version| shared.put_in(version));
        shared
    }

    /// What the setup writes down when a version is in its folder.
    fn put_in(&self, version: &str) {
        self.0.install(version);
        let mut held = self.for_all().hold(PATIENCE).unwrap();
        held.state.switch_to(&v(version), Some(MADE));
        held.keep().unwrap();
    }

    fn for_all(&self) -> Home {
        Home::for_all_at(self.0.0.root())
    }

    fn person(&self, name: &str) -> Person {
        Person(self.0.0.clone().with_part(self.0.0.root().join("people").join(name)))
    }

    /// What everybody can read and only the setup changes.
    fn decided(&self) -> (String, Vec<std::ffi::OsString>) {
        let mut files: Vec<_> = std::fs::read_dir(self.0.0.root()).unwrap().map(|entry| entry.unwrap().file_name()).collect();
        files.retain(|name| name != "people");
        files.sort_unstable();
        (self.0.text(), files)
    }
}

struct Person(Home);

impl Person {
    fn change<T>(&self, change: impl FnOnce(&mut State) -> T) -> T {
        let mut held = self.0.hold(PATIENCE).unwrap();
        let changed = change(&mut held.state);
        held.keep().unwrap();
        changed
    }

    fn start(&self) -> Option<Start> {
        self.change(|state| {
            let start = state.next_start(&self.0);
            state.started(0);
            start
        })
    }

    fn current(&self) -> Option<Version> {
        self.0.state().unwrap().current()
    }
}

#[test]
fn what_an_administrator_decides_is_all_that_a_shared_home_says() {
    let shared = Shared::with(&["0.1.0", "0.2.0", "0.3.0"]);
    let state = shared.for_all().state().unwrap();
    assert!(state.is_shared() && shared.for_all().is_shared() && shared.0.0.is_shared());
    // Nobody could say of 0.2.0 that it works, and it is the way back all the same.
    assert_eq!((state.current(), state.previous(), state.arrived()), (Some(v("0.3.0")), Some(v("0.2.0")), None));
    let text: serde_json::Value = serde_json::from_str(&shared.0.text()).unwrap();
    let names: Vec<_> = text.as_object().unwrap().keys().collect();
    assert_eq!(names, ["current", "made", "previous", "shared", "switched"]);
    assert!(!state.proved_itself(MADE + 900 * DAY), "nobody knows whether it has worked for everybody");
    // A home for one account is none of that.
    let own = Trial::with(&["0.1.0"]);
    own.change(|state| state.switch_to(&v("0.1.0"), None));
    assert!(!own.0.is_shared() && !own.text().contains("switched") && own.0.own() == own.0.root());
}

/// The version does not work for one of them, who gets the one before. For the other it works.
#[test]
fn one_persons_trouble_is_not_the_others() {
    let shared = Shared::with(&["0.1.0", "0.2.0"]);
    let before = shared.decided();
    let (one, other) = (shared.person("one"), shared.person("other"));
    assert_eq!([one.start(), one.start(), one.start()], [plain("0.2.0"), plain("0.2.0"), back("0.1.0", "0.2.0")]);
    one.0.arrived(&v("0.1.0")).unwrap();
    assert_eq!(one.start(), plain("0.1.0"), "it stays there");
    for _ in 0..3 {
        assert_eq!(other.start(), plain("0.2.0"));
        other.0.arrived(&v("0.2.0")).unwrap();
    }
    assert_eq!((one.current(), other.current()), (Some(v("0.1.0")), Some(v("0.2.0"))));
    assert_eq!(one.0.state().unwrap().failed(), [v("0.2.0")]);
    assert_eq!(shared.decided(), before, "nothing of it is written down for all");
}

#[test]
fn a_persons_state_begins_anew_with_what_the_administrator_decides() {
    let shared = Shared::with(&["0.1.0", "0.2.0"]);
    let one = shared.person("one");
    one.change(|state| state.go_back(&shared.0.0)).unwrap();
    assert_eq!(one.current(), Some(v("0.1.0")));
    assert_eq!(one.change(|state| state.go_back(&shared.0.0)), None, "there is no other way back");
    // The next version comes for everybody.
    shared.put_in("0.3.0");
    let state = one.0.state().unwrap();
    assert_eq!((state.current(), state.previous(), state.failed()), (Some(v("0.3.0")), Some(v("0.2.0")), vec![]));
    assert_eq!(one.start(), plain("0.3.0"));
    // The same one is put in anew, because something was wrong with it.
    one.change(|state| state.go_back(&shared.0.0)).unwrap();
    shared.put_in("0.3.0");
    assert_eq!((one.current(), one.0.state().unwrap().previous()), (Some(v("0.3.0")), Some(v("0.2.0"))));
    // Coy was removed and installed again, and the person's part has stayed behind.
    one.change(|state| state.go_back(&shared.0.0)).unwrap();
    shared.for_all().forget().unwrap();
    std::fs::remove_dir_all(shared.0.0.version(&v("0.2.0"))).unwrap();
    shared.put_in("0.3.0");
    assert_eq!(one.start(), plain("0.3.0"), "nothing is said of a version that this home never had");
}

#[test]
fn what_another_version_wrote_into_a_persons_part_stays() {
    let shared = Shared::with(&["0.1.0", "0.2.0"]);
    let one = shared.person("one");
    one.start();
    let path = one.0.own().join("state.json");
    let mut there: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    there["channel"] = "slow".into();
    // A later version tells more apart.
    there["for"]["computer"] = "that one".into();
    std::fs::write(&path, there.to_string()).unwrap();
    one.start();
    assert_eq!(one.0.state().unwrap().starts().len(), 2, "it is still the state for this version");
    shared.put_in("0.3.0");
    assert_eq!(one.start(), plain("0.3.0"));
    assert!(std::fs::read_to_string(&path).unwrap().contains("slow"));
}

#[test]
fn a_part_that_cannot_be_read_or_written_keeps_nobody_from_starting() {
    let shared = Shared::with(&["0.1.0", "0.2.0", "0.3.0"]);
    shared.for_all().hold(PATIENCE).map(|mut held| (held.state.switch_to(&v("0.2.0"), None), held.keep().unwrap())).unwrap();
    let one = shared.person("one");
    std::fs::create_dir_all(one.0.part().unwrap()).unwrap();
    std::fs::write(one.0.own().join("state.json"), "{ half").unwrap();
    assert_eq!(one.start(), plain("0.2.0"), "what everybody has, and not the newest that lies there");
    // There is a file where the folder should be.
    let other = shared.person("other");
    std::fs::write(other.0.part().unwrap(), b"").unwrap();
    assert!(other.0.hold(PATIENCE).is_err());
    assert_eq!(other.0.state().unwrap().next_start(&other.0), plain("0.2.0"));
    // The system does not say where the person's files are. Their word is not written down for all.
    let nobody = Home { root: shared.0.0.root().to_owned(), side: Side::Person(None) };
    let before = shared.decided();
    assert_eq!(nobody.hold(PATIENCE).unwrap_err().kind(), io::ErrorKind::NotFound);
    assert_eq!((nobody.state().unwrap().current(), shared.decided()), (Some(v("0.2.0")), before));
}

/// The window's lock, what comes down and the locks belong to the person, too.
#[test]
fn everything_that_a_person_writes_lies_in_their_part() {
    let shared = Shared::with(&["0.1.0", "0.2.0"]);
    let before = shared.decided();
    let (one, other) = (shared.person("one").0, shared.person("other").0);
    let window = one.window_lock().unwrap();
    window.try_lock_shared().unwrap();
    assert!(one.window_lock().unwrap().try_lock().is_err(), "the same person sees the window");
    other.window_lock().unwrap().try_lock().unwrap();
    assert_eq!((one.downloads(), one.versions()), (one.part().unwrap().join("downloads"), shared.0.0.root().join("versions")));
    one.left_to_another().unwrap();
    drop(window);
    one.forget().unwrap();
    assert_eq!(std::fs::read_dir(one.part().unwrap()).unwrap().count(), 0);
    assert_eq!(shared.decided(), before);
    // In a home of one's own the lock is where it always was.
    let own = Trial::with(&["0.1.0"]);
    own.0.window_lock().unwrap();
    assert!(own.0.root().join(WINDOW).is_file());
}

#[test]
fn the_setup_of_the_version_that_runs_puts_the_next_one_in() {
    let shared = Shared::with(&["0.1.0", "0.2.0"]);
    let one = shared.person("one").0;
    assert!(one.put_in_for_all(&v("0.2.0")).is_none());
    std::fs::write(one.root().join(SETUP), b"").unwrap();
    assert_eq!(one.put_in_for_all(&v("0.2.0")).unwrap().get_program(), one.root().join(SETUP));
    std::fs::write(one.setup(&v("0.2.0")), b"").unwrap();
    let command = one.put_in_for_all(&v("0.2.0")).unwrap();
    assert_eq!(command.get_program(), one.root().join("versions").join("0.2.0").join(SETUP));
    assert_eq!(command.get_args().collect::<Vec<_>>(), ["--all-accounts".as_ref(), "--take".as_ref(), one.part().unwrap().join("downloads").as_os_str()]);
}

/// Whoever can read a lock can hold it on Linux, and would keep the administrator from changing anything.
#[cfg(unix)]
#[test]
fn nobody_else_can_open_a_lock() {
    use std::os::unix::fs::PermissionsExt as _;
    let shared = Shared::with(&["0.1.0"]);
    let lock = std::fs::metadata(shared.0.0.root().join("state.lock")).unwrap();
    assert_eq!(lock.permissions().mode() & 0o777, 0o600);
}
