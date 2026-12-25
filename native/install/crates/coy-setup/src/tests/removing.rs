use super::*;

fn remove(trial: &Trial, with_data: bool, end_work: bool) -> Result<Left, Failure> {
    trial.setup.remove(with_data, end_work, &mut |_| ())
}

#[test]
fn nothing_is_left_but_conversations_and_settings() {
    let mut trial = Trial::new();
    let data = trial.has_data();
    trial.install().unwrap();
    // The desktop has shown a notification, and Computer Use was turned on.
    let notifications = trial.setup.places.notifications.clone().unwrap();
    trial.setup.system.write_entry(&Entry { key: notifications, values: Vec::new() }).unwrap();
    std::fs::create_dir_all(trial.root.join("left by Coy")).unwrap();
    std::fs::write(trial.root.join("left by Coy").join("extension.js"), b"").unwrap();
    // An update is on its way, and the version before is still there.
    std::fs::create_dir_all(trial.home().versions().join("0.1.0-pre.1").join("core")).unwrap();
    std::fs::create_dir_all(trial.home().downloads()).unwrap();
    std::fs::write(trial.home().downloads().join("coy-0.1.0-pre.3.sigstore.json"), b"").unwrap();
    let (sign_in, starter) = (trial.setup.places.sign_in.clone().unwrap(), trial.setup.places.starter());
    sign_in.switch_on(&starter).unwrap();
    // A window was open.
    std::fs::write(trial.home().root().join(coy_home::WINDOW), b"").unwrap();
    let left = remove(&trial, false, false).unwrap();
    assert_eq!(left, Left { folder: None, data: Some(data), data_gone: false });
    assert_eq!(trial.files(), ["person/.coy/data/sessions/1.json"]);
    assert!(!sign_in.is_on(&starter), "nothing starts it any more");
    assert!(!trial.home().root().exists() && trial.home().root().parent().unwrap().exists());
    assert_eq!(trial.setup.found(), Found::Nothing);
    assert!(trial.setup.program.is_file(), "the setup in the downloads folder stays");
    // Once more does no harm, and the data can go later.
    let left = remove(&trial, true, false).unwrap();
    assert_eq!(left, Left { folder: None, data: None, data_gone: true });
    assert_eq!(trial.files(), [""; 0]);
}

#[test]
fn what_the_person_has_put_into_the_home_stays() {
    let trial = Trial::new();
    trial.install().unwrap();
    std::fs::write(trial.home().root().join("notes.txt"), b"theirs").unwrap();
    // Their own shortcut has the same name, and leads elsewhere.
    let desktop = trial.setup.places.shortcuts()[1].path.clone();
    std::fs::write(&desktop, b"/somewhere/else").unwrap();
    // And another Coy of theirs starts at the sign-in.
    let (sign_in, other) = (trial.setup.places.sign_in.clone().unwrap(), trial.root.join("another").join("Coy"));
    sign_in.switch_on(&other).unwrap();
    let left = remove(&trial, false, false).unwrap();
    assert!(sign_in.is_on(&other));
    sign_in.switch_off(&other).unwrap();
    assert_eq!(left.folder.as_deref(), Some(trial.home().root()));
    let desktop = desktop.strip_prefix(&trial.root).unwrap().to_str().unwrap().replace('\\', "/");
    assert_eq!(trial.files(), [desktop, "programs/Coy/notes.txt".into()]);
    assert_eq!(trial.setup.found(), Found::SomebodyElses, "what is left there is theirs");
}

#[test]
fn a_task_is_not_stopped_without_a_word() {
    let trial = Trial::new();
    trial.install().unwrap();
    assert_eq!(trial.setup.is_open(), None);
    trial.runs(&exe("coy-desktop"));
    trial.runs(&format!("core/{}", exe("coyd")));
    trial.paper.runs.lock().unwrap().working = 3;
    assert_eq!(trial.setup.is_open(), Some(3));
    let before = trial.files();
    assert_eq!(remove(&trial, false, false), Err(Failure::Working(3)));
    let asked = std::mem::take(&mut trial.paper.runs.lock().unwrap().asked);
    let expected = ["ctl --json status", "ctl --json stop --when-idle --reason userStop", "ctl --json cancel-drain --drain-id d-1"];
    assert_eq!(asked, expected, "the core goes on with what it does");
    assert_eq!(trial.files(), before);
    remove(&trial, false, true).unwrap();
    assert_eq!(trial.paper.runs.lock().unwrap().asked, ["ctl --json stop --force --reason userStop"]);
    assert_eq!(trial.files(), [""; 0]);
}

#[test]
fn nothing_goes_while_coy_stays_open() {
    let trial = Trial::new();
    trial.install().unwrap();
    trial.runs(&exe("coy-desktop"));
    trial.paper.runs.lock().unwrap().stubborn = true;
    let before = trial.files();
    assert_eq!(remove(&trial, true, true), Err(Failure::StillOpen));
    assert_eq!(trial.files(), before);
    // Neither while somebody works with it in a terminal, though the desktop has closed.
    trial.paper.runs.lock().unwrap().stubborn = false;
    trial.runs(&format!("core/{}", exe("coy")));
    assert_eq!(remove(&trial, true, true), Err(Failure::StillOpen));
    assert_eq!((trial.files(), trial.paper.runs.lock().unwrap().programs.len()), (before, 1));
    // A Coy that somebody unpacked elsewhere is no concern of this one.
    let mut runs = trial.paper.runs.lock().unwrap();
    runs.programs = vec![Program { id: 7, path: trial.root.join("unpacked").join(exe("coy-desktop")) }];
    drop(runs);
    remove(&trial, false, false).unwrap();
}

#[test]
fn only_a_folder_that_looks_like_coys_is_offered_for_deleting() {
    let mut trial = Trial::new();
    let person = trial.setup.places.person.clone();
    assert_eq!(crate::plan::is_data(person.join(".coy"), &person), None, "there is none");
    let data = trial.has_data();
    assert_eq!(crate::plan::is_data(data.clone(), &person), Some(data));
    // `COY_HOME` names the person's own folder, or one above it, and there is a `data` in it.
    std::fs::create_dir_all(person.join("data")).unwrap();
    std::fs::create_dir_all(trial.root.join("data")).unwrap();
    assert_eq!(crate::plan::is_data(person.clone(), &person), None);
    assert_eq!(crate::plan::is_data(trial.root.clone(), &person), None);
    assert_eq!(crate::plan::is_data(person.join(".coy").join(".."), &person), None);
    assert_eq!(crate::plan::is_data("data".into(), &person), None);
}
