//! Settings, General, Sign-ins from Firefox (docs/adr/0057): the person names a site, and its sign-in comes over from their own Firefox into the tabs
//! that they choose. The core gives no list of what Firefox has, for that would be the person's history. What stands below the field is what they
//! have taken over themselves.

use std::sync::Arc;

use coy_i18n::Arg;
use gpui_kit::component::button::ButtonVariant;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::select::Select;
use gpui_kit::component::{IconName, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use mixdog_app_protocol::v2::browser_sign_ins::{
    BrowserSignIn, BrowserSignInTarget, BrowserSignIns, BrowserSignInsForgetParams, BrowserSignInsTakeParams, BrowserSignInsTakeResult,
};
use mixdog_app_server_client::engine::Client;
use mixdog_app_server_client::{CallOptions, ClientError, ProtocolClientExt};
use serde_json::{Value, json};

use crate::about_you::{Choice, List, list};
use crate::account::error_text;
use crate::confirm::{self, Question};
use crate::connection::Core;
use crate::strings::{I18n, local_time, t, t_with};
use crate::theme::AppTheme;
use crate::widgets::{self, Look};
use crate::workbench::side::{reachable, small_button};

const READ: &str = "browser/signIns/read";
const TAKE: &str = "browser/signIns/take";
const FORGET: &str = "browser/signIns/forget";

const TITLE: &str = "Sign-ins from Firefox";
const ABOUT: &str = "Sites where you are signed in with Firefox open signed in here too. \
                     Some sites sign you out of Firefox when the same sign-in is used in a second browser.";
const SITE: &str = "Site";
const LIKE: &str = "github.com";
const WHERE: &str = "Where the sign-in is used";
/// Whose tabs get it: the id in the list, and its name. The first one is chosen until the person chooses another.
const PLACES: [(&str, &str); 3] = [("agents", "Tabs of agents"), ("person", "Your own page tabs"), ("both", "All tabs")];
const IMPORT: &str = "Import";
const IMPORTING: &str = "Importing…";
const AGAIN: &str = "Import again";
const IS_HERE: &str = "The cookies of {{site}} are here now. Open the site to see whether you are signed in.";
const SINCE: &str = "{{place}}, imported {{time}}";
const NOT_SAVED: &str = "Not saved yet. Close all open pages. If none is open, import it again.";

const DELETE: &str = "Delete the sign-in of {{site}}";
const DELETES: &str = "Deletes the cookies and site data of this site from {{place}}.";
const GOES: &str = "Delete";
const STAYS: &str = "The sign-in could not be deleted.";

const NO_SITE: &str = "Enter the address of a site, such as github.com.";
const NO_FIREFOX: &str = "Firefox has no saved sign-ins on this computer.";
const NOTHING: &str = "Firefox has no saved sign-in for {{site}}. Sign in there with Firefox, choose to stay signed in, and then import it here.";
const BUSY: &str = "Another import is still running.";
const FAILED: &str = "The sign-in could not be imported.";

fn targets(place: &str) -> Vec<BrowserSignInTarget> {
    match place {
        "person" => vec![BrowserSignInTarget::Person],
        "both" => vec![BrowserSignInTarget::Agents, BrowserSignInTarget::Person],
        _ => vec![BrowserSignInTarget::Agents],
    }
}

/// The name of the tabs that have a sign-in.
fn place(targets: &[BrowserSignInTarget]) -> &'static str {
    let [agents, person] = [BrowserSignInTarget::Agents, BrowserSignInTarget::Person].map(|target| targets.contains(&target));
    PLACES[if agents && person { 2 } else { usize::from(person) }].1
}

/// The sentence for what the core said against an import, and whether the core's own words say more.
fn why_not(error: &ClientError) -> (&'static str, bool) {
    let ClientError::Rpc(rpc) = error else { return (FAILED, true) };
    match rpc.data.as_ref().and_then(|data| data["code"].as_str()) {
        Some("badSite") => (NO_SITE, false),
        Some("noFirefox") => (NO_FIREFOX, false),
        Some("nothing") => (NOTHING, false),
        Some("busy") => (BUSY, false),
        Some("engine") => (FAILED, false),
        _ => (FAILED, true),
    }
}

