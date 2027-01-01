//! The one take that there can be, from the press until its words are there, without a window and without a core: what each thing that happens
//! makes of it, and what has to be done then ([`Do`]).

use std::time::Duration;

use super::microphone::{Capture, Heard, Trouble};

/// As much as the core takes at once. The microphone ends by itself then.
pub const LIMIT: Duration = Duration::from_secs(120);
/// From here on the time says how much there is.
const NEARLY: Duration = Duration::from_secs(105);
/// Less than this was a slip of the finger.
const LEAST: Duration = Duration::from_millis(500);

#[derive(Default)]
pub enum Stage {
    #[default]
    Rests,
    /// Pressed, and the microphone does not hear yet.
    Starts,
    Records(Box<dyn Capture>),
    /// The core has it.
    Writes,
}

/// What a person sees of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shows {
    Rests,
    Starts,
    Records,
    Writes,
}

/// Why there are no words, or not all.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Told {
    Microphone(Trouble),
    /// It went away while somebody spoke. What was said until then has been written down.
    CutOff,
    NothingHeard,
    /// The core does not take recordings now.
    NotReady,
    /// The core's word for what went wrong; `None` when the connection is lost.
    Core(Option<String>),
}

/// What is to be done after something has happened.
#[derive(Default)]
pub enum Do {
    #[default]
    Nothing,
    /// Open the microphone for the take of this number.
    Open(u64),
    /// Have the core write this down.
    Write(u64, Heard),
    /// Tell the core that nobody waits for it any more.
    Cancel,
}

#[derive(Default)]
pub struct Takes {
    stage: Stage,
    /// The number of the last one. An answer about an earlier one is late.
    number: u64,
    /// The microphone went away in this one.
    cut_off: bool,
    told: Option<Told>,
}

impl Takes {
    pub fn shows(&self) -> Shows {
        match self.stage {
            Stage::Rests => Shows::Rests,
            Stage::Starts => Shows::Starts,
            Stage::Records(_) => Shows::Records,
            Stage::Writes => Shows::Writes,
        }
    }

    pub fn told(&self) -> Option<&Told> {
        self.told.as_ref()
    }

    /// The button or the shortcut: begins a take, ends it, or gives up what is being written down.
    pub fn press(&mut self) -> Do {
        match self.stage {
            Stage::Rests => {
                (self.stage, self.told, self.cut_off) = (Stage::Starts, None, false);
                self.number += 1;
                Do::Open(self.number)
            }
            Stage::Records(_) => self.finish(),
            Stage::Starts | Stage::Writes => self.throw_away(),
        }
    }

    /// Ends the take, and what was said goes to the core.
    pub fn finish(&mut self) -> Do {
        let Stage::Records(capture) = std::mem::take(&mut self.stage) else { return Do::Nothing };
        let heard = capture.finish();
        if heard.length < LEAST || heard.is_silent {
            // Who has heard nothing because it is gone says that.
            self.told = Some(if self.cut_off { Told::Microphone(Trouble::NoMicrophone) } else { Told::NothingHeard });
            return Do::Nothing;
        }
        self.stage = Stage::Writes;
        Do::Write(self.number, heard)
    }

    /// Nobody wants it any more.
    pub fn throw_away(&mut self) -> Do {
        match std::mem::take(&mut self.stage) {
            Stage::Writes => Do::Cancel,
            // To drop the microphone ends it.
            Stage::Rests | Stage::Starts | Stage::Records(_) => Do::Nothing,
        }
    }

    /// Enter in a field: the take ends, and nothing is sent. `None` when the Enter is the field's own.
    pub fn enter(&mut self) -> Option<Do> {
        match self.stage {
            Stage::Records(_) => Some(self.finish()),
            // Whoever means to end it has not said anything yet.
            Stage::Starts => Some(Do::Nothing),
            Stage::Rests | Stage::Writes => None,
        }
    }

    /// Escape in a field. `None` when there is nothing to throw away.
    pub fn escape(&mut self) -> Option<Do> {
        (!matches!(self.stage, Stage::Rests)).then(|| self.throw_away())
    }

    /// Nothing could begin: `told` is why, unless the button itself says what is missing.
    pub fn gives_up(&mut self, number: u64, told: Option<Told>) {
        if self.waits_for(number) && matches!(self.stage, Stage::Starts) {
            (self.stage, self.told) = (Stage::Rests, told);
        }
    }

