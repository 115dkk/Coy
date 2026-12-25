//! The scroll bars of a page. The engine paints none and says how large its page is and what of it is seen ([`Extent`]), and the Kit draws them over
//! the page and hears the pointer on them, as it does with every other bar of Coy.
//!
//! **They are always there** when the page is larger than its room: nobody finds the right half of a site by a bar that comes with scrolling. The one
//! across stops before the one down, so that both can be pressed to their ends.
//!
//! **Their colour is the page's matter.** A page is white in a dark window more often than not, and there the window's own thumb would not be seen.
//! So each bar is dark or light by what the page has under it ([`Shade`]).
//!
//! **A thumb follows the pointer and not the page**, which answers a moment later and not at all while a script of it is busy.

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use coy_page_link::Extent;
use gpui_kit::component::scroll::{Scrollbar, ScrollbarHandle, ScrollbarMode};
use gpui_kit::*;

use super::PageDocument;

/// The width of a track, with a thumb of 6 px in its middle that grows to 8 px under the pointer.
const TRACK: f32 = 14.;

/// How long the engine may take to say where the page is by now. Until then it is told of no other place: the answers would come one after the other,
/// and the thumb would jump back to the first of them. One that is lost is not to stop the bar for good.
const PATIENCE: Duration = Duration::from_millis(500);

/// Whether a page is dark where its bars are.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Shade {
    pub across: bool,
    pub down: bool,
}

