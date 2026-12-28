//! "Allot to agents" (docs/adr/0035): Coy asks a model once which agents need which plugins, the page shows what would become of each and
//! why, and the person takes it over or leaves it. The answer may take minutes: the question goes on while the person is elsewhere, and
//! what was answered is there until they have seen to it.

use gpui_kit::component::{Icon, IconName, Sizable, Size, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::{Value, json};

use super::{PluginsPanel, View};
use crate::account::error_text;
use crate::allotment::{By, Members, NOBODY_FITS, Who, reason};
use crate::extensions::{button, head, text, title};
use crate::skills::back_button;
use crate::strings::{I18n, t};
use crate::theme::AppTheme;
use crate::widgets::{self, Look};
use crate::working_mark::WorkingMark;

/// The key under which the question about all plugins waits for the core.
const ALL: &str = "allot all";

/// What would become of a plugin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fate {
    Changes,
    /// It is with the right agents already.
    Stays,
    /// The person chose, and Coy leaves that alone.
    Kept,
    /// The answer named nobody that there is.
    Undecided,
}

/// A row of the answer.
#[derive(Clone, Debug, PartialEq)]
struct Offer {
    plugin: String,
    title: String,
    now: Who,
    then: Who,
    why: String,
    fate: Fate,
}

impl Offer {
    fn read(row: &Value) -> Offer {
        let fate = match (row["kept"] == true, row["undecided"] == true, row["changes"] == true) {
            (true, ..) => Fate::Kept,
            (_, true, _) => Fate::Undecided,
            (_, _, true) => Fate::Changes,
            _ => Fate::Stays,
        };
        let (now, then) = (Who::read(&row["agents"]), Who::read(&row["proposed"]));
        Offer { plugin: text(row, "plugin"), title: text(row, "title"), now, then, why: text(row, "why"), fate }
    }

    fn list(answer: &Value) -> Vec<Offer> {
        answer["plugins"].as_array().into_iter().flatten().map(Offer::read).collect()
    }
}

/// Whether what was `taken` over is what was `shown`. A plugin or an agent that changed in between has the core ask anew. One that the
/// person decided about in between is no surprise to them.
fn as_shown(shown: &[Offer], taken: &[Offer]) -> bool {
    let same = |offer: &Offer| shown.iter().any(|it| it.plugin == offer.plugin && it.then == offer.then);
    taken.iter().filter(|offer| offer.fate != Fate::Kept).all(same)
}

#[derive(Clone, Debug, PartialEq)]
enum Stage {
    Asking,
    /// Nothing is changed yet.
    Shown(Vec<Offer>),
    Taking(Vec<Offer>),
    /// It is done, and otherwise than it was shown.
    Otherwise(Vec<Offer>),
    Failed(Option<&'static str>),
}

impl Stage {
    /// Whether it goes on, or waits for the person.
    fn is_open(&self) -> bool {
        match self {
            Stage::Asking | Stage::Taking(_) => true,
            Stage::Shown(offers) => changes(offers),
            Stage::Otherwise(_) | Stage::Failed(_) => false,
        }
    }
}

fn changes(offers: &[Offer]) -> bool {
    offers.iter().any(|offer| offer.fate == Fate::Changes)
}

/// The question about all plugins, and what became of it.
pub struct Allotting {
    stage: Stage,
    /// The link to the core that was asked. Another core knows nothing of it.
    link: usize,
}

impl PluginsPanel {
    /// The question about all plugins, as long as the core is there that was asked.
    pub(super) fn allotting(&self, cx: &App) -> Option<&Allotting> {
        self.allotting.as_ref().filter(|allotting| allotting.link == self.lists.read(cx).link())
    }

    fn stage(&mut self, stage: Stage, cx: &mut Context<Self>) {
        if let Some(allotting) = &mut self.allotting {
            allotting.stage = stage;
        }
        cx.notify();
    }

    /// The person leaves the page of the question. An answer stays for later as long as there is something to do about it.
    pub(super) fn leave_allotting(&mut self) {
        self.allotting = self.allotting.take().filter(|allotting| allotting.stage.is_open());
    }

    /// The question is on the screen, and is asked if it was not yet.
    fn open_allotting(&mut self, cx: &mut Context<Self>) {
        if self.allotting(cx).is_none() {
            self.ask_for_all(cx);
        }
        self.turn(View::Allotting, cx);
    }

