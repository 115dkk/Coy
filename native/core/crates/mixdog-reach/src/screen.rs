//! The pairing screen, as the core sees it: a port ([`PairingScreen`]), the lines that pass over it, and the real one, a
//! program the core starts itself and speaks to over its standard input and output.
//!
//! The screen is the only place that is told the invitation and the six digits, and the only one that can say that they
//! match. It decides nothing: it draws what it is told and reports what was pressed.
//!
//! Each line is one JSON object with its `type`:
//!
//! ```text
//! core → screen   look { theme, locale, reducedMotion }   first, and once
//!                 intro
//!                 code { invitation }
//!                 compare { code, phone: { name, model } }
//!                 paired { phone: { name, model } }
//!                 ended { reason }      different | expired | left | failed
//!                 bye                   the program goes back to the person's desktop and ends
//! screen → core   ready                 the first frame is painted
//!                 alive                 at least every two seconds, from the thread that draws
//!                 start | newCode | matches | differs | leave
//! ```
//!
//! After `expired`, `left` and `failed` the person may ask for a new code; after `different` and `paired` only leave.

use std::io;
use std::io::BufRead as _;
use std::io::Read as _;
use std::path::Path;
use std::path::PathBuf;

use async_trait::async_trait;
use mixdog_reach_wire::InvitationText;
use mixdog_reach_wire::pairing::ComparisonCode;
use mixdog_reach_wire::pairing::PhoneDescription;
use mixdog_spawn::owned::OwnedChild;
use mixdog_spawn::owned::OwnedCommand;
use mixdog_spawn::owned::OwnedPipes;
use serde::Deserialize;
use serde_json::Value;
use serde_json::json;
use tokio::sync::mpsc;

/// The program, without the platform's suffix: the desktop, started as the pairing screen alone.
pub const PROGRAM: &str = "coy-desktop";

/// The argument that makes the desktop the pairing screen and nothing else.
pub const PROGRAM_ARGUMENT: &str = "--pairing-screen";

/// The longest line the core reads from the screen.
const MAX_LINE_BYTES: u64 = 256;

/// Lines that may wait in either direction.
const QUEUE: usize = 16;

/// How the person's Coy looks, handed on from the client that asked for the pairing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Look {
    pub theme: String,
    pub locale: String,
    pub reduced_motion: bool,
}

impl Look {
    /// Whether both names are ones, and not text of any kind on its way to a screen the person trusts.
    pub(crate) fn is_plain(&self) -> bool {
        [&self.theme, &self.locale]
            .into_iter()
            .all(|name| (1..=64).contains(&name.len()) && name.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.')))
    }
}

/// Why the screen shows an end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    /// The person said that the numbers differ.
    Different,
    /// The two minutes of the code are over.
    Expired,
    /// The phone went away before the person had answered.
    Left,
    Failed,
}

/// What the screen is to show. `Debug` hides what only the screen may know.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToScreen {
    Look(Look),
    Intro,
    Code { invitation: InvitationText },
    Compare { code: ComparisonCode, phone: PhoneDescription },
    Paired { phone: PhoneDescription },
    Ended(Ended),
    Bye,
}

fn described(phone: &PhoneDescription) -> Value {
    json!({ "name": phone.name(), "model": phone.model() })
}

impl ToScreen {
    /// The line for it, without its end.
    fn line(&self) -> String {
        let line = match self {
            Self::Look(look) => json!({ "type": "look", "theme": look.theme, "locale": look.locale, "reducedMotion": look.reduced_motion }),
            Self::Intro => json!({ "type": "intro" }),
            Self::Code { invitation } => json!({ "type": "code", "invitation": invitation.as_str() }),
            Self::Compare { code, phone } => json!({ "type": "compare", "code": code.as_str(), "phone": described(phone) }),
            Self::Paired { phone } => json!({ "type": "paired", "phone": described(phone) }),
            Self::Ended(ended) => {
                let reason = match ended {
                    Ended::Different => "different",
                    Ended::Expired => "expired",
                    Ended::Left => "left",
                    Ended::Failed => "failed",
                };
                json!({ "type": "ended", "reason": reason })
            }
            Self::Bye => json!({ "type": "bye" }),
        };
        line.to_string()
    }
}

/// What the screen says.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FromScreen {
    /// Its first frame is painted.
    Ready,
    Alive,
    /// The person read the introduction and goes on.
    Start,
    NewCode,
    Matches,
    Differs,
    Leave,
}

