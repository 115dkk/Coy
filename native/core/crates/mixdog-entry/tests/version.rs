#![allow(clippy::disallowed_methods, clippy::disallowed_types, reason = "the test runs the program")]

use std::process::Command;

/// Nothing of the person's is read or written for it: the home that the program is given does not exist.
#[test]
fn the_command_says_its_version() {
    let nowhere = std::env::temp_dir().join(format!("coy-version-{}", std::process::id())).join("home");
    for word in ["--version", "-V"] {
        let said = Command::new(mixdog_testkit::bin_exe!("coy"))
            .arg(word)
            .env("HOME", &nowhere)
            .env("USERPROFILE", &nowhere)
            .env("COY_HOME", &nowhere)
            .output()
            .unwrap();
        assert!(said.status.success());
        assert_eq!(String::from_utf8(said.stdout).unwrap().trim_end(), format!("coy {}", env!("CARGO_PKG_VERSION")));
        assert!(said.stderr.is_empty() && !nowhere.exists());
    }
}
