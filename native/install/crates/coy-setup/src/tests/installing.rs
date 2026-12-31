use super::*;

/// What is there when all is done, on the computer of a person who wants a shortcut on the desktop.
fn whole(version: &str) -> Vec<String> {
    let icon = if cfg!(windows) { None } else { Some("programs/Coy/coy.svg".to_owned()) };
    let shortcut = if cfg!(windows) { "Coy.lnk".to_owned() } else { format!("{IDENTITY}.desktop") };
    let mut files = vec![
        format!("programs/Coy/bin/{}", exe("coy")),
        format!("desktop/{shortcut}"),
        format!("menu/{shortcut}"),
        format!("programs/Coy/{}", exe("Coy")),
        format!("programs/Coy/{}", exe("coy-setup")),
        "programs/Coy/setup-licenses.txt".into(),
        "programs/Coy/state.json".into(),
        "programs/Coy/state.lock".into(),
        format!("programs/Coy/versions/{version}/core/{}", exe("coyd")),
        format!("programs/Coy/versions/{version}/{}", exe("coy-desktop")),
        "programs/Coy/work.lock".into(),
        "registry/Software.Coy tests.trial.Uninstall.Coy".into(),
    ];
    files.extend(icon);
    files.sort_unstable();
    files
}

#[test]
fn all_that_is_made_is_on_the_plan() {
    let trial = Trial::new();
    assert_eq!(trial.setup.found(), Found::Nothing);
    assert_eq!(trial.install(), Ok(v("0.1.0-pre.2")));
    assert_eq!(trial.files(), whole("0.1.0-pre.2"));
    assert_eq!(trial.setup.found(), Found::There(v("0.1.0-pre.2")));
    let home = trial.home().root();
    assert_eq!(std::fs::read(home.join(coy_home::STARTER)).unwrap(), b"the starter of 0.1.0-pre.2");
    assert_eq!(std::fs::read(home.join(COPY)).unwrap(), b"the setup of 0.1.0-pre.2");
    let entry = trial.paper.read(trial.setup.places.entry.as_ref().unwrap()).unwrap();
    let copy = home.join(COPY).display().to_string();
    for line in [
        "DisplayName=Coy",
        "DisplayVersion=0.1.0-pre.2",
        "Publisher=115dkk",
        &format!("InstallLocation={}", home.display()),
        &format!("UninstallString=\"{copy}\" --uninstall"),
        &format!("QuietUninstallString=\"{copy}\" --uninstall --quiet"),
        "EstimatedSize=97",
        "NoModify=1",
        "InstallDate=20261224",
    ] {
        assert!(entry.lines().any(|there| there == line), "{line} is not in\n{entry}");
    }
}

#[test]
fn an_old_setup_brings_the_newest_version_and_leaves_what_a_newer_one_made() {
    let mut trial = Trial::new();
    trial.again("0.1.0-pre.2", "0.1.0-pre.9");
    assert_eq!(trial.install(), Ok(v("0.1.0-pre.9")), "it has lain in the downloads folder for months");
    trial.again("0.1.0-pre.5", "0.1.0-pre.9");
    trial.install().unwrap();
    let starter = || std::fs::read_to_string(trial.setup.places.starter()).unwrap();
    assert_eq!(starter(), "the starter of 0.1.0-pre.5");
    assert_eq!(trial.home().state().unwrap().setup(), Some(v("0.1.0-pre.5")));
    let mut trial = trial;
    trial.again("0.1.0-pre.2", "0.1.0-pre.9");
    trial.install().unwrap();
    assert_eq!(std::fs::read_to_string(trial.setup.places.starter()).unwrap(), "the starter of 0.1.0-pre.5");
    // Unless something is missing. Then all of it is of one setup again, and is known as that.
    std::fs::remove_file(trial.setup.places.starter()).unwrap();
    assert_eq!(trial.setup.found(), Found::Unfinished);
    trial.install().unwrap();
    assert_eq!(std::fs::read_to_string(trial.setup.places.starter()).unwrap(), "the starter of 0.1.0-pre.2");
    assert_eq!(std::fs::read_to_string(trial.setup.places.copy()).unwrap(), "the setup of 0.1.0-pre.2");
    assert_eq!(trial.home().state().unwrap().setup(), Some(v("0.1.0-pre.2")));
}

/// Coy has updated itself since, and the setup is older than what is there.
#[test]
fn an_old_setup_never_takes_a_newer_version_away() {
    let mut trial = Trial::new();
    trial.again("0.1.0-pre.2", "0.1.0-pre.9");
    trial.install().unwrap();
    trial.again("0.1.0-pre.2", "0.1.0-pre.3");
    assert_eq!(trial.install(), Ok(v("0.1.0-pre.9")));
    assert_eq!(trial.setup.repair(false, &Stop::new(), &mut |_| ()), Ok(v("0.1.0-pre.9")));
    assert_eq!(trial.home().state().unwrap().current(), Some(v("0.1.0-pre.9")));
}

#[test]
fn nothing_is_put_beside_files_that_are_not_coys() {
    let trial = Trial::new();
    let theirs = trial.home().root().join("versions").join("1.0.0").join("my work.txt");
    std::fs::create_dir_all(theirs.parent().unwrap()).unwrap();
    std::fs::write(&theirs, b"years of it").unwrap();
    assert_eq!(trial.setup.found(), Found::SomebodyElses);
    assert_eq!(trial.install(), Err(Failure::NotOurs(trial.home().root().to_owned())));
    assert_eq!(trial.setup.repair(true, &Stop::new(), &mut |_| ()), Err(Failure::NotOurs(trial.home().root().to_owned())));
    assert_eq!(trial.files(), ["programs/Coy/versions/1.0.0/my work.txt"]);
    // Neither does removing touch them.
    trial.setup.remove(true, true, &mut |_| ()).unwrap();
    assert_eq!(trial.files(), ["programs/Coy/versions/1.0.0/my work.txt"]);
    // An empty folder is nobody's, and a file with its name is somebody's.
    let trial = Trial::new();
    std::fs::create_dir_all(trial.home().root()).unwrap();
    assert_eq!(trial.setup.found(), Found::Nothing);
    std::fs::remove_dir(trial.home().root()).unwrap();
    std::fs::write(trial.home().root(), b"").unwrap();
    assert_eq!(trial.setup.found(), Found::SomebodyElses);
}

