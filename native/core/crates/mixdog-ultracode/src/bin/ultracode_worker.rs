//! The process of a script, as `coyd ultracode-worker` is: what the tests of this crate start.
//!
//! With arguments it is one that a script has broken: it takes the script and the word to begin as the engine does, then says each
//! argument as a line and nothing more until its input ends.

use std::io::BufRead;
use std::io::Write;

fn main() {
    mixdog_rt::abort_on_panic();
    let lines: Vec<String> = std::env::args().skip(1).collect();
    if lines.is_empty() {
        mixdog_ultracode::serve_stdio();
    }
    let mut heard = std::io::stdin().lock().lines();
    let mut say = std::io::stdout();
    let mut next = || drop(heard.next());
    next();
    writeln!(say, r#"{{"script":{{"Ok":{{"name":"broken","description":"b"}}}}}}"#).expect("the core hears");
    next();
    for line in lines {
        writeln!(say, "{line}").expect("the core hears");
    }
    while heard.next().is_some() {}
}
