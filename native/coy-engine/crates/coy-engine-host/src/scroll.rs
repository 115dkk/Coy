//! Where a page stands and how large it is, for an engine that says neither. Servo 0.9 paints no bars, and its interface has no word of the extent of a
//! page nor of the place that it is scrolled to, so the page itself is asked, by a script that the engine runs in it.
//!
//! **When it is asked.** Whatever changes one of the two changes the picture as well: scrolling, another size, content that grows. So a page is asked
//! after it was painted, and one that rests is asked nothing. There is one question at a time, and while a person does something in the page or it
//! has just moved, one after each frame. A page that moves by itself without an end, with an advertisement for example, is asked now and then.
//!
//! **What it costs.** The script takes a tenth of a millisecond of the page's own thread. The layout that it asks about is there already, because the
//! frame was made of it.
use std::time::{Duration, Instant};

use coy_page_link::Extent;

/// How long a page is asked after each frame once a person has done something or the answer was a new one.
const LIVELY: Duration = Duration::from_secs(1);
/// How often it is asked otherwise.
const REST: Duration = Duration::from_millis(200);
/// How long an answer may take. A script that is busy answers late, and a page that went away in between never does.
const LOST: Duration = Duration::from_secs(5);

/// Seven numbers with a space between them, for [`read`]. `GO` goes to a place first. The window's own scrolling is that of the body in an old page, and
/// neither has any if the page has put `hidden` there, as it does behind a dialog. In a page that is read from right to left the places count down from
/// 0 at its right end.
const ASK: &str = r#"(() => {
    const root = document.documentElement, page = document.scrollingElement ?? root;
    if (!page) return "";
    const body = document.body ?? root, own = getComputedStyle(root), inner = getComputedStyle(body);
    const { overflowX, overflowY } = own.overflowX === "visible" ? inner : own;
    const stays = (overflow) => overflow === "hidden" || overflow === "clip";
    const { clientWidth, clientHeight } = page;
    const left = inner.direction === "rtl" ? page.scrollWidth - clientWidth : 0;
    GO
    const width = stays(overflowX) ? clientWidth : page.scrollWidth, height = stays(overflowY) ? clientHeight : page.scrollHeight;
    return [scrollX + left, scrollY, width, height, clientWidth, clientHeight, devicePixelRatio].join(" ");
})()"#;

