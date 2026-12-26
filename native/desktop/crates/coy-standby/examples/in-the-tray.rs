//! For the tests of the icon: puts one in the tray, says what it hears line by line, and does what it is told: `icon <tooltip>`, `marked <tooltip>`,
//! `none`. It ends with its input.

use std::io::{BufRead, Write};

use coy_standby::tray::{Act, Face, Line, Tray};

fn main() {
    let say = |line: String| {
        let mut out = std::io::stdout().lock();
        let _ = writeln!(out, "{line}").and_then(|()| out.flush());
    };
    let tray = Tray::follow("Coy", move |heard| say(format!("{heard:?}"))).expect("a thread for the icon");
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        let (what, tooltip) = line.split_once(' ').unwrap_or((&line, ""));
        let menu = vec![
            Line::Says("2_tasks & more".into()),
            Line::Rule,
            Line::Does(Act::Open, "Open Coy".into()),
            Line::Does(Act::NewTask, "New task".into()),
            Line::Does(Act::Last, "Quit Coy".into()),
        ];
        let face = Face { tooltip: tooltip.replace("\\n", "\n"), marked: what == "marked", menu };
        tray.show((what != "none").then_some(face));
    }
}
