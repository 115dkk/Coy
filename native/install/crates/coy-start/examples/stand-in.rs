//! Stands in for the desktop in the starter's tests (`tests/starter.rs`). It writes down what it was given into `given` beside it, and then
//! does what the file `does` beside it says: `arrives`, or nothing, as a desktop that breaks at its start.
use std::io::Write as _;

fn main() {
    let me = std::env::current_exe().expect("the program knows where it lies");
    let beside = |name: &str| me.parent().expect("a program lies in a folder").join(name);
    let given: Vec<_> = std::env::args().skip(1).collect();
    let mut lines = std::fs::File::options().create(true).append(true).open(beside("given")).expect("its folder can be written to");
    writeln!(lines, "{} {}", std::process::id(), given.join("|")).expect("its folder can be written to");
    if std::fs::read_to_string(beside("does")).is_ok_and(|does| does == "arrives") {
        let (home, version) = coy_home::Home::of_this_program().expect("it lies in a home");
        home.arrived(&version).expect("the state can be written");
        writeln!(lines, "arrived").expect("its folder can be written to");
    }
}