/// How the last thing went that the person did here.
enum Said {
    IsHere(SharedString),
    Failed(SharedString, Option<SharedString>),
}

/// What is on its way.
#[derive(Clone, PartialEq)]
enum Doing {
    /// What was typed.
    Typed,
    /// A site that is there already.
    Again(String),
    Deletes(String),
}

pub struct SignIns {
    core: Option<Core>,
    /// `None` until the core has said, and from a core that knows nothing of them.
    known: Option<BrowserSignIns>,
    site: Entity<InputState>,
    place: List,
    doing: Option<Doing>,
    said: Option<Said>,
    _subscription: Subscription,
}

impl SignIns {
    pub fn new(core: Option<Core>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let site = cx.new(|cx| InputState::new(window, cx).placeholder(LIKE));
        let _subscription = cx.subscribe_in(&site, window, |this, _, event: &InputEvent, window, cx| match event {
            // Its button is ready once something was typed.
            InputEvent::Change => cx.notify(),
            InputEvent::PressEnter { .. } => this.take_typed(window, cx),
            _ => {}
        });
        let places = PLACES.map(|(id, name)| (id.to_owned(), name.to_owned()));
        let place = list(Choice::plain(&places, cx), Some(PLACES[0].0), window, cx);
        let mut sign_ins = SignIns { core, known: None, site, place, doing: None, said: None, _subscription };
        sign_ins.read(cx);
        sign_ins
    }

    pub fn set_core(&mut self, core: Option<Core>, cx: &mut Context<Self>) {
        (self.core, self.known, self.doing, self.said) = (core, None, None, None);
        self.read(cx);
        cx.notify();
    }

    /// The page comes on the screen.
    pub fn shown(&mut self, cx: &mut Context<Self>) {
        self.said = None;
        self.read(cx);
    }

    /// Whether there is something to show: a Firefox, or what came from one.
    pub fn is_there(&self) -> bool {
        self.known.as_ref().is_some_and(|known| known.firefox || !known.taken.is_empty())
    }