impl Shade {
    /// Of a frame, by a look at some pixels in the middle of each bar.
    pub fn of(bgra: &[u8], width: usize, height: usize) -> Shade {
        const LOOKS: usize = 32;
        let light = |x: usize, y: usize| {
            let at = (y * width + x) * 4;
            bgra.get(at..at + 3).map_or(0, |part| 7 * u32::from(part[0]) + 72 * u32::from(part[1]) + 21 * u32::from(part[2]))
        };
        let is_dark = |light: u32| light < LOOKS as u32 * 100 * 128;
        let along = |length: usize| (0..LOOKS).map(move |look| (2 * look + 1) * length / (2 * LOOKS));
        let [right, foot] = [width, height].map(|length| length.saturating_sub(TRACK as usize / 2));
        Shade { across: is_dark(along(width).map(|x| light(x, foot)).sum()), down: is_dark(along(height).map(|y| light(right, y)).sum()) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    Across,
    Down,
}

impl Way {
    /// The part of a pair that is of this way.
    fn of<T>(self, [across, down]: [T; 2]) -> T {
        match self {
            Way::Across => across,
            Way::Down => down,
        }
    }
}

/// What the bars know. The Kit asks for it and changes it without the page.
#[derive(Clone, Default)]
pub(super) struct Bars(Rc<Cell<Stand>>);

#[derive(Clone, Copy, Default)]
struct Stand {
    extent: Extent,
    /// Where the page is in the window.
    room: Bounds<Pixels>,
    /// Where a bar has put the page, for as long as the page has not said where it is since.
    to: Option<[f32; 2]>,
    /// The engine does not know of that place yet.
    unsaid: bool,
    /// Since when the engine knows of one and has not answered.
    waits: Option<Instant>,
    held: bool,
}

impl Stand {
    /// How long the page is this way, and how much of that is seen.
    fn lengths(&self, way: Way) -> (f32, f32) {
        let Extent { width, height, view_width, view_height, .. } = self.extent;
        way.of([(width, view_width), (height, view_height)])
    }

    /// Whether there is anything to scroll. A page's lengths are rounded, so one more pixel than there is room for is none.
    fn runs(&self, way: Way) -> bool {
        let (whole, seen) = self.lengths(way);
        whole.is_finite() && seen >= 1. && whole - seen > 1.
    }

    /// The place in the left upper corner.
    fn at(&self) -> [f32; 2] {
        self.to.unwrap_or([self.extent.x, self.extent.y])
    }

    /// What the bar of this way lies in, at whose end the Kit puts it.
    fn track(&self, way: Way) -> Bounds<Pixels> {
        let mut track = self.room;
        if way == Way::Across && self.runs(Way::Down) {
            track.size.width -= px(TRACK);
        }
        track
    }

    /// How many pixels of the window one of the page's takes, in the measure of this bar: in that the track is as long as what is seen.
    fn measure(&self, way: Way) -> f32 {
        let track = self.track(way).size;
        f32::from(way.of([track.width, track.height])) / self.lengths(way).1
    }

    /// The page as large as it is in that measure. The other way does not count.
    fn content(&self, way: Way) -> gpui_kit::Size<Pixels> {
        let track = self.track(way).size;
        if !self.runs(way) {
            return track;
        }
        let whole = px(self.lengths(way).0 * self.measure(way));
        match way {
            Way::Across => size(whole, track.height),
            Way::Down => size(track.width, whole),
        }
    }

    /// The bar was put somewhere, to a whole pixel of the page.
    fn put(&mut self, way: Way, offset: Pixels) {
        if !self.runs(way) {
            return;
        }
        let (whole, seen) = self.lengths(way);
        let place = (-f32::from(offset) / self.measure(way)).round().clamp(0., whole - seen);
        let [x, y] = self.at();
        let to = way.of([[place, y], [x, place]]);
        if to != self.at() {
            (self.to, self.unsaid) = (Some(to), true);
        }
    }

    fn told(&mut self, extent: Extent) {
        (self.extent, self.waits) = (extent, None);
        self.rests();
    }

    /// Where the page is counts again, once nobody holds the thumb and the engine has answered.
    fn rests(&mut self) {
        if !self.held && !self.unsaid && self.waits.is_none() {
            self.to = None;
        }
    }
}

impl Bars {
    fn with<T>(&self, change: impl FnOnce(&mut Stand) -> T) -> T {
        let mut stand = self.0.get();
        let answer = change(&mut stand);
        self.0.set(stand);
        answer
    }

    pub fn has_room(&self, room: Bounds<Pixels>) {
        self.with(|stand| stand.room = room);
    }

    pub fn told(&self, extent: Extent) {
        self.with(|stand| stand.told(extent));
    }

    /// Of the room for the page.
    pub fn width(&self) -> Pixels {
        self.0.get().room.size.width
    }

    pub fn extent(&self) -> Extent {
        self.0.get().extent
    }

    /// There is no page any more, or another one.
    pub fn forget(&self) {
        self.with(|stand| *stand = Stand { room: stand.room, ..Stand::default() });
    }

    /// Where the engine is to be told that the page goes, once for each place, and the last of several.
    pub fn wishes(&self, now: Instant) -> Option<[f32; 2]> {
        self.with(|stand| {
            let is_free = stand.waits.is_none_or(|since| now.saturating_duration_since(since) >= PATIENCE);
            let to = stand.to.filter(|_| stand.unsaid && is_free)?;
            (stand.unsaid, stand.waits) = (false, Some(now));
            Some(to)
        })
    }
}

/// One of the two.
#[derive(Clone)]
struct Bar {
    bars: Bars,
    way: Way,
}

impl ScrollbarHandle for Bar {
    fn viewport_bounds(&self) -> Bounds<Pixels> {
        self.bars.0.get().track(self.way)
    }

    fn offset(&self) -> Point<Pixels> {
        let stand = self.bars.0.get();
        if !stand.runs(self.way) {
            return Point::default();
        }
        let offset = px(-self.way.of(stand.at()) * stand.measure(self.way));
        match self.way {
            Way::Across => point(offset, px(0.)),
            Way::Down => point(px(0.), offset),
        }
    }

    fn set_offset(&self, offset: Point<Pixels>) {
        self.bars.with(|stand| stand.put(self.way, self.way.of([offset.x, offset.y])));
    }

    fn content_size(&self) -> gpui_kit::Size<Pixels> {
        self.bars.0.get().content(self.way)
    }

    fn start_drag(&self) {
        self.bars.with(|stand| stand.held = true);
    }

    fn end_drag(&self) {
        self.bars.with(|stand| {
            stand.held = false;
            stand.rests();
        });
    }
}

/// Black on a light page and white on a dark one: the track, the thumb, and the thumb under the pointer.
fn inks(is_dark: bool) -> [Hsla; 3] {
    let ink = if is_dark { white() } else { black() };
    [0.08, 0.45, 0.62].map(|part| ink.opacity(part))
}

impl PageDocument {
    /// The bars that the page has a use for, each on a strip that keeps the pointer from the page behind it. The wheel goes through to the page.
    pub(super) fn bars(&self) -> Vec<AnyElement> {
        let stand = self.bars.0.get();
        let bar = |way: Way| {
            let bar = Bar { bars: self.bars.clone(), way };
            let [track, thumb, hovered] = inks(way.of([self.shade.across, self.shade.down]));
            let (id, kit) = way.of([("across", Scrollbar::horizontal(&bar)), ("down", Scrollbar::vertical(&bar))]);
            let kit = kit.id(id).mode(ScrollbarMode::Always).styles(|styles| {
                styles
                    .track(|style| style.width(px(TRACK)).bg(track))
                    .thumb(|style| style.bg(thumb))
                    .thumb_hover(|style| style.bg(hovered))
                    .thumb_active(|style| style.bg(hovered))
            });
            let strip = div().absolute().right_0().bottom_0().block_mouse_except_scroll();
            let strip = match way {
                Way::Across => strip.left_0().h(px(TRACK)),
                Way::Down => strip.top_0().w(px(TRACK)),
            };
            strip.child(kit).into_any_element()
        };
        [Way::Across, Way::Down].into_iter().filter(|way| stand.runs(*way)).map(bar).collect()
    }
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

    use super::*;

    /// A page of 1,280 by 4,000 in a room of 640 by 800, at its beginning.
    const WIDE: Extent = Extent { x: 0., y: 0., width: 1280., height: 4000., view_width: 640., view_height: 800., percent: 100 };

    fn bars(extent: Extent) -> Bars {
        let bars = Bars::default();
        bars.has_room(Bounds::new(point(px(700.), px(100.)), size(px(640.), px(800.))));
        bars.told(extent);
        bars
    }

    fn bar(bars: &Bars, way: Way) -> Bar {
        Bar { bars: bars.clone(), way }
    }

    /// How far the thumb stands from the beginning of its way, from 0 to 1, as the Kit reckons it.
    fn part(bar: &Bar) -> f32 {
        let (track, content, offset) = (bar.viewport_bounds().size, bar.content_size(), bar.offset());
        let along = |size: gpui_kit::Size<Pixels>| f32::from(bar.way.of([size.width, size.height]));
        -f32::from(bar.way.of([offset.x, offset.y])) / (along(content) - along(track))
    }

    #[test]
    fn a_bar_is_there_for_each_way_in_which_the_page_is_larger_than_its_room() {
        let runs = |width: f32, height: f32| {
            let stand = Stand { extent: Extent { width, height, ..WIDE }, ..Stand::default() };
            [Way::Across, Way::Down].map(|way| stand.runs(way))
        };
        assert_eq!([runs(1280., 4000.), runs(640., 4000.), runs(1280., 800.), runs(640., 800.)], [[true, true], [false, true], [true, false], [false; 2]]);
        assert_eq!(runs(641., 801.), [false; 2], "that is how a page rounds");
        assert_eq!(runs(f32::INFINITY, f32::NAN), [false; 2]);
        assert_eq!([Way::Across, Way::Down].map(|way| Stand::default().runs(way)), [false; 2], "nothing was told yet");
    }

    #[test]
    fn a_thumb_is_as_long_and_as_far_as_what_is_seen_of_the_page() {
        for (x, y, across, down) in [(0., 0., 0., 0.), (320., 800., 0.5, 0.25), (640., 3200., 1., 1.)] {
            let bars = bars(Extent { x, y, ..WIDE });
            let (over, under) = (bar(&bars, Way::Across), bar(&bars, Way::Down));
            assert!((part(&over) - across).abs() < 0.001 && (part(&under) - down).abs() < 0.001, "{x} {y}");
            // Half of the page is seen, and a fifth of it.
            assert!((over.viewport_bounds().size.width / over.content_size().width - 0.5).abs() < 0.001);
            assert!((under.viewport_bounds().size.height / under.content_size().height - 0.2).abs() < 0.001);
        }
        // The one across ends where the one down begins, and has all of the width without that.
        let both = bar(&bars(WIDE), Way::Across).viewport_bounds();
        assert_eq!((both.left(), both.right(), both.bottom()), (px(700.), px(1340. - TRACK), px(900.)));
        let alone = bar(&bars(Extent { height: 800., ..WIDE }), Way::Across).viewport_bounds();
        assert_eq!(alone.right(), px(1340.));
    }

    #[test]
    fn a_bar_puts_the_page_where_its_thumb_is_whatever_the_size_of_the_page() {
        // At 50 % the same room shows twice as much.
        for extent in [WIDE, Extent { width: 2560., height: 16_000., view_width: 1280., view_height: 1600., percent: 50, ..WIDE }] {
            let (bars, now) = (bars(extent), Instant::now());
            let (over, under) = (bar(&bars, Way::Across), bar(&bars, Way::Down));
            let last = under.content_size().height - under.viewport_bounds().size.height;
            under.set_offset(point(px(0.), -last));
            assert_eq!(bars.wishes(now), Some([0., extent.height - extent.view_height]));
            bars.told(Extent { y: extent.height - extent.view_height, ..extent });
            let half = (over.content_size().width - over.viewport_bounds().size.width) / 2.;
            over.set_offset(point(-half, px(0.)));
            assert_eq!(bars.wishes(now), Some([(extent.width - extent.view_width) / 2., extent.height - extent.view_height]), "the other way stays");
            assert_eq!(bars.wishes(now + PATIENCE), None, "each place is said once");
            over.set_offset(point(px(500.), px(0.)));
            assert_eq!(bars.wishes(now), None, "the engine has not answered");
            assert_eq!(bars.wishes(now + PATIENCE).unwrap()[0], 0., "it never did, and there is nothing before the beginning");
        }
    }

    #[test]
    fn a_thumb_stays_under_the_pointer_until_the_page_has_answered() {
        let (bars, now) = (bars(WIDE), Instant::now());
        let down = bar(&bars, Way::Down);
        let put = |part: f32| down.set_offset(point(px(0.), -(down.content_size().height - down.viewport_bounds().size.height) * part));
        down.start_drag();
        put(0.5);
        assert_eq!(bars.wishes(now), Some([0., 1600.]));
        put(0.75);
        assert_eq!(bars.wishes(now), None, "one after the other");
        // The answer to the first of the two comes while the thumb is further on.
        bars.told(Extent { y: 1600., ..WIDE });
        assert!((part(&down) - 0.75).abs() < 0.001);
        assert_eq!(bars.wishes(now), Some([0., 2400.]));
        down.end_drag();
        assert!((part(&down) - 0.75).abs() < 0.001, "it has not answered yet");
        // This page does not go further than here.
        bars.told(Extent { y: 2000., ..WIDE });
        assert!((part(&down) - 0.625).abs() < 0.001);
        // Whoever holds still first and then lets go gets no other answer.
        down.start_drag();
        put(1.);
        bars.wishes(now);
        bars.told(Extent { y: 3000., ..WIDE });
        assert!((part(&down) - 1.).abs() < 0.001);
        down.end_drag();
        assert!((part(&down) - 0.9375).abs() < 0.001);
        // Whoever lets go before the engine has heard of the last place sees no other one in between.
        down.start_drag();
        put(0.25);
        bars.wishes(now);
        put(0.5);
        down.end_drag();
        bars.told(Extent { y: 800., ..WIDE });
        assert!((part(&down) - 0.5).abs() < 0.001);
        assert_eq!(bars.wishes(now), Some([0., 1600.]));
        bars.told(Extent { y: 1600., ..WIDE });
        assert!((part(&down) - 0.5).abs() < 0.001 && bars.0.get().to.is_none());
    }

    #[test]
    fn the_shade_is_that_of_the_page_below_each_bar() {
        // White, with a dark band at its foot, and one red pixel that is not to count.
        let mut page = vec![255; 200 * 100 * 4];
        page[80 * 200 * 4..].fill(30);
        page[193 * 4..193 * 4 + 2].fill(0);
        assert_eq!(Shade::of(&page, 200, 100), Shade { across: true, down: false });
        assert_eq!(Shade::of(&[20; 200 * 100 * 4], 200, 100), Shade { across: true, down: true });
        assert_eq!(Shade::of(&[250; 4], 1, 1), Shade::default(), "a page that is smaller than a bar");
    }

    #[test]
    fn a_thumb_is_seen_on_a_white_page_and_on_a_black_one() {
        // WCAG's contrast for what is no text is 3.
        let light = |part: f32| if part <= 0.04045 { part / 12.92 } else { ((part + 0.055) / 1.055).powf(2.4) };
        for is_dark in [false, true] {
            let [track, thumb, hovered] = inks(is_dark).map(|ink| light(if is_dark { ink.a } else { 1. - ink.a }));
            let page = if is_dark { 0. } else { 1. };
            let contrast = |ink: f32| (ink.max(page) + 0.05) / (ink.min(page) + 0.05);
            assert!(contrast(track) > 1.05 && contrast(thumb) > 3. && contrast(hovered) > contrast(thumb), "{is_dark}");
        }
    }
}
