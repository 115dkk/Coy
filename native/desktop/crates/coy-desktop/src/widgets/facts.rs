//! Several facts of one thing beside each other: a version, a size, how long something took. They stand apart by space alone, clearly more of it than
//! between words, and by ink.

use gpui_kit::component::h_flex;
use gpui_kit::*;

use crate::fonts;

/// Between two facts in a line: clearly more than between two words, so that nothing else has to stand there.
pub const BETWEEN: Pixels = px(12.);
/// A fact of more letters than this is cut where there is no room for all. The shorter ones stand whole beside it.
const LONG: usize = 28;
/// Less than this is not left of a fact that is cut: then one behind it goes.
const LEAST: f32 = 48.;

/// One of several facts in a line.
pub struct Fact {
    gives_way: bool,
    shown: Div,
}

pub fn fact(words: impl Into<SharedString>) -> Fact {
    let words = words.into();
    Fact::drawn(words.chars().count(), words)
}

impl Fact {
    /// One that is more than plain words, and how many letters it has.
    pub fn drawn(letters: usize, shown: impl IntoElement) -> Fact {
        Fact { gives_way: letters > LONG, shown: div().child(shown) }
    }

    /// It is cut before another goes, however short it is.
    pub fn gives_way(self) -> Fact {
        Fact { gives_way: true, ..self }
    }

    pub fn ink(self, ink: Hsla) -> Fact {
        Fact { shown: self.shown.text_color(ink), ..self }
    }

    /// The one that counts among them.
    pub fn counts(self, ink: Hsla) -> Fact {
        Fact { shown: self.shown.font_weight(fonts::LABEL).text_color(ink), ..self }
    }
}

/// Facts in one line. Where there is no room for all, the long ones are cut, and then whole ones go from the end: a cut end never hides the short
/// ones behind it.
pub fn facts(facts: impl IntoIterator<Item = Fact>) -> Div {
    line(facts, false)
}

/// The same at the right end of something: what goes leaves its room free on the left.
pub fn facts_at_end(facts: impl IntoIterator<Item = Fact>) -> Div {
    line(facts, true)
}

fn line(facts: impl IntoIterator<Item = Fact>, at_end: bool) -> Div {
    let facts = facts.into_iter().map(|Fact { gives_way, shown }| (shown.truncate().into_any_element(), gives_way)).collect();
    beside().min_w_0().child(Line { facts, at_end })
}

/// Facts that go on in the next line where there is no room, each of them whole.
pub fn facts_in_lines(facts: impl IntoIterator<Item = Fact>) -> Div {
    beside().min_w_0().flex_wrap().gap_x(BETWEEN).children(facts.into_iter().map(|fact| fact.shown.min_w_0()))
}

fn beside() -> Div {
    let mut line = h_flex();
    // A time that goes on does not move what stands beside it.
    line.style().text.font_features = Some(fonts::figures());
    line
}

/// How wide each fact stands in `room`. Those of which nothing is answered are left out; the first never is.
fn fit(facts: &[(f32, bool)], room: f32) -> Vec<f32> {
    let least = |(width, gives_way): &(f32, bool)| if *gives_way { width.min(LEAST) } else { *width };
    let between = |count: usize| f32::from(BETWEEN) * count.saturating_sub(1) as f32;
    // What is laid out may be a little narrower than its parts were measured, for it ends on a pixel.
    let has_room = |count: &usize| facts[..*count].iter().map(least).sum::<f32>() + between(*count) <= room + 0.5;
    let Some(count) = (1..=facts.len()).rev().find(has_room) else { return facts.first().map(|_| room.max(0.)).into_iter().collect() };
    let mut widths: Vec<f32> = facts[..count].iter().map(least).collect();
    // What is left goes to those that are cut, first to the one that lacks least.
    let mut left = room - widths.iter().sum::<f32>() - between(count);
    let mut cut: Vec<usize> = (0..count).filter(|at| widths[*at] < facts[*at].0).collect();
    cut.sort_by(|a, b| facts[*a].0.total_cmp(&facts[*b].0));
    for (at, others) in cut.iter().zip((1..=cut.len()).rev()) {
        let more = (left / others as f32).clamp(0., facts[*at].0 - widths[*at]);
        widths[*at] += more;
        left -= more;
    }
    widths
}

