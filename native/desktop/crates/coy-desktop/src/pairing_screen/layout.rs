//! Where everything of a card stands, as plain numbers from the size of the monitor, its scale, the person's text and how large
//! each text comes out. The card is one size on all steps: nothing jumps when the step changes, and the way out stays where it was.
//! The text scrolls where the screen is too small for it. The code, the digits and the buttons never do.

use super::conversation::{DIGITS, Press};
use super::pages::{Action, ESC, Figure, Page};
use crate::theme::AppTheme;

/// The side of the field with the code. 240 is the least a camera reads with ease.
const FIGURE: f32 = 320.;
const LEAST_FIGURE: f32 = 240.;
/// Between the text and the figure.
const GAP: f32 = 40.;
/// What the text takes beside the figure, at 100 % of its size, and what it may take where that keeps a title on one line.
const TEXT: f32 = 400.;
const WIDEST_TEXT: f32 = 480.;
const LEAST_TEXT: f32 = 300.;

/// A monitor in logical pixels, and its scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    pub width: f32,
    pub height: f32,
    pub scale: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    pub fn right(&self) -> f32 {
        self.x + self.width
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.height
    }
}

/// How a text is set.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Style {
    Name,
    Title,
    Lead,
    Step,
    Note,
    PhoneName,
    PhoneModel,
    Button,
    Key,
}

/// The size and the line of each [`Style`], from the desktop's own with the person's text size in them.
#[derive(Clone, Copy, Debug)]
pub struct Sizes {
    ui: (f32, f32),
    body: (f32, f32),
    title: (f32, f32),
    meta: (f32, f32),
    micro: f32,
    /// The person's text size, 1 at 100 %.
    pub text: f32,
}

impl Sizes {
    pub fn of(app: &AppTheme) -> Sizes {
        let pair = |size: gpui_kit::Pixels, line: gpui_kit::Pixels| (f32::from(size), f32::from(line));
        let (title, title_line) = pair(app.font_page_title, app.line_page_title);
        Sizes {
            ui: pair(app.font_ui, app.line_ui),
            body: pair(app.font_body, app.line_body),
            title: (title * 1.2, title_line * 1.2),
            meta: pair(app.font_meta, app.line_ui),
            micro: f32::from(app.font_micro),
            text: f32::from(app.font_ui) / 14.,
        }
    }

    /// The sizes for a monitor of `height`: a large text gives way where the screen is so low that the card would have room for
    /// nothing else.
    pub fn on(self, height: f32) -> Sizes {
        let share = (height / 200. / self.text).min(1.);
        let pair = |(size, line): (f32, f32)| (size * share, line * share);
        Sizes { ui: pair(self.ui), body: pair(self.body), title: pair(self.title), meta: pair(self.meta), micro: self.micro * share, text: self.text * share }
    }

    /// The size of a text and the height of its line.
    pub fn of_style(&self, style: Style) -> (f32, f32) {
        match style {
            Style::Name | Style::Button => self.ui,
            Style::Title => self.title,
            Style::Lead | Style::Step | Style::PhoneName => self.body,
            Style::Note | Style::PhoneModel => self.meta,
            Style::Key => (self.micro, self.ui.1),
        }
    }

    pub fn badge(&self) -> f32 {
        self.body.1
    }
}

/// How large a text comes out: its width and its height, wrapped at a width when one is given.
pub type Measure<'a> = dyn Fn(&str, Style, Option<f32>) -> (f32, f32) + 'a;

/// A part of the text column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Title,
    Lead,
    Phone,
    /// The number before a step, and the step.
    Badge(usize),
    Step(usize),
    NoteIcon,
    Note,
}

