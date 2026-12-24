//! `coy-desktop --pairing-screen`: the screen on which a person connects a phone. The core starts it, on Windows on a desktop of
//! its own, and speaks to it through its standard input and output alone: whoever reads the code and says that the numbers match
//! lets a phone into everything Coy can do, so neither passes through anything another program can reach.
//!
//! It covers every monitor, which alone is enough to frighten somebody. So the person's own desktop stays in sight behind it,
//! nothing counts down, nothing is red, and Esc leads back from every step at once.
//!
//! In the order of what depends on what: [`conversation`] has the lines and the steps, [`pages`] what each step says, [`layout`]
//! where it stands, [`code`] the code as rectangles, [`draw`] the card, [`backdrop`] the soft copy of the desktop, [`desk`] the
//! monitors and the way back for each system, and [`stage`] the windows and what happens in time.

pub mod backdrop;
pub mod code;
pub mod conversation;
pub mod desk;
pub mod draw;
pub mod layout;
pub mod pages;
pub mod stage;

use std::io::{self, BufRead, Read, Write};
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::mpsc;

use conversation::{Line, MAX_LINE_BYTES, Said};
use desk::WayBack;

/// The argument that makes the program this screen and nothing else.
pub const ARGUMENT: &str = "--pairing-screen";

/// From the end of the input, or of the conversation, to the end of the program, whatever its windows are doing.
const GONE_WITHIN: Duration = Duration::from_millis(600);

/// The way to the core. Nothing else in the program can write to it.
pub struct Out(Box<dyn Write>);

impl Out {
    fn say(&mut self, said: Said) {
        // An error means that nobody listens any more. The input ends then too, and with it the screen.
        if let Err(error) = self.0.write_all(said.line().as_bytes()).and_then(|()| self.0.flush()) {
            log::warn!("the core does not listen: {error}");
        }
    }
}

/// Takes the standard output for the conversation alone: what a library prints from here on goes to the standard error.
#[cfg(unix)]
fn take_output() -> io::Result<Out> {
    use std::os::fd::AsFd;
    let own = io::stdout().as_fd().try_clone_to_owned()?;
    // SAFETY: both are open for the whole life of the program.
    if unsafe { libc::dup2(libc::STDERR_FILENO, libc::STDOUT_FILENO) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(Out(Box::new(std::fs::File::from(own))))
}

#[cfg(windows)]
fn take_output() -> io::Result<Out> {
    use std::os::windows::io::AsHandle;
    use windows_sys::Win32::System::Console::{GetStdHandle, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE, SetStdHandle};
    let own = io::stdout().as_handle().try_clone_to_owned()?;
    // SAFETY: the calls take numbers alone, and the handle of the error output stays open as long as the program runs.
    if unsafe { SetStdHandle(STD_OUTPUT_HANDLE, GetStdHandle(STD_ERROR_HANDLE)) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(Out(Box::new(std::fs::File::from(own))))
}

/// Reads the core's lines to the end of the input, or to the first that is none, and then sees to it that the program ends.
fn listen(input: impl Read, lines: &mpsc::UnboundedSender<Line>) -> Result<(), String> {
    let mut input = io::BufReader::new(input);
    loop {
        let mut line = Vec::new();
        let read = input.by_ref().take(MAX_LINE_BYTES).read_until(b'\n', &mut line).map_err(|error| error.to_string())?;
        if read == 0 {
            return Ok(());
        }
        if !line.ends_with(b"\n") {
            return Err("a line without an end".to_owned());
        }
        let line = Line::read(&line)?;
        // After its goodbye the core has nothing more to say, and the end begins here, not when the windows come to it.
        let last = line == Line::Bye {};
        if lines.send(line).is_err() || last {
            return Ok(());
        }
    }
}

/// Runs the screen to its end.
pub fn run() -> io::Result<()> {
    let out = take_output()?;
    #[cfg(windows)]
    desk::no_input_method();
    // Before anything else: once the core has switched to this program's desktop, the way back can no longer be asked for.
    let way_back = WayBack::remember().map(Arc::new);
    let seen = std::thread::Builder::new().name("pairing-desk".into()).spawn(desk::look_around)?;
    let (to, lines) = mpsc::unbounded_channel();
    let back = way_back.clone();
    std::thread::Builder::new().name("pairing-lines".into()).spawn(move || {
        if let Err(error) = listen(io::stdin(), &to) {
            log::error!("the core said something this screen does not take: {error}");
        }
        drop(to);
        desk::end_within(GONE_WITHIN, back);
    })?;
    stage::run(out, lines, seen, way_back);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heard(input: &str) -> (Vec<Line>, Result<(), String>) {
        let (to, mut lines) = mpsc::unbounded_channel();
        let end = listen(input.as_bytes(), &to);
        drop(to);
        (std::iter::from_fn(|| lines.blocking_recv()).collect(), end)
    }

    #[test]
    fn lines_are_heard_to_the_end_of_the_input() {
        assert_eq!(heard("{\"type\":\"intro\"}\n{\"type\":\"bye\"}\n"), (vec![Line::Intro {}, Line::Bye {}], Ok(())));
        assert_eq!(heard(""), (vec![], Ok(())));
        assert_eq!(heard("{\"type\":\"bye\"}\nhello\n"), (vec![Line::Bye {}], Ok(())), "and nothing after a goodbye");
    }

    #[test]
    fn the_first_line_that_is_none_ends_it() {
        let (lines, end) = heard("{\"type\":\"intro\"}\n{\"type\":\"hello\"}\n{\"type\":\"bye\"}\n");
        assert_eq!(lines, [Line::Intro {}]);
        assert!(end.is_err());
        let (lines, end) = heard("{\"type\":\"bye\"}");
        assert!(lines.is_empty() && end.is_err(), "a line that was cut off is none");
        let (lines, end) = heard(&format!("{}{{\"type\":\"bye\"}}\n", " ".repeat(5_000)));
        assert!(lines.is_empty() && end.is_err(), "nor is one that is too long");
    }

    #[test]
    fn no_error_repeats_what_the_line_held() {
        let (_, end) = heard("{\"type\":\"code\",\"invitation\":\"coy-pair:1:secret\",\"more\":1}\n");
        assert!(!end.unwrap_err().contains("secret"));
    }
}
