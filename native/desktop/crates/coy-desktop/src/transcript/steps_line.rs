//! The line of a stretch of work (`coy_presentation::steps`): what was done in it by kind, each with the picture that its cards have, what failed
//! and how long it took. A press on it opens the cards and closes them again.
//!
//! The list keeps an item for every row. The first row of a stretch draws the line over itself, and a row that is folded away draws nothing. So
//! whatever goes by the rows (the marks of the messages, finding, the place that is read) needs not to know of stretches.

use coy_presentation::steps::{Deed, Kind, Stretch};

use super::*;
use crate::workbench::side::reachable;

/// The height of the line, a little less than that of a card's header.
const HEIGHT: f32 = 32.;
/// The least height of a thought that stands for what the agent does now: that of the card before and after it, so that the line above does not
/// move when one follows the other.
pub(super) const NOW: f32 = 36.;
/// The line begins at the edge of the text around it, as a thought does, and its wash reaches a little beyond. At its other end the mark stands
/// over those of the cards.
const BEYOND: f32 = 8.;
const RIGHT: f32 = 7.;
const ICON: f32 = 14.;
/// Between a picture and its words, and the clearly wider space between two parts. Nothing else stands between them.
const WITHIN: f32 = 5.;
const BETWEEN: f32 = 16.;
/// Between the time and the mark that opens the line.
const AT_END: f32 = 6.;

/// What of a row stands in the list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Place {
    /// The line of its stretch, which stands over it.
    pub line: bool,
    /// The row itself is folded away.
    pub hidden: bool,
    /// It is what the agent does now.
    pub now: bool,
}

/// What the line says, and whether its cards are shown.
#[derive(Clone, PartialEq)]
pub(super) struct Told {
    stretch: Stretch,
    open: bool,
}

/// The stretches of the conversation, and what the person did with them.
#[derive(Default)]
pub(super) struct Folds {
    steps: Steps,
    places: Vec<Place>,
    /// The first row of each stretch that the person has opened. One that grows or meets another stays open by it.
    opened: HashSet<String>,
    /// The cards and thoughts that the person has opened or closed. They stay under the line when it closes by itself: whoever reads there goes on
    /// reading. The person's own press on the line folds them away.
    kept: HashSet<String>,
}

/// How many of the parts stand beside each other in `room`. Where they do not all, `rest` is what the words for the others take.
fn fit(widths: &[f32], rest: f32, room: f32) -> usize {
    let all = widths.iter().sum::<f32>() + BETWEEN * widths.len().saturating_sub(1) as f32;
    if all <= room {
        return widths.len();
    }
    let mut taken = rest;
    let stands = |width: &&f32| {
        taken += **width + BETWEEN;
        taken <= room
    };
    widths.iter().take_while(stands).count()
}

/// The picture of a kind of work, on the line and on its cards.
pub(super) fn work_icon(deed: &Deed) -> Icon {
    use gpui_kit::assets::IconName as Lucide;
    match (deed.category.as_str(), deed.done.as_str(), deed.noun.as_str()) {
        ("Read", _, "image") | ("Media", ..) => Icon::new(Lucide::Image),
        ("Read", ..) => Icon::new(IconName::FileText),
        ("Search" | "Explore", ..) => Icon::new(IconName::Search),
        ("Patch", "Created", _) => Icon::new(Lucide::FilePlus),
        ("Patch", "Deleted", _) => Icon::new(Lucide::FileX),
        ("Patch" | "Office", ..) => Icon::new(Lucide::Pencil),
        ("Git", ..) => Icon::new(Lucide::GitBranch),
        ("Web Research" | "Browser", ..) => Icon::new(IconName::Globe),
        ("MCP" | "Load" | "Skill", ..) => Icon::new(Lucide::Plug),
        ("Task", ..) | (.., "plan") => Icon::new(Lucide::ListChecks),
        ("Agent", ..) => Icon::new(IconName::Bot),
        (.., "user") => Icon::new(Lucide::MessageCircleQuestionMark),
        (.., "goal") => Icon::new(Lucide::Goal),
        ("Shell" | "Terminal" | "Computer", ..) => Icon::new(IconName::SquareTerminal),
        _ => Icon::new(Lucide::Wrench),
    }
}

/// A part of the line: a picture and the words beside it.
struct Shown {
    icon: Icon,
    ink: Hsla,
    words: String,
    calls: usize,
}

impl Shown {
    fn draw(self) -> Div {
        let icon = self.icon.size(px(ICON)).flex_none().text_color(self.ink);
        h_flex().flex_none().gap(px(WITHIN)).child(icon).child(div().flex_none().whitespace_nowrap().child(self.words))
    }
}