/// Rectangles of the window, but those of `parts`, which stand in the text column and scroll with it.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub card: Rect,
    pub pad: f32,
    /// None where the screen is too low for it.
    pub name: Option<Rect>,
    /// What is seen of the text column, and how high its text is.
    pub text: Rect,
    pub text_height: f32,
    pub parts: Vec<(Part, Rect)>,
    pub figure: Rect,
    /// What lies on a code that ran out, where the code is large enough for it. Otherwise the button is the last of `actions`.
    pub renew: Option<Renew>,
    pub entry: Option<Entry>,
    /// The plate the buttons stand on.
    pub footer: Rect,
    pub way_out: Rect,
    /// The page's own, in its order.
    pub actions: Vec<Rect>,
}

impl Layout {
    pub fn scrolls(&self) -> bool {
        self.text_height > self.text.height + 0.5
    }
}

/// What lies on a code that ran out.
#[derive(Clone, Debug, PartialEq)]
pub struct Renew {
    pub line: Rect,
    pub button: Rect,
}

/// Where the six digits are typed: a field for each, and under them the keys for whoever has no keyboard. The keys go where the figure
/// is too small for them.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub size: f32,
    pub fields: [Rect; DIGITS],
    pub keys: Vec<(Press, Rect)>,
}

struct Setter<'a> {
    sizes: &'a Sizes,
    measure: &'a Measure<'a>,
}

impl Setter<'_> {
    fn button_height(&self) -> f32 {
        (self.sizes.ui.1 + 16.).max(36.)
    }

    fn button_width(&self, label: &str) -> f32 {
        ((self.measure)(label, Style::Button, None).0 + 2. * 18.).max(96.).ceil()
    }

    /// The way out has the name of its key in it.
    fn way_out_width(&self, label: &str) -> f32 {
        (self.button_width(label) + (self.measure)(ESC, Style::Key, None).0 + 2. * 6. + 10.).ceil()
    }

    /// The text column of a page at `width`, from its top: the parts and the height of all.
    fn text(&self, page: &Page, width: f32) -> (Vec<(Part, Rect)>, f32) {
        let sizes = self.sizes;
        let mut parts = Vec::new();
        let mut y = 0.;
        // A pixel narrower than it is drawn: a rounding must not break a line that was measured whole.
        let height = |text: &str, style, width: f32| (self.measure)(text, style, Some(width - 1.)).1.ceil();
        let title = height(&page.title, Style::Title, width);
        parts.push((Part::Title, Rect { x: 0., y, width, height: title }));
        y += title;
        if let Some(lead) = &page.lead {
            y += 10.;
            let tall = height(lead, Style::Lead, width);
            parts.push((Part::Lead, Rect { x: 0., y, width, height: tall }));
            y += tall;
        }
        if page.phone.is_some() {
            y += 20.;
            let tall = (sizes.body.1 + sizes.meta.1 + 2. * 12.).ceil();
            parts.push((Part::Phone, Rect { x: 0., y, width, height: tall }));
            y += tall;
        }
        let badge = sizes.badge().ceil();
        for (at, step) in page.steps.iter().enumerate() {
            y += if at == 0 { 22. } else { 12. };
            let left = badge + 12.;
            let tall = height(step, Style::Step, width - left).max(badge);
            parts.push((Part::Badge(at), Rect { x: 0., y, width: badge, height: badge }));
            parts.push((Part::Step(at), Rect { x: left, y, width: width - left, height: tall }));
            y += tall;
        }
        if let Some(note) = &page.note {
            y += 22.;
            // The icon stands in the middle of the space of the numbers, on the first line.
            let left = badge + 12.;
            let icon = (sizes.meta.0 * 1.25).round();
            let tall = height(note, Style::Note, width - left);
            parts.push((Part::NoteIcon, Rect { x: (badge - icon) / 2., y: y + (sizes.meta.1 - icon) / 2., width: icon, height: icon }));
            parts.push((Part::Note, Rect { x: left, y, width: width - left, height: tall }));
            y += tall;
        }
        (parts, y)
    }

    /// The rows of buttons in `width`: the way out at the left of the last one, the others at the right, above it where they do
    /// not fit beside it.
    fn buttons(&self, actions: &[&Action], way_out: f32, width: f32) -> (usize, Vec<Rect>) {
        let height = self.button_height();
        // The answers of one question are of one width: neither is the easier one to press.
        let labels = actions.iter().flat_map(|action| [Some(&action.label), action.meanwhile.as_ref()]).flatten();
        let own = labels.map(|label| self.button_width(label)).fold(0., f32::max);
        let count = actions.len();
        let all = (own + 8.) * count as f32 - 8.;
        let side_by_side = |y: f32| (0..count).map(|at| Rect { x: width - all + (own + 8.) * at as f32, y, width: own, height }).collect();
        if count == 0 || way_out + 24. + all <= width {
            (1, side_by_side(0.))
        } else if all <= width {
            (2, side_by_side(-(height + 8.)))
        } else {
            // One above the other, the one that leads on nearest to where it always is.
            (count + 1, (0..count).map(|at| Rect { x: 0., y: -((height + 8.) * (count - at) as f32), width, height }).collect())
        }
    }
}

