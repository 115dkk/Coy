//! The two engines of the web in one tab, for the person: the button in the bar that has the other one show the page, and what stands in the place
//! of a page while the Gecko engine is not on this computer. It is asked for there and nowhere else, and everybody who waits for it sees the same.

use coy_i18n::Arg;
use coy_page_link::Shows;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::gecko::{Gecko, Stands};
use super::leads::{engine_of, web_is_open};
use super::link::{Engine, NoPage};
use super::{PageDocument, State, known};
use crate::prefs::Prefs;
use crate::strings::{size, t, t_with};
use crate::theme::AppTheme;
use crate::widgets::{self, Look};
use crate::workbench::side::band_button;

/// What a button says that has Gecko show the page, and one that has the standard engine do it.
const WITH_GECKO: &str = "Open with the Gecko engine";
const WITH_STANDARD: &str = "Open with the standard engine";

/// What is said and what can be done while it is not here.
#[derive(Debug, PartialEq, Eq)]
enum Asks {
    /// Whether it is to be downloaded: so many bytes, where that is known.
    Download(Option<u64>),
    /// It comes: so many bytes of so many.
    Wait(u64, u64),
    /// All of it has come.
    Unpacks,
    /// It did not come, and why in the words of the core.
    Again(SharedString),
}

impl Asks {
    fn of(stands: &Stands) -> Asks {
        match stands {
            Stands::Absent(size) => Asks::Download(Some(*size)),
            Stands::Comes { received, size } => Asks::Wait(*received, *size),
            Stands::Unpacks => Asks::Unpacks,
            Stands::Failed(why) => Asks::Again(why.clone()),
            // The core has just said that it is not there, and tells in a moment how it stands.
            Stands::Never | Stands::Unknown | Stands::Ready(_) | Stands::Goes(_) => Asks::Download(None),
        }
    }

    fn title(&self) -> &'static str {
        match self {
            Asks::Download(_) => "The Gecko engine is not on this computer yet.",
            Asks::Wait(..) => COMES,
            Asks::Unpacks => UNPACKS,
            Asks::Again(_) => FAILED,
        }
    }
}

/// What is said of the download here and in the settings.
pub const COMES: &str = "Downloading the Gecko engine";
pub const UNPACKS: &str = "Preparing the Gecko engine";
pub const FAILED: &str = "The Gecko engine could not be downloaded.";

/// How much of it has come, in whole megabytes, and which part that is in percent.
pub fn progress(received: u64, size: u64) -> ([i64; 2], f64) {
    let whole = |bytes: u64| ((bytes + 500_000) / 1_000_000) as i64;
    ([whole(received), whole(size)], if size == 0 { 0. } else { received as f64 / size as f64 * 100. })
}

/// The bar of the download, with its figures while there are some.
pub fn bar(stands: &Stands, width: Pixels, app: &AppTheme, cx: &App) -> Option<Div> {
    let (label, percent, figures) = match stands {
        Stands::Comes { received, size } => {
            let ([received, total], percent) = progress(*received, *size);
            let figures = t_with(cx, "{{received}} of {{total}} MB", &[("received", Arg::Int(received)), ("total", Arg::Int(total))]);
            (COMES, percent, Some(figures))
        }
        Stands::Unpacks => (UNPACKS, 100., None),
        _ => return None,
    };
    let track = widgets::bar(percent, px(4.), app.status_running, app.border_muted).id("gecko-progress").role(Role::ProgressIndicator);
    let track = track.aria_label(t(cx, label)).aria_min_numeric_value(0.).aria_max_numeric_value(100.);
    let track = track.when(figures.is_some(), |track| track.aria_numeric_value(percent.round()));
    let figures = figures.map(|figures| widgets::muted(figures, app).text_center().whitespace_nowrap());
    Some(v_flex().w_full().max_w(width).gap(px(6.)).child(track).children(figures))
}

impl PageDocument {
    /// Whether there is another engine for what the tab is to show.
    pub(super) fn can_turn(&self, cx: &App) -> bool {
        if self.agents.is_some() {
            return false;
        }
        let of_the_web = self.url.as_ref().is_some_and(|url| engine_of(url, web_is_open()) == Some(Shows::Web));
        of_the_web && Gecko::stands(cx) != Stands::Never
    }

    pub(super) fn turn_button(&self, app: &AppTheme, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.can_turn(cx) {
            return None;
        }
        let icon = Icon::new(gpui_kit::assets::IconName::Replace);
        // Each has a name of its own, or the one that the pointer rests on would keep the words of the other.
        let button = if self.engine == Engine::Gecko {
            band_button("standard-engine", icon, t(cx, WITH_STANDARD), app).bg(app.pressed).text_color(app.text)
        } else {
            band_button("gecko-engine", icon, t(cx, WITH_GECKO), app)
        };
        Some(button.on_click(cx.listener(|this, _, window, cx| this.turn(window, cx))).into_any_element())
    }

    /// The other engine shows the address from now on, here and wherever its site is opened.
    fn turn(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(url) = self.url.clone() else { return };
        let gecko = self.engine != Engine::Gecko;
        Prefs::update(cx, |prefs| prefs.site_engines.choose(&url, gecko));
        if let Some(site) = known::site(&url) {
            self.anyway.retain(|name| *name != site.name);
            // They have said that they want to see it with that engine.
            self.anyway.extend((!gecko).then_some(site.name));
        }
        self.engine = Engine::default();
        self.leads_to(url, window, cx);
    }

