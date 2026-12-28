//! The size of a page: the steps that Ctrl with plus and minus go, the size at which a page fits into its tab, and the size that each site has in this
//! tab. The page lays itself out for it (`ToEngine::Zoom`), so its letters are sharp at every size.

use std::collections::HashMap;

use coy_page_link::{Extent, ToEngine};
use gpui_kit::component::{Icon, h_flex};
use gpui_kit::*;
use url::Url;

use super::{PageDocument, says};
use crate::strings::t;
use crate::theme::AppTheme;
use crate::workbench::side::{band_button, reachable};

/// In percent.
pub const USUAL: u16 = 100;
/// The sizes that a person steps through, as other browsers have them. The engine takes no smaller and no larger ones.
const SIZES: [u16; 17] = [25, 33, 50, 67, 75, 80, 90, USUAL, 110, 125, 150, 175, 200, 250, 300, 400, 500];
/// Nobody reads a page that is smaller than this. One that would have to be is still wider than its tab.
const SMALLEST_FIT: u16 = 50;
/// How often a page is made to fit for one press of the button. One that sees more room may take more: a site has another layout for a wide window.
const TRIES: u8 = 3;

/// The next size.
pub fn step(from: u16, larger: bool) -> u16 {
    let next = if larger { SIZES.into_iter().find(|size| *size > from) } else { SIZES.into_iter().rev().find(|size| *size < from) };
    next.unwrap_or(from)
}

/// The size at which the page is as wide as its tab. `None` when it is no wider, and when it cannot be made to fit any better.
pub fn that_fits(extent: &Extent) -> Option<u16> {
    let Extent { width, view_width, percent, .. } = *extent;
    if !width.is_finite() || view_width < 1. || width - view_width <= 1. {
        return None;
    }
    // A little too small fits, a little too large does not. What is a whole percent is not to become the one below it by the way it is reckoned.
    let fits = (f32::from(percent) * view_width / width + 0.01) as u16;
    Some(fits.max(SMALLEST_FIT)).filter(|size| *size < percent)
}

/// Makes a page fit that lays itself out anew for the room it gets.
#[derive(Debug, Default)]
pub struct Fitting(u8);

impl Fitting {
    /// The person wants it. Answers the size to begin with.
    pub fn begin(&mut self, extent: &Extent) -> Option<u16> {
        self.0 = TRIES;
        self.next(extent, extent.percent)
    }

    /// The page tells how large it is. Answers another size if it does not fit yet at the one that it was given.
    pub fn next(&mut self, extent: &Extent, given: u16) -> Option<u16> {
        if self.0 == 0 || extent.percent != given {
            return None;
        }
        let size = that_fits(extent);
        self.0 = if size.is_some() { self.0 - 1 } else { 0 };
        size
    }

    pub fn give_up(&mut self) {
        self.0 = 0;
    }
}

/// The sizes of the sites that are not shown at the usual one.
#[derive(Debug, Default)]
pub struct Sizes(HashMap<String, u16>);

/// Whose page an address is of. Two servers of this computer are two sites.
fn site(url: &Url) -> Option<String> {
    let host = url.host_str()?;
    Some(url.port().map_or_else(|| host.to_owned(), |port| format!("{host}:{port}")))
}

impl Sizes {
    pub fn of(&self, url: Option<&Url>) -> u16 {
        url.and_then(site).and_then(|site| self.0.get(&site).copied()).unwrap_or(USUAL)
    }

    pub fn set(&mut self, url: &Url, percent: u16) {
        let Some(site) = site(url) else { return };
        if percent == USUAL {
            self.0.remove(&site);
        } else {
            self.0.insert(site, percent);
        }
    }
}

/// The turns of a wheel with Ctrl held. A mouse sends some lines for each notch, as many as the person has set, and that is one step. A touchpad and a
/// wheel without notches send parts of a line, which add up.
#[derive(Debug, Default)]
pub struct Turns(f32);

impl Turns {
    /// Whether that makes a step, and whether it is to a larger size.
    pub fn turn(&mut self, delta: ScrollDelta) -> Option<bool> {
        let lines = match delta {
            ScrollDelta::Lines(lines) => lines.y,
            ScrollDelta::Pixels(pixels) => pixels.y / px(40.),
        };
        if lines == 0. || !lines.is_finite() {
            return None;
        }
        self.0 = if self.0 * lines < 0. { lines } else { self.0 + lines };
        (self.0.abs() >= 1.).then(|| std::mem::take(&mut self.0) > 0.)
    }
}

