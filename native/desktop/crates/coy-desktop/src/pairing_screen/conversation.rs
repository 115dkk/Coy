//! What the core and the pairing screen say to each other, and where the conversation stands. The lines are those of
//! `mixdog-reach`'s `screen.rs`. The core decides: a press changes what is shown only to say that it was taken, and the next line
//! brings the next step. Nothing here draws.

use std::fmt;
use std::time::Duration;

use serde::Deserialize;

/// The longest line the core has a use for: an invitation of eight addresses, or a phone's name and model.
pub const MAX_LINE_BYTES: u64 = 4096;

/// The longest text the code may hold. The longest invitation there is has 261 characters.
const MAX_INVITATION_CHARS: usize = 512;

/// A press this soon after a step came up was meant for the one before: the second click of a double click, or one on "Make a new
/// code" that lands on another button. The way out is not held back.
pub const SETTLE: Duration = Duration::from_millis(400);

/// How many digits the phone shows.
pub const DIGITS: usize = 6;

/// How the person's Coy looks.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Look {
    pub theme: String,
    pub locale: String,
    pub reduced_motion: bool,
}

/// The phone, as it calls itself.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Phone {
    pub name: String,
    /// Empty when the phone did not say.
    pub model: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Reason {
    Different,
    Expired,
    Left,
    Failed,
}

/// A line of the core's. The empty braces make serde refuse fields it does not know there too.
#[derive(Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub enum Line {
    Look(Look),
    Intro {},
    Code { invitation: String },
    Cable { code: bool },
    Digits { phone: Phone, again: bool },
    Paired { phone: Phone },
    Ended { reason: Reason },
    Bye {},
}

/// Without the invitation and the digits, which nothing but the screen may show.
impl fmt::Debug for Line {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Line::Look(_) => "look",
            Line::Intro {} => "intro",
            Line::Code { .. } => "code",
            Line::Cable { .. } => "cable",
            Line::Digits { .. } => "digits",
            Line::Paired { .. } => "paired",
            Line::Ended { .. } => "ended",
            Line::Bye {} => "bye",
        })
    }
}

impl Line {
    /// Reads a line. An error names no part of it: it may hold the secret of the code.
    pub fn read(line: &[u8]) -> Result<Line, &'static str> {
        let line: Line = serde_json::from_slice(line).map_err(|_| "a line this screen does not know")?;
        let sound = match &line {
            Line::Code { invitation } => (1..=MAX_INVITATION_CHARS).contains(&invitation.len()) && invitation.bytes().all(|byte| byte.is_ascii_graphic()),
            _ => true,
        };
        if sound { Ok(line) } else { Err("a code that is none") }
    }
}

/// What the screen says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Said {
    Ready,
    Alive,
    /// The six digits that the person has read off the phone.
    Typed(u32),
    Pressed(Press),
}

/// What the person can press.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Press {
    Start,
    NewCode,
    Cable,
    /// A digit of the keypad on the screen.
    Digit(u8),
    Erase,
    /// The six digits are typed.
    Connect,
    Leave,
}

impl Said {
    pub fn line(self) -> String {
        let word = match self {
            Said::Ready => "ready",
            Said::Alive => "alive",
            Said::Typed(digits) => return format!("{{\"type\":\"typed\",\"code\":\"{digits:06}\"}}\n"),
            Said::Pressed(press) => match press {
                Press::Start => "start",
                Press::NewCode => "newCode",
                Press::Cable => "cable",
                Press::Leave => "leave",
                // They change what is typed, and go to nobody.
                Press::Digit(_) | Press::Erase | Press::Connect => "alive",
            },
        };
        format!("{{\"type\":\"{word}\"}}\n")
    }
}

/// What is shown.
#[derive(Clone, PartialEq, Eq)]
pub enum Step {
    Intro,
    /// `expired`: the two minutes are over, the code is pale and the button for a new one lies on it.
    Code {
        invitation: String,
        expired: bool,
    },
    /// How to connect the phone by cable. `code`: there is a code to go back to.
    Cable {
        code: bool,
    },
    /// The person types the digits that the phone shows. `again`: those before were others.
    Digits {
        phone: Phone,
        again: bool,
    },
    Paired(Phone),
    Ended(Reason),
}