/// A line of the screen's.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Said {
    r#type: FromScreen,
}

impl FromScreen {
    /// Whether the person did something.
    pub(crate) fn is_input(self) -> bool {
        !matches!(self, Self::Ready | Self::Alive)
    }
}

/// Where the screen stands: a desktop of its own, or windows over all monitors. Dropped, it is gone and the person has their
/// own desktop back, whatever state the program is in.
pub trait Stage: Send {
    /// Brings the screen before the person. Called once, after [`FromScreen::Ready`]: before it there is nothing to see.
    fn show(&mut self) -> io::Result<()>;
}

/// A running screen.
pub struct ScreenLink {
    /// To the screen; dropped, the screen's input ends and it goes by itself.
    pub to: mpsc::Sender<ToScreen>,
    /// From the screen; it ends when the screen has.
    pub from: mpsc::Receiver<FromScreen>,
    pub stage: Box<dyn Stage>,
}

/// Starts pairing screens.
#[async_trait]
pub trait PairingScreen: Send + Sync {
    /// Starts one, which nobody sees before its [`Stage`] shows it. An error says why there is none, in words.
    async fn open(&self) -> Result<ScreenLink, String>;
}

/// The real screen: `coy-desktop --pairing-screen`, from the bundle this core stands in.
pub struct ScreenProgram {
    program: Option<PathBuf>,
}

impl ScreenProgram {
    /// The program beside the folder of `core`, the running core's own program: a bundle has `coy-desktop` at its top and the
    /// core under `core/`. No client names it, and no variable does.
    pub fn of_core(core: &Path) -> Self {
        let folder = core.parent().filter(|folder| folder.file_name().is_some_and(|name| name == "core"));
        Self { program: folder.and_then(Path::parent).map(|bundle| bundle.join(format!("{PROGRAM}{}", std::env::consts::EXE_SUFFIX))) }
    }

    pub fn program(&self) -> Option<&Path> {
        self.program.as_deref()
    }
}

#[async_trait]
impl PairingScreen for ScreenProgram {
    async fn open(&self) -> Result<ScreenLink, String> {
        let program = self.program.as_ref().ok_or("this core does not stand in a Coy bundle, so it has no pairing screen")?;
        let (pipes, stage) = start(&OwnedCommand::new(program).arg(PROGRAM_ARGUMENT)).await.map_err(|error| format!("{}: {error}", program.display()))?;
        let (to, lines_in) = mpsc::channel(QUEUE);
        let (lines_out, from) = mpsc::channel(QUEUE);
        let OwnedPipes { input, output, errors } = pipes;
        thread("reach-screen-in", move || write_lines(input, lines_in)).map_err(|error| error.to_string())?;
        thread("reach-screen-out", move || read_lines(output, &lines_out)).map_err(|error| error.to_string())?;
        thread("reach-screen-err", move || log_lines(errors)).map_err(|error| error.to_string())?;
        Ok(ScreenLink { to, from, stage })
    }
}

/// How the program is started and brought before the person. **The one place for it**: on Windows it belongs on a private
/// desktop, made here before the program and switched to by [`Stage::show`]. Until then, and on Linux, the program's
/// own windows cover all monitors as soon as it opens them, and there is nothing to switch.
async fn start(command: &OwnedCommand) -> io::Result<(OwnedPipes, Box<dyn Stage>)> {
    let (child, pipes) = OwnedChild::spawn(command).await?;
    Ok((pipes, Box::new(OwnWindows { _child: child })))
}

/// The program over the person's own desktop. Dropping the child ends it, and its windows with it.
struct OwnWindows {
    _child: OwnedChild,
}

