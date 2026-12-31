//! Coy for all accounts, on a computer of a test's own. The first program has no rights, and the second one is started by it as the system would do.
use super::*;
use crate::for_all::Ended;
use std::ffi::OsString;
use std::sync::Mutex;

/// A computer whose person is no administrator.
struct Both {
    trial: Trial,
}

impl Both {
    fn new() -> Self {
        Self::with("0.1.0-pre.2", "0.1.0-pre.2")
    }

    fn with(own: &str, newest: &str) -> Self {
        let mut both = Self { trial: Trial::new() };
        both.again(own, newest);
        both.trial.paper.runs.lock().unwrap().is_nobody = true;
        both
    }

    fn again(&mut self, own: &str, newest: &str) {
        self.trial.again(own, newest);
        let for_all = stand_in::places_for_all(&self.trial.root, "trial");
        // Each version brings its setup along.
        let shelf = Shelf { setup: Some(format!("the setup in {newest}").into_bytes()), home_of_all: Some(for_all.home.clone()), ..Shelf::with(newest) };
        self.trial.setup = Setup { for_all: Some(for_all), source: Arc::new(shelf), ..self.trial.setup.clone() };
    }

    /// The person says yes, and the second program does what it is told, with the rights that it has.
    fn agrees(&self) -> Arc<Mutex<Vec<String>>> {
        let told = Arc::new(Mutex::new(Vec::new()));
        let (setup, runs, hears) = (self.trial.setup.clone(), self.trial.paper.runs.clone(), told.clone());
        let second = move |given: &[OsString]| {
            hears.lock().unwrap().extend(given.iter().map(|given| given.to_str().unwrap().to_owned()));
            runs.lock().unwrap().is_nobody = false;
            let arguments = Arguments::read(given.iter().cloned()).unwrap();
            assert!(arguments.computers_part && arguments.all_accounts);
            let done = setup.for_the_computer().unwrap().quiet(&arguments);
            runs.lock().unwrap().is_nobody = true;
            Some(done.map_or_else(|failure| failure.code(), |()| 0))
        };
        self.trial.paper.runs.lock().unwrap().answers.push(Box::new(second));
        told
    }

    fn change(&self, change: Change, end_work: bool) -> Result<Heard, Failure> {
        self.trial.setup.change_for_all(change, end_work, &Stop::new(), &mut |_| ())
    }

    fn installs(&self) {
        self.agrees();
        assert_eq!(self.change(Change::Install { on_desktop: true }, false), Ok(Heard::Installed));
    }

    fn all(&self) -> Setup {
        self.trial.setup.for_the_computer().unwrap()
    }

    /// Coy runs from the home of all accounts, for this person or for somebody else.
    fn runs(&self, name: &str, for_somebody_else: bool) {
        let home = self.all().places.home;
        let path = home.version(&home.state().unwrap().current().unwrap()).join(name);
        let mut runs = self.trial.paper.runs.lock().unwrap();
        let id = 500 + runs.programs.len() as u32;
        runs.programs.push(Program { id, path });
        if for_somebody_else {
            runs.of_others.push(id);
        }
    }
}

/// All that is there for all accounts.
fn whole(version: &str) -> Vec<String> {
    let shortcut = if cfg!(windows) { "Coy.lnk".to_owned() } else { format!("{IDENTITY}.desktop") };
    let mut files = vec![
        format!("everybody/Coy/bin/{}", exe("coy")),
        format!("everybody/Coy/{}", exe("Coy")),
        format!("everybody/Coy/{}", exe("coy-setup")),
        "everybody/Coy/setup-licenses.txt".into(),
        "everybody/Coy/state.json".into(),
        "everybody/Coy/state.lock".into(),
        format!("everybody/Coy/versions/{version}/core/{}", exe("coyd")),
        format!("everybody/Coy/versions/{version}/{}", exe("coy-desktop")),
        format!("everybody/Coy/versions/{version}/{}", exe("coy-setup")),
        "everybody/Coy/work.lock".into(),
        format!("everybody/desktop/{shortcut}"),
        format!("everybody/menu/{shortcut}"),
        "registry/HKEY_LOCAL_MACHINE.Software.Coy tests.trial.Uninstall.Coy".into(),
    ];
    if cfg!(not(windows)) {
        files.push("everybody/Coy/coy.svg".into());
    }
    files.sort_unstable();
    files
}