    /// The same as a way out of what stands in the place of a page.
    pub(super) fn gecko_way(&self, app: &AppTheme, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.engine == Engine::Gecko || !self.can_turn(cx) {
            return None;
        }
        let button = widgets::button("with-gecko", t(cx, WITH_GECKO), Look::Primary, true, app).on_click(cx.listener(|this, _, window, cx| {
            // The button goes with what it was for.
            this.focus.focus(window, cx);
            this.turn(window, cx);
        }));
        Some(button.into_any_element())
    }

    /// Gecko stands otherwise than before. A tab that waits for it goes on, and one where it would do better than what is said there does too.
    pub(super) fn gecko_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        let Some(url) = self.url.clone() else { return };
        let (wanted, stands) = (self.engine_for(&url, cx), Gecko::stands(cx));
        // Without a core nobody knows. The tab is told of the next one.
        let known = !matches!(stands, Stands::Never | Stands::Unknown);
        let goes_on = match self.state {
            State::NoPage(NoPage::WithoutGecko) => stands.is_ready() || known && wanted != Engine::Gecko,
            State::Unfit(_) => stands.is_ready() && self.engine != Engine::Gecko && wanted == Engine::Gecko,
            _ => false,
        };
        if goes_on {
            self.load(window, cx);
        }
    }

    /// What stands there while the engine that is to show the page is not here.
    pub(super) fn without_gecko(&self, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let stands = Gecko::stands(cx);
        let asks = Asks::of(&stands);
        let more = match &asks {
            Asks::Download(bytes) => bytes.map(|bytes| t_with(cx, "It is downloaded once from Mozilla, {{size}}.", &[("size", Arg::Str(&size(bytes)))])),
            Asks::Wait(..) | Asks::Unpacks => None,
            Asks::Again(why) => Some(why.clone()).filter(|why| !why.trim().is_empty()),
        };
        // It says and does something else in each, so each has a name of its own.
        let act = |id: &'static str, label: &str, look: Look, does: fn(&mut Gecko, &mut Context<Gecko>), cx: &mut Context<Self>| {
            let button = widgets::button(id, t(cx, label), look, true, app).on_click(cx.listener(move |this, _, window, cx| {
                // The button goes with what it was for.
                this.focus.focus(window, cx);
                Gecko::shared(cx).update(cx, does);
            }));
            button.into_any_element()
        };
        let (act, elsewhere) = match &asks {
            Asks::Download(_) => (Some(act("download-gecko", "Download", Look::Primary, Gecko::install, cx)), true),
            Asks::Wait(..) => (Some(act("cancel-gecko", "Cancel", Look::Plain, Gecko::cancel, cx)), false),
            Asks::Unpacks => (None, false),
            Asks::Again(_) => (Some(act("gecko-again", "Try again", Look::Primary, Gecko::install, cx)), true),
        };
        let browser = elsewhere.then(|| {
            let button = widgets::button("browse", t(cx, "Open in browser"), Look::Plain, true, app);
            button.on_click(cx.listener(|this, _, _, cx| this.browse(cx))).into_any_element()
        });
        let buttons: Vec<_> = act.into_iter().chain(browser).collect();
        let bar = bar(&stands, px(240.), app, cx).map(IntoElement::into_any_element);
        in_its_place(t(cx, asks.title()), more, bar, buttons, app)
    }
}

/// What stands in the place of a page: what is so, what is to be known of it, and what can be done.
pub fn in_its_place(what: SharedString, more: Option<SharedString>, bar: Option<AnyElement>, buttons: Vec<AnyElement>, app: &AppTheme) -> AnyElement {
    let words =
        v_flex().max_w(px(420.)).gap(px(6.)).text_center().child(div().text_color(app.text).child(what)).children(more.map(|more| widgets::muted(more, app)));
    v_flex()
        .size_full()
        .items_center()
        .justify_center()
        .gap(px(16.))
        .p(px(24.))
        .pb(px(24. + super::BAR))
        .text_size(app.font_ui)
        .line_height(app.line_ui)
        .child(words)
        .children(bar)
        .when(!buttons.is_empty(), |column| column.child(h_flex().flex_wrap().justify_center().gap(px(8.)).children(buttons)))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

    use super::*;

    const SIZE: u64 = 85_495_448;

    #[test]
    fn everybody_who_waits_sees_how_it_stands_with_the_download() {
        assert_eq!(Asks::of(&Stands::Absent(SIZE)), Asks::Download(Some(SIZE)));
        assert_eq!(Asks::of(&Stands::Comes { received: 7, size: SIZE }), Asks::Wait(7, SIZE));
        assert_eq!(Asks::of(&Stands::Unpacks), Asks::Unpacks);
        assert_eq!(Asks::of(&Stands::Failed("no room".into())), Asks::Again("no room".into()));
        // Between a refusal and the news of why.
        for stands in [Stands::Unknown, Stands::Ready("1".into()), Stands::Goes("1".into())] {
            assert_eq!(Asks::of(&stands), Asks::Download(None), "{stands:?}");
        }
    }

    #[test]
    fn what_has_come_is_counted_in_whole_megabytes() {
        assert_eq!(progress(0, SIZE), ([0, 85], 0.));
        let (figures, percent) = progress(31_200_000, SIZE);
        assert_eq!((figures, percent.round()), ([31, 85], 36.));
        assert_eq!(progress(SIZE, SIZE), ([85, 85], 100.));
        assert_eq!(progress(0, 0), ([0, 0], 0.));
        // The figure of the whole is the one that was asked about.
        assert_eq!(size(SIZE), "85 MB");
    }

    #[test]
    fn what_is_said_is_said_in_every_language() {
        let titles = [Asks::Download(None), Asks::Wait(0, 0), Asks::Unpacks, Asks::Again("".into())].map(|asks| asks.title());
        assert_eq!(crate::strings::tests::untranslated(titles.into_iter().chain([WITH_GECKO, WITH_STANDARD])), [""; 0]);
    }
}