/// A tab that is as wide as this has room for the words of a button beside the address.
const ROOMY: Pixels = px(560.);

impl PageDocument {
    /// The size that the site has in this tab.
    fn percent(&self) -> u16 {
        // Where things are on its page an agent reckons in the page's own measure.
        if self.agents.is_some() {
            return USUAL;
        }
        self.sizes.of(self.url.as_ref())
    }

    /// The engine keeps the size of a page wherever that goes. So it is told when the tab has come to a site with another one.
    pub(super) fn tell_size(&mut self) {
        let percent = self.percent();
        if let Some(link) = self.link.as_mut().filter(|link| link.percent != percent) {
            link.percent = percent;
            link.pipe.say(ToEngine::Zoom { percent });
        }
    }

    fn show_at(&mut self, percent: u16, cx: &mut Context<Self>) {
        let Some(url) = &self.url else { return };
        self.sizes.set(url, percent);
        // The page lays itself out anew, and the field is not where the list stands.
        self.leave_list(cx);
        self.tell_size();
        cx.notify();
    }

    /// One step, or back to the usual size. Without a page the keys for it are not the page's.
    pub(super) fn zoom(&mut self, larger: Option<bool>, cx: &mut Context<Self>) {
        if !self.is_there() {
            return cx.propagate();
        }
        if self.agents.is_some() {
            return;
        }
        self.fitting.give_up();
        self.show_at(larger.map_or(USUAL, |larger| step(self.percent(), larger)), cx);
    }

    /// The wheel with Ctrl held.
    pub(super) fn wheel_zooms(&mut self, delta: ScrollDelta, cx: &mut Context<Self>) {
        if let Some(larger) = self.turns.turn(delta).filter(|_| self.is_there()) {
            self.zoom(Some(larger), cx);
        }
    }

    fn fit(&mut self, cx: &mut Context<Self>) {
        if let Some(percent) = self.fitting.begin(&self.bars.extent()) {
            self.show_at(percent, cx);
        }
    }

    /// The page has told how large it is.
    pub(super) fn has_extent(&mut self, extent: Extent, cx: &mut Context<Self>) {
        self.bars.told(extent);
        if let Some(percent) = self.fitting.next(&extent, self.percent()) {
            self.show_at(percent, cx);
        }
        cx.notify();
    }

