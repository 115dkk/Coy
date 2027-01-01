//! The browsers that the person uses anyway: Chrome, Edge and Firefox (docs/adr/0056). An add-on there offers a tab, and here the person accepts it
//! for the conversation that they look at, or refuses it. All windows see the same, so it is held once.
//!
//! What stands over the message field: the tab that is offered, as a card, and a line for each that is shared, with the button that ends it. In the
//! settings, on the page Browser: the switch for each browser and the way to the add-on.

use std::sync::Arc;

use coy_i18n::Arg;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable, Icon, IconName, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use mixdog_app_protocol::v2::browser_link::BrowserLinks;
use mixdog_app_protocol::v2::browser_link::{
    Browser, BrowserLinkAnswerParams, BrowserLinkOffer, BrowserLinkSetParams, BrowserLinkStatus, BrowserLinkStopParams,
};
use mixdog_app_server_client::{CallOptions, ClientError, ProtocolClientExt, RpcNotification};
use serde::Serialize;
use serde_json::{Value, json};

use crate::account::error_text;
use crate::connection::Core;
use crate::fonts;
use crate::strings::{t, t_with};
use crate::theme::AppTheme;
use crate::widgets::{self, Look};
use crate::windows;
use crate::workbench::page::agents::{self, Agents};
use crate::workbench::page::share::{MEANS, why_not};
use crate::workbench::side::{reachable, small_button};
use crate::working_mark::WorkingMark;

/// The core's message that something of them is different now.
pub const CHANGED: &str = "browser/link/changed";

const LIST: &str = "browser/link/list";
const SET: &str = "browser/link/set";
const ANSWER: &str = "browser/link/answer";
const STOP: &str = "browser/link/stop";
const FORGET: &str = "browser/link/forget";

const OFFER: &str = "Share a {{browser}} tab with this session";
const NO_SESSION: &str = "Start a session to share this tab with it.";
const SHARE: &str = "Share tab";
const REFUSE: &str = "Deny";
const ALWAYS: &str = "From now on Coy can also open this site in {{browser}} by itself, even when the browser is closed.";
const SHARED: &str = "{{browser}} tab shared";
const END: &str = "Stop sharing this tab";
const STILL: &str = "Sharing could not be stopped.";

const TITLE: &str = "Tabs of your own browser";
const ABOUT: &str = "With the Coy extension you can share a tab of your browser with a session. The agent reads the page, clicks and enters text \
     with your sign-ins. In Firefox an agent can also ask for a site by itself. You answer in Coy, on this computer or on your phone.";
const MISSING: &str = "Not installed on this computer";
const WAITS: &str = "The extension is not connected.";
const JOINED: &str = "The extension is connected.";
const FOLDER: &str = "Open extension folder";
const SITES: &str = "Sites that Coy can open by itself";
const FORGETS: &str = "Do not let Coy open {{address}} by itself";
const NOT_SET: &str = "The setting could not be saved.";

pub fn name(browser: Browser) -> &'static str {
    match browser {
        Browser::Chrome => "Chrome",
        Browser::Edge => "Edge",
        Browser::Firefox => "Firefox",
    }
}

/// How the add-on gets into the browser from its folder. The addresses are the browsers' own, and no other program can open them.
fn way_in(browser: Browser) -> &'static str {
    match browser {
        Browser::Chrome => "Open chrome://extensions in Chrome, turn on Developer mode, choose Load unpacked and select the extension folder.",
        Browser::Edge => "Open edge://extensions in Edge, turn on developer mode and load the extension folder there.",
        Browser::Firefox => {
            "Open about:debugging#/runtime/this-firefox in Firefox and load manifest.json from the extension folder as a temporary add-on. \
             Firefox removes it when it closes, so load it again after each start. Coy can open a closed Firefox only with an extension that stays \
             installed."
        }
    }
}

