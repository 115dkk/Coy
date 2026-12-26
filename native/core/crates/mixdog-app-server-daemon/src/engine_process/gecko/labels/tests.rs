use std::os::windows::io::{FromRawHandle, OwnedHandle};

use mixdog_fsio::Unlaned;
use mixdog_testkit as fixture;
use windows_sys::Win32::Security::{
    CreateWellKnownSid, SECURITY_MAX_SID_SIZE, SID_AND_ATTRIBUTES, SetTokenInformation, TOKEN_ADJUST_DEFAULT, TOKEN_MANDATORY_LABEL, TokenIntegrityLevel,
    WinLowLabelSid,
};
use windows_sys::Win32::Storage::FileSystem::FILE_GENERIC_EXECUTE;
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

use super::*;

const DATA: &str = "COY_TEST_LOW_INTEGRITY_DATA";

#[test]
fn only_engine_files_open_at_low_integrity() {
    let place = tempfile::tempdir().unwrap();
    let data = place.path();
    let engine = data.join("engine");
    let program = engine.join("gecko-program/version");
    fixture::create_dir_all(program.join("libraries"));
    fixture::write(program.join("firefox.exe"), "program");
    fixture::write(program.join("libraries/module"), "module");
    fixture::create_dir_all(data.join("private"));
    fixture::write(data.join("private/existing"), "secret");
    protect(&Unlaned, data).unwrap();
    fixture::write(data.join("private/new"), "secret");
    for path in ["private/existing", "private/new"] {
        let file = opened(&Unlaned, &data.join(path), false, Access::Strict).unwrap().unwrap();
        assert!(Label::new(PRIVATE).unwrap().matches(&file, false).unwrap());
    }
    fs::OpenOptions::new().access_mode(FILE_GENERIC_EXECUTE).open(&Unlaned, data.join("private/existing")).unwrap();
    prepare(&Unlaned, &engine, &program).unwrap();
    fixture::write(program.join("libraries/script"), "script");
    for path in ["picked", "web/picked", "gecko/picked"] {
        fixture::write(engine.join(path).join("chosen"), "picked");
    }
    protect(&Unlaned, data).unwrap();
    prepare(&Unlaned, &engine, &program).unwrap();
    let mut child = fixture::spawn_with_env(std::env::current_exe().unwrap(), &["::labels::tests::low_reader".as_ref()], &[(DATA, data.as_os_str())], false);
    // A filter matching zero tests also exits successfully. Only the probe writes this file.
    assert!(child.wait().unwrap().success());
    assert_eq!(fixture::read_string(engine.join("gecko/profile/result")), "passed");
}

#[test]
fn the_walk_shares_live_files_and_does_not_enter_servos_profile() {
    use std::io::{Read, Write};

    let place = tempfile::tempdir().unwrap();
    let data = place.path();
    let profile = data.join("engine/profile");
    fixture::create_dir_all(&profile);
    let low = Label::new(WRITABLE).unwrap();
    low.set(&directory(&Unlaned, &profile).unwrap(), true).unwrap();
    fixture::write(profile.join("session"), "open");
    let dir = data.join("state");
    fixture::create_dir(&dir);
    let current = dir.join("current");
    let log = dir.join("log");
    fixture::write(&current, "old");
    fixture::write(&log, "a");
    let mut reader = File::open(&Unlaned, &log).unwrap();
    let mut writer = fs::OpenOptions::new().append(true).open(&Unlaned, &log).unwrap();
    let mut replaced = false;
    let mut read = String::new();
    protect_with(&Unlaned, data, |path| {
        if path == current && !replaced {
            let new = dir.join("next");
            fixture::write(&new, "new");
            fs::rename(&Unlaned, new, &current).unwrap();
            replaced = true;
        } else if path == log && read.is_empty() {
            writer.write_all(b"b").unwrap();
            reader.read_to_string(&mut read).unwrap();
        }
    })
    .unwrap();
    assert!(replaced);
    assert_eq!(fixture::read_string(&current), "new");
    assert_eq!(read, "ab");
    let private = Label::new(PRIVATE).unwrap();
    for path in [current, log] {
        let file = opened(&Unlaned, &path, false, Access::Live).unwrap().unwrap();
        assert!(private.matches(&file, false).unwrap());
    }
    assert!(private.matches(&directory(&Unlaned, &data.join("engine")).unwrap(), true).unwrap());
    assert!(low.matches(&directory(&Unlaned, &profile).unwrap(), true).unwrap());
    let session = opened(&Unlaned, &profile.join("session"), false, Access::Live).unwrap().unwrap();
    assert!(low.matches(&session, false).unwrap());
    protect_with(&Unlaned, data, |_| panic!("the marker should have saved the walk")).unwrap();
    fixture::remove_file(data.join("engine/gecko-program").join(walk::COMPLETE));
    let mut visited = false;
    protect_with(&Unlaned, data, |_| visited = true).unwrap();
    assert!(visited, "a labelled root is not proof of a completed walk");
}

