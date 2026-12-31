use super::*;
use crate::command::path::{contains, edit};
use std::fs;

fn state(trial: &Trial) -> CommandState {
    trial.setup.system.command_state(&trial.setup.places).unwrap()
}

#[test]
fn the_command_is_on_the_first_time_only_and_removal_takes_it_away() {
    let mut trial = Trial::new();
    trial.install().unwrap();
    let terminal = trial.home().root().join("bin").join(exe("coy"));
    assert_eq!(fs::read(&terminal).unwrap(), b"the terminal of 0.1.0-pre.2");
    assert_eq!(state(&trial), CommandState::On);
    trial.again("0.1.0-pre.3", "0.1.0-pre.3");
    trial.install().unwrap();
    assert_eq!(state(&trial), CommandState::On);
    fs::remove_file(&terminal).unwrap();
    trial.setup.repair(false, &Stop::new(), &mut |_| ()).unwrap();
    assert_eq!(fs::read(&terminal).unwrap(), b"the terminal of 0.1.0-pre.3");
    assert_eq!(state(&trial), CommandState::On);
    trial.setup.remove(false, false, &mut |_| ()).unwrap();
    assert_eq!(state(&trial), CommandState::Off);
    assert!(!terminal.exists() && !trial.home().root().exists());
}

#[test]
fn an_older_installation_gets_the_file_but_no_command() {
    let mut trial = Trial::new();
    let installed = trial.install().unwrap();
    trial.setup.command(CommandAction::Off).unwrap();
    let terminal = trial.setup.places.terminal();
    fs::remove_file(&terminal).unwrap();
    fs::remove_dir(trial.home().root().join("bin")).unwrap();
    trial.again("0.1.0-pre.3", "0.1.0-pre.3");
    assert_eq!(trial.setup.found(), Found::There(installed));
    trial.install().unwrap();
    assert_eq!(state(&trial), CommandState::Off);
    assert!(terminal.is_file());
    fs::remove_file(&terminal).unwrap();
    trial.setup.repair(false, &Stop::new(), &mut |_| ()).unwrap();
    assert_eq!(state(&trial), CommandState::Off);
    assert!(terminal.is_file());
    fs::remove_file(&terminal).unwrap();
    trial.setup.command(CommandAction::On).unwrap();
    assert_eq!(state(&trial), CommandState::On);
    assert!(terminal.is_file());
}

#[test]
fn the_path_is_edited_only_at_the_entry_for_this_home() {
    let bin = r"C:\Users\Zoë\Coy\bin";
    let old = r"%SystemRoot%\system32;;C:\Users\Zoë\Coy\binary;%TOOLS%";
    let new = format!("{old};{bin}");
    assert!(!contains(old, bin));
    assert_eq!(edit(old, bin, true), Some(new.clone()));
    assert_eq!(edit(&new, bin, false).as_deref(), Some(old));
    let middle = r"%SystemRoot%\system32;;c:\users\ZOË\coy\BIN\;C:\Users\Zoë\Coy\binary;%TOOLS%";
    assert_eq!(edit(middle, bin, true), None);
    assert_eq!(edit(middle, bin, false).as_deref(), Some(old));
    assert_eq!(edit("", bin, false), None);
    assert_eq!(edit("", bin, true).as_deref(), Some(bin));
    assert_eq!(edit(bin, bin, false).as_deref(), Some(""));
    assert_eq!(edit(&format!("{bin};{old}"), bin, false).as_deref(), Some(old));
}

#[test]
fn the_command_needs_one_action_and_no_other_job() {
    let read = |given: &str| Arguments::read(given.split_whitespace().map(Into::into));
    for (value, action) in [("on", CommandAction::On), ("off", CommandAction::Off), ("state", CommandAction::State)] {
        assert_eq!(read(&format!("--command {value}")).unwrap().command, Some(action));
    }
    for wrong in ["", "bad", "on --repair", "off --uninstall", "on --command off", "state --desktop-shortcut"] {
        assert!(read(&format!("--command {wrong}")).is_err());
    }
}

#[test]
fn a_folder_in_the_way_of_the_command_neither_breaks_setup_nor_goes_with_it() {
    let trial = Trial::new();
    let work = Work::begin(trial.home()).unwrap();
    let folder = trial.setup.places.terminal();
    fs::create_dir_all(&folder).unwrap();
    let notes = folder.join("notes.txt");
    fs::write(&notes, b"mine").unwrap();
    drop(work);
    trial.install().unwrap();
    assert_eq!(state(&trial), CommandState::Off);
    trial.setup.remove(false, false, &mut |_| ()).unwrap();
    assert_eq!(fs::read(notes).unwrap(), b"mine");
}

#[test]
fn a_build_without_the_terminal_starter_installs_nothing() {
    let mut trial = Trial::new();
    trial.setup.terminal = Default::default();
    assert_eq!(trial.install(), Err(Failure::NoStarter));
    assert_eq!(trial.files(), [""; 0]);
}

#[cfg(windows)]
#[test]
fn the_registry_keeps_the_type_and_rejects_a_number() {
    use windows_registry::{CURRENT_USER, Type, Value};
    let trial = Trial::new();
    let key = trial.root.file_name().unwrap().to_str().unwrap();
    let places = places(&trial.root, key);
    let environment = CURRENT_USER.create(format!(r"{}\Environment", registry(&trial.root))).unwrap();
    for ty in [Type::String, Type::ExpandString] {
        let mut before = Value::from(r"%SystemRoot%\System32;%USERPROFILE%");
        before.set_ty(ty);
        environment.set_value("Path", &before).unwrap();
        ThisSystem.set_command(&places, true).unwrap();
        assert_eq!(ThisSystem.command_state(&places).unwrap(), CommandState::On);
        assert_eq!(environment.get_value("Path").unwrap().ty(), ty);
        ThisSystem.set_command(&places, false).unwrap();
        assert_eq!(environment.get_value("Path").unwrap(), before);
    }
    environment.set_u32("Path", 123).unwrap();
    assert!(ThisSystem.command_state(&places).is_err());
    for on in [true, false] {
        assert!(ThisSystem.set_command(&places, on).is_err());
        assert_eq!(environment.get_u32("Path").unwrap(), 123);
    }
}
