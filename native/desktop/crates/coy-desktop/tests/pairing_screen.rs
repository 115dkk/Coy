//! The pairing screen's card on every monitor, at every scale and text size and in every language, measured with the system's own
//! text engine: nothing overlaps, nothing is cut, the way out is always there and always in the same place, the code is legible.

#![allow(clippy::unwrap_used, reason = "a test stops with a panic")]

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use coy_desktop::fonts::{self, Fonts};
use coy_desktop::pairing_screen::code::Code;
use coy_desktop::pairing_screen::conversation::{Phone, Reason, Step};
use coy_desktop::pairing_screen::draw::measure;
use coy_desktop::pairing_screen::layout::{Area, Frame, Layout, Measure, Part, Rect, Sizes, Style};
use coy_desktop::pairing_screen::pages::{ESC, Figure, Page};
use coy_desktop::prefs::Prefs;
use coy_desktop::theme::{self, AppTheme};
use coy_i18n::{Locale, Strings};
use gpui_kit::{App, Application, Platform, WindowTextSystem, platform};

/// Monitors in physical pixels.
const MONITORS: [(u32, u32); 7] = [(1280, 720), (1366, 768), (1920, 1080), (2560, 1440), (3440, 1440), (3840, 2160), (1080, 1920)];
const SCALES: [f32; 7] = [1., 1.25, 1.5, 1.75, 2., 2.5, 3.];

fn steps() -> Vec<Step> {
    let phone = || Phone { name: "민지의 아주 오래 써 온 Galaxy Z Fold7 회사 업무용 두 번째 휴대폰".into(), model: "SM-F966N".into() };
    let code = |expired| Step::Code { invitation: "coy-pair:1:abc".into(), expired };
    let ends = [Reason::Different, Reason::Expired, Reason::Left, Reason::Failed].map(Step::Ended);
    let cable = |code| Step::Cable { code };
    let digits = |again| Step::Digits { phone: phone(), again };
    let first = [Step::Intro, code(false), code(true), cable(false), cable(true), digits(false), digits(true), Step::Paired(phone())];
    first.into_iter().chain(ends).collect()
}

/// As long as an invitation gets: eight addresses of IPv6.
fn longest_code() -> Code {
    Code::of(&format!("coy-pair:1:{}", "Zk3_x-9Qa0".repeat(25))).unwrap()
}

fn overlap(a: &Rect, b: &Rect) -> bool {
    let shared = |a: f32, a_end: f32, b: f32, b_end: f32| a_end.min(b_end) - a.max(b) > 0.01;
    shared(a.x, a.right(), b.x, b.right()) && shared(a.y, a.bottom(), b.y, b.bottom())
}

fn inside(a: &Rect, b: &Rect) -> bool {
    a.x >= b.x - 0.01 && a.y >= b.y - 0.01 && a.right() <= b.right() + 0.01 && a.bottom() <= b.bottom() + 0.01
}

/// Text that is measured once, however many monitors show it.
type Measured = RefCell<HashMap<(String, Style, Option<u32>, u32), (f32, f32)>>;

struct Case<'a> {
    area: Area,
    sizes: &'a Sizes,
    page: &'a Page,
    layout: &'a Layout,
    measure: &'a Measure<'a>,
}

