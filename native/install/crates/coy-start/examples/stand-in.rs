//! Stands in for the desktop in the starter's tests (`tests/starter.rs`). It writes down what it was given into `given` beside it, and then
//! does what the file `does` beside it says: `arrives`, or `stays` for a minute after that, or nothing, as a desktop that breaks at its start.
//! Where people cannot write beside a program, `COY_STAND_IN` names a folder for `given`, which is called after the version then.
use std::io::Write as _;

fn main() {
    let me = std::env::current_exe().expect("the program knows where it lies");
    let folder = me.parent().expect("a program lies in a folder");
    let beside = |name: &str| folder.join(name);
    let given: Vec<_> = std::env::args().skip(1).collect();
    let notes = std::env::var_os("COY_STAND_IN").map(|notes| {
        let version = folder.file_name().expect("a version lies in a folder").to_string_lossy();
        std::path::Path::new(&notes).join(format!("given-{version}"))
    });
    let mut lines = std::fs::File::options().create(true).append(true).open(notes.unwrap_or(beside("given"))).expect("its folder can be written to");
    writeln!(lines, "{} {}", std::process::id(), given.join("|")).expect("its folder can be written to");
    let does = std::fs::read_to_string(beside("does")).unwrap_or_default();
    if does == "arrives" || does == "stays" {
        let (home, version) = coy_home::Home::of_this_program().expect("it lies in a home");
        home.arrived(&version).expect("the state can be written");
        writeln!(lines, "arrived").expect("its folder can be written to");
    }
    if does == "stays" {
        std::thread::sleep(std::time::Duration::from_secs(60));
    }
}