#[test]
fn the_second_program_makes_what_is_for_all_and_nothing_of_a_person() {
    let both = Both::new();
    let told = both.agrees();
    assert_eq!(both.change(Change::Install { on_desktop: true }, false), Ok(Heard::Installed));
    assert_eq!(*told.lock().unwrap(), ["--all-accounts", "--computers-part", "--desktop-shortcut"]);
    assert_eq!(both.trial.files(), whole("0.1.0-pre.2"));
    let all = both.all();
    assert_eq!(all.found(), Found::There(v("0.1.0-pre.2")));
    let home = all.places.home.root();
    assert!(std::fs::read_to_string(home.join("state.json")).unwrap().contains(r#""shared": true"#));
    let entry = both.trial.paper.read(all.places.entry.as_ref().unwrap()).unwrap();
    let copy = home.join(COPY).display().to_string();
    for line in
        [format!("UninstallString=\"{copy}\" --uninstall --all-accounts"), format!("QuietUninstallString=\"{copy}\" --uninstall --all-accounts --quiet")]
    {
        assert!(entry.lines().any(|there| there == line), "{line} is not in\n{entry}");
        // Windows starts it as it stands there.
        let switches = line.split_once("\" ").unwrap().1;
        assert!(Arguments::read(switches.split(' ').map(OsString::from)).unwrap().all_accounts);
    }
    // The program for removing is the one whose proof was looked at, and not the one from a folder that a person can write to.
    assert_eq!(std::fs::read(home.join(COPY)).unwrap(), b"the setup in 0.1.0-pre.2");
}

#[test]
fn without_the_rights_nothing_is_changed() {
    let both = Both::new();
    let all = both.all();
    let stop = Stop::new();
    assert_eq!(all.install(None, &stop, &mut |_| ()), Err(Failure::NoRights));
    assert_eq!(all.repair(true, &stop, &mut |_| ()), Err(Failure::NoRights));
    assert_eq!(all.take(&both.trial.root, &stop, &mut |_| ()), Err(Failure::NoRights));
    assert_eq!(both.trial.files(), [""; 0]);
    // The person has said no.
    let back = Heard::Back { code: 3, own: Found::Nothing, all: Found::Nothing };
    assert_eq!(both.change(Change::Install { on_desktop: true }, false), Ok(back));
    assert_eq!(both.trial.files(), [""; 0]);
    both.installs();
    let before = both.trial.files();
    assert_eq!(all.remove(false, true, &mut |_| ()), Err(Failure::NoRights));
    let there = Found::There(v("0.1.0-pre.2"));
    assert_eq!(both.change(Change::Remove { with_data: true }, true), Ok(Heard::Back { code: 3, own: Found::Nothing, all: there }));
    assert_eq!(both.trial.files(), before);
}

#[test]
fn the_coy_for_one_account_gives_way_and_leaves_what_the_person_did() {
    let mut both = Both::new();
    let data = both.trial.has_data();
    both.trial.install().unwrap();
    // Coy has put these there for the person, and the next one goes on with them.
    let notifications = both.trial.setup.places.notifications.clone().unwrap();
    both.trial.setup.system.write_entry(&Entry { key: notifications, values: Vec::new() }).unwrap();
    std::fs::create_dir_all(both.trial.root.join("left by Coy")).unwrap();
    std::fs::write(both.trial.root.join("left by Coy").join("extension.js"), b"").unwrap();
    both.trial.runs(&exe("coy-desktop"));
    both.trial.runs(&format!("core/{}", exe("coyd")));
    both.trial.paper.runs.lock().unwrap().working = 1;
    let own = |both: &Both| both.trial.setup.found();

    // The person says no to Windows. Their Coy was not even closed.
    assert!(matches!(both.change(Change::Install { on_desktop: true }, true), Ok(Heard::Back { .. })));
    assert_eq!((own(&both), both.trial.paper.runs.lock().unwrap().programs.len()), (Found::There(v("0.1.0-pre.2")), 2));
    // The one for all accounts is in, and a task runs that nobody has agreed to stop.
    both.agrees();
    assert_eq!(both.change(Change::Install { on_desktop: true }, false), Err(Failure::Working(1)));
    assert_eq!((both.all().found(), own(&both)), (Found::There(v("0.1.0-pre.2")), Found::There(v("0.1.0-pre.2"))));
    // Then only the rest is done, and nobody asks for rights again.
    assert_eq!(both.change(Change::Install { on_desktop: true }, true), Ok(Heard::Installed));
    let mut files = whole("0.1.0-pre.2");
    files.extend(["left by Coy/extension.js", "person/.coy/data/sessions/1.json", "registry/Software.Coy tests.trial.AppUserModelId.Coy"].map(Into::into));
    files.sort_unstable();
    assert_eq!(both.trial.files(), files);
    assert!(data.is_dir());
}

#[test]
fn an_update_comes_from_the_persons_folder() {
    let mut both = Both::new();
    both.installs();
    both.again("0.1.0-pre.2", "0.1.0-pre.3");
    let folder = both.trial.root.join("downloads").join("of Coy");
    std::fs::create_dir_all(&folder).unwrap();
    // Coy asks for this. Without an archive there nobody is asked for anything.
    assert_eq!(both.trial.setup.has_taken(&folder), Err(Failure::NoVersion));
    std::fs::write(folder.join("next"), "0.1.0-pre.3").unwrap();
    let (stop, all) = (Stop::new(), both.all());
    both.trial.paper.runs.lock().unwrap().is_nobody = false;
    // Somebody else's Coy runs from the older one, and is not disturbed.
    both.runs(&exe("coy-desktop"), true);
    assert_eq!(all.take(&folder, &stop, &mut |_| ()), Ok(v("0.1.0-pre.3")));
    let state = all.places.home.state().unwrap();
    assert_eq!((state.current(), state.previous()), (Some(v("0.1.0-pre.3")), Some(v("0.1.0-pre.2"))));
    assert_eq!(both.trial.paper.runs.lock().unwrap().programs.len(), 1);
    assert_eq!(std::fs::read(all.places.copy()).unwrap(), b"the setup in 0.1.0-pre.3");
    let entry = both.trial.paper.read(all.places.entry.as_ref().unwrap()).unwrap();
    assert!(entry.contains("DisplayVersion=0.1.0-pre.3\n"), "{entry}");
    // Another account was faster, or somebody wants the old one back.
    for next in ["0.1.0-pre.3", "0.1.0-pre.1"] {
        std::fs::write(folder.join("next"), next).unwrap();
        assert_eq!(all.take(&folder, &stop, &mut |_| ()), Ok(v("0.1.0-pre.3")), "{next}");
    }
}

/// The first program, as Coy starts it: it passes on how the second one ended, and throws away what that has found to be wrong.
#[test]
fn what_the_second_program_says_of_an_update_is_passed_on() {
    let both = Both::new();
    both.installs();
    let folder = both.trial.root.join("part").join("downloads");
    let system = if cfg!(windows) { "win32-x64.zip" } else { "linux-x64.tar.gz" };
    let fetches = || {
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(format!("coy-0.1.0-pre.3-{system}")), b"").unwrap();
        std::fs::write(folder.join("coy-0.1.0-pre.3.sigstore.json"), b"").unwrap();
    };
    let ends_with = |code: Option<u8>| {
        both.trial.paper.runs.lock().unwrap().answers.push(Box::new(move |_| code));
        let ended = both.trial.setup.has_taken(&folder);
        (ended, std::fs::read_dir(&folder).unwrap().count())
    };
    fetches();
    assert_eq!(ends_with(None), (Ok(Ended::No), 2), "it waits until somebody says yes");
    assert_eq!(ends_with(Some(13)), (Ok(Ended::Badly(13)), 2));
    assert_eq!(ends_with(Some(0)), (Ok(Ended::Well), 2), "Coy tidies it away");
    assert_eq!(ends_with(Some(16)), (Ok(Ended::Badly(16)), 0));
    fetches();
    assert_eq!(ends_with(Some(17)), (Ok(Ended::Badly(17)), 0));
}

#[test]
fn another_accounts_coy_is_not_touched_and_keeps_all_of_it() {
    let both = Both::new();
    both.installs();
    let before = both.trial.files();
    both.runs(&exe("coy-desktop"), true);
    both.runs(&format!("core/{}", exe("coyd")), true);
    // This person sees none of it, and is told by the second program.
    let ended = |code| Ok(Heard::Back { code, own: Found::Nothing, all: Found::There(v("0.1.0-pre.2")) });
    for change in [Change::Repair, Change::Remove { with_data: false }] {
        both.agrees();
        assert_eq!(both.change(change, true), ended(27), "{change:?}");
        assert_eq!(both.trial.files(), before, "{change:?}");
    }
    let runs = |both: &Both| both.trial.paper.runs.lock().unwrap().programs.len();
    assert_eq!((runs(&both), both.trial.paper.runs.lock().unwrap().asked.len()), (2, 0), "nobody said anything to that core");
    // They have signed out.
    let mut there = both.trial.paper.runs.lock().unwrap();
    (there.programs, there.of_others) = (Vec::new(), Vec::new());
    drop(there);
    // This person's own Coy is closed first, as everywhere.
    both.runs(&exe("coy-desktop"), false);
    both.agrees();
    assert_eq!(both.change(Change::Repair, false), Ok(Heard::Installed));
    assert_eq!(runs(&both), 0);
}

#[test]
fn removing_takes_the_persons_part_and_leaves_that_of_the_others() {
    let mut both = Both::new();
    let data = both.trial.has_data();
    both.installs();
    let person = Home::at(both.all().places.home.root()).with_part(both.trial.root.join("part"));
    person.arrived(&v("0.1.0-pre.2")).unwrap();
    person.window_lock().unwrap();
    // On Windows Gecko has an empty folder in there.
    let for_gecko = both.trial.root.join("part").join("Gecko engine");
    std::fs::create_dir(&for_gecko).unwrap();
    both.trial.setup.places.leftovers.push(for_gecko);
    let other = Home::at(person.root()).with_part(both.trial.root.join("part of another"));
    other.arrived(&v("0.1.0-pre.2")).unwrap();
    both.agrees();
    let left = Left { folder: None, data: Some(data.clone()), data_gone: false };
    assert_eq!(both.change(Change::Remove { with_data: false }, false), Ok(Heard::Removed(left)));
    assert_eq!(both.trial.files(), ["part of another/state.json", "part of another/state.lock", "person/.coy/data/sessions/1.json"]);
    assert!(!both.trial.root.join("part").exists() && !both.all().places.home.root().exists());
    // It is gone, and the person thinks better of what they have kept.
    let left = Left { folder: None, data: None, data_gone: true };
    assert_eq!(both.change(Change::Remove { with_data: true }, false), Ok(Heard::Removed(left)));
    assert!(!data.exists());
}

/// Somebody has a Coy of their own, and removes the one that all accounts share.
#[test]
fn removing_for_all_leaves_a_coy_of_ones_own() {
    let both = Both::new();
    both.installs();
    both.trial.install().unwrap();
    let notifications = both.trial.setup.places.notifications.clone().unwrap();
    both.trial.setup.system.write_entry(&Entry { key: notifications.clone(), values: Vec::new() }).unwrap();
    both.agrees();
    assert!(matches!(both.change(Change::Remove { with_data: false }, false), Ok(Heard::Removed(_))));
    assert_eq!((both.all().found(), both.trial.setup.found()), (Found::Nothing, Found::There(v("0.1.0-pre.2"))));
    assert!(both.trial.setup.system.has_key(&notifications));
}

#[test]
fn which_coy_the_setup_is_about() {
    let mut both = Both::new();
    let about_all = |both: &Both| (both.trial.setup.is_about_all(false), both.trial.setup.is_about_all(true));
    assert_eq!(about_all(&both), (false, true));
    both.trial.install().unwrap();
    assert_eq!(about_all(&both), (false, true));
    both.installs();
    assert_eq!(about_all(&both), (true, true), "there is one for all accounts now");
    // The program that Windows starts for removing Coy is about the one that it belongs to.
    both.trial.install().unwrap();
    both.trial.setup.program = both.trial.setup.places.copy();
    assert_eq!(about_all(&both), (false, true));
    let all = both.all().places.home;
    for program in [all.root().join(COPY), all.setup(&v("0.1.0-pre.2"))] {
        both.trial.setup.program = program;
        assert_eq!(about_all(&both), (true, true));
    }
}

/// A person starts every program as an administrator. There is no second one, and all is done as if there were.
#[test]
fn an_administrator_needs_no_second_program() {
    let both = Both::new();
    both.trial.install().unwrap();
    both.trial.paper.runs.lock().unwrap().is_nobody = false;
    assert_eq!(both.change(Change::Install { on_desktop: true }, false), Ok(Heard::Installed));
    assert_eq!(both.trial.files(), whole("0.1.0-pre.2"));
    assert_eq!(both.change(Change::Repair, false), Ok(Heard::Installed));
    assert!(matches!(both.change(Change::Remove { with_data: false }, false), Ok(Heard::Removed(_))));
    assert_eq!(both.trial.files(), [""; 0]);
}

#[test]
fn the_shared_listener_is_updated_and_removed_with_its_old_copies() {
    let both = Both::new();
    both.installs();
    let all = both.all();
    let home = &all.places.home;
    let version = home.state().unwrap().current().unwrap();
    let source = home.version(&version).join("core").join(coy_home::PORT);
    let target = home.root().join(coy_home::PORT);
    both.trial.paper.runs.lock().unwrap().is_nobody = false;
    for bytes in [b"first", b"later"] {
        std::fs::write(&source, bytes).unwrap();
        all.install(None, &Stop::new(), &mut |_| ()).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), bytes);
    }
    let old = home.root().join("coy-port.exe.old2");
    std::fs::write(&old, b"older").unwrap();
    assert!(all.remove(false, false, &mut |_| ()).unwrap().folder.is_none());
    assert!(!target.exists() && !old.exists());
}

#[test]
fn the_command_is_read_without_rights_and_changed_only_with_them() {
    let both = Both::new();
    both.installs();
    let setup = &both.trial.setup;
    let state = || setup.system.command_state(&both.all().places).unwrap();
    assert_eq!(setup.command_for_all(CommandAction::State), Ok(Ended::Well));
    assert_eq!(state(), CommandState::On);
    assert_eq!(setup.command_for_all(CommandAction::Off), Ok(Ended::No));
    assert_eq!(state(), CommandState::On);
    let told = both.agrees();
    assert_eq!(setup.command_for_all(CommandAction::Off), Ok(Ended::Well));
    assert_eq!(*told.lock().unwrap(), ["--all-accounts", "--computers-part", "--command", "off"]);
    assert_eq!(state(), CommandState::Off);
    assert_eq!(setup.command_for_all(CommandAction::On), Ok(Ended::No));
    both.agrees();
    assert_eq!(setup.command_for_all(CommandAction::On), Ok(Ended::Well));
    assert_eq!(state(), CommandState::On);
}
