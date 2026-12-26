#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used, reason = "a test stops with a panic")]

mod support;

use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::symlink;
use std::path::PathBuf;
use std::process::Command;
use std::{env, fs};

use coy_engine_fence::{Kind, fonts};
use support::Place;

// Give each test its own HOME and program, without changing the test runner's environment.
fn at(custom: bool, test: impl FnOnce(PathBuf, PathBuf)) {
    let current = std::thread::current();
    let name = current.name().unwrap();
    if let Some(folder) = env::var_os("COY_TEST_FONTS") {
        test(folder.into(), env::home_dir().unwrap());
        return;
    }
    let place = Place::new();
    let program = place.0.join("engine");
    let test_program = env::current_exe().unwrap();
    if fs::hard_link(&test_program, &program).is_err() {
        fs::copy(test_program, &program).unwrap();
    }
    let home = place.0.join("A&B");
    fs::create_dir(&home).unwrap();
    let status = Command::new(program)
        .args(["--exact", name])
        .env_clear()
        .env("HOME", home)
        .env("FONTCONFIG_FILE", if custom { place.0.join("base.conf") } else { PathBuf::new() })
        .env("XDG_DATA_DIRS", std::ffi::OsStr::from_bytes(b"/invalid-\xff:/opt/extra"))
        .env("COY_TEST_FONTS", &place.0)
        .status()
        .unwrap();
    assert!(status.success());
}

#[test]
fn only_an_installed_fonts_folder_is_added_after_the_original_config() {
    at(true, |place, home| {
        let base = place.join("base.conf");
        fs::write(&base, "<fontconfig/>").unwrap();
        let folder = place.join("fonts");
        for present in [false, true] {
            if present {
                fs::create_dir(&folder).unwrap();
            }
            for kind in [Kind::Web, Kind::Gecko] {
                let read = fonts::to_read();
                let file = fonts::write(&place.join("data"), kind).unwrap();
                let xml = fs::read_to_string(file).unwrap();
                let include = format!(r#"<include ignore_missing="yes">{}</include>"#, base.display());
                let after = xml.split_once(&include).unwrap().1;
                assert_eq!(after.contains(&format!("<dir>{}</dir>", folder.display())), present);
                assert_eq!(read.contains(&folder), present);
                assert!(read.contains(&base));
                assert!(!read.contains(&place));
                assert!(after.contains(&format!("<cachedir>{}/data/fontconfig</cachedir>", place.display())));
                assert!(place.join("data/fontconfig").is_dir());
                assert!(!xml.contains("Pretendard"));
                if kind == Kind::Web {
                    assert!(!xml.contains("A&amp;B"));
                    assert!(!read.contains(&home));
                }
            }
        }
    });
}

#[test]
fn a_previous_page_cannot_choose_where_the_file_is_written() {
    let place = Place::new();
    let cache = place.own();
    let file = fonts::write(&cache, Kind::Here).unwrap();
    let other = place.0.join("other");
    fs::write(&other, "untouched").unwrap();
    fs::remove_file(&file).unwrap();
    symlink(&other, &file).unwrap();
    assert_eq!(fonts::write(&cache, Kind::Here).unwrap(), file);
    assert_eq!(fs::read_to_string(other).unwrap(), "untouched");
    assert!(!file.is_symlink());
    assert!(fs::read_to_string(file).unwrap().ends_with("</fontconfig>\n"));
}

#[test]
fn the_persons_fonts_survive_a_change_of_home() {
    at(false, |place, home| {
        let personal = home.join(".local/share/fonts");
        fs::create_dir_all(&personal).unwrap();
        fs::create_dir_all(home.join(".config/fontconfig")).unwrap();
        symlink(&place, home.join(".fonts")).unwrap();
        let read = fonts::to_read();
        let file = fonts::write(&place.join("data"), Kind::Gecko).unwrap();
        let xml = fs::read_to_string(file).unwrap();
        assert!(xml.contains(r#"<include ignore_missing="yes">/etc/fonts/fonts.conf</include>"#));
        assert!(xml.contains("/A&amp;B/.config/fontconfig/fonts.conf</include>"));
        assert!(xml.contains("/A&amp;B/.local/share/fonts</dir>"));
        assert!(xml.contains("<dir>/opt/extra/fonts</dir>"));
        assert!(!xml.contains("/invalid-"));
        assert!(!xml.contains("/.fonts</dir>"));
        assert!(read.contains(&personal));
        assert!(read.iter().all(|path| path.exists() && !home.starts_with(path.canonicalize().unwrap())));
    });
}