    fn ask_for_all(&mut self, cx: &mut Context<Self>) {
        let link = self.lists.read(cx).link();
        self.allotting = Some(Allotting { stage: Stage::Asking, link });
        let asked = self.lists.update(cx, |lists, cx| lists.change(ALL, None, "plugins/allotAgents", json!({ "apply": false }), cx));
        cx.spawn(async move |this, cx| {
            let answer = asked.await;
            let _ = this.update(cx, |panel, cx| {
                if panel.allotting(cx).is_none_or(|allotting| allotting.link != link) {
                    return;
                }
                match answer {
                    Some(Ok(answer)) => panel.stage(Stage::Shown(Offer::list(&answer)), cx),
                    Some(Err(error)) => panel.stage(Stage::Failed(reason(&error_text(&error))), cx),
                    None => panel.allotting = None,
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Has it stand as it is shown.
    fn take_over(&mut self, cx: &mut Context<Self>) {
        let Some(Allotting { stage: Stage::Shown(offers), link }) = self.allotting(cx) else { return };
        let (offers, link) = (offers.clone(), *link);
        // One that was installed since then is not on the page, and none of these is there any more that was removed.
        let there =
            self.lists.read(cx).plugins.iter().flatten().filter(|plugin| plugin.is_offered() && plugin.is_coys_to_allot()).map(|plugin| plugin.id.as_str());
        let there: Vec<&str> = there.filter(|id| offers.iter().any(|offer| offer.plugin == *id)).collect();
        let params = json!({ "apply": true, "plugins": there });
        let asked = self.lists.update(cx, |lists, cx| lists.change(ALL, None, "plugins/allotAgents", params, cx));
        self.stage(Stage::Taking(offers.clone()), cx);
        cx.spawn(async move |this, cx| {
            let answer = asked.await;
            let _ = this.update(cx, |panel, cx| {
                if panel.allotting(cx).is_none_or(|allotting| allotting.link != link) {
                    return;
                }
                match answer {
                    Some(Ok(answer)) => panel.taken_over(&offers, Offer::list(&answer), cx),
                    Some(Err(error)) => {
                        panel.stage(Stage::Shown(offers), cx);
                        let why = reason(&error_text(&error)).map(|why| t(cx, why));
                        panel.lists.update(cx, |lists, cx| lists.fail(t(cx, NOT_ALLOTTED), why, cx));
                    }
                    None => panel.allotting = None,
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn taken_over(&mut self, shown: &[Offer], taken: Vec<Offer>, cx: &mut Context<Self>) {
        if !as_shown(shown, &taken) {
            return self.stage(Stage::Otherwise(taken), cx);
        }
        self.allotting = None;
        if matches!(self.view, View::Allotting) {
            self.turn(View::List, cx);
        }
        if matches!(self.view, View::List) {
            self.done = Some(t(cx, "The plugins are allotted to the agents."));
        }
    }

    // ── what is drawn ──

    /// The way to the question, which says how it stands.
    pub(super) fn allot_button(&self, app: &AppTheme, cx: &mut Context<Self>) -> Stateful<Div> {
        let connected = self.lists.read(cx).core().is_some();
        let works = || WorkingMark::new(app.status_running).with_size(Size::Size(px(12.))).into_any_element();
        let waits = |ink: Hsla| div().size(px(6.)).rounded_full().bg(ink).into_any_element();
        let (words, mark) = match self.allotting(cx).map(|allotting| &allotting.stage) {
            None => ("Allot to agents", None),
            Some(Stage::Asking) => ("Preparing a proposal…", Some(works())),
            Some(Stage::Taking(_)) => ("Applying…", Some(works())),
            Some(Stage::Shown(_) | Stage::Otherwise(_)) => ("See the proposal", Some(waits(app.status_running))),
            Some(Stage::Failed(_)) => ("Allotment failed", Some(waits(app.danger))),
        };
        // The mark goes before the words, which the button has already.
        button("allot-plugins", t(cx, words), Look::Plain, connected, app)
            .flex_row_reverse()
            .gap(px(6.))
            .children(mark)
            .when(connected, |button| button.on_click(cx.listener(|this, _, _, cx| this.open_allotting(cx))))
    }

    pub(super) fn allot_view(&self, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let Some(Allotting { stage, .. }) = self.allotting(cx) else { return div().into_any_element() };
        let connected = self.lists.read(cx).core().is_some();
        let again = |words: &'static str, cx: &mut Context<Self>| {
            button("allot-again", t(cx, words), Look::Plain, connected, app)
                .when(connected, |button| button.on_click(cx.listener(|this, _, _, cx| this.ask_for_all(cx))))
        };
        let buttons: Vec<Stateful<Div>> = match stage {
            Stage::Asking => Vec::new(),
            Stage::Failed(_) => vec![again("Try again", cx)],
            Stage::Shown(offers) if changes(offers) => {
                let take = button("take-allotment", t(cx, "Apply"), Look::Primary, connected, app);
                vec![again("Ask again", cx), take.when(connected, |button| button.on_click(cx.listener(|this, _, _, cx| this.take_over(cx))))]
            }
            Stage::Shown(_) => vec![again("Ask again", cx)],
            Stage::Taking(_) => vec![button("take-allotment", t(cx, "Applying…"), Look::Primary, false, app)],
            Stage::Otherwise(_) => {
                vec![button("allotment-seen", t(cx, "Done"), Look::Primary, true, app).on_click(cx.listener(|this, _, _, cx| this.back(cx)))]
            }
        };
        let top = h_flex()
            .w_full()
            .gap(px(8.))
            .child(back_button(cx.listener(|this, _, _, cx| this.back(cx)), app, cx))
            .child(head(t(cx, "Allot to agents"), app).flex_1())
            .children(buttons);
        let page = v_flex().w_full().gap(px(16.)).child(top);
        let page = match stage {
            Stage::Asking => {
                let mark = div().h(app.line_ui).flex().items_center().flex_none().child(WorkingMark::new(app.status_running).with_size(Size::Size(px(14.))));
                let words = v_flex().flex_1().min_w_0().gap(px(4.)).child(title(t(cx, LOOKING), app)).child(widgets::muted(t(cx, PATIENCE), app));
                let row = h_flex().w_full().items_start().py(px(20.)).gap(px(10.)).child(mark).child(words);
                page.child(widgets::card(vec![row.into_any_element()], app))
            }
            Stage::Failed(why) => page.child(widgets::error_notice(t(cx, NOT_ALLOTTED), why.map(|why| t(cx, why)), app)),
            Stage::Shown(offers) | Stage::Taking(offers) => {
                page.child(widgets::muted(t(cx, if changes(offers) { ABOUT } else { "No plugin has to change." }), app)).children(self.offers(offers, app, cx))
            }
            Stage::Otherwise(offers) => page.child(widgets::warning_notice(t(cx, DECIDED_ANEW), app)).children(self.offers(offers, app, cx)),
        };
        page.into_any_element()
    }

    /// What changes, each with the reason, and below it in short what does not.
    fn offers(&self, offers: &[Offer], app: &AppTheme, cx: &App) -> Vec<Div> {
        let Some(members) = self.members(cx) else { return Vec::new() };
        let (change, stay): (Vec<&Offer>, Vec<&Offer>) = offers.iter().partition(|offer| offer.fate == Fate::Changes);
        let changes = change.iter().enumerate().map(|(at, offer)| self.change(offer, &members, at + 1 == change.len(), app, cx)).collect();
        let stays = stay.iter().enumerate().map(|(at, offer)| self.stay(offer, &members, at + 1 == stay.len(), app, cx)).collect();
        let changes = (!change.is_empty()).then(|| widgets::group(t(cx, "What changes"), None, changes, app).gap(px(10.)));
        let stays = (!stay.is_empty()).then(|| widgets::group(t(cx, "What stays as it is"), None, stays, app).gap(px(10.)));
        changes.into_iter().chain(stays).collect()
    }

    fn who_words(&self, offer: &Offer, who: &Who, members: &Members, cx: &App) -> SharedString {
        let brings = self.plugin(&offer.plugin, cx).is_some_and(|plugin| plugin.brings_agents());
        members.in_words(who, brings, &cx.global::<I18n>().0).into()
    }

    fn change(&self, offer: &Offer, members: &Members, last: bool, app: &AppTheme, cx: &App) -> AnyElement {
        let (now, then) = (self.who_words(offer, &offer.now, members, cx), self.who_words(offer, &offer.then, members, cx));
        let arrow = div().h(app.line_ui).flex().items_center().flex_none();
        let arrow = arrow.child(Icon::new(IconName::ArrowRight).size(px(14.)).text_color(app.icon_muted));
        let words = |words: SharedString, ink: Hsla| div().text_size(app.font_ui).line_height(app.line_ui).text_color(ink).child(words);
        let step = h_flex()
            .w_full()
            .items_start()
            .gap(px(10.))
            .child(words(now, app.text_muted).max_w(relative(0.45)))
            .child(arrow)
            .child(words(then, app.text).flex_1().min_w_0());
        v_flex()
            .w_full()
            .py(px(14.))
            .gap(px(4.))
            .when(!last, |row| row.border_b_1().border_color(app.border_muted))
            .child(title(&offer.title, app).truncate())
            .child(step)
            .children((!offer.why.is_empty()).then(|| widgets::muted(&offer.why, app)))
            .into_any_element()
    }

    fn stay(&self, offer: &Offer, members: &Members, last: bool, app: &AppTheme, cx: &App) -> AnyElement {
        let why = match offer.fate {
            Fate::Kept => Some((By::Person.words(), app.text_muted)),
            Fate::Undecided => Some((NOBODY_FITS, app.text_soft)),
            Fate::Changes | Fate::Stays => None,
        };
        let who = self.who_words(offer, &offer.now, members, cx);
        let words =
            v_flex().flex_1().min_w_0().gap(px(2.)).child(title(&offer.title, app).truncate().text_color(app.text_soft)).child(widgets::muted(who, app));
        h_flex()
            .w_full()
            .items_start()
            .py(px(12.))
            .gap(px(24.))
            .when(!last, |row| row.border_b_1().border_color(app.border_muted))
            .child(words)
            .children(why.map(|(why, ink)| widgets::muted(t(cx, why), app).line_height(app.line_ui).flex_none().max_w(relative(0.5)).text_color(ink)))
            .into_any_element()
    }
}

const NOT_ALLOTTED: &str = "The plugins could not be allotted.";
const LOOKING: &str = "Looking at the plugins and the roles of the agents…";
const PATIENCE: &str = "This can take longer than a minute. It goes on while you are on another page.";
const ABOUT: &str = "This is a proposal from what each plugin does and the roles of the agents. Once you apply it, it holds for new conversations.";
const DECIDED_ANEW: &str = "Plugins or agents have changed in the meantime, so the plugins were allotted anew. This holds now:";

#[cfg(test)]
mod tests {
    use coy_i18n::{Locale, Strings};
    use serde_json::{Value, json};

    use super::{ABOUT, DECIDED_ANEW, Fate, LOOKING, NOT_ALLOTTED, Offer, PATIENCE, Stage, as_shown};
    use crate::allotment::Who;

    fn answer() -> Value {
        json!({ "applied": false, "plugins": [
            { "plugin": "docs-1a", "title": "Documents", "agents": null, "agentsBy": null, "changes": true, "proposed": ["writer"], "why": "It writes.", "kept": false, "undecided": false },
            { "plugin": "qt-2b", "title": "Qt", "agents": ["worker"], "agentsBy": "coy", "changes": false, "proposed": ["worker"], "why": "It builds.", "kept": false, "undecided": false },
            { "plugin": "mine-3c", "title": "Mine", "agents": [], "agentsBy": "person", "changes": false, "proposed": [], "why": "", "kept": true, "undecided": false },
            { "plugin": "odd-4d", "title": "Odd", "agents": null, "agentsBy": null, "changes": false, "proposed": null, "why": "", "kept": false, "undecided": true }] })
    }

    #[test]
    fn each_plugin_of_an_answer_changes_or_says_why_not() {
        let offers = Offer::list(&answer());
        assert_eq!(offers.iter().map(|offer| offer.fate).collect::<Vec<_>>(), [Fate::Changes, Fate::Stays, Fate::Kept, Fate::Undecided]);
        assert_eq!((&offers[0].now, &offers[0].then, offers[0].why.as_str()), (&Who::Everybody, &Who::These(vec!["writer".into()]), "It writes."));
        assert_eq!(offers[2].now, Who::These(Vec::new()));
        assert!(Offer::list(&json!({})).is_empty());
    }

    #[test]
    fn what_was_taken_over_is_told_when_it_is_not_what_was_shown() {
        let shown = Offer::list(&answer());
        assert!(as_shown(&shown, &shown));
        assert!(as_shown(&shown, &shown[1..]), "one was removed in between");
        let mut other = shown.clone();
        other[0].then = Who::These(vec!["lead".into()]);
        assert!(!as_shown(&shown, &other), "its skills changed in between, and the model was asked again");
        other[0].fate = Fate::Kept;
        assert!(as_shown(&shown, &other), "the person has chosen for it in between");
        assert!(!as_shown(&shown[1..], &shown), "one that was not shown");
    }

    #[test]
    fn what_there_is_nothing_to_do_about_is_gone_once_it_was_seen() {
        let offers = Offer::list(&answer());
        assert!(Stage::Asking.is_open() && Stage::Shown(offers.clone()).is_open() && Stage::Taking(offers.clone()).is_open());
        assert!(!Stage::Shown(offers[1..].to_vec()).is_open(), "nothing changes");
        assert!(!Stage::Failed(None).is_open() && !Stage::Otherwise(offers).is_open());
    }

    #[test]
    fn the_words_kept_in_tables_are_in_the_catalogs() {
        let ko = Strings::new(Locale::Ko);
        let buttons =
            ["Allot to agents", "Preparing a proposal…", "Applying…", "See the proposal", "Allotment failed", "Apply", "Ask again", "Try again", "Done"];
        for text in [NOT_ALLOTTED, LOOKING, PATIENCE, ABOUT, DECIDED_ANEW, "No plugin has to change."].into_iter().chain(buttons) {
            assert_ne!(ko.t(text), text);
        }
    }
}
