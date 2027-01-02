//! The Gecko engine in the settings (docs/adr/0040). On the page Browser, below the switch for websites in tabs: whether it is on this computer, its
//! download and its removal, and the sites that open with it. In the list of the documents' skills: the same without the sites (docs/adr/0067). On the
//! page About: whose it is. Where it cannot be had, nothing of this is there.

use coy_i18n::Arg;
use gpui_kit::component::{IconName, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::fonts;
use crate::prefs::Prefs;
use crate::strings::{size, t, t_with};
use crate::theme::AppTheme;
use crate::widgets::{self, Look};
use crate::workbench::page::gecko::{Gecko, Stands};
use crate::workbench::page::turn::{FAILED, UNPACKS, bar};
use crate::workbench::side::{reachable, small_button};

const TITLE: &str = "Gecko engine";
const HELP: &str = "For sites that the standard engine cannot show";
const NEEDED_TO_DESIGN_DOCUMENTS: &str = "Needed to design new Word, PowerPoint, Excel and PDF documents.";
const SITES: &str = "Sites that open with it";
const WHOSE: &str = "The Gecko engine is made by Mozilla.";
/// The licence by its short name, which is the same in every language.
const LICENCE: &str = "MPL-2.0";

/// Where Mozilla has the source of a version: `153.9.0esr` is of the branch `esr153`.
fn source_of(version: &str) -> Option<String> {
    let major = version.split('.').next().filter(|major| !major.is_empty() && major.bytes().all(|letter| letter.is_ascii_digit()))?;
    Some(format!("https://github.com/mozilla-firefox/firefox/tree/esr{major}"))
}

/// The row on the page Browser.
pub fn row(app: &AppTheme, cx: &mut App) -> Option<AnyElement> {
    let stands = Gecko::stands(cx);
    let row = v_flex().w_full().py(px(14.)).gap(px(12.)).border_b_1().border_color(app.border_muted);
    Some(row.child(head(&stands, HELP, app, cx)?).children(sites(&stands, app, cx)).into_any_element())
}

/// The line among the documents' skills.
pub fn line(last: bool, app: &AppTheme, cx: &mut App) -> Option<AnyElement> {
    let head = head(&Gecko::stands(cx), NEEDED_TO_DESIGN_DOCUMENTS, app, cx)?;
    Some(div().w_full().py(px(12.)).when(!last, |line| line.border_b_1().border_color(app.border_muted)).child(head).into_any_element())
}

/// What it is and how it stands, with what can be done with it; `help` says what it is for in this place.
fn head(stands: &Stands, help: &'static str, app: &AppTheme, cx: &mut App) -> Option<Div> {
    if *stands == Stands::Never {
        return None;
    }
    // What did not work takes the place of what it is for, with the words of the core below it.
    let (help, why) = match stands {
        Stands::Failed(why) => (FAILED, Some(why.clone())),
        _ => (help, Gecko::shared(cx).read(cx).trouble()),
    };
    let why = why.filter(|why| !why.trim().is_empty()).map(|why| widgets::muted(why, app));
    let title = div().text_size(app.font_ui).line_height(app.line_ui).font_weight(fonts::LABEL).text_color(app.text).child(t(cx, TITLE));
    let words = v_flex().flex_1().min_w(px(180.)).gap(px(4.)).child(title).child(widgets::muted(t(cx, help), app)).children(why);
    // Where the page is too narrow for both, how it stands goes under what it is for.
    Some(h_flex().w_full().flex_wrap().gap_x(px(24.)).gap_y(px(10.)).child(words).children(control(stands, app, cx)))
}

/// How it stands, and the one button that goes with that.
fn control(stands: &Stands, app: &AppTheme, cx: &mut App) -> Option<Div> {
    // Always the same one, whatever it does now: it keeps the keys.
    let button = |label: SharedString, enabled: bool, does: fn(&mut Gecko, &mut Context<Gecko>)| {
        let button = widgets::button("gecko-act", label, Look::Plain, enabled, app);
        button.when(enabled, |button| button.on_click(move |_, _, cx| Gecko::shared(cx).update(cx, does)))
    };
    let quiet = |words: SharedString| widgets::muted(words, app).whitespace_nowrap();
    let coming = bar(stands, px(160.), app, cx).map(|bar| bar.w(px(160.)));
    let (said, button) = match stands {
        Stands::Never | Stands::Unknown => return None,
        Stands::Absent(bytes) => (None, Some(button(t_with(cx, "Download ({{size}})", &[("size", Arg::Str(&size(*bytes)))]), true, Gecko::install))),
        Stands::Comes { .. } => (coming, Some(button(t(cx, "Cancel"), true, Gecko::cancel))),
        Stands::Unpacks => (coming.map(|bar| bar.child(quiet(t(cx, UNPACKS)).text_center())), None),
        Stands::Ready(version) => (Some(quiet(version.clone())), Some(button(t(cx, "Remove"), true, Gecko::remove))),
        Stands::Goes(version) => (Some(quiet(version.clone())), Some(button(t(cx, "Remove"), false, Gecko::remove))),
        Stands::Failed(_) => (None, Some(button(t(cx, "Try again"), true, Gecko::install))),
    };
    Some(h_flex().flex_wrap().gap(px(12.)).children(said).children(button))
}

/// The sites that open with it, each with a cross that takes it out.
fn sites(stands: &Stands, app: &AppTheme, cx: &App) -> Option<Div> {
    let sites = Prefs::get(cx).site_engines.with_gecko(stands.for_a_site());
    let plates = sites.iter().enumerate().map(|(at, site)| {
        let label = t_with(cx, "Open {{address}} with the standard engine", &[("address", Arg::Str(site))]);
        let cross = reachable(small_button(("gecko-site", at), IconName::Close, label, true, app), app);
        let name = site.clone();
        let cross = cross.on_click(move |_, _, cx| Prefs::update(cx, |prefs| prefs.site_engines.take_out(&name)));
        let words = div().min_w_0().truncate().text_size(app.font_meta).line_height(app.line_meta).text_color(app.text_soft).child(site.clone());
        h_flex().max_w_full().pl(px(8.)).gap(px(2.)).rounded(app.radius_md).bg(app.hover).child(words).child(cross)
    });
    let list = h_flex().w_full().flex_wrap().gap(px(6.)).children(plates);
    (!sites.is_empty()).then(|| v_flex().w_full().gap(px(6.)).child(widgets::muted(t(cx, SITES), app)).child(list))
}

/// The last row on the page About, below the licences.
pub fn whose(app: &AppTheme, cx: &mut App) -> Option<AnyElement> {
    let source = source_of(&Gecko::shared(cx).read(cx).version()?)?;
    let source = widgets::link("gecko-source", t(cx, "Source code"), source, app);
    let licence = h_flex().gap(px(16.)).child(widgets::muted(LICENCE, app)).child(source);
    Some(widgets::wrapping_setting(t(cx, TITLE), t(cx, WHOSE), licence, true, app))
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

    use super::*;

    #[test]
    fn the_source_is_that_of_the_version() {
        assert_eq!(source_of("153.9.0esr").as_deref(), Some("https://github.com/mozilla-firefox/firefox/tree/esr153"));
        assert_eq!([source_of(""), source_of("esr"), source_of("../153")], [None, None, None]);
    }

    #[test]
    fn the_words_are_in_every_catalog() {
        assert_eq!(crate::strings::tests::untranslated([TITLE, HELP, SITES, WHOSE]), [""; 0]);
    }
}