/// The card itself, before anything stands on it: large enough for each of the pages, and the same for all of them.
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    scale: f32,
    /// In logical pixels of the monitor.
    left: f32,
    top: f32,
    width: f32,
    height: f32,
    pad: f32,
    /// The line with the name, which a low screen has none of, and the space down to the text.
    name: f32,
    head: f32,
    /// Whether the figure stands beside the text, else below it.
    beside: bool,
    gap: f32,
    text_width: f32,
    figure: f32,
    /// The height of what is between the head and the foot.
    body: f32,
    foot: f32,
    /// The space around the buttons.
    around: f32,
    button: f32,
    way_out: f32,
}

impl Frame {
    pub fn new(area: Area, sizes: &Sizes, pages: &[Page], measure: &Measure<'_>) -> Frame {
        let set = Setter { sizes, measure };
        // Of a small screen the card takes more, and of one that is hardly larger than a window's title nearly all.
        let small = area.height < 620. || area.width < 620.;
        let tiny = area.height < 420.;
        let of = |usual: f32, on_small: f32, on_tiny: f32| {
            if tiny {
                on_tiny
            } else if small {
                on_small
            } else {
                usual
            }
        };
        let (margin, pad, around, gap) = (of(32., 12., 4.), of(32., 20., 12.), of(16., 12., 8.), of(GAP, 24., 16.));
        let inner = area.width - 2. * margin - 2. * pad;

        // The name goes first where the screen is low: the text says it as well.
        let name = if tiny { 0. } else { sizes.ui.1.ceil() };
        let head = pad + if name > 0. { name + of(20., 12., 0.) } else { 0. };
        let way_out = pages.iter().map(|page| set.way_out_width(&page.way_out)).fold(0., f32::max).min(inner);
        let button = set.button_height();
        let foot = |width: f32| {
            // A button that has no room on the code stands here too, which takes no more than it does on an end that offers it.
            let rows = pages.iter().map(|page| set.buttons(&page.actions.iter().collect::<Vec<_>>(), way_out, width).0).max().unwrap_or(1) as f32;
            rows * button + (rows - 1.) * 8. + 2. * around
        };
        let most = |foot: f32| area.height - 2. * margin - head - pad - foot;
        // A pixel more than the text: a rounding must not make it one that scrolls.
        let need = |width: f32| pages.iter().map(|page| set.text(page, width).1).fold(0., f32::max) + 1.;

        let titles = pages.iter().map(|page| measure(&page.title, Style::Title, None).0 + 2.).filter(|width| *width <= WIDEST_TEXT * sizes.text);
        let ideal = titles.fold(TEXT * sizes.text, f32::max).ceil();

        // Beside each other where there is room for both, and on a screen that is wider than high in any case.
        let beside = inner >= FIGURE + GAP + LEAST_TEXT * sizes.text || (area.width > area.height && inner >= LEAST_TEXT);
        // The column is as wide as it was measured, to the physical pixel.
        let whole = |width: f32| (width * area.scale).floor() / area.scale;
        let (text_width, figure, body, foot) = if beside {
            let widest = |figure: f32| inner - gap - figure;
            // A narrow screen gives the text its share first, a low one the code what is left.
            let mut figure = widest(LEAST_TEXT * sizes.text).clamp(LEAST_FIGURE.min(inner / 2.), FIGURE);
            let mut width = whole(widest(figure).min(ideal));
            loop {
                let foot = foot(width + gap + figure);
                let most = most(foot);
                figure = figure.min(most);
                let need = need(width);
                // Text that is too high for the screen takes more of its width before it scrolls.
                if need <= most || width + 1. >= widest(figure) {
                    break (width, figure, need.max(figure).min(most), foot);
                }
                width = whole((width + 40.).min(widest(figure)));
            }
        } else {
            let width = whole(inner.min(ideal));
            let foot = foot(width);
            let (most, text) = (most(foot), need(width));
            let least_text = (sizes.title.1 + 3. * sizes.body.1).min(text);
            let figure = FIGURE.min(width).min((most - gap - text).max(LEAST_FIGURE)).min((most - gap - least_text).max(0.));
            (width, figure, (text + gap + figure).min(most), foot)
        };
        let width = if beside { text_width + gap + figure } else { text_width } + 2. * pad;
        let height = head + body + pad + foot;
        let snap = |value: f32| (value * area.scale).round() / area.scale;
        let (left, top) = (snap((area.width - width) / 2.), snap((area.height - height) / 2.));
        Frame { scale: area.scale, left, top, width, height, pad, name, head, beside, gap, text_width, figure, body, foot, around, button, way_out }
    }