fn script(to: Option<[f32; 2]>) -> String {
    let go = to.map_or_else(String::new, |[x, y]| format!(r#"scrollTo({{ left: {x} - left, top: {y}, behavior: "instant" }});"#));
    ASK.replace("GO", &go)
}

/// What the page has answered. It may say what it likes, so numbers that are none are no answer, and the place is one that there is. `scale` is that of
/// the screen, which the page knows only together with its own size.
fn read(answer: &str, scale: f32) -> Option<Extent> {
    let numbers: Vec<f32> = answer.split(' ').map(|number| number.parse().ok().filter(|number: &f32| number.is_finite())).collect::<Option<_>>()?;
    let &[x, y, width, height, view_width, view_height, ratio] = numbers.as_slice() else { return None };
    if view_width < 1. || view_height < 1. || ratio <= 0. || scale <= 0. {
        return None;
    }
    let (width, height) = (width.max(view_width), height.max(view_height));
    let (x, y) = (x.clamp(0., width - view_width), y.clamp(0., height - view_height));
    Some(Extent { x, y, width, height, view_width, view_height, percent: (ratio / scale * 100.).round() as u16 })
}

struct Asked {
    number: u64,
    at: Instant,
    /// It was told to go somewhere, and the answer is waited for.
    goes: bool,
}

/// The questions to one page.
#[derive(Default)]
pub struct Scroll {
    /// There was a frame since the last question.
    painted: bool,
    /// Where the page is to go with the next one.
    to: Option<[f32; 2]>,
    asked: Option<Asked>,
    count: u64,
    last: Option<Instant>,
    lively: Option<Instant>,
    told: Option<Extent>,
}

impl Scroll {
    /// The page was painted.
    pub fn painted(&mut self) {
        self.painted = true;
    }

    /// A person does something in the page that may move it.
    pub fn touched(&mut self, now: Instant) {
        self.lively = Some(now + LIVELY);
    }

    /// The page is to go there. Of several places before the next question the last one counts.
    pub fn go(&mut self, x: f32, y: f32, now: Instant) {
        self.to = Some([x, y]);
        self.touched(now);
    }

    /// Another page is there, and what is on its way from the one before counts no more. A place that a person has asked for goes with it.
    pub fn starts_over(&mut self) {
        *self = Self { count: self.count, ..Self::default() };
    }

    /// How long until the page is to be asked. `None` when there is nothing to ask.
    pub fn due(&self, now: Instant) -> Option<Duration> {
        let at = match (&self.asked, self.last) {
            (Some(asked), _) => asked.at + LOST,
            (None, Some(last)) if self.to.is_none() && self.lively.is_none_or(|until| until <= now) => last + REST,
            _ => now,
        };
        (self.painted || self.to.is_some()).then(|| at.saturating_duration_since(now))
    }

    /// The script to run in the page now, with the number that its answer comes with.
    pub fn ask(&mut self, now: Instant) -> Option<(u64, String)> {
        if self.due(now)? > Duration::ZERO {
            return None;
        }
        let to = self.to.take();
        self.painted = false;
        self.count += 1;
        self.last = Some(now);
        self.asked = Some(Asked { number: self.count, at: now, goes: to.is_some() });
        Some((self.count, script(to)))
    }

    /// The answer to a question, `None` if the script did not run. Answers what is to be told: something new, or what was asked for.
    pub fn hears(&mut self, number: u64, answer: Option<&str>, scale: f32, now: Instant) -> Option<Extent> {
        let asked = self.asked.take_if(|asked| asked.number == number)?;
        let Some(extent) = answer.and_then(|answer| read(answer, scale)) else {
            return self.told.filter(|_| asked.goes);
        };
        let is_new = self.told.replace(extent) != Some(extent);
        if is_new {
            self.touched(now);
        }
        (is_new || asked.goes).then_some(extent)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANSWER: &str = "0 0 1280 4000 640 800 1.5";
    const WIDE: Extent = Extent { x: 0., y: 0., width: 1280., height: 4000., view_width: 640., view_height: 800., percent: 100 };

    #[test]
    fn a_page_says_seven_numbers_and_nothing_else_is_believed() {
        assert_eq!(read(ANSWER, 1.5), Some(WIDE));
        assert_eq!(read("640 100.5 1280 4000 640 800 1.005", 1.5), Some(Extent { x: 640., y: 100.5, percent: 67, ..WIDE }));
        // Past the end, before the beginning, and a page that is smaller than its room.
        assert_eq!(read("700 -3 1280 4000 640 800 1", 1.), Some(Extent { x: 640., ..WIDE }));
        assert_eq!(read("9 9 300 200 640 800 1", 1.), Some(Extent { width: 640., height: 800., ..WIDE }));
        for wrong in
            ["", "undefined", "0 0 1280 4000 640 800", "0 0 1280 4000 640 800 1 1", "0 0 NaN 4000 640 800 1", "0 0 1280 inf 640 800 1", "0 0 9 9 0 0 1"]
        {
            assert_eq!(read(wrong, 1.), None, "{wrong}");
        }
        assert_eq!((read(ANSWER, 0.), read("0 0 1280 4000 640 800 -1", 1.)), (None, None));
    }

    #[test]
    fn the_script_goes_to_a_place_only_when_it_is_told_to() {
        assert!(!script(None).contains("scrollTo") && !script(None).contains("GO"));
        assert!(script(Some([640., 1200.5])).contains(r#"scrollTo({ left: 640 - left, top: 1200.5, behavior: "instant" });"#));
    }

    #[test]
    fn a_page_is_asked_after_a_frame_once_at_a_time_and_told_of_when_it_changes() {
        let (mut scroll, start) = (Scroll::default(), Instant::now());
        assert_eq!((scroll.due(start), scroll.ask(start)), (None, None), "nothing was painted");
        scroll.painted();
        let (first, _) = scroll.ask(start).unwrap();
        scroll.painted();
        assert_eq!((scroll.ask(start + FRAME), scroll.due(start + FRAME)), (None, Some(LOST - FRAME)), "it has not answered yet");
        assert_eq!(scroll.hears(first, Some(ANSWER), 1.5, start + FRAME), Some(WIDE));
        // It has just changed, so the next frame counts too.
        let (second, _) = scroll.ask(start + FRAME).unwrap();
        assert_eq!(scroll.hears(first, Some("1 1 9 9 9 9 1"), 1., start), None, "an answer counts once");
        assert_eq!(scroll.hears(second, Some(ANSWER), 1.5, start + 2 * FRAME), None, "nothing new");
        assert_eq!(scroll.due(start + 2 * FRAME), None);
    }

    const FRAME: Duration = Duration::from_millis(16);

    #[test]
    fn a_page_that_moves_by_itself_is_asked_now_and_then_and_its_last_frame_is_not_forgotten() {
        let (mut scroll, start) = (Scroll::default(), Instant::now());
        let mut asked = 0;
        // A frame every 16 ms for ten seconds.
        for frame in 0..625 {
            let now = start + frame * FRAME;
            scroll.painted();
            if let Some((number, _)) = scroll.ask(now) {
                asked += 1;
                scroll.hears(number, Some(ANSWER), 1.5, now);
            }
        }
        assert!((100..120).contains(&asked), "sixty in the first second, and five in each of the others: {asked}");
        let end = start + 625 * FRAME;
        scroll.painted();
        let wait = scroll.due(end).unwrap();
        assert!(wait <= REST && scroll.ask(end + wait).is_some());
        // Under a person's hand it is asked after each frame.
        scroll.hears(scroll.count, Some(ANSWER), 1.5, end + wait);
        scroll.touched(end + wait);
        scroll.painted();
        assert_eq!(scroll.due(end + wait), Some(Duration::ZERO));
    }

    #[test]
    fn who_asks_for_a_place_gets_an_answer_and_of_several_places_the_last_counts() {
        let (mut scroll, now) = (Scroll::default(), Instant::now());
        scroll.go(10., 20., now);
        let (first, script) = scroll.ask(now).unwrap();
        assert!(script.contains("left: 10 - left, top: 20"));
        for y in [30., 40., 50.] {
            scroll.go(10., y, now);
            assert_eq!(scroll.ask(now), None);
        }
        assert_eq!(scroll.hears(first, Some(ANSWER), 1.5, now), Some(WIDE));
        let (second, script) = scroll.ask(now).unwrap();
        assert!(script.contains("top: 50"));
        assert_eq!(scroll.hears(second, Some(ANSWER), 1.5, now), Some(WIDE), "it stayed where it was, and says so");
        scroll.go(0., 0., now);
        let (third, _) = scroll.ask(now).unwrap();
        assert_eq!(scroll.hears(third, None, 1.5, now), Some(WIDE), "the script did not run, and the page is where it was");
    }

    #[test]
    fn a_page_that_never_answers_is_asked_again_and_the_one_before_it_is_not_heard() {
        let (mut scroll, start) = (Scroll::default(), Instant::now());
        scroll.painted();
        let (first, _) = scroll.ask(start).unwrap();
        scroll.painted();
        let (second, _) = scroll.ask(start + LOST).unwrap();
        assert_eq!(scroll.hears(first, Some(ANSWER), 1.5, start + LOST), None);
        assert_eq!(scroll.hears(second, Some(ANSWER), 1.5, start + LOST), Some(WIDE));
        scroll.painted();
        let (third, _) = scroll.ask(start + LOST).unwrap();
        scroll.starts_over();
        assert_eq!((scroll.due(start + LOST), scroll.hears(third, Some(ANSWER), 1.5, start + LOST)), (None, None));
        scroll.painted();
        let (fourth, _) = scroll.ask(start + LOST).unwrap();
        assert_eq!(scroll.hears(fourth, Some(ANSWER), 1.5, start + LOST), Some(WIDE), "the next page may be just as large, and is told of");
    }
}
