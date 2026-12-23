//! A list of hundreds of rows in a page that scrolls as a whole. GPUI's own lists scroll by themselves, and one inside a page that
//! scrolls too would take the wheel from it. This one is as high as all its rows, and makes only those that are on the screen.

use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;

use gpui_kit::*;

/// How many rows are made above and below those on the screen, for Tab goes only to what is made.
const SPARE: usize = 3;
/// What stays free between a row that is brought on the screen and the edge.
const EDGE: Pixels = px(12.);

/// Where the list stands in the page, for as long as the page is open.
#[derive(Clone)]
pub struct LongList {
    /// Moves the page.
    scroll: ScrollHandle,
    /// Where the list would begin in the window if the page were at its top.
    top: Rc<Cell<Pixels>>,
}

impl LongList {
    pub fn new(scroll: ScrollHandle) -> Self {
        LongList { scroll, top: Rc::default() }
    }

    /// `count` rows, each `height` high. `rows` makes those of a range.
    pub fn rows(&self, count: usize, height: Pixels, rows: impl FnOnce(Range<usize>, &mut Window, &mut App) -> Vec<AnyElement> + 'static) -> impl IntoElement {
        let LongList { scroll, top } = self.clone();
        let make = move |bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App| {
            top.set(bounds.top() - scroll.offset().y);
            let sight = window.content_mask().bounds;
            let range = on_screen(bounds.top(), sight.top()..sight.bottom(), height, count);
            let space = size(AvailableSpace::Definite(bounds.size.width), AvailableSpace::Definite(height));
            let mut rows = rows(range.clone(), window, cx);
            for (at, row) in range.zip(&mut rows) {
                row.prepaint_as_root(point(bounds.left(), bounds.top() + height * at as f32), space, window, cx);
            }
            rows
        };
        let paint = |_: Bounds<Pixels>, rows: Vec<AnyElement>, window: &mut Window, cx: &mut App| {
            for mut row in rows {
                row.paint(window, cx);
            }
        };
        canvas(make, paint).w_full().h(height * count as f32)
    }

    /// Moves the page as little as it takes to have the row `at` on the screen.
    pub fn show(&self, at: usize, height: Pixels) {
        let (sight, offset) = (self.scroll.bounds(), self.scroll.offset());
        let row = self.top.get() + height * at as f32;
        let y = offset_showing(offset.y, sight.top()..sight.bottom(), row..row + height);
        self.scroll.set_offset(point(offset.x, y));
    }
}

/// The rows to make of a list that begins at `top`, when `sight` of the window shows the page.
fn on_screen(top: Pixels, sight: Range<Pixels>, height: Pixels, count: usize) -> Range<usize> {
    let row_at = |y: Pixels| ((y - top) / height).max(0.);
    let first = (row_at(sight.start).floor() as usize).saturating_sub(SPARE);
    let last = row_at(sight.end).ceil() as usize + SPARE;
    first.min(count)..last.min(count)
}

/// How far the page is moved (`y`, up is negative) to have `row` in `sight`; `row` is where it is with the page at its top.
fn offset_showing(y: Pixels, sight: Range<Pixels>, row: Range<Pixels>) -> Pixels {
    let (up_to_its_end, down_to_its_begin) = (sight.end - EDGE - row.end, sight.start + EDGE - row.start);
    y.min(up_to_its_end).max(down_to_its_begin).min(px(0.))
}

#[cfg(test)]
mod tests {
    use gpui_kit::px;

    use super::{offset_showing, on_screen};

    #[test]
    fn only_the_rows_on_the_screen_are_made() {
        let sight = px(100.)..px(700.);
        assert_eq!(on_screen(px(300.), sight.clone(), px(80.), 316), 0..8, "five below the top of the page, and three to spare");
        assert_eq!(on_screen(px(-7_900.), sight.clone(), px(80.), 316), 97..111);
        assert_eq!(on_screen(px(300.), sight.clone(), px(80.), 2), 0..2);
        assert_eq!(on_screen(px(9_000.), sight.clone(), px(80.), 316), 0..3, "the list is further down");
        assert!(on_screen(px(300.), sight, px(80.), 0).is_empty());
    }

    #[test]
    fn a_row_is_brought_on_the_screen_by_the_shortest_way() {
        let sight = px(100.)..px(700.);
        let show = |y: f32, at: f32| offset_showing(px(y), sight.clone(), px(at)..px(at + 80.));
        assert_eq!(show(0., 300.), px(0.), "it is there already");
        assert_eq!(show(0., 660.), px(-52.), "a little below the edge");
        assert_eq!(show(-5_000., 300.), px(-188.), "far above");
        assert_eq!(show(-20., 105.), px(0.), "the page does not go below its top");
    }
}