#[test]
fn a_cancelled_one_leaves_nothing_but_the_download_and_the_next_goes_on() {
    let trial = Trial::new();
    let stop = Stop::new();
    let part = trial.home().downloads().join("coy-0.1.0-pre.2-linux-x64.tar.gz.part");
    let stopped = trial.setup.install(Some(true), &stop, &mut |step| {
        if let Step::Bringing(_) = step {
            std::fs::create_dir_all(trial.home().downloads()).unwrap();
            std::fs::write(&part, b"half of it").unwrap();
            std::fs::create_dir_all(trial.home().versions()).unwrap();
            stop.stop();
        }
    });
    assert_eq!(stopped, Err(Failure::Getting(Error::Stopped)));
    assert_eq!(trial.files(), ["programs/Coy/downloads/coy-0.1.0-pre.2-linux-x64.tar.gz.part", "programs/Coy/work.lock"]);
    assert!(!trial.home().versions().exists());
    assert_eq!(trial.setup.found(), Found::Unfinished, "it is still known as Coy's folder");
    trial.install().unwrap();
    assert_eq!(trial.setup.found(), Found::There(v("0.1.0-pre.2")));
}

#[test]
fn a_shortcut_on_the_desktop_is_there_only_if_somebody_wants_it() {
    let trial = Trial::new();
    let desktop = trial.setup.places.shortcuts()[1].path.clone();
    let install = |wants| trial.setup.install(wants, &Stop::new(), &mut |_| ()).unwrap();
    install(Some(false));
    assert!(!desktop.exists() && trial.setup.places.shortcuts()[0].path.exists());
    install(None);
    assert!(!desktop.exists(), "nobody was asked");
    install(Some(true));
    // One that is there is made anew, as when it leads nowhere any more.
    std::fs::write(&desktop, b"damaged").unwrap();
    trial.setup.repair(false, &Stop::new(), &mut |_| ()).unwrap();
    assert_eq!(std::fs::read_to_string(&desktop).unwrap(), trial.setup.places.starter().display().to_string());
}

#[test]
fn a_repair_brings_the_version_anew_and_closes_coy_for_it() {
    let trial = Trial::new();
    trial.install().unwrap();
    let desktop = trial.home().program(&v("0.1.0-pre.2"));
    std::fs::write(&desktop, b"damaged").unwrap();
    trial.install().unwrap();
    assert_eq!(std::fs::read(&desktop).unwrap(), b"damaged", "installing does not look into a version that is there");
    trial.runs(&exe("coy-desktop"));
    trial.runs(&format!("core/{}", exe("coyd")));
    trial.paper.runs.lock().unwrap().working = 2;
    let repair = |end_work| trial.setup.repair(end_work, &Stop::new(), &mut |_| ());
    assert_eq!(repair(false), Err(Failure::Working(2)), "nobody has agreed to that");
    assert_eq!(std::fs::read(&desktop).unwrap(), b"damaged");
    assert_eq!(trial.paper.runs.lock().unwrap().programs.len(), 2, "and nothing was closed");
    assert_eq!(repair(true), Ok(v("0.1.0-pre.2")));
    assert_eq!(std::fs::read(&desktop).unwrap(), b"the desktop");
    assert_eq!(trial.paper.runs.lock().unwrap().programs, []);
}

#[test]
fn a_setup_without_a_starter_installs_nothing() {
    let mut trial = Trial::new();
    trial.setup.starter = Default::default();
    assert_eq!(trial.install(), Err(Failure::NoStarter));
    assert_eq!(trial.files(), [""; 0]);
    // As the setup of this very build, unless somebody has handed it one.
    if option_env!("COY_SETUP_STARTER").is_none_or(str::is_empty) {
        assert!(Setup::usual().unwrap().starter.is_empty());
    }
}

#[test]
fn a_setup_that_is_started_again_at_once_waits_for_the_one_before() {
    let trial = Trial::new();
    let before = Work::begin(trial.home()).unwrap();
    std::thread::scope(|scope| {
        scope.spawn(move || {
            std::thread::sleep(Duration::from_millis(900));
            drop(before);
        });
        assert_eq!(trial.install(), Ok(v("0.1.0-pre.2")));
    });
    let _at_it = Work::begin(trial.home()).unwrap();
    assert_eq!(trial.install(), Err(Failure::Getting(Error::Busy)));
}

/// An Internet café that lets nobody put anything on the desktop.
#[test]
fn coy_is_installed_also_where_the_desktop_is_closed() {
    let trial = Trial::new();
    std::fs::write(trial.root.join("desktop"), b"it is not even a folder").unwrap();
    assert_eq!(trial.install(), Ok(v("0.1.0-pre.2")));
    assert!(trial.setup.places.shortcuts()[0].path.is_file());
    assert_eq!(trial.setup.found(), Found::There(v("0.1.0-pre.2")));
    // Without the menu nobody would find it.
    let trial = Trial::new();
    std::fs::write(trial.root.join("menu"), b"").unwrap();
    assert!(matches!(trial.install(), Err(Failure::Getting(Error::NotWritable { .. }))));
}