    /// Somebody still wants what comes of the take of this number.
    pub fn waits_for(&self, number: u64) -> bool {
        self.number == number && !matches!(self.stage, Stage::Rests)
    }

    /// The microphone is open, or it is not. One that nobody waits for any more is closed again by being dropped.
    pub fn opened(&mut self, number: u64, opened: Result<Box<dyn Capture>, Trouble>) {
        if self.number != number || !matches!(self.stage, Stage::Starts) {
            return;
        }
        match opened {
            Ok(capture) => self.stage = Stage::Records(capture),
            Err(trouble) => (self.stage, self.told) = (Stage::Rests, Some(Told::Microphone(trouble))),
        }
    }

    /// Looks at the open microphone: how loud and how long, and whether it has ended by itself.
    pub fn look(&mut self) -> (Option<(f32, Duration)>, Do) {
        let Stage::Records(capture) = &self.stage else { return (None, Do::Nothing) };
        let now = Some((capture.level(), capture.length()));
        if capture.has_failed().is_some() {
            self.cut_off = true;
            return (now, self.finish());
        }
        (now, if capture.is_full() { self.finish() } else { Do::Nothing })
    }

    /// The core has answered. The words are for the field in which the take began.
    pub fn written(&mut self, number: u64, answer: Result<String, Option<String>>) -> Option<String> {
        if self.number != number || !matches!(self.stage, Stage::Writes) {
            return None;
        }
        self.stage = Stage::Rests;
        match answer {
            Ok(words) if words.trim().is_empty() => {
                self.told = Some(Told::NothingHeard);
                None
            }
            Ok(words) => {
                self.told = self.cut_off.then_some(Told::CutOff);
                Some(words.trim().to_owned())
            }
            Err(code) => {
                self.told = Some(Told::Core(code));
                None
            }
        }
    }

    /// There is no window any more in which somebody could speak or read.
    pub fn end(&mut self) -> Do {
        self.told = None;
        self.throw_away()
    }
}

/// How long somebody speaks: `0:12`, and towards the end how much there is.
pub fn time(length: Duration) -> String {
    let clock = |length: Duration| format!("{}:{:02}", length.as_secs() / 60, length.as_secs() % 60);
    if length < NEARLY { clock(length) } else { format!("{} / {}", clock(length.min(LIMIT)), clock(LIMIT)) }
}

/// The words with a space on either side where they would touch other words.
pub fn spaced(before: &str, words: &str, after: &str) -> String {
    let touches = |next: Option<char>| next.is_some_and(|next| !next.is_whitespace());
    let gap = |touches: bool| if touches { " " } else { "" };
    format!("{}{words}{}", gap(touches(before.chars().next_back())), gap(touches(after.chars().next())))
}

/// How loud it was lately, each from 0 to 1, the newest last.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Bars(pub [f32; Bars::COUNT]);

impl Bars {
    pub const COUNT: usize = 24;
    /// A quiet room has no bar, and a voice close to the microphone a whole one. What lies between them is seen best then.
    const QUIET: f32 = 0.06;
    const LOUD: f32 = 0.6;

    /// The newest stands as high as it is loud now.
    pub fn stands(&mut self, level: f32) {
        self.0[Bars::COUNT - 1] = ((level - Bars::QUIET) / (Bars::LOUD - Bars::QUIET)).clamp(0., 1.);
    }

    /// The newest stays as it is, and the next one begins behind it.
    pub fn moves_on(&mut self) {
        self.0.rotate_left(1);
        self.0[Bars::COUNT - 1] = self.0[Bars::COUNT - 2];
    }
}

#[cfg(test)]
pub(super) mod tests {
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use super::super::microphone::{Capture, Heard, Microphone, Trouble};
    use super::{Bars, Do, LIMIT, Shows, Takes, Told, spaced, time};

    /// A microphone that hears what a test says.
    #[derive(Clone, Default)]
    pub struct Fake(Arc<Mutex<Hears>>);

    #[derive(Clone, Default)]
    struct Hears {
        seconds: f32,
        is_silent: bool,
        trouble: Option<Trouble>,
        is_open: bool,
    }

    impl Fake {
        fn hears(&self, seconds: f32) -> &Self {
            self.0.lock().unwrap().seconds = seconds;
            self
        }

        fn is_open(&self) -> bool {
            self.0.lock().unwrap().is_open
        }
    }