impl TranscriptView {
    /// Follows the rows after `ops` have changed them.
    pub(super) fn fold_rows(&mut self, ops: &[RowOp], cx: &mut Context<Self>) {
        for op in ops {
            if let RowOp::Splice { at, remove, insert } = *op {
                self.folds.places.splice(at..at + remove, std::iter::repeat_n(Place::default(), insert));
            }
        }
        for changed in self.folds.steps.apply(self.mirror.rows(), ops) {
            self.settle_folds(changed, cx);
        }
    }

    fn is_open(&self, rows: Range<usize>) -> bool {
        !self.folds.opened.is_empty() && self.mirror.rows()[rows].iter().any(|row| self.folds.opened.contains(row.id()))
    }

    /// Has these rows show what the stretches that they are in leave of them. No stretch reaches beyond `rows`.
    fn settle_folds(&mut self, rows: Range<usize>, cx: &mut Context<Self>) {
        let mut at = rows.start;
        while at < rows.end {
            let told = self.folds.steps.at(at).cloned().map(|stretch| Told { open: self.is_open(stretch.rows.clone()), stretch });
            let end = told.as_ref().map_or(at + 1, |told| told.stretch.rows.end);
            for row in at..end {
                let id = self.mirror.rows()[row].id();
                let place = told.as_ref().map_or_else(Place::default, |Told { stretch, open }| {
                    let now = stretch.now.contains(&row);
                    Place { line: row == stretch.rows.start, hidden: !open && !now && !self.folds.kept.contains(id), now }
                });
                let moves = std::mem::replace(&mut self.folds.places[row], place) != place;
                // Of a long stretch most rows are and stay folded away while it goes on.
                if moves || place.line {
                    let told = if place.line { told.clone() } else { None };
                    self.rows[row].update(cx, |view, cx| view.set_place(place, told, cx));
                }
                if moves {
                    self.scroller.update(cx, |scroller, cx| scroller.remeasure_items(row..row + 1, cx));
                }
            }
            at = end;
        }
        cx.notify();
    }

    /// The person has pressed the line that stands over the row `first`.
    fn turn_steps(&mut self, first: &str, cx: &mut Context<Self>) {
        let Some(at) = self.mirror.rows().iter().position(|row| row.id() == first) else { return };
        let Some(rows) = self.folds.steps.at(at).map(|stretch| stretch.rows.clone()) else { return };
        // The line stays under the pointer, also at the end of the conversation.
        self.stay(cx);
        if self.is_open(rows.clone()) {
            for row in &self.mirror.rows()[rows.clone()] {
                self.folds.opened.remove(row.id());
                self.folds.kept.remove(row.id());
            }
        } else {
            self.folds.opened.insert(first.to_owned());
        }
        self.settle_folds(rows, cx);
    }

    /// The person has opened or closed a card or a thought.
    pub(super) fn keep_row(&mut self, id: &str) {
        self.folds.kept.insert(id.to_owned());
    }

    /// Opens the stretch in which a row is folded away. Answers whether it was.
    pub(super) fn unfold_row(&mut self, at: usize, cx: &mut Context<Self>) -> bool {
        if !self.folds.places.get(at).is_some_and(|place| place.hidden) {
            return false;
        }
        let Some(rows) = self.folds.steps.at(at).map(|stretch| stretch.rows.clone()) else { return false };
        self.folds.opened.insert(self.mirror.rows()[rows.start].id().to_owned());
        self.settle_folds(rows, cx);
        true
    }

    /// The room above each row; `None` for one of which nothing stands in the list.
    pub(super) fn rooms(&self) -> Vec<Option<f32>> {
        let mut before = None;
        let room = |(at, (row, place)): (usize, (&Arc<Row>, &Place))| {
            let shape = (!place.hidden).then(|| rows::shape(row));
            // The line is an ordinary one between cards.
            let (first, last) = if place.line { (Shape::Tool, shape.unwrap_or(Shape::Tool)) } else { (shape?, shape?) };
            let room = rows::gap_before(before.replace(last), first);
            Some(if at == 0 { room + self.lead() } else { room })
        };
        self.mirror.rows().iter().zip(&self.folds.places).enumerate().map(room).collect()
    }
}

impl RowView {
    fn set_place(&mut self, place: Place, told: Option<Told>, cx: &mut Context<Self>) {
        if self.place != place || self.told_steps != told {
            (self.place, self.told_steps) = (place, told);
            cx.notify();
        }
    }