#[derive(Default)]
pub struct OwnBrowsers {
    core: Option<Core>,
    /// `None` until the core has said, and from a core that knows nothing of them.
    links: Option<BrowserLinks>,
    /// How often the core has told of them. An answer to a question from before that may be older.
    told: u64,
    /// The offer that is being answered.
    answers: Option<String>,
    /// What the core said against sharing a tab, for the offer that it was about.
    refused: Option<(String, &'static str)>,
    /// A share that could not be ended.
    still: Option<String>,
    error: Option<(&'static str, SharedString)>,
}

#[derive(Default)]
struct Shared(Option<Entity<OwnBrowsers>>);

impl Global for Shared {}

impl OwnBrowsers {
    /// The one that the whole program has.
    pub fn shared(cx: &mut App) -> Entity<OwnBrowsers> {
        if let Some(browsers) = &cx.default_global::<Shared>().0 {
            return browsers.clone();
        }
        let browsers = cx.new(|_| OwnBrowsers::default());
        cx.default_global::<Shared>().0 = Some(browsers.clone());
        browsers
    }

    pub fn set_core(&mut self, core: Option<Core>, cx: &mut Context<Self>) {
        // The tabs hang on the core. Without it there is neither an offer nor a switch to speak of.
        *self = OwnBrowsers { core, told: self.told + 1, ..OwnBrowsers::default() };
        self.read_again(cx);
        cx.notify();
    }

    pub fn is_told(&mut self, notification: &RpcNotification, cx: &mut Context<Self>) {
        let Some(told) = notification.params.clone().and_then(|params| serde_json::from_value(params).ok()) else { return };
        self.told += 1;
        self.takes(told, cx);
    }

    fn takes(&mut self, told: BrowserLinks, cx: &mut Context<Self>) {
        let known = |offer: &BrowserLinkOffer| self.links.iter().flat_map(|links| &links.offers).any(|known| known.offer_id == offer.offer_id);
        let comes = told.offers.iter().any(|offer| !known(offer));
        let there = |id: &String| told.offers.iter().any(|offer| offer.offer_id == *id);
        self.answers = self.answers.take().filter(there);
        self.refused = self.refused.take().filter(|(id, _)| there(id));
        self.links = Some(told);
        cx.notify();
        if comes {
            // The person has pressed the button in the browser, and goes on here.
            cx.defer(windows::show_conversation);
        }
    }

    pub fn read_again(&mut self, cx: &mut Context<Self>) {
        self.ask(LIST, json!({}), cx, |_, error, _| log::debug!("{LIST}: {error}"));
    }

    /// Asks the core for something that it answers with how they stand then.
    fn ask<P: Serialize + Send + Sync + 'static>(
        &mut self,
        method: &'static str,
        params: P,
        cx: &mut Context<Self>,
        fails: impl FnOnce(&mut Self, ClientError, &mut Context<Self>) + 'static,
    ) {
        let Some(core) = self.core.clone() else { return };
        let (client, told) = (core.client.clone(), self.told);
        let asked = core.spawn(async move { client.call_typed::<_, BrowserLinks>(method, &params, CallOptions::default()).await });
        cx.spawn(async move |this, cx| {
            let answer = asked.await;
            let _ = this.update(cx, |this, cx| {
                if !this.core.as_ref().is_some_and(|now| Arc::ptr_eq(&now.client, &core.client)) {
                    return;
                }
                match answer {
                    Some(Ok(links)) if this.told == told => this.takes(links, cx),
                    Some(Err(error)) => {
                        fails(this, error, cx);
                        cx.notify();
                    }
                    _ => {}
                }
            });
        })
        .detach();
    }

    /// Shows the switch so until the core has said how it stands.
    fn stands(&mut self, browser: Browser, on: bool) {
        for known in self.links.iter_mut().flat_map(|links| &mut links.browsers).filter(|known| known.browser == browser) {
            known.on = on;
        }
    }

    fn set(&mut self, browser: Browser, on: bool, cx: &mut Context<Self>) {
        self.error = None;
        self.stands(browser, on);
        cx.notify();
        self.ask(SET, BrowserLinkSetParams { browser, on }, cx, move |this, error, _| {
            log::warn!("{SET}: {error}");
            this.error = Some((NOT_SET, error_text(&error).into()));
            this.stands(browser, !on);
        });
    }

    /// Coy opens this site by itself no more.
    fn forget(&mut self, browser: Browser, site: &str, cx: &mut Context<Self>) {
        self.error = None;
        self.ask(FORGET, json!({ "browser": browser, "origin": site }), cx, |this, error, _| {
            log::warn!("{FORGET}: {error}");
            this.error = Some((NOT_SET, error_text(&error).into()));
        });
    }

    /// Accepts the tab for this conversation, or refuses it.
    fn answer(&mut self, offer: &str, thread: Option<String>, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone().filter(|_| self.answers.is_none()) else { return };
        (self.answers, self.refused) = (Some(offer.to_owned()), None);
        cx.notify();
        let (client, params) = (core.client.clone(), BrowserLinkAnswerParams { offer_id: offer.to_owned(), thread_id: thread });
        let accepts = params.thread_id.is_some();
        let asked = core.spawn(async move { client.call_typed::<_, Value>(ANSWER, &params, CallOptions::default()).await });
        let offer = offer.to_owned();
        cx.spawn(async move |this, cx| {
            let answer = asked.await;
            let _ = this.update(cx, |this, cx| {
                // What came of it is told to every window. This is for an answer that changed nothing.
                this.answers = this.answers.take().filter(|now| *now != offer);
                match answer {
                    Some(Ok(answer)) if !accepts || answer["shared"] == json!(true) => {}
                    Some(answer) => {
                        let error = answer.err();
                        log::warn!("{ANSWER}: {error:?}");
                        this.refused = Some((offer, why_not(error.as_ref())));
                    }
                    None => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn stop(&mut self, page: &str, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else { return };
        self.still = None;
        let (client, params, page) = (core.client.clone(), BrowserLinkStopParams { page_id: page.to_owned() }, page.to_owned());
        let asked = core.spawn(async move { client.call_typed::<_, Value>(STOP, &params, CallOptions::default()).await });
        cx.spawn(async move |this, cx| {
            if let Some(Err(error)) = asked.await {
                log::warn!("{STOP}: {error}");
                let _ = this.update(cx, |this, cx| {
                    this.still = Some(page);
                    cx.notify();
                });
            }
        })
        .detach();
        cx.notify();
    }
}

fn now(cx: &App) -> Option<(&Entity<OwnBrowsers>, &OwnBrowsers)> {
    let browsers = cx.try_global::<Shared>()?.0.as_ref()?;
    Some((browsers, browsers.read(cx)))
}

/// Whether this tab of the agents is one of these browsers.
pub fn has(tab: &str, cx: &App) -> bool {
    agents::known(tab, cx).is_some_and(|page| page.browser.is_some())
}

/// The tab that is offered, for the conversation `thread` that stands below. One is asked about at a time.
pub fn offer(thread: Option<&str>, app: &AppTheme, cx: &App) -> Option<AnyElement> {
    let (browsers, now) = now(cx)?;
    let offer = now.links.as_ref()?.offers.first()?;
    let refused = now.refused.as_ref().filter(|(id, _)| *id == offer.offer_id).map(|(_, why)| t(cx, why));
    let ready = now.answers.is_none();
    let button = |id: &'static str, words: &str, look: Look, ready: bool, thread: Option<String>| {
        let (browsers, offer) = (browsers.downgrade(), offer.offer_id.clone());
        widgets::button(id, t(cx, words), look, ready, app)
            .when(ready, |button| button.on_click(move |_, _, cx| drop(browsers.update(cx, |browsers, cx| browsers.answer(&offer, thread.clone(), cx)))))
    };
    let buttons = h_flex().w_full().justify_end().gap(px(8.)).child(button("refuse-tab", REFUSE, Look::Plain, ready, None)).child(button(
        "accept-tab",
        SHARE,
        Look::Primary,
        ready && thread.is_some(),
        thread.map(str::to_owned),
    ));
    // The address is what the browser says of the tab. The title is the page's own word, and can say anything.
    let words = v_flex()
        .flex_1()
        .min_w_0()
        .child(div().w_full().font_weight(fonts::LABEL).text_color(app.text).child(SharedString::from(offer.origin.clone())))
        .children((!offer.title.trim().is_empty()).then(|| widgets::muted(crate::workbench::page::one_line(&offer.title), app).w_full().truncate()));
    let plate = h_flex()
        .w_full()
        .items_start()
        .gap(px(10.))
        .px(px(12.))
        .py(px(10.))
        .rounded(app.radius_lg)
        .bg(app.surface_plate)
        .border_1()
        .border_color(app.border_muted)
        .child(div().h(app.line_ui).flex().items_center().flex_none().child(Icon::new(IconName::Globe).size(px(16.)).text_color(app.icon_muted)))
        .child(words);
    let means = match thread {
        Some(_) => t_with(cx, MEANS, &[("site", Arg::Str(&offer.origin))]),
        None => t(cx, NO_SESSION),
    };
    let title = t_with(cx, OFFER, &[("browser", Arg::Str(name(offer.browser)))]);
    let card = widgets::asking_card(app)
        .child(div().text_size(app.font_body).line_height(px(22.)).font_weight(fonts::TITLE).child(title))
        .child(plate)
        .child(div().text_color(app.text_muted).child(means))
        // It lasts longer than the tab, so it is not in the muted ink.
        .children(offer.always.then(|| div().text_color(app.text).child(t_with(cx, ALWAYS, &[("browser", Arg::Str(name(offer.browser)))]))))
        .children(refused.map(|why| widgets::error_notice(why, None, app)))
        .child(buttons);
    Some(card.into_any_element())
}

/// A line for each tab of these browsers that is shared with the conversation.
pub fn shared_tabs(thread: &str, app: &AppTheme, cx: &App) -> Vec<AnyElement> {
    let Some((browsers, now)) = now(cx) else { return Vec::new() };
    let line = |(at, page): (usize, &mixdog_app_protocol::v2::browser_surface::BrowserAgentPage)| {
        let browser = page.browser?;
        let site = page.shared.as_ref()?.origin.clone();
        let (page_id, browsers) = (page.page_id.clone(), browsers.downgrade());
        let stop = reachable(small_button(("stop-own-tab", at), IconName::Close, t(cx, END), true, app), app)
            .on_click(move |_, _, cx| drop(browsers.update(cx, |browsers, cx| browsers.stop(&page_id, cx))));
        let mark = if page.working {
            WorkingMark::new(app.status_running).into_any_element()
        } else {
            Icon::new(IconName::Globe).size(px(14.)).text_color(app.icon_muted).into_any_element()
        };
        let still = now.still.as_ref().is_some_and(|still| *still == page.page_id);
        let shared = if still { t(cx, STILL) } else { t_with(cx, SHARED, &[("browser", Arg::Str(name(browser)))]) };
        let line = h_flex()
            .w_full()
            .h(px(30.))
            .gap(px(8.))
            .pl(px(10.))
            .pr(px(4.))
            .text_size(app.font_meta)
            .line_height(app.line_meta)
            .child(div().flex_none().child(mark))
            .child(div().flex_none().text_color(if still { app.danger } else { app.text }).child(shared))
            .child(div().flex_1().min_w_0().truncate().text_color(app.text_muted).child(SharedString::from(site)))
            .child(stop);
        Some(line.into_any_element())
    };
    Agents::of_own_browsers(thread, cx).enumerate().filter_map(line).collect()
}

/// Whether the core knows such browsers.
pub fn are_known(cx: &App) -> bool {
    now(cx).and_then(|(_, now)| now.links.as_ref()).is_some_and(|links| !links.browsers.is_empty())
}

/// The group of the page Browser. Nothing, from a core that knows no such browsers.
pub fn settings(app: &AppTheme, cx: &App) -> Option<AnyElement> {
    let (browsers, now) = now(cx)?;
    let known = Some(&now.links.as_ref()?.browsers).filter(|browsers| !browsers.is_empty())?;
    let rows = known.iter().enumerate().map(|(at, status)| row(browsers, status, at + 1 == known.len(), app, cx)).collect();
    let heading = v_flex().w_full().gap(px(4.)).child(widgets::heading(t(cx, TITLE), app)).child(widgets::muted(t(cx, ABOUT), app));
    let error = now.error.clone().map(|(what, detail)| widgets::error_notice(t(cx, what), Some(detail), app));
    Some(v_flex().w_full().gap(px(12.)).child(widgets::group_under(heading, rows, app)).children(error).into_any_element())
}

fn row(browsers: &Entity<OwnBrowsers>, status: &BrowserLinkStatus, last: bool, app: &AppTheme, cx: &App) -> AnyElement {
    let browser = status.browser;
    let switch = Switch::new(SharedString::from(format!("own-{}", browser.key()))).checked(status.on).disabled(!status.found && !status.on);
    let switch = switch.on_click({
        let browsers = browsers.downgrade();
        move |on: &bool, _, cx| drop(browsers.update(cx, |browsers, cx| browsers.set(browser, *on, cx)))
    });
    let help = match (status.found, status.on, status.joined) {
        (false, false, _) => Some(MISSING),
        (_, false, _) => None,
        (_, true, 0) => Some(WAITS),
        (_, true, _) => Some(JOINED),
    };
    let folder = status.folder.as_ref().filter(|_| status.on && status.joined == 0).map(|folder| {
        let folder = std::path::PathBuf::from(folder).join("");
        let open = widgets::button(SharedString::from(format!("folder-{}", browser.key())), t(cx, FOLDER), Look::Plain, true, app);
        let open = h_flex().child(open.on_click(move |_, _, cx| cx.open_with_system(&folder)));
        v_flex().w_full().gap(px(8.)).child(widgets::muted(t(cx, way_in(browser)), app)).child(open)
    });
    let sites = sites(browsers, status, app, cx);
    v_flex()
        .w_full()
        .gap(px(12.))
        .pb(px(if folder.is_some() || sites.is_some() { 14. } else { 0. }))
        .when(!last, |row| row.border_b_1().border_color(app.border_muted))
        .child(widgets::setting(name(browser).into(), help.map(|help| t(cx, help)), switch, true, app))
        .children(folder)
        .children(sites)
        .into_any_element()
}

/// The sites that Coy can open in this browser by itself, each with a cross that takes it off.
fn sites(browsers: &Entity<OwnBrowsers>, status: &BrowserLinkStatus, app: &AppTheme, cx: &App) -> Option<Div> {
    let browser = status.browser;
    let plates = status.sites.iter().enumerate().map(|(at, site)| {
        let label = t_with(cx, FORGETS, &[("address", Arg::Str(site))]);
        let id = SharedString::from(format!("site-{}-{at}", browser.key()));
        let cross = reachable(small_button(id, IconName::Close, label, true, app), app).on_click({
            let (browsers, site) = (browsers.downgrade(), site.clone());
            move |_, _, cx| drop(browsers.update(cx, |browsers, cx| browsers.forget(browser, &site, cx)))
        });
        let words = div().min_w_0().truncate().text_size(app.font_meta).line_height(app.line_meta).text_color(app.text_soft).child(site.clone());
        h_flex().max_w_full().pl(px(8.)).gap(px(2.)).rounded(app.radius_md).bg(app.hover).child(words).child(cross)
    });
    let list = h_flex().w_full().flex_wrap().gap(px(6.)).children(plates);
    (!status.sites.is_empty()).then(|| v_flex().w_full().gap(px(6.)).child(widgets::muted(t(cx, SITES), app)).child(list))
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

    use super::*;

    #[test]
    fn what_is_said_of_these_browsers_is_said_in_every_language() {
        let words = [OFFER, NO_SESSION, SHARE, REFUSE, ALWAYS, SHARED, END, STILL, TITLE, ABOUT, MISSING, WAITS, JOINED, FOLDER, SITES, FORGETS, NOT_SET];
        assert_eq!(crate::strings::tests::untranslated(words), [""; 0]);
        assert_eq!(crate::strings::tests::untranslated(Browser::ALL.map(way_in)), [""; 0]);
    }
}
