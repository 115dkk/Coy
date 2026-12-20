//! The stand-in engine: `coy-frame-producer` started beside this program, its stdout read on a thread so the ping echoes it
//! prints (`ping <sent_at> echoed in frame <seq>`) can be matched with the frames that carry them.

use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};

pub struct Producer {
    child: Child,
    pub lines: Receiver<String>,
}

/// The producer program: next to this one, `coy-frame-producer` (`.exe` on Windows).
pub fn program_path() -> PathBuf {
    let name = if cfg!(windows) { "coy-frame-producer.exe" } else { "coy-frame-producer" };
    std::env::current_exe().ok().and_then(|exe| exe.parent().map(|dir| dir.join(name))).unwrap_or_else(|| PathBuf::from(name))
}

impl Producer {
    pub fn start(name: &str, scale: u32, fps: u32) -> std::io::Result<Self> {
        let mut child = Command::new(program_path())
            .args(["--name", name, "--width", "1280", "--height", "900", "--scale", &scale.to_string(), "--fps", &fps.to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()?;
        let (send, lines) = channel();
        if let Some(stdout) = child.stdout.take() {
            std::thread::spawn(move || {
                for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                    if send.send(line).is_err() {
                        break;
                    }
                }
            });
        }
        Ok(Self { child, lines })
    }

    pub fn stop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for Producer {
    fn drop(&mut self) {
        self.stop();
    }
}

/// `ping 123456 echoed in frame 42` -> (123456, 42).
pub fn parse_ping_echo(line: &str) -> Option<(u64, u64)> {
    let mut words = line.split_whitespace();
    if words.next()? != "ping" {
        return None;
    }
    let sent = words.next()?.parse().ok()?;
    if words.next()? != "echoed" || words.next()? != "in" || words.next()? != "frame" {
        return None;
    }
    let seq = words.next()?.parse().ok()?;
    Some((sent, seq))
}

#[cfg(test)]
mod tests {
    use super::parse_ping_echo;

    #[test]
    fn a_ping_echo_line_names_the_time_and_the_frame() {
        assert_eq!(parse_ping_echo("ping 123456 echoed in frame 42"), Some((123456, 42)));
        assert_eq!(parse_ping_echo("fps=60 drawn_ms_avg=1.2 input=0 dropped_input=0"), None);
        assert_eq!(parse_ping_echo("ping x echoed in frame 1"), None);
    }
}