    impl Microphone for Fake {
        fn open(&self, _: Duration) -> Result<Box<dyn Capture>, Trouble> {
            let mut hears = self.0.lock().unwrap();
            if let Some(trouble) = hears.trouble.clone() {
                return Err(trouble);
            }
            hears.is_open = true;
            Ok(Box::new(Open(self.clone())))
        }
    }

    struct Open(Fake);

    impl Drop for Open {
        fn drop(&mut self) {
            self.0.0.lock().unwrap().is_open = false;
        }
    }

    impl Capture for Open {
        fn level(&self) -> f32 {
            0.5
        }

        fn length(&self) -> Duration {
            Duration::from_secs_f32(self.0.0.lock().unwrap().seconds)
        }

        fn is_full(&self) -> bool {
            self.length() >= LIMIT
        }

        fn has_failed(&self) -> Option<Trouble> {
            self.0.0.lock().unwrap().trouble.clone()
        }

        fn finish(self: Box<Self>) -> Heard {
            Heard { length: self.length(), is_silent: self.0.0.lock().unwrap().is_silent, file: Box::new(|| b"RIFF".to_vec()) }
        }
    }

    /// Presses, and opens the microphone as the window does.
    fn speaks(takes: &mut Takes, microphone: &Fake) -> u64 {
        let Do::Open(number) = takes.press() else { panic!("a press begins") };
        assert_eq!(takes.shows(), Shows::Starts, "nobody is to speak yet");
        takes.opened(number, microphone.open(LIMIT));
        number
    }

    #[test]
    fn a_press_begins_and_a_press_ends_and_the_words_come() {
        let (mut takes, microphone) = (Takes::default(), Fake::default());
        let number = speaks(&mut takes, microphone.hears(3.));
        assert_eq!((takes.shows(), takes.look().0), (Shows::Records, Some((0.5, Duration::from_secs(3)))));
        let Do::Write(of, heard) = takes.press() else { panic!("it goes to the core") };
        assert_eq!((of, (heard.file)()), (number, b"RIFF".to_vec()));
        assert!(takes.shows() == Shows::Writes && !microphone.is_open());
        assert_eq!(takes.written(number, Ok(" 설정 화면을 고쳐 주세요.\n".into())).as_deref(), Some("설정 화면을 고쳐 주세요."));
        assert_eq!((takes.shows(), takes.told()), (Shows::Rests, None));
    }

    #[test]
    fn enter_ends_it_and_is_the_fields_own_before_and_after() {
        let (mut takes, microphone) = (Takes::default(), Fake::default());
        assert!(takes.enter().is_none(), "it sends");
        let Do::Open(number) = takes.press() else { panic!() };
        assert!(matches!(takes.enter(), Some(Do::Nothing)) && takes.shows() == Shows::Starts, "nothing is sent while it begins");
        takes.opened(number, microphone.hears(2.).open(LIMIT));
        assert!(matches!(takes.enter(), Some(Do::Write(..))));
        assert!(takes.enter().is_none(), "the field can be used while it is written down");
    }

    #[test]
    fn escape_throws_it_away_at_every_stage() {
        let (mut takes, microphone) = (Takes::default(), Fake::default());
        assert!(takes.escape().is_none(), "it stops a turn");
        let Do::Open(early) = takes.press() else { panic!() };
        assert!(matches!(takes.escape(), Some(Do::Nothing)));
        takes.opened(early, microphone.hears(5.).open(LIMIT));
        assert!(takes.shows() == Shows::Rests && !microphone.is_open(), "one that opens too late is closed again");
        speaks(&mut takes, &microphone);
        assert!(microphone.is_open() && matches!(takes.escape(), Some(Do::Nothing)) && !microphone.is_open());
        let number = speaks(&mut takes, &microphone);
        takes.press();
        assert!(matches!(takes.escape(), Some(Do::Cancel)));
        assert_eq!((takes.written(number, Ok("late".into())), takes.told()), (None, None), "the core may have been faster");
    }

    #[test]
    fn it_ends_by_itself_after_two_minutes() {
        let (mut takes, microphone) = (Takes::default(), Fake::default());
        speaks(&mut takes, microphone.hears(119.));
        assert!(matches!(takes.look().1, Do::Nothing));
        microphone.hears(120.);
        assert!(matches!(takes.look().1, Do::Write(..)) && takes.shows() == Shows::Writes);
    }