impl Case<'_> {
    /// What is wrong with it, in words.
    fn faults(&self, code: &Code) -> Vec<String> {
        let mut faults = Vec::new();
        let mut hold = |good: bool, what: &str| {
            if !good {
                faults.push(what.to_owned());
            }
        };
        let Layout { card, name, text, text_height, parts, figure, renew, entry, footer, way_out, actions, .. } = self.layout;
        let screen = Rect { x: 0., y: 0., width: self.area.width, height: self.area.height };
        // A monitor of 1280 × 720 logical pixels or more, either way up.
        let ample = self.area.width.max(self.area.height) >= 1280. && self.area.width.min(self.area.height) >= 720.;

        hold(inside(card, &screen), "the card leaves the screen");
        let blocks: Vec<&Rect> = name.iter().chain([text, figure, footer]).collect();
        for (at, block) in blocks.iter().enumerate() {
            hold(inside(block, card) && block.width > 0. && block.height > 0., &format!("block {at} is not on the card: {block:?}, {card:?}"));
            hold(!blocks[..at].iter().any(|other| overlap(block, other)), &format!("block {at} lies on another"));
        }
        let buttons: Vec<&Rect> = [way_out].into_iter().chain(actions).collect();
        for (at, button) in buttons.iter().enumerate() {
            hold(inside(button, footer), &format!("button {at} is not at the foot"));
            hold(!buttons[..at].iter().any(|other| overlap(button, other)), &format!("button {at} lies on another"));
            hold(button.height >= 24., "a button too low to press");
        }
        let on_foot = if let (Figure::Code { renew: Some((_, action)) }, None) = (&self.page.figure, renew) { Some(action) } else { None };
        let offered: Vec<_> = self.page.actions.iter().chain(on_foot).collect();
        hold(actions.len() == offered.len(), "a button is missing");
        hold(!ample || on_foot.is_none(), "the button for a new code is not on the code");
        let label = |text: &str| (self.measure)(text, Style::Button, None).0;
        let key = (self.measure)(ESC, Style::Key, None).0;
        hold(label(&self.page.way_out) + key + 24. <= way_out.width, "the way out is cut");
        for (action, rect) in offered.into_iter().zip(actions) {
            for says in [Some(&action.label), action.meanwhile.as_ref()].into_iter().flatten() {
                hold(label(says) + 4. <= rect.width, &format!("{says:?} is cut"));
            }
        }

        let mut foot = 0.0_f32;
        for (at, (part, rect)) in parts.iter().enumerate() {
            hold(rect.x >= 0. && rect.right() <= text.width + 0.01, &format!("{part:?} is wider than the column"));
            hold(!parts[..at].iter().any(|(_, other)| overlap(rect, other)), &format!("{part:?} lies on another"));
            foot = foot.max(rect.bottom());
            let words = match part {
                Part::Title => Some((&self.page.title, Style::Title)),
                Part::Lead => self.page.lead.as_ref().map(|lead| (lead, Style::Lead)),
                Part::Step(step) => Some((&self.page.steps[*step], Style::Step)),
                Part::Note => self.page.note.as_ref().map(|note| (note, Style::Note)),
                Part::Phone | Part::Badge(_) | Part::NoteIcon => None,
            };
            if let Some((words, style)) = words {
                let (width, height) = (self.measure)(words, style, Some(rect.width));
                hold(height <= rect.height + 1. / self.area.scale && width <= rect.width + 0.01, &format!("{part:?} is cut"));
            }
        }
        hold(foot <= text_height + 1., "text below its own end");
        hold(!ample || !self.layout.scrolls(), "text that must be scrolled on a monitor of ordinary size");
        // Where it does scroll, two lines are seen at once.
        hold(text.height >= 2. * self.sizes.of_style(Style::Lead).1 || !self.layout.scrolls(), "a slit of text");

        let field = figure.width.min(figure.height);
        hold(!ample || field >= 240., "a small code");
        if let Figure::Code { .. } = self.page.figure {
            let side = (field * self.area.scale).round() as u32;
            let place = code.place(0, 0, side);
            let whole = place.module * code.units() as u32;
            hold(whole <= side, "the code is larger than its field");
            hold(!ample || whole as f32 / self.area.scale >= 240., "a small code");
        }
        let typed: Vec<&Rect> = entry.iter().flat_map(|entry| entry.fields.iter().chain(entry.keys.iter().map(|(_, rect)| rect))).collect();
        for rect in renew.iter().flat_map(|renew| [&renew.line, &renew.button]).chain(typed.iter().copied()) {
            hold(inside(rect, figure), "something reaches out of the figure");
        }
        if let (Some(renew), Figure::Code { renew: Some((line, action)) }) = (renew, &self.page.figure) {
            hold(!overlap(&renew.line, &renew.button), "the line lies on the button");
            hold(label(&action.label) + 4. <= renew.button.width, "the button for a new code is cut");
            hold((self.measure)(line, Style::Note, Some(renew.line.width)).1 <= renew.line.height + 1. / self.area.scale, "the line over the button is cut");
        }
        hold(entry.is_some() == (self.page.figure == Figure::Digits), "digits");
        if let Some(entry) = entry {
            for (at, rect) in typed.iter().enumerate() {
                hold(!typed[..at].iter().any(|other| overlap(rect, other)), &format!("field or key {at} lies on another"));
            }
            hold(entry.size >= 10. && (!ample || entry.size >= 20.), "digits too small to read");
            hold(entry.keys.iter().all(|(_, key)| key.width >= 24. && key.height >= 24.), "a key too small to press");
            hold(entry.keys.len() == if ample { 11 } else { entry.keys.len().min(11) }, "no keypad on a monitor of ordinary size");
        }
        for rect in blocks.into_iter().chain(buttons).chain(typed) {
            let whole = |value: f32| ((value * self.area.scale).round() - value * self.area.scale).abs() < 0.02;
            hold(whole(rect.x) && whole(rect.y) && whole(rect.width) && whole(rect.height), "an edge between two pixels");
        }
        faults
    }
}