    /// Runs `asks` against the core, and hands on what it said if that core is still the one.
    fn ask<T: Send + 'static>(
        &self,
        asks: impl Future<Output = Result<T, ClientError>> + Send + 'static,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, Result<T, ClientError>, &mut Context<Self>) + 'static,
    ) {
        let Some(core) = self.core.clone() else { return };
        let asked = core.spawn(asks);
        cx.spawn(async move |this, cx| {
            let answer = asked.await;
            let _ = this.update(cx, |this, cx| {
                let same = this.core.as_ref().is_some_and(|now| Arc::ptr_eq(&now.client, &core.client));
                if let Some(answer) = answer.filter(|_| same) {
                    then(this, answer, cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn read(&mut self, cx: &mut Context<Self>) {
        let Some(core) = &self.core else { return };
        let client = core.client.clone();
        let asks = async move { client.call_typed::<_, BrowserSignIns>(READ, &json!({}), CallOptions::default()).await };
        self.ask(asks, cx, |this, answer, _| match answer {
            Ok(known) => this.known = Some(known),
            Err(error) => log::debug!("{READ}: {error}"),
        });
    }

    fn take_typed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let site = self.site.read(cx).value().trim().to_owned();
        if site.is_empty() {
            return self.site.update(cx, |field, cx| field.focus(window, cx));
        }
        let place = self.place.read(cx).selected_value().cloned().unwrap_or_default();
        self.take(Doing::Typed, site, targets(&place), window, cx);
    }

    fn take(&mut self, doing: Doing, site: String, targets: Vec<BrowserSignInTarget>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(core) = self.core.as_ref().filter(|_| self.doing.is_none()) else { return };
        let client = core.client.clone();
        let typed = doing == Doing::Typed;
        (self.doing, self.said) = (Some(doing), None);
        cx.notify();
        let params = BrowserSignInsTakeParams { site: site.clone(), targets };
        let asks = async move { client.call_typed::<_, BrowserSignInsTakeResult>(TAKE, &params, CallOptions::default()).await };
        let window = window.window_handle();
        self.ask(asks, cx, move |this, answer, cx| {
            this.doing = None;
            this.said = Some(match answer {
                Ok(taken) => {
                    if typed {
                        let field = this.site.clone();
                        cx.defer(move |cx| drop(window.update(cx, |_, window, cx| field.update(cx, |field, cx| field.set_value("", window, cx)))));
                    }
                    Said::IsHere(t_with(cx, IS_HERE, &[("site", Arg::Str(&taken.site))]))
                }
                Err(error) => {
                    log::warn!("{TAKE}: {error}");
                    let (why, more) = why_not(&error);
                    Said::Failed(t_with(cx, why, &[("site", Arg::Str(&site))]), more.then(|| error_text(&error).into()))
                }
            });
            // Also where it failed: one engine may have it and the other not.
            this.read(cx);
        });
    }

    fn delete(&mut self, row: &BrowserSignIn, cx: &mut Context<Self>) {
        let Some(core) = self.core.as_ref().filter(|_| self.doing.is_none()) else { return };
        let asks = Core::forget_sign_in(core.client.clone(), row.clone());
        (self.doing, self.said) = (Some(Doing::Deletes(row.site.clone())), None);
        cx.notify();
        self.ask(asks, cx, |this, answer, cx| {
            this.doing = None;
            if let Err(error) = answer {
                log::warn!("{FORGET}: {error}");
                this.said = Some(Said::Failed(t(cx, STAYS), Some(error_text(&error).into())));
            }
            this.read(cx);
        });
    }

    /// The field for a site, whose tabs get it, and the button. How it went stands right below, however long the list is.
    fn form(&self, last: bool, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let typed = !self.site.read(cx).value().trim().is_empty();
        let ready = typed && self.core.is_some() && self.doing.is_none();
        let words = if self.doing == Some(Doing::Typed) { IMPORTING } else { IMPORT };
        let button = widgets::button("import-sign-in", t(cx, words), Look::Primary, ready, app)
            .when(ready, |button| button.on_click(cx.listener(|this, _, window, cx| this.take_typed(window, cx))));
        let place = Select::new(&self.place).id("sign-in-place").accessibility_label(t(cx, WHERE)).menu_width(px(200.));
        // All as high as the field, so that their middles and the labels above them stand in one line.
        let high = |control: AnyElement| h_flex().w_full().h(px(32.)).child(control);
        let part = |name: &str, control: AnyElement, cx: &App| v_flex().gap(px(6.)).child(widgets::muted(t(cx, name), app)).child(high(control));
        let site = part(SITE, widgets::field(&self.site, app).into_any_element(), cx).flex_1().min_w(px(200.));
        let place = part(WHERE, div().w_full().h(px(28.)).child(place).into_any_element(), cx).w(px(200.)).max_w_full();
        let said = self.said.as_ref().map(|said| match said {
            Said::IsHere(words) => widgets::success_notice(words.clone(), app),
            Said::Failed(words, more) => widgets::error_notice(words.clone(), more.clone(), app),
        });
        let fields = h_flex().w_full().flex_wrap().items_end().gap(px(12.)).child(site).child(place).child(h_flex().h(px(32.)).child(button));
        v_flex()
            .w_full()
            .gap(px(12.))
            .py(px(14.))
            .when(!last, |row| row.border_b_1().border_color(app.border_muted))
            .child(fields)
            .children(said)
            .into_any_element()
    }

    /// A site that was taken over.
    fn row(&self, at: usize, row: &BrowserSignIn, last: bool, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let ready = self.core.is_some() && self.doing.is_none();
        let comes = self.doing == Some(Doing::Again(row.site.clone()));
        let place = t(cx, place(&row.targets));
        let time = local_time(&cx.global::<I18n>().0, row.at).map(|at| at.full).unwrap_or_default();
        let help = if row.pending { t(cx, NOT_SAVED) } else { t_with(cx, SINCE, &[("place", Arg::Str(&place)), ("time", Arg::Str(&time))]) };
        let again = widgets::button(("sign-in-again", at), t(cx, if comes { IMPORTING } else { AGAIN }), Look::Plain, ready, app).when(ready, |button| {
            let row = row.clone();
            button.on_click(cx.listener(move |this, _, window, cx| {
                this.take(Doing::Again(row.site.clone()), row.site.clone(), row.targets.clone(), window, cx);
            }))
        });
        let label = t_with(cx, DELETE, &[("site", Arg::Str(&row.site))]);
        let cross = reachable(small_button(("sign-in-delete", at), IconName::Close, label.clone(), ready, app), app).when(ready, |button| {
            let row = row.clone();
            button.on_click(cx.listener(move |_, _, window, cx| {
                let (this, row) = (cx.entity().downgrade(), row.clone());
                let about = t_with(cx, DELETES, &[("place", Arg::Str(&place))]);
                let question = Question { title: label.clone(), about, confirm: t(cx, GOES), look: ButtonVariant::Danger };
                confirm::ask(question, window, cx, move |_, cx| drop(this.update(cx, |this, cx| this.delete(&row, cx))));
            }))
        });
        let buttons = h_flex().gap(px(6.)).child(again).child(cross);
        widgets::setting(row.site.clone().into(), Some(help), buttons, last, app)
    }
}

impl Core {
    /// Each target has engines of its own, and is asked by itself.
    async fn forget_sign_in(client: Arc<Client>, row: BrowserSignIn) -> Result<(), ClientError> {
        for target in row.targets {
            let params = BrowserSignInsForgetParams { site: row.site.clone(), target };
            client.call_typed::<_, Value>(FORGET, &params, CallOptions::default()).await?;
        }
        Ok(())
    }
}

impl Render for SignIns {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let taken = self.known.as_ref().map(|known| known.taken.clone()).unwrap_or_default();
        let mut rows = vec![self.form(taken.is_empty(), &app, cx)];
        rows.extend(taken.iter().enumerate().map(|(at, row)| self.row(at, row, at + 1 == taken.len(), &app, cx)));
        let heading = v_flex().w_full().gap(px(4.)).child(widgets::heading(t(cx, TITLE), &app)).child(widgets::muted(t(cx, ABOUT), &app));
        widgets::group_under(heading, rows, &app)
    }
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

    use super::*;

    #[test]
    fn the_tabs_that_were_chosen_are_named_again_in_the_row() {
        for (id, name) in PLACES {
            assert_eq!(place(&targets(id)), name);
        }
        assert_eq!(targets(""), [BrowserSignInTarget::Agents], "agents alone, until something else was chosen");
    }

    #[test]
    fn the_core_says_why_with_a_code() {
        let said = |code: &str| {
            let data = json!({ "reason": "domainError", "domain": "browser/signIns", "code": code, "message": null });
            why_not(&ClientError::Rpc(serde_json::from_value(json!({ "code": -32600, "message": "x", "data": data })).unwrap()))
        };
        assert_eq!(["badSite", "noFirefox", "nothing", "busy", "engine"].map(|code| said(code).0), [NO_SITE, NO_FIREFOX, NOTHING, BUSY, FAILED]);
        assert_eq!(said("other"), (FAILED, true), "one that this program does not know shows the core's words");
    }

    #[test]
    fn what_is_said_of_a_sign_in_is_said_in_every_language() {
        // A site is a "Site" in French and in Portuguese too.
        let words = [TITLE, ABOUT, WHERE, IMPORT, IMPORTING, AGAIN, IS_HERE, SINCE, NOT_SAVED, DELETE, DELETES, GOES, STAYS];
        assert_eq!(crate::strings::tests::untranslated(words), [""; 0]);
        assert_eq!(crate::strings::tests::untranslated([NO_SITE, NO_FIREFOX, NOTHING, BUSY, FAILED]), [""; 0]);
        assert_eq!(crate::strings::tests::untranslated(PLACES.map(|(_, name)| name)), [""; 0]);
    }
}