    #[test]
    fn where_nothing_was_said_the_core_is_not_asked() {
        let (mut takes, microphone) = (Takes::default(), Fake::default());
        speaks(&mut takes, microphone.hears(0.4));
        assert!(matches!(takes.press(), Do::Nothing));
        assert_eq!((takes.shows(), takes.told()), (Shows::Rests, Some(&Told::NothingHeard)));
        microphone.hears(4.).0.lock().unwrap().is_silent = true;
        speaks(&mut takes, &microphone);
        assert_eq!(takes.told(), None, "the next try takes the line away");
        assert!(matches!(takes.press(), Do::Nothing) && takes.told() == Some(&Told::NothingHeard));
        microphone.0.lock().unwrap().is_silent = false;
        let number = speaks(&mut takes, &microphone);
        takes.press();
        assert_eq!((takes.written(number, Ok("  ".into())), takes.told()), (None, Some(&Told::NothingHeard)));
    }

    #[test]
    fn a_microphone_that_goes_away_leaves_what_was_said() {
        let (mut takes, microphone) = (Takes::default(), Fake::default());
        let number = speaks(&mut takes, microphone.hears(8.));
        microphone.0.lock().unwrap().trouble = Some(Trouble::Other("gone".into()));
        assert!(matches!(takes.look().1, Do::Write(..)));
        assert_eq!(takes.written(number, Ok("여기까지".into())).as_deref(), Some("여기까지"));
        assert_eq!(takes.told(), Some(&Told::CutOff));
        // It is still away.
        let Do::Open(number) = takes.press() else { panic!() };
        takes.opened(number, microphone.open(LIMIT));
        assert_eq!((takes.shows(), takes.told()), (Shows::Rests, Some(&Told::Microphone(Trouble::Other("gone".into())))));
    }

    #[test]
    fn what_the_core_refuses_is_told_and_the_next_take_can_begin() {
        let (mut takes, microphone) = (Takes::default(), Fake::default());
        let number = speaks(&mut takes, microphone.hears(2.));
        takes.press();
        assert_eq!(takes.written(number, Err(Some("VOICE_TRANSCRIPTION_TIMED_OUT".into()))), None);
        assert_eq!(takes.told(), Some(&Told::Core(Some("VOICE_TRANSCRIPTION_TIMED_OUT".into()))));
        let Do::Open(next) = takes.press() else { panic!() };
        takes.gives_up(number, None);
        assert!(takes.shows() == Shows::Starts && takes.waits_for(next), "that was about the one before");
        takes.gives_up(next, None);
        assert_eq!((takes.shows(), takes.told(), takes.waits_for(next)), (Shows::Rests, None, false));
    }

    #[test]
    fn with_the_last_window_it_is_over() {
        let (mut takes, microphone) = (Takes::default(), Fake::default());
        speaks(&mut takes, microphone.hears(9.));
        assert!(matches!(takes.end(), Do::Nothing) && !microphone.is_open() && takes.shows() == Shows::Rests);
    }

    #[test]
    fn the_time_says_how_much_there_is_when_it_runs_out() {
        let at = |seconds| time(Duration::from_secs(seconds));
        assert_eq!([0, 12, 61, 104, 105, 120].map(at), ["0:00", "0:12", "1:01", "1:44", "1:45 / 2:00", "2:00 / 2:00"]);
    }

    #[test]
    fn words_get_a_space_where_they_would_touch_others() {
        assert_eq!([spaced("", "a", ""), spaced("b", "a", "c"), spaced("b ", "a", " c"), spaced("b\n", "a", "\nc")], ["a", " a ", "a", "a"]);
        assert_eq!(spaced("화면을", "고쳐", "주세요"), " 고쳐 ");
    }

    #[test]
    fn the_bars_go_to_the_left() {
        let mut bars = Bars::default();
        bars.stands(1.);
        bars.stands(0.33);
        bars.moves_on();
        bars.stands(4.);
        assert!((bars.0[Bars::COUNT - 2] - 0.5).abs() < 0.01, "{:?}", bars.0);
        assert_eq!((bars.0[Bars::COUNT - 3], bars.0[Bars::COUNT - 1]), (0., 1.));
        bars.stands(0.03);
        assert_eq!(bars.0[Bars::COUNT - 1], 0., "the noise of a room is no voice");
    }
}