fn every_card_is_whole(cx: &mut App) {
    let code = longest_code();
    let text_system = Rc::new(WindowTextSystem::new(cx.text_system().clone()));
    let mut faults: Vec<String> = Vec::new();
    let mut cards = 0;
    // Every third size and the largest. With all fourteen it takes 40 s and finds no more.
    for text in fonts::SIZES.step_by(3 * usize::from(fonts::SIZE_STEP)).chain([*fonts::SIZES.end()]) {
        fonts::change(cx, |fonts| fonts.size = text);
        let (chosen, fonts) = (Sizes::of(AppTheme::global(cx)), Fonts::global(cx).clone());
        for locale in Locale::ALL {
            let strings = Strings::new(locale);
            let known: Measured = RefCell::default();
            let all = Page::all(&strings);
            let pages: Vec<Page> = steps().iter().map(|step| Page::of(step, &strings)).collect();
            for (width, height) in MONITORS {
                for scale in SCALES {
                    let area = Area { width: width as f32 / scale, height: height as f32 / scale, scale };
                    let sizes = chosen.on(area.height);
                    let own = measure(&text_system, &fonts, &sizes);
                    let measured = |text: &str, style: Style, width: Option<f32>| {
                        let key = (text.to_owned(), style, width.map(f32::to_bits), sizes.text.to_bits());
                        if let Some(found) = known.borrow().get(&key) {
                            return *found;
                        }
                        let found = own(text, style, width);
                        known.borrow_mut().insert(key, found);
                        found
                    };
                    let frame = Frame::new(area, &sizes, &all, &measured);
                    let layouts: Vec<Layout> = pages.iter().map(|page| frame.lay_out(page, &sizes, &measured)).collect();
                    for (page, layout) in pages.iter().zip(&layouts) {
                        cards += 1;
                        let case = Case { area, sizes: &sizes, page, layout, measure: &measured };
                        let mut found = case.faults(&code);
                        if (layout.card, layout.way_out, layout.figure) != (layouts[0].card, layouts[0].way_out, layouts[0].figure) {
                            found.push("something moves from one step to the next".to_owned());
                        }
                        faults.extend(
                            found.into_iter().map(|fault| format!("{width}×{height} at {scale}, text {text} %, {locale:?}, “{}”: {fault}", page.title)),
                        );
                    }
                }
            }
        }
    }
    assert_eq!(cards, 6 * 12 * 7 * 7 * 12);
    let count = faults.len();
    faults.truncate(40);
    assert!(faults.is_empty(), "{count} faults, the first of them:\n{}", faults.join("\n"));
}

/// The platform with the system's text engine. On Windows a platform without windows has a stand-in; no window is opened here.
fn with_text() -> Rc<dyn Platform> {
    platform::current_platform(!cfg!(windows))
}

#[test]
fn every_card_on_every_monitor() {
    Application::with_platform(with_text()).run(|cx| {
        gpui_kit::init(cx);
        cx.set_global(Prefs::for_this_run(Default::default()));
        fonts::install(cx);
        theme::apply(coy_theme::Mode::Dark, cx);
        every_card_is_whole(cx);
        cx.spawn(async |cx| cx.update(|cx| cx.quit())).detach();
    });
}

/// Reads the code off pictures of the real screen, as the graphics card has drawn it:
/// `PAIRING_PICTURES=100.png:200.png cargo test -p coy-desktop --test pairing_screen -- --ignored --nocapture`.
#[ignore = "needs pictures of the screen"]
#[test]
fn the_code_in_a_picture_of_the_screen_is_read() {
    let pictures = std::env::var_os("PAIRING_PICTURES").expect("PAIRING_PICTURES names pictures of the code");
    for path in std::env::split_paths(&pictures) {
        let picture = image::open(&path).unwrap().to_luma8();
        let (width, height) = picture.dimensions();
        let at = |x: usize, y: usize| picture.get_pixel(x as u32, y as u32).0[0];
        let read: Vec<String> = rqrr::PreparedImage::prepare_from_greyscale(width as usize, height as usize, at)
            .detect_grids()
            .iter()
            .filter_map(|grid| grid.decode().ok())
            .map(|(_, text)| text)
            .collect();
        println!("{}: {read:?}", path.display());
        assert!(read.len() == 1 && read[0].starts_with("coy-pair:1:"), "{}: {read:?}", path.display());
    }
}