impl Stage for OwnWindows {
    fn show(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn thread(name: &str, work: impl FnOnce() + Send + 'static) -> io::Result<()> {
    std::thread::Builder::new().name(name.to_owned()).spawn(work).map(drop)
}

/// Ends, and with it the program's input, when the core has no more to say or the program does not listen.
fn write_lines(mut input: impl io::Write, mut lines: mpsc::Receiver<ToScreen>) {
    while let Some(line) = lines.blocking_recv() {
        if input.write_all(format!("{}\n", line.line()).as_bytes()).and_then(|()| input.flush()).is_err() {
            return;
        }
    }
}

/// Ends at the end of the program's output, and at the first line that is none of the screen's: a program that says
/// something else is not the one this core belongs to.
fn read_lines(output: impl io::Read, lines: &mpsc::Sender<FromScreen>) {
    let mut output = io::BufReader::new(output);
    loop {
        let mut line = Vec::new();
        match output.by_ref().take(MAX_LINE_BYTES).read_until(b'\n', &mut line) {
            Ok(read) if read > 0 && line.ends_with(b"\n") => {}
            _ => return,
        }
        let Ok(Said { r#type: said }) = serde_json::from_slice(&line) else {
            tracing::warn!("the pairing screen said something this core does not know");
            return;
        };
        if lines.blocking_send(said).is_err() {
            return;
        }
    }
}

/// Reads the program's errors to their end, so that it never waits for room to write one.
fn log_lines(errors: impl io::Read) {
    let mut errors = io::BufReader::new(errors);
    let mut line = Vec::new();
    while errors.by_ref().take(4096).read_until(b'\n', &mut line).is_ok_and(|read| read > 0) {
        tracing::debug!(target: "pairing_screen", "{}", String::from_utf8_lossy(&line).trim_end());
        line.clear();
    }
}

/// A screen without a program, for tests: what the core shows arrives in [`StandInScreen::shown`], and [`StandInScreen::press`]
/// does what a person would.
#[cfg(any(test, feature = "test-support"))]
pub mod stand_in {
    use std::sync::Arc;
    use std::sync::Mutex;
    use std::sync::atomic::AtomicBool;
    use std::sync::atomic::Ordering;

    use super::*;

    /// Opens [`StandInScreen`]s and hands them to the test.
    pub struct StandIn {
        opened: mpsc::UnboundedSender<StandInScreen>,
        /// In words, why no screen comes up.
        pub refuses: Mutex<Option<String>>,
    }

    impl StandIn {
        pub fn new() -> (Arc<Self>, mpsc::UnboundedReceiver<StandInScreen>) {
            let (opened, screens) = mpsc::unbounded_channel();
            (Arc::new(Self { opened, refuses: Mutex::default() }), screens)
        }
    }

    #[async_trait]
    impl PairingScreen for StandIn {
        async fn open(&self) -> Result<ScreenLink, String> {
            if let Some(refusal) = self.refuses.lock().unwrap().clone() {
                return Err(refusal);
            }
            let (to, shown) = mpsc::channel(QUEUE);
            let (press, from) = mpsc::channel(QUEUE);
            let (before, gone) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
            let _ = self.opened.send(StandInScreen { shown, press: Some(press), before: before.clone(), gone: gone.clone() });
            Ok(ScreenLink { to, from, stage: Box::new(Flags { before, gone }) })
        }
    }

    struct Flags {
        before: Arc<AtomicBool>,
        gone: Arc<AtomicBool>,
    }

    impl Stage for Flags {
        fn show(&mut self) -> io::Result<()> {
            self.before.store(true, Ordering::SeqCst);
            Ok(())
        }
    }

    impl Drop for Flags {
        fn drop(&mut self) {
            self.gone.store(true, Ordering::SeqCst);
        }
    }

    pub struct StandInScreen {
        shown: mpsc::Receiver<ToScreen>,
        press: Option<mpsc::Sender<FromScreen>>,
        before: Arc<AtomicBool>,
        gone: Arc<AtomicBool>,
    }

    impl StandInScreen {
        /// The next thing the core shows; `None` once it has let go of the screen.
        pub async fn shown(&mut self) -> Option<ToScreen> {
            self.shown.recv().await
        }

        pub async fn press(&self, said: FromScreen) {
            if let Some(press) = &self.press {
                let _ = press.send(said).await;
            }
        }

        /// The program ends.
        pub fn end(&mut self) {
            self.press = None;
        }

        /// The person sees it.
        pub fn is_before_the_person(&self) -> bool {
            self.before.load(Ordering::SeqCst) && !self.is_gone()
        }

        /// The person has their desktop back.
        pub fn is_gone(&self) -> bool {
            self.gone.load(Ordering::SeqCst)
        }
    }
}

#[cfg(test)]
mod tests {
    use mixdog_reach_wire::Invitation;
    use mixdog_reach_wire::KeyDigest;
    use mixdog_reach_wire::PairingSecret;

    use super::*;

    #[test]
    fn the_screens_program_stands_above_the_cores_folder() {
        let suffix = std::env::consts::EXE_SUFFIX;
        let bundle = Path::new("bundle");
        let program = ScreenProgram::of_core(&bundle.join("core").join("coyd"));
        assert_eq!(program.program(), Some(bundle.join(format!("coy-desktop{suffix}")).as_path()));
        for elsewhere in ["coyd", "bin/coyd", "target/debug/coyd", "core"] {
            assert_eq!(ScreenProgram::of_core(Path::new(elsewhere)).program(), None, "{elsewhere}");
        }
    }

    #[test]
    fn the_lines_to_the_screen_are_fixed() {
        let phone = PhoneDescription::new("내 휴대폰", "SM-F966N").unwrap();
        let lines = [
            (
                ToScreen::Look(Look { theme: "dark".into(), locale: "ko".into(), reduced_motion: true }),
                r#"{"type":"look","theme":"dark","locale":"ko","reducedMotion":true}"#,
            ),
            (ToScreen::Intro, r#"{"type":"intro"}"#),
            (ToScreen::Paired { phone }, r#"{"type":"paired","phone":{"name":"내 휴대폰","model":"SM-F966N"}}"#),
            (ToScreen::Ended(Ended::Different), r#"{"type":"ended","reason":"different"}"#),
            (ToScreen::Ended(Ended::Expired), r#"{"type":"ended","reason":"expired"}"#),
            (ToScreen::Ended(Ended::Left), r#"{"type":"ended","reason":"left"}"#),
            (ToScreen::Ended(Ended::Failed), r#"{"type":"ended","reason":"failed"}"#),
            (ToScreen::Bye, r#"{"type":"bye"}"#),
        ];
        for (shown, line) in lines {
            assert_eq!(shown.line(), line);
        }
    }

    #[test]
    fn what_only_the_screen_may_know_is_in_its_line_and_not_in_debug() {
        let secret = PairingSecret::from_bytes([9; 16]);
        let invitation = Invitation::new(KeyDigest::from_bytes([7; 32]), secret, 1, vec!["10.0.0.1".parse().unwrap()]).unwrap().to_text();
        let code = ToScreen::Code { invitation: invitation.clone() };
        assert_eq!(code.line(), format!(r#"{{"type":"code","invitation":"{}"}}"#, invitation.as_str()));
        assert_eq!(format!("{code:?}"), "Code { invitation: InvitationText(..) }");
    }

    #[test]
    fn the_screens_words_are_read_strictly() {
        let read = |text: &str| {
            let (lines, mut heard) = mpsc::channel(QUEUE);
            read_lines(text.as_bytes(), &lines);
            drop(lines);
            std::iter::from_fn(|| heard.blocking_recv()).collect::<Vec<_>>()
        };
        let all = "{\"type\":\"ready\"}\n{\"type\":\"alive\"}\n{\"type\":\"start\"}\r\n{\"type\":\"newCode\"}\n{\"type\":\"matches\"}\n{\"type\":\"differs\"}\n{\"type\":\"leave\"}\n";
        assert_eq!(
            read(all),
            [FromScreen::Ready, FromScreen::Alive, FromScreen::Start, FromScreen::NewCode, FromScreen::Matches, FromScreen::Differs, FromScreen::Leave]
        );
        for wrong in ["matches", "{\"type\":\"Matches\"}", "{\"type\":\"matches\",\"code\":\"1\"}", "\"matches\"", "{}", ""] {
            assert_eq!(read(&format!("{{\"type\":\"ready\"}}\n{wrong}\n{{\"type\":\"matches\"}}\n")), [FromScreen::Ready], "{wrong:?} ends it");
        }
        assert!(read("{\"type\":\"matches\"}").is_empty(), "a line that was cut off is none");
        assert!(read(&format!("{{\"type\":\"matches\"{}}}\n", " ".repeat(300))).is_empty(), "nor is one without an end");
    }

    #[test]
    fn a_look_is_two_names() {
        let look = |theme: &str, locale: &str| Look { theme: theme.into(), locale: locale.into(), reduced_motion: false }.is_plain();
        assert!(look("dark", "ko") && look("rose-pine.dawn", "pt_BR"));
        assert!(!look("", "ko") && !look("dark", "") && !look("your PC is locked", "ko") && !look("dark", "ko\n") && !look(&"a".repeat(65), "ko"));
    }
}
