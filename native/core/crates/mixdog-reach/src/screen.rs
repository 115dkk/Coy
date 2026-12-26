//! The pairing screen, as the core sees it: a port ([`PairingScreen`]), the lines that pass over it, and the real one, a
//! program the core starts itself and speaks to over its standard input and output.
//!
//! The screen is the only place that is told the invitation, and the only one that can hand on the six digits that the person reads off
//! the phone. It is never told which they are. It decides nothing: it draws what it is told and reports what was pressed and typed.
//!
//! Each line is one JSON object with its `type`:
//!
//! ```text
//! core → screen   look { theme, locale, reducedMotion }   first, and once
//!                 intro
//!                 code { invitation }
//!                 cable { code }        how to connect the phone by cable
//!                 digits { phone: { name, model }, again }
//!                 paired { phone: { name, model } }
//!                 ended { reason }      different | expired | left | failed
//!                 bye                   the program goes back to the person's desktop and ends
//! screen → core   ready                 the first frame is painted
//!                 alive                 at least every two seconds, from the thread that draws
//!                 start | newCode | cable | typed { code } | leave
//! ```
//!
//! After `expired`, `left` and `failed` the person may ask for a new code; after `different` and `paired` only leave.

use std::fmt;
use std::io;
use std::io::BufRead as _;
use std::io::Read as _;
use std::path::Path;
use std::path::PathBuf;

use async_trait::async_trait;
use mixdog_reach_wire::InvitationText;
use mixdog_reach_wire::pairing::ComparisonCode;
use mixdog_reach_wire::pairing::PhoneDescription;
#[cfg(not(windows))]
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
    Code {
        invitation: InvitationText,
    },
    /// How to connect the phone by cable (ADR 0043). `code`: there is an address already, and so a code to go back to.
    Cable {
        code: bool,
    },
    /// The person is to type the digits that this phone shows. They are never sent here: what stands on this screen cannot prove that
    /// somebody has looked at the phone. `again`: those before were others.
    Digits {
        phone: PhoneDescription,
        again: bool,
    },
    Paired {
        phone: PhoneDescription,
    },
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
            Self::Cable { code } => json!({ "type": "cable", "code": code }),
            Self::Digits { phone, again } => json!({ "type": "digits", "phone": described(phone), "again": again }),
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

/// Six digits that the person has typed.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Digits([u8; 6]);

impl Digits {
    pub fn read(text: &str) -> Option<Self> {
        let digits: [u8; 6] = text.as_bytes().try_into().ok()?;
        digits.iter().all(u8::is_ascii_digit).then_some(Self(digits))
    }

    pub(crate) fn are(self, code: &ComparisonCode) -> bool {
        self.0 == *code.as_str().as_bytes()
    }
}

impl fmt::Debug for Digits {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Digits(..)")
    }
}

/// What the screen says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FromScreen {
    /// Its first frame is painted.
    Ready,
    Alive,
    /// The person read the introduction and goes on.
    Start,
    NewCode,
    /// The person wants to connect the phone by cable.
    Cable,
    Typed(Digits),
    Leave,
}

/// A line of the screen's.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Said {
    r#type: String,
    code: Option<String>,
}

impl FromScreen {
    fn read(line: &[u8]) -> Option<Self> {
        let said: Said = serde_json::from_slice(line).ok()?;
        Some(match (said.r#type.as_str(), said.code) {
            ("ready", None) => Self::Ready,
            ("alive", None) => Self::Alive,
            ("start", None) => Self::Start,
            ("newCode", None) => Self::NewCode,
            ("cable", None) => Self::Cable,
            ("typed", Some(code)) => Self::Typed(Digits::read(&code)?),
            ("leave", None) => Self::Leave,
            _ => return None,
        })
    }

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
    /// Return before waiting for the program to answer the goodbye.
    fn leave(&mut self) {}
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
        let (pipes, stage) = start(OwnedCommand::new(program).arg(PROGRAM_ARGUMENT)).await.map_err(|error| format!("{}: {error}", program.display()))?;
        let (to, lines_in) = mpsc::channel(QUEUE);
        let (lines_out, from) = mpsc::channel(QUEUE);
        let OwnedPipes { input, output, errors } = pipes;
        thread("reach-screen-in", move || write_lines(input, lines_in)).map_err(|error| error.to_string())?;
        thread("reach-screen-out", move || read_lines(output, &lines_out)).map_err(|error| error.to_string())?;
        thread("reach-screen-err", move || log_lines(errors)).map_err(|error| error.to_string())?;
        Ok(ScreenLink { to, from, stage })
    }
}

#[cfg(any(windows, test))]
mod private;
#[cfg(windows)]
use private::start;

#[cfg(not(windows))]
async fn start(command: OwnedCommand) -> io::Result<(OwnedPipes, Box<dyn Stage>)> {
    let (child, pipes) = OwnedChild::spawn(&command).await?;
    Ok((pipes, Box::new(OwnWindows { _child: child })))
}

/// The program over the person's own desktop. Dropping the child ends it, and its windows with it.
#[cfg(not(windows))]
struct OwnWindows {
    _child: OwnedChild,
}

#[cfg(not(windows))]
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
        let Some(said) = FromScreen::read(&line) else {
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
    // A crashing screen may repeat its input in a diagnostic. No diagnostic belongs in a log.
    let _ = io::copy(&mut { errors }, &mut io::sink());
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
        let all = "{\"type\":\"ready\"}\n{\"type\":\"alive\"}\n{\"type\":\"start\"}\r\n{\"type\":\"newCode\"}\n{\"type\":\"cable\"}\n{\"type\":\"typed\",\"code\":\"004213\"}\n{\"type\":\"leave\"}\n";
        assert_eq!(
            read(all),
            [
                FromScreen::Ready,
                FromScreen::Alive,
                FromScreen::Start,
                FromScreen::NewCode,
                FromScreen::Cable,
                FromScreen::Typed(Digits::read("004213").unwrap()),
                FromScreen::Leave
            ]
        );
        assert_eq!(format!("{:?}", FromScreen::Typed(Digits::read("004213").unwrap())), "Typed(Digits(..))");
        let typed = [r#"{"type":"typed"}"#, r#"{"type":"typed","code":"12345"}"#, r#"{"type":"typed","code":"12345a"}"#, r#"{"type":"typed","code":"١٢٣"}"#];
        for wrong in ["start", "{\"type\":\"Start\"}", "{\"type\":\"start\",\"code\":\"1\"}", "\"start\"", "{}", ""].into_iter().chain(typed) {
            assert_eq!(read(&format!("{{\"type\":\"ready\"}}\n{wrong}\n{{\"type\":\"start\"}}\n")), [FromScreen::Ready], "{wrong:?} ends it");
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