    /// The size, when it is not the usual one, and the way to the right half of a page that is wider than its tab.
    pub(super) fn size_buttons(&self, app: &AppTheme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        if !self.is_there() || self.agents.is_some() {
            return Vec::new();
        }
        let percent = self.percent();
        let words = |id: &'static str, icon: Option<Icon>, label: SharedString, [rests, hovered]: [Hsla; 2]| {
            let button = h_flex().id(id).flex_none().h(px(28.)).gap(px(6.)).px(px(8.)).rounded(app.radius_md).cursor_pointer().whitespace_nowrap();
            let button = button.text_size(app.font_ui).text_color(app.text_soft).bg(rests).hover(|style| style.bg(hovered).text_color(app.text));
            let button = button.role(Role::Button).aria_label(label.clone());
            reachable(button.children(icon.map(|icon| icon.size(px(16.)).text_color(app.icon_muted))).child(label), app)
        };
        let size = (percent != USUAL).then(|| {
            let back = SharedString::from(format!("{}  Ctrl+0", t(cx, "Actual size")));
            let button = words("size", None, format!("{percent}%").into(), [app.hover, app.pressed]).mr(px(2.)).tooltip(says(back));
            button.on_click(cx.listener(|this, _, _, cx| this.zoom(None, cx))).into_any_element()
        });
        let fit = that_fits(&self.bars.extent()).map(|_| {
            let (icon, label) = (Icon::new(gpui_kit::assets::IconName::FoldHorizontal), t(cx, "Fit to width"));
            let is_roomy = self.bars.width() >= ROOMY;
            let button = if is_roomy { words("fit", Some(icon), label, [transparent_black(), app.hover]) } else { band_button("fit", icon, label, app) };
            button.on_click(cx.listener(|this, _, _, cx| this.fit(cx))).into_any_element()
        });
        size.into_iter().chain(fit).collect()
    }
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

    use super::*;

    #[test]
    fn the_steps_go_through_the_sizes_and_end_at_the_last() {
        assert_eq!((step(100, true), step(100, false)), (110, 90));
        assert_eq!((step(54, true), step(54, false)), (67, 50), "from a size that fits, to the next one there is");
        assert_eq!((step(500, true), step(25, false)), (500, 25));
        assert!(SIZES.is_sorted());
    }

    /// A page of this width in a tab of 640 px.
    fn wide(width: f32, percent: u16) -> Extent {
        let view_width = 640. * 100. / f32::from(percent);
        Extent { width: width.max(view_width), height: 4000., view_width, view_height: 800., percent, ..Extent::default() }
    }

    #[test]
    fn a_page_fits_at_the_size_that_makes_it_as_wide_as_its_tab() {
        for (width, percent, expected) in [
            (1280., 100, Some(50)),
            (1000., 100, Some(64)),
            // It would be 32 %.
            (2000., 100, Some(50)),
            (2000., 50, None),
            (640., 100, None),
            (641., 100, None),
            (900., 150, Some(71)),
        ] {
            let extent = wide(width, percent);
            assert_eq!(that_fits(&extent), expected, "{width} at {percent}");
            if let Some(size) = expected.filter(|size| *size > SMALLEST_FIT) {
                assert_eq!(that_fits(&wide(width, size)), None, "{width} fits at {size}");
            }
        }
        assert_eq!(that_fits(&Extent::default()), None);
        assert_eq!(that_fits(&Extent { width: f32::INFINITY, ..wide(1280., 100) }), None);
    }

    #[test]
    fn a_page_that_takes_more_room_when_it_gets_it_is_made_to_fit_again_and_not_without_an_end() {
        let mut fitting = Fitting::default();
        assert_eq!(fitting.next(&wide(1280., 100), 100), None, "nobody has asked for it");
        assert_eq!(fitting.begin(&wide(900., 100)), Some(71));
        // What the page still says of the size before counts for nothing.
        assert_eq!(fitting.next(&wide(900., 100), 71), None);
        // 640 is 64 % of 1,000.
        assert_eq!(fitting.next(&wide(1000., 71), 71), Some(64));
        assert_eq!(fitting.next(&wide(1000., 64), 64), None);
        assert_eq!(fitting.next(&wide(1280., 64), 64), None, "it has fitted, and what comes later is another matter");
        // One that is always a little wider.
        fitting.begin(&wide(700., 100));
        assert_eq!((fitting.next(&wide(750., 91), 91), fitting.next(&wide(800., 85), 85), fitting.next(&wide(850., 80), 80)), (Some(85), Some(80), None));
        fitting.begin(&wide(900., 100));
        fitting.give_up();
        assert_eq!(fitting.next(&wide(1000., 71), 71), None);
    }

    #[test]
    fn each_site_keeps_its_size() {
        let mut sizes = Sizes::default();
        let url = |text: &str| Url::parse(text).unwrap();
        sizes.set(&url("https://www.naver.com/"), 54);
        sizes.set(&url("http://localhost:3000/a"), 150);
        for (address, expected) in [
            ("https://www.naver.com/news?a=1", 54),
            ("https://github.com/", USUAL),
            ("http://localhost:3000/b", 150),
            ("http://localhost:4000/b", USUAL),
            ("about:blank", USUAL),
        ] {
            assert_eq!(sizes.of(Some(&url(address))), expected, "{address}");
        }
        sizes.set(&url("https://www.naver.com/"), USUAL);
        assert_eq!((sizes.of(Some(&url("https://www.naver.com/"))), sizes.of(None), sizes.0.len()), (USUAL, USUAL, 1));
    }

    #[test]
    fn a_notch_is_a_step_and_parts_of_a_line_add_up() {
        let mut turns = Turns::default();
        let mut lines = |lines: f32| turns.turn(ScrollDelta::Lines(point(0., lines)));
        assert_eq!([lines(3.), lines(-3.), lines(1.), lines(10.)], [Some(true), Some(false), Some(true), Some(true)]);
        assert_eq!([lines(0.4), lines(0.4), lines(0.4)], [None, None, Some(true)]);
        assert_eq!([lines(0.9), lines(-0.2), lines(-0.9)], [None, None, Some(false)], "the other way begins anew");
        assert_eq!([lines(0.), lines(f32::NAN)], [None; 2]);
        assert_eq!(Turns::default().turn(ScrollDelta::Pixels(point(px(0.), px(-40.)))), Some(false));
    }
}