    /// `rect` with its edges on whole physical pixels, or each of them is a little soft.
    fn square(&self, rect: Rect) -> Rect {
        let snap = |value: f32| (value * self.scale).round() / self.scale;
        let (x, y) = (snap(rect.x), snap(rect.y));
        Rect { x, y, width: snap(rect.x + rect.width) - x, height: snap(rect.y + rect.height) - y }
    }

    /// The same for one that is counted from the corner of the card.
    fn on_card(&self, x: f32, y: f32, width: f32, height: f32) -> Rect {
        self.square(Rect { x: self.left + x, y: self.top + y, width, height })
    }

    /// Puts a page on the card.
    pub fn lay_out(&self, page: &Page, sizes: &Sizes, measure: &Measure<'_>) -> Layout {
        let set = Setter { sizes, measure };
        let Frame { width, height, pad, head, body, gap, text_width, .. } = *self;
        let inner = width - 2. * pad;
        let card = self.on_card(0., 0., width, height);

        let (mut parts, mut text_height) = set.text(page, text_width);
        // The quiet line ends where the figure does, on every page at the same place.
        let down = body - 1. - text_height;
        if self.beside && page.note.is_some() && down > 0. {
            for (part, rect) in &mut parts {
                rect.y += if matches!(part, Part::Note | Part::NoteIcon) { down } else { 0. };
            }
            text_height += down;
        }
        let side = self.figure;
        let (text_room, x, y) = if self.beside {
            (body, pad + text_width + gap, head + (body - side) / 2.)
        } else {
            (body - gap - side, pad + (text_width - side) / 2., head + body - side)
        };
        let spot = self.on_card(x, y, side, side);
        // Square to the pixel.
        let figure = Rect { width: spot.width.min(spot.height), height: spot.width.min(spot.height), ..spot };

        let renew = renew(&set, page, figure);
        let mut actions: Vec<&Action> = page.actions.iter().collect();
        if let (None, Figure::Code { renew: Some((_, action)) }) = (&renew, &page.figure) {
            actions.push(action);
        }
        let last_row = height - self.around - self.button;
        let (_, actions) = set.buttons(&actions, self.way_out, inner);
        let footer = self.on_card(0., height - self.foot, width, self.foot);
        Layout {
            card,
            pad,
            name: (self.name > 0.).then(|| self.on_card(pad, pad, inner, self.name)),
            text: self.on_card(pad, head, text_width, text_room),
            text_height,
            parts: parts.into_iter().map(|(part, rect)| (part, self.square(rect))).collect(),
            renew: renew.map(|renew| Renew { line: self.square(renew.line), button: self.square(renew.button) }),
            entry: (page.figure == Figure::Digits).then(|| entry(figure, |rect| self.square(rect))),
            figure,
            footer: Rect { height: card.bottom() - footer.y, ..footer },
            way_out: self.on_card(pad, last_row, self.way_out, self.button),
            actions: actions.into_iter().map(|rect| self.on_card(pad + rect.x, last_row + rect.y, rect.width, rect.height)).collect(),
        }
    }
}