impl Step {
    /// What has the focus when the step comes up, for Enter. Nothing has it while the digits are typed: they go to no button, and
    /// Enter counts once there are six. And nothing beside a fresh code, where the only button leaves.
    pub fn first_focus(&self) -> Option<Press> {
        match self {
            Step::Intro => Some(Press::Start),
            Step::Code { expired: false, .. } | Step::Cable { .. } | Step::Digits { .. } => None,
            Step::Code { expired: true, .. } => Some(Press::NewCode),
            Step::Paired(_) | Step::Ended(Reason::Different) => Some(Press::Leave),
            Step::Ended(_) => Some(Press::NewCode),
        }
    }
}

/// Where the conversation stands.
#[derive(Default)]
pub struct Conversation {
    look: Option<Look>,
    step: Option<Step>,
    /// A press the core has not answered yet.
    pressed: Option<Press>,
    /// The digits so far.
    typed: String,
    /// Counts the steps shown, so that a press can tell which one it was meant for.
    turn: u64,
    over: bool,
}

impl Conversation {
    /// Takes a line in. An error: the core and this program do not belong together, and the screen goes.
    pub fn hear(&mut self, line: Line) -> Result<(), &'static str> {
        if self.look.is_none() != matches!(line, Line::Look(_)) && !matches!(line, Line::Bye {}) {
            return Err("the look comes first, and once");
        }
        let step = match (line, &self.step) {
            (Line::Look(look), _) => {
                self.look = Some(look);
                return Ok(());
            }
            (Line::Bye {}, _) => {
                self.over = true;
                return Ok(());
            }
            (Line::Intro {}, None) => Step::Intro,
            (Line::Code { invitation }, Some(_)) => Step::Code { invitation, expired: false },
            (Line::Cable { code }, Some(_)) => Step::Cable { code },
            (Line::Digits { phone, again }, Some(Step::Code { .. } | Step::Digits { .. })) => Step::Digits { phone, again },
            // Over the cable a phone needs no digits.
            (Line::Paired { phone }, Some(Step::Digits { .. } | Step::Code { .. })) => Step::Paired(phone),
            (Line::Ended { reason: Reason::Expired }, Some(Step::Code { invitation, .. })) => Step::Code { invitation: invitation.clone(), expired: true },
            (Line::Ended { reason }, Some(_)) => Step::Ended(reason),
            _ => return Err("a line out of its turn"),
        };
        self.step = Some(step);
        self.pressed = None;
        self.typed.clear();
        self.turn += 1;
        Ok(())
    }

    /// What to tell the core when `press` was pressed and the step had been seen for `seen`: nothing where the screen has no such
    /// button, when the step has only just come up, or when the last press is still on its way. To leave is always possible.
    pub fn press(&mut self, press: Press, seen: Duration) -> Option<Said> {
        if self.over {
            return None;
        }
        if press == Press::Leave {
            self.over = true;
        } else if seen < SETTLE || self.pressed.is_some() || !self.offers(press) {
            return None;
        }
        match press {
            Press::Digit(digit) => {
                if self.typed.len() < DIGITS {
                    self.typed.push(char::from(b'0' + digit % 10));
                }
                return None;
            }
            Press::Erase => {
                self.typed.pop();
                return None;
            }
            _ => self.pressed = Some(press),
        }
        Some(if press == Press::Connect { Said::Typed(self.typed.parse().ok()?) } else { Said::Pressed(press) })
    }

    pub fn typed(&self) -> &str {
        &self.typed
    }

    fn offers(&self, press: Press) -> bool {
        match &self.step {
            Some(Step::Intro) => press == Press::Start,
            Some(Step::Code { expired, .. }) => press == if *expired { Press::NewCode } else { Press::Cable },
            Some(Step::Cable { code }) => *code && press == Press::NewCode,
            Some(Step::Digits { .. }) => match press {
                Press::Digit(_) | Press::Erase => true,
                Press::Connect => self.typed.len() == DIGITS,
                _ => false,
            },
            Some(Step::Ended(reason)) => *reason != Reason::Different && press == Press::NewCode,
            Some(Step::Paired(_)) | None => false,
        }
    }

    pub fn look(&self) -> Option<&Look> {
        self.look.as_ref()
    }

    pub fn step(&self) -> Option<&Step> {
        self.step.as_ref()
    }

    pub fn pressed(&self) -> Option<Press> {
        self.pressed
    }

    pub fn turn(&self) -> u64 {
        self.turn
    }

    /// The screen goes: the person left, or the core said goodbye.
    pub fn is_over(&self) -> bool {
        self.over
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOOK: &str = r#"{"type":"look","theme":"dark","locale":"ko","reducedMotion":true}"#;
    const INTRO: &str = r#"{"type":"intro"}"#;
    const CODE: &str = r#"{"type":"code","invitation":"coy-pair:1:abc"}"#;
    const COMPARE: &str = r#"{"type":"digits","phone":{"name":"내 휴대폰","model":"SM-F966N"},"again":false}"#;
    const AGAIN: &str = r#"{"type":"digits","phone":{"name":"내 휴대폰","model":"SM-F966N"},"again":true}"#;
    const PAIRED: &str = r#"{"type":"paired","phone":{"name":"내 휴대폰","model":"SM-F966N"}}"#;
    const BYE: &str = r#"{"type":"bye"}"#;

    fn type_in(talk: &mut Conversation, digits: &str) {
        for digit in digits.bytes() {
            assert_eq!(talk.press(Press::Digit(digit - b'0'), SETTLE), None, "what is typed goes to nobody yet");
        }
    }

    fn ended(reason: &str) -> String {
        format!(r#"{{"type":"ended","reason":"{reason}"}}"#)
    }

    fn after(lines: &[&str]) -> Conversation {
        let mut conversation = Conversation::default();
        for line in lines {
            conversation.hear(Line::read(line.as_bytes()).unwrap()).unwrap_or_else(|error| panic!("{line}: {error}"));
        }
        conversation
    }

    #[test]
    fn the_cores_lines_are_read_as_it_writes_them() {
        let look = Look { theme: "dark".into(), locale: "ko".into(), reduced_motion: true };
        let phone = Phone { name: "내 휴대폰".into(), model: "SM-F966N".into() };
        assert_eq!(Line::read(LOOK.as_bytes()), Ok(Line::Look(look)));
        assert_eq!(Line::read(INTRO.as_bytes()), Ok(Line::Intro {}));
        assert_eq!(Line::read(CODE.as_bytes()), Ok(Line::Code { invitation: "coy-pair:1:abc".into() }));
        assert_eq!(Line::read(COMPARE.as_bytes()), Ok(Line::Digits { phone: phone.clone(), again: false }));
        assert_eq!(Line::read(PAIRED.as_bytes()), Ok(Line::Paired { phone }));
        for (word, reason) in [("different", Reason::Different), ("expired", Reason::Expired), ("left", Reason::Left), ("failed", Reason::Failed)] {
            assert_eq!(Line::read(ended(word).as_bytes()), Ok(Line::Ended { reason }));
        }
        assert_eq!(Line::read(b"{\"type\":\"bye\"}\r\n"), Ok(Line::Bye {}));
    }

    #[test]
    fn anything_else_is_no_line() {
        let wrong = [
            "",
            "intro",
            r#""intro""#,
            r#"{"type":"Intro"}"#,
            r#"{"type":"intro","who":"an agent"}"#,
            r#"{"type":"countdown","seconds":3}"#,
            r#"{"type":"look","theme":"dark","locale":"ko"}"#,
            r#"{"type":"code"}"#,
            r#"{"type":"code","invitation":""}"#,
            r#"{"type":"code","invitation":"two words"}"#,
            r#"{"type":"compare","code":"12345","phone":{"name":"a","model":""}}"#,
            r#"{"type":"digits","code":"123456","phone":{"name":"a","model":""},"again":false}"#,
            r#"{"type":"digits","phone":{"name":"a"},"again":false}"#,
            r#"{"type":"ended","reason":"bored"}"#,
            r#"{"type":"bye"} {"type":"bye"}"#,
        ];
        for line in wrong {
            assert!(Line::read(line.as_bytes()).is_err(), "{line}");
        }
        let long = format!(r#"{{"type":"code","invitation":"{}"}}"#, "a".repeat(MAX_INVITATION_CHARS + 1));
        assert!(Line::read(long.as_bytes()).is_err());
    }

    #[test]
    fn what_only_the_screen_may_know_is_not_in_debug() {
        assert_eq!(format!("{:?} {:?}", Line::read(CODE.as_bytes()).unwrap(), Line::read(COMPARE.as_bytes()).unwrap()), "code digits");
    }

    #[test]
    fn a_pairing_goes_from_the_introduction_to_the_phone() {
        let mut talk = after(&[LOOK, INTRO]);
        assert!(talk.step() == Some(&Step::Intro));
        assert_eq!(talk.press(Press::Start, SETTLE), Some(Said::Pressed(Press::Start)));
        assert_eq!(talk.press(Press::Start, SETTLE), None, "a second press before the answer is none");
        talk.hear(Line::read(CODE.as_bytes()).unwrap()).unwrap();
        assert!(matches!(talk.step(), Some(Step::Code { expired: false, .. })));
        assert_eq!(talk.pressed(), None);
        for press in [Press::Start, Press::NewCode, Press::Digit(1), Press::Erase, Press::Connect] {
            assert_eq!(talk.press(press, SETTLE), None, "{press:?}: the code has no such button");
        }
        assert_eq!(talk.press(Press::Cable, SETTLE), Some(Said::Pressed(Press::Cable)));
        talk.hear(Line::read(br#"{"type":"cable","code":true}"#).unwrap()).unwrap();
        assert_eq!(talk.press(Press::NewCode, SETTLE), Some(Said::Pressed(Press::NewCode)), "back to a code");
        talk.hear(Line::read(br#"{"type":"cable","code":false}"#).unwrap()).unwrap();
        assert_eq!(talk.press(Press::NewCode, SETTLE), None, "there is none before the phone is connected");
        talk.hear(Line::read(CODE.as_bytes()).unwrap()).unwrap();
        talk.hear(Line::read(COMPARE.as_bytes()).unwrap()).unwrap();
        assert_eq!(talk.press(Press::Connect, SETTLE), None, "nothing is typed yet");
        type_in(&mut talk, "0042139");
        assert_eq!(talk.typed(), "004213", "six and no more");
        talk.press(Press::Erase, SETTLE);
        assert_eq!(talk.typed(), "00421");
        assert_eq!(talk.press(Press::Connect, SETTLE), None, "five are too few");
        type_in(&mut talk, "8");
        assert_eq!(talk.press(Press::Connect, SETTLE), Some(Said::Typed(4218)));
        type_in(&mut talk, "1");
        talk.press(Press::Erase, SETTLE);
        assert_eq!(talk.typed(), "004218", "the answer is given");
        assert_eq!(talk.press(Press::Connect, SETTLE), None);
        talk.hear(Line::read(AGAIN.as_bytes()).unwrap()).unwrap();
        assert_eq!(talk.typed(), "", "they are typed anew");
        type_in(&mut talk, "004213");
        assert_eq!(talk.press(Press::Connect, SETTLE), Some(Said::Typed(4213)));
        talk.hear(Line::read(PAIRED.as_bytes()).unwrap()).unwrap();
        assert_eq!(talk.press(Press::NewCode, SETTLE), None);
        assert!(!talk.is_over());
        assert_eq!(talk.press(Press::Leave, SETTLE), Some(Said::Pressed(Press::Leave)));
        assert!(talk.is_over());
        assert_eq!(talk.press(Press::Leave, SETTLE), None, "it is said once");
    }

    #[test]
    fn one_can_leave_from_every_step_and_while_a_press_is_on_its_way() {
        let left = ended("left");
        let expired = ended("expired");
        let steps: [&[&str]; 8] = [
            &[],
            &[LOOK],
            &[LOOK, INTRO],
            &[LOOK, INTRO, CODE],
            &[LOOK, INTRO, CODE, &expired],
            &[LOOK, INTRO, r#"{"type":"cable","code":false}"#],
            &[LOOK, INTRO, CODE, COMPARE],
            &[LOOK, INTRO, CODE, COMPARE, &left],
        ];
        for lines in steps {
            let mut talk = after(lines);
            assert_eq!(talk.press(Press::Leave, SETTLE), Some(Said::Pressed(Press::Leave)), "{lines:?}");
            assert!(talk.is_over());
        }
        let mut talk = after(&[LOOK, INTRO, CODE, COMPARE]);
        type_in(&mut talk, "004213");
        talk.press(Press::Connect, SETTLE);
        assert_eq!(talk.press(Press::Leave, SETTLE), Some(Said::Pressed(Press::Leave)));
    }

    #[test]
    fn a_press_meant_for_the_step_before_is_none() {
        let expired = ended("expired");
        let failed = ended("failed");
        let steps: [(&[&str], Press); 3] =
            [(&[LOOK, INTRO], Press::Start), (&[LOOK, INTRO, CODE, &expired], Press::NewCode), (&[LOOK, INTRO, &failed], Press::NewCode)];
        for (lines, press) in steps {
            let mut talk = after(lines);
            assert_eq!(talk.press(press, Duration::ZERO), None, "{press:?}");
            assert_eq!(talk.press(press, SETTLE - Duration::from_millis(1)), None, "{press:?}");
            assert_eq!(talk.pressed(), None, "it leaves no trace");
            assert_eq!(talk.press(press, SETTLE), Some(Said::Pressed(press)));
            assert_eq!(after(lines).press(Press::Leave, Duration::ZERO), Some(Said::Pressed(Press::Leave)), "the way out is not held back");
        }
    }

    #[test]
    fn a_code_that_ran_out_stays_and_a_new_one_takes_its_place() {
        let expired = ended("expired");
        let mut talk = after(&[LOOK, INTRO, CODE, &expired]);
        assert!(talk.step() == Some(&Step::Code { invitation: "coy-pair:1:abc".into(), expired: true }));
        assert_eq!(talk.press(Press::NewCode, SETTLE), Some(Said::Pressed(Press::NewCode)));
        talk.hear(Line::read(CODE.as_bytes()).unwrap()).unwrap();
        assert!(matches!(talk.step(), Some(Step::Code { expired: false, .. })));
    }

    #[test]
    fn after_an_end_a_new_code_is_offered_unless_the_numbers_differed() {
        for (word, again) in [("left", true), ("failed", true), ("different", false)] {
            let end = ended(word);
            let mut talk = after(&[LOOK, INTRO, CODE, COMPARE, &end]);
            assert_eq!(talk.press(Press::NewCode, SETTLE).is_some(), again, "{word}");
        }
        // There may be no code to show at all, and again none.
        let failed = ended("failed");
        after(&[LOOK, INTRO, &failed, &failed, CODE]);
    }

    #[test]
    fn a_line_out_of_its_turn_is_an_error() {
        for (before, line) in [
            (&[][..], INTRO),
            (&[LOOK][..], LOOK),
            (&[LOOK][..], CODE),
            (&[LOOK, INTRO][..], INTRO),
            (&[LOOK, INTRO][..], COMPARE),
            (&[LOOK, INTRO, r#"{"type":"cable","code":true}"#][..], COMPARE),
            (&[LOOK][..], r#"{"type":"cable","code":true}"#),
            (&[LOOK, INTRO][..], PAIRED),
        ] {
            assert!(after(before).hear(Line::read(line.as_bytes()).unwrap()).is_err(), "{line} after {before:?}");
        }
        for before in [&[][..], &[LOOK][..], &[LOOK, INTRO, CODE][..]] {
            assert!(after(&[before, &[BYE]].concat()).is_over(), "goodbye is always in turn");
        }
    }

    #[test]
    fn nothing_that_confirms_has_the_focus_unasked() {
        let phone = Phone { name: "a".into(), model: String::new() };
        assert_eq!(Step::Digits { phone: phone.clone(), again: false }.first_focus(), None);
        assert_eq!(Step::Code { invitation: "a".into(), expired: false }.first_focus(), None);
        let all =
            [Step::Intro, Step::Code { invitation: "a".into(), expired: true }, Step::Paired(phone), Step::Ended(Reason::Different), Step::Ended(Reason::Left)];
        for step in all {
            let mut talk = Conversation { step: Some(step.clone()), ..Conversation::default() };
            let press = step.first_focus().unwrap();
            assert!(talk.press(press, SETTLE).is_some(), "what has the focus can be pressed");
        }
    }

    #[test]
    fn every_step_shown_has_a_turn_of_its_own() {
        let mut talk = after(&[LOOK, INTRO]);
        let first = talk.turn();
        talk.hear(Line::read(CODE.as_bytes()).unwrap()).unwrap();
        assert_ne!(talk.turn(), first);
    }

    #[test]
    fn what_the_screen_says_is_a_type_and_nothing_else() {
        let all = [
            (Said::Ready, "ready"),
            (Said::Alive, "alive"),
            (Said::Pressed(Press::Start), "start"),
            (Said::Pressed(Press::NewCode), "newCode"),
            (Said::Pressed(Press::Cable), "cable"),
            (Said::Pressed(Press::Leave), "leave"),
        ];
        for (said, word) in all {
            assert_eq!(said.line(), format!("{{\"type\":\"{word}\"}}\n"));
        }
        assert_eq!(Said::Typed(4213).line(), "{\"type\":\"typed\",\"code\":\"004213\"}\n");
    }
}