#[test]
fn a_sharing_violation_is_retried_but_not_ignored() {
    let mut calls = 0;
    let busy = || io::Error::from_raw_os_error(ERROR_SHARING_VIOLATION as i32);
    retry(&Unlaned, || {
        calls += 1;
        if calls == 1 { Err(busy()) } else { Ok(()) }
    })
    .unwrap();
    assert_eq!(calls, 2);
    assert_eq!(retry::<()>(&Unlaned, || Err(busy())).unwrap_err().raw_os_error(), busy().raw_os_error());
}

#[test]
fn a_junction_never_changes_what_it_points_to() {
    let place = tempfile::tempdir().unwrap();
    let data = place.path().join("data");
    // Name by name: mklink takes what follows a slash for a switch.
    let program = data.join("engine").join("gecko-program").join("version");
    let elsewhere = place.path().join("elsewhere");
    let link = program.join("link");
    fixture::create_dir_all(&program);
    fixture::create_dir(&elsewhere);
    let mut cmd = fixture::spawn_with_env(
        "cmd.exe",
        &["/d".as_ref(), "/c".as_ref(), "mklink".as_ref(), "/J".as_ref(), link.as_os_str(), elsewhere.as_os_str()],
        &[],
        false,
    );
    assert!(cmd.wait().unwrap().success());
    protect(&Unlaned, &data).unwrap();
    assert!(!Label::new(PRIVATE).unwrap().matches(&directory(&Unlaned, &elsewhere).unwrap(), true).unwrap());
    assert!(prepare(&Unlaned, &data.join("engine"), &program).is_err());
    assert!(!Label::new(PROGRAM).unwrap().matches(&directory(&Unlaned, &elsewhere).unwrap(), true).unwrap());
}

#[test]
fn low_reader() {
    let Some(data) = std::env::var_os(DATA) else { return };
    let data = Path::new(&data);
    assert_eq!(fixture::read_string(data.join("private/existing")), "secret");
    lower_this_process().unwrap();
    for path in ["private/existing", "private/new"] {
        assert_eq!(fs::read(&Unlaned, data.join(path)).unwrap_err().kind(), io::ErrorKind::PermissionDenied);
    }
    let engine = data.join("engine");
    let program = engine.join("gecko-program/version");
    fs::OpenOptions::new().access_mode(FILE_GENERIC_EXECUTE).open(&Unlaned, program.join("firefox.exe")).unwrap();
    assert_eq!(fixture::read_string(program.join("libraries/module")), "module");
    assert_eq!(fixture::read_string(program.join("libraries/script")), "script");
    for path in ["picked", "web/picked", "gecko/picked"] {
        assert_eq!(fixture::read_string(engine.join(path).join("chosen")), "picked");
    }
    for path in [program.join("firefox.exe"), program.join("new"), engine.join("gecko/picked/chosen"), engine.join("gecko/new")] {
        assert_eq!(fs::write(&Unlaned, path, "changed").unwrap_err().kind(), io::ErrorKind::PermissionDenied);
    }
    fixture::write(engine.join("gecko/gecko-frames/frame"), "frame");
    fixture::write(engine.join("gecko/profile/result"), "passed");
}

fn lower_this_process() -> io::Result<()> {
    let mut token = null_mut();
    let mut storage = [0u32; (SECURITY_MAX_SID_SIZE as usize).div_ceil(4)];
    let mut size = size_of_val(&storage) as u32;
    let sid = storage.as_mut_ptr().cast();
    // SAFETY: the token output and the aligned SID buffer are writable for the sizes supplied.
    unsafe {
        worked(OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_DEFAULT, &raw mut token))?;
        let token = OwnedHandle::from_raw_handle(token);
        worked(CreateWellKnownSid(WinLowLabelSid, null_mut(), sid, &raw mut size))?;
        const SE_GROUP_INTEGRITY: u32 = 0x20;
        let label = TOKEN_MANDATORY_LABEL { Label: SID_AND_ATTRIBUTES { Sid: sid, Attributes: SE_GROUP_INTEGRITY } };
        worked(SetTokenInformation(token.as_raw_handle(), TokenIntegrityLevel, (&raw const label).cast(), size_of_val(&label) as u32))
    }
}