/// The line and the button on a code that ran out, in the middle of it. `None` where they would not fit.
fn renew(set: &Setter<'_>, page: &Page, figure: Rect) -> Option<Renew> {
    let Figure::Code { renew: Some((line, action)) } = &page.figure else { return None };
    let wide = figure.width - 2. * 16.;
    let (own, tall) = (set.measure)(line, Style::Note, Some(wide));
    let (width, height) = (set.button_width(&action.label), set.button_height());
    let all = tall + 12. + height;
    if width > wide || all > figure.height - 2. * 16. {
        return None;
    }
    let y = figure.y + (figure.height - all) / 2.;
    // A little wider than the text, so that a rounding does not break its line.
    let own = (own.ceil() + 2.).min(wide);
    Some(Renew {
        line: Rect { x: figure.x + (figure.width - own) / 2., y, width: own, height: tall },
        button: Rect { x: figure.x + (figure.width - width) / 2., y: y + tall + 12., width, height },
    })
}

fn entry(figure: Rect, square: impl Fn(Rect) -> Rect) -> Entry {
    let (edge, gap) = ((figure.width / 16.).min(20.), (figure.width / 50.).min(6.));
    let width = figure.width - 2. * edge;
    // The two groups of three stand a little apart, as one reads them out. Where that makes them tiny, one stands below the other.
    let middle = 2. * gap;
    let abreast = (width - 5. * gap - middle) / DIGITS as f32;
    let rows = if abreast < 24. { 2 } else { 1 };
    let field = if rows == 2 { (width - 2. * gap) / 3. } else { abreast }.max(0.);
    let tall = (field * 1.25).min((figure.height - 2. * edge - (rows - 1) as f32 * gap) / rows as f32).max(0.);
    let all = rows as f32 * tall + (rows - 1) as f32 * gap;
    let key = (figure.height - all - 3. * edge - 3. * gap) / 4.;
    let has_keys = key >= 28.;
    let top = if has_keys { figure.y + edge } else { figure.y + (figure.height - all) / 2. };
    let fields = std::array::from_fn(|at| {
        let (group, place) = (at / 3, at % 3);
        let (row, column) = if rows == 2 { (group, place) } else { (0, at) };
        let x = figure.x + edge + column as f32 * (field + gap) + if rows == 1 { group as f32 * middle } else { 0. };
        square(Rect { x, y: top + row as f32 * (tall + gap), width: field, height: tall })
    });
    let wide = (width - 2. * gap) / 3.;
    let on = |row: usize, column: usize| {
        let (x, y) = (figure.x + edge + column as f32 * (wide + gap), top + all + edge + row as f32 * (key + gap));
        square(Rect { x, y, width: wide, height: key })
    };
    let digits = (1..=9u8).map(|digit| (Press::Digit(digit), on(usize::from(digit - 1) / 3, usize::from(digit - 1) % 3)));
    let keys = digits.chain([(Press::Digit(0), on(3, 1)), (Press::Erase, on(3, 2))]);
    Entry { size: field.min(tall) * 0.66, fields, keys: if has_keys { keys.collect() } else { Vec::new() } }
}