/// The line itself. It knows how wide its facts are before it is told its room.
struct Line {
    /// Each with whether it gives way.
    facts: Vec<(AnyElement, bool)>,
    at_end: bool,
}

impl Element for Line {
    /// Each fact as large as it is by itself.
    type RequestLayoutState = Vec<gpui_kit::Size<Pixels>>;
    /// How many of them stand there.
    type PrepaintState = usize;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Vec<gpui_kit::Size<Pixels>>) {
        let free = size(AvailableSpace::MaxContent, AvailableSpace::MaxContent);
        let sizes: Vec<_> = self.facts.iter_mut().map(|(fact, _)| fact.layout_as_root(free, window, cx)).collect();
        let between = BETWEEN * sizes.len().saturating_sub(1) as f32;
        let width = sizes.iter().fold(between, |sum, size| sum + size.width);
        let height = sizes.iter().map(|size| size.height).fold(px(0.), Pixels::max);
        let mut style = Style::default();
        style.min_size.width = px(0.).into();
        let layout = window.request_measured_layout(style, move |known, room, _, _| {
            let width = known.width.unwrap_or(match room.width {
                AvailableSpace::Definite(room) => width.min(room),
                AvailableSpace::MinContent => px(0.),
                AvailableSpace::MaxContent => width,
            });
            size(width, known.height.unwrap_or(height))
        });
        (layout, sizes)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        sizes: &mut Vec<gpui_kit::Size<Pixels>>,
        window: &mut Window,
        cx: &mut App,
    ) -> usize {
        let facts: Vec<_> = sizes.iter().zip(&self.facts).map(|(size, (_, gives_way))| (f32::from(size.width), *gives_way)).collect();
        let widths = fit(&facts, f32::from(bounds.size.width));
        let free = bounds.size.width - px(widths.iter().sum()) - BETWEEN * widths.len().saturating_sub(1) as f32;
        let mut left = bounds.left() + if self.at_end { free.max(px(0.)) } else { px(0.) };
        for (((fact, _), own), width) in self.facts.iter_mut().zip(sizes).zip(&widths) {
            let width = px(*width);
            if width < own.width {
                fact.layout_as_root(size(AvailableSpace::Definite(width), AvailableSpace::Definite(own.height)), window, cx);
            }
            fact.prepaint_at(point(left, bounds.top() + (bounds.size.height - own.height) / 2.), window, cx);
            left += width + BETWEEN;
        }
        widths.len()
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Vec<gpui_kit::Size<Pixels>>,
        shown: &mut usize,
        window: &mut Window,
        cx: &mut App,
    ) {
        for (fact, _) in &mut self.facts[..*shown] {
            fact.paint(window, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

    use super::fit;

    const SHORT: bool = false;
    const LONG: bool = true;

    #[test]
    fn a_long_fact_is_cut_before_a_short_one_goes() {
        let place = [(50., SHORT), (300., LONG), (60., SHORT)];
        assert_eq!(fit(&place, 434.), [50., 300., 60.]);
        assert_eq!(fit(&place, 234.), [50., 100., 60.], "the last one is still there");
        assert_eq!(fit(&place, 150.), [50., 88.], "of the long one more than its first letters stays");
        assert_eq!(fit(&place, 100.), [50.]);
        assert_eq!(fit(&place, 30.), [30.], "the first one stays");
    }

    #[test]
    fn whole_facts_go_from_the_end() {
        let counts = [(40., SHORT), (40., SHORT), (40., SHORT)];
        assert_eq!((fit(&counts, 144.), fit(&counts, 143.), fit(&counts, 91.)), (vec![40.; 3], vec![40.; 2], vec![40.]));
        assert_eq!(fit(&counts, 143.7), [40.; 3], "it ends on a pixel");
        assert!(fit(&[], 100.).is_empty());
    }

    #[test]
    fn two_long_facts_share_what_there_is() {
        assert_eq!(fit(&[(300., LONG), (200., LONG)], 212.), [100., 100.]);
        assert_eq!(fit(&[(300., LONG), (60., LONG)], 212.), [140., 60.], "one that is nearly whole is whole");
    }
}