    /// The line over the row, when a stretch begins with it.
    pub(super) fn steps_line(&self, window: &Window, app: &AppTheme, cx: &App) -> Option<Stateful<Div>> {
        let Told { stretch, open } = self.told_steps.as_ref()?;
        let strings = cx.global::<I18n>().0;
        let kinds: Vec<Shown> = stretch.kinds.iter().map(|kind| Self::shown(kind, &strings, app)).collect();
        let part = |icon, ink, words: &str, calls: usize| {
            let words = strings.t_with(words, &[("count", Arg::Int(calls as i64))]);
            Shown { icon: Icon::new(icon), ink, words, calls }
        };
        let ends = [
            (stretch.failed > 0).then(|| part(IconName::CircleX, app.danger, "{{count}} calls failed", stretch.failed)),
            (stretch.warned > 0).then(|| part(IconName::TriangleAlert, app.warning, "{{count}} ended with an error", stretch.warned)),
        ];
        let ends: Vec<Shown> = ends.into_iter().flatten().collect();
        let took = stretch.took_ms.map(|ms| elapsed(&strings, ms)).filter(|took| !took.is_empty());
        let label = kinds.iter().chain(&ends).map(|part| part.words.clone()).chain(took.clone()).collect::<Vec<_>>().join(", ");

        let width = |words: &str, size: Pixels| {
            let run = TextRun {
                len: words.len(),
                font: fonts::Fonts::global(cx).figures(fonts::BODY),
                color: app.text_muted,
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            window.text_system().shape_line(words.to_owned().into(), size, &[run], None).width().as_f32().ceil()
        };
        let beside = |part: &Shown| ICON + WITHIN + width(&part.words, app.font_ui);
        let more = |calls: usize| strings.t_with("{{count}} more", &[("count", Arg::Int(calls as i64))]);
        let all: usize = kinds.iter().map(|part| part.calls).sum();
        let column = self.transcript.read_with(cx, |transcript, _| transcript.laid_out.get().map(|(width, _)| width.as_f32())).ok().flatten();
        let column = column.unwrap_or_else(|| conversation_width::column(cx).as_f32()) - 2. * TEXT_INSET;
        let held = ends.iter().map(|part| beside(part) + BETWEEN).sum::<f32>() + took.as_ref().map_or(0., |took| width(took, app.font_meta) + AT_END);
        let room = column - RIGHT - ICON - BETWEEN - held;
        let widths: Vec<f32> = kinds.iter().map(beside).collect();
        let stands = fit(&widths, width(&more(all), app.font_ui), room);
        let rest: usize = kinds[stands..].iter().map(|part| part.calls).sum();
        let rest = (rest > 0).then(|| match stands {
            0 => strings.t_with("{{count}} calls", &[("count", Arg::Int(rest as i64))]),
            _ => more(rest),
        });

        let (first, transcript) = (self.row.id().to_owned(), self.transcript.clone());
        let line =
            h_flex().id("steps").ml(px(-BEYOND)).h(px(HEIGHT)).gap(px(BETWEEN)).pl(px(BEYOND - 1.)).pr(px(RIGHT - 1.)).rounded(app.radius_lg).overflow_hidden();
        let line = reachable(line, app).role(Role::Button).aria_label(label).aria_expanded(*open).cursor_pointer();
        let mut line = line.hover(|style| style.bg(app.hover)).text_size(app.font_ui).line_height(app.line_ui).text_color(app.text_muted);
        line.style().text.font_features = Some(fonts::figures());
        Some(
            line.children(kinds.into_iter().take(stands).map(Shown::draw))
                .children(rest.map(|rest| div().flex_none().whitespace_nowrap().child(rest)))
                .children(ends.into_iter().map(Shown::draw))
                .child(div().flex_1())
                .child(
                    h_flex()
                        .flex_none()
                        .gap(px(AT_END))
                        .children(took.map(|took| div().flex_none().text_size(app.font_meta).child(took)))
                        .child(fold_mark(*open, app)),
                )
                // Not by way of this row: it changes, too.
                .on_click(move |_, _, cx| {
                    let _ = transcript.update(cx, |transcript, cx| transcript.turn_steps(&first, cx));
                }),
        )
    }

    fn shown(kind: &Kind, strings: &coy_i18n::Strings, app: &AppTheme) -> Shown {
        Shown { icon: work_icon(&kind.deed), ink: app.icon_muted, words: tool_words::kind(strings, kind), calls: kind.calls }
    }
}

#[cfg(test)]
mod tests {
    use super::{BETWEEN, fit};

    #[test]
    fn whole_parts_give_way_from_the_end() {
        let widths = [100., 60., 80.];
        let all = 240. + 2. * BETWEEN;
        assert_eq!((fit(&widths, 50., all), fit(&widths, 50., all - 1.)), (3, 2), "the last goes when it does not fit whole");
        // The words for the others need their room, too.
        let two = 100. + 60. + 50. + 2. * BETWEEN;
        assert_eq!((fit(&widths, 50., two), fit(&widths, 50., two - 1.)), (2, 1));
        assert_eq!((fit(&widths, 50., 120.), fit(&[], 50., 0.)), (0, 0));
    }
}
