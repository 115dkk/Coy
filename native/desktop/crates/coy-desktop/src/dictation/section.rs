//! Settings, General: dictation. Whether the message field has the button, which model writes down what is said, the names that are often misheard,
//! and what all of it takes on the disk.

use std::time::Duration;

use coy_i18n::Arg;
use gpui_kit::component::button::ButtonVariant;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable, IconName, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::models::At;
use super::status::{Status, Vocabulary};
use super::{Dictation, NAME};
use crate::confirm::{self, Question};
use crate::extensions::title;
use crate::prefs::Prefs;
use crate::strings::{size, t, t_with};
use crate::theme::AppTheme;
use crate::widgets::{self, Look};
use crate::workbench::side::{reachable, small_button};

const SWITCH: &str = "Dictate into the message field";
const VOCABULARY: &str = "Vocabulary";
const NO_TERMS: &str = "No names or terms";
const LEFT_OUT: &str = "Left out, the list is too long";
const DISK: &str = "Disk usage";
const REMOVE_ALL: &str = "Remove all…";
const REMOVE_QUESTION: (&str, &str) = ("Remove all models for dictation", "This frees {{size}}. To dictate again, a model has to be downloaded again.");

/// The parts of the page that ask the core first are there after this. The person scrolls as they like then.
const SETTLED: Duration = Duration::from_millis(1_200);

/// A list stays as high as this, and is scrolled.
const LIST: Pixels = px(232.);
/// A line of the list is no wider than this, or its button stands far from its name.
const LINE: Pixels = px(600.);

pub struct Section {
    term: Entity<InputState>,
    list: ScrollHandle,
    /// The page that this is a part of.
    scroll: ScrollHandle,
    /// Somebody was led here, and it stays in view until what stands above it on the page has come.
    led: Option<Task<()>>,
    _follows: [Subscription; 3],
}

/// What is typed, as it goes on the list. `None` for nothing, and for what stands there already.
fn added(terms: &[String], typed: &str) -> Option<Vec<String>> {
    let typed = typed.trim();
    (!typed.is_empty() && terms.iter().all(|term| term != typed)).then(|| terms.iter().cloned().chain([typed.to_owned()]).collect())
}

impl Vocabulary {
    /// Each term, and whether there was room for it.
    fn lines(&self) -> impl Iterator<Item = (&String, bool)> {
        self.terms.iter().map(|term| (term, !self.dropped.contains(term)))
    }
}

impl Section {
    pub fn new(scroll: ScrollHandle, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hint = t(cx, "Name or term");
        let term = cx.new(|cx| InputState::new(window, cx).placeholder(hint));
        let dictation = Dictation::shared(cx);
        let follows = [
            cx.subscribe_in(&term, window, |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } => this.add(window, cx),
                InputEvent::Change => cx.notify(),
                _ => {}
            }),
            cx.observe(&dictation, |_, _, cx| cx.notify()),
            cx.observe_global::<Prefs>(|_, cx| cx.notify()),
        ];
        dictation.update(cx, Dictation::read);
        Section { term, list: ScrollHandle::new(), scroll, led: None, _follows: follows }
    }

    /// Moves the page so that this is seen.
    pub fn is_led_to(&mut self, cx: &mut Context<Self>) {
        self.led = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SETTLED).await;
            let _ = this.update(cx, |section, _| section.led = None);
        }));
        cx.notify();
    }

    fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (typed, shared) = (self.term.read(cx).value(), Dictation::shared(cx));
        let Some(terms) = shared.read(cx).status.as_ref().map(|status| added(&status.vocabulary.terms, &typed)) else { return };
        if let Some(terms) = terms {
            shared.update(cx, |dictation, cx| dictation.set_terms(terms, cx));
            self.list.scroll_to_bottom();
        }
        self.term.update(cx, |term, cx| {
            term.set_value("", window, cx);
            term.focus(window, cx);
        });
    }

    fn vocabulary(&self, status: &Status, last: bool, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let lines = status.vocabulary.lines().enumerate().map(|(at, (term, fits))| {
            let remove = small_button(("remove-term", at), IconName::Close, t_with(cx, "Remove {{name}}", &[("name", Arg::Str(term))]), true, app);
            let gone = term.clone();
            let remove = reachable(remove, app).on_click(cx.listener(move |_, _, _, cx| {
                Dictation::shared(cx).update(cx, |dictation, cx| {
                    let terms = dictation.status.iter().flat_map(|status| &status.vocabulary.terms).filter(|term| **term != gone).cloned().collect();
                    dictation.set_terms(terms, cx);
                });
            }));
            let ink = if fits { app.text } else { app.text_muted };
            let words = div().flex_1().min_w_0().truncate().text_size(app.font_ui).line_height(app.line_ui).text_color(ink).child(term.clone());
            let left_out = (!fits).then(|| widgets::muted(t(cx, LEFT_OUT), app).flex_none().text_color(app.warning));
            h_flex().w_full().h(px(32.)).flex_none().gap(px(8.)).pl(px(10.)).pr(px(4.)).child(words).children(left_out).child(remove)
        });
        let lines: Vec<_> = lines.collect();
        let list = v_flex().id("vocabulary").w_full().max_h(LIST).overflow_y_scroll().track_scroll(&self.list).rounded(app.radius_md).border_1();
        let list = list.border_color(app.border_muted);
        let list = if lines.is_empty() { list.child(widgets::muted(t(cx, NO_TERMS), app).px(px(10.)).py(px(8.))) } else { list.children(lines) };
        let ready = added(&status.vocabulary.terms, &self.term.read(cx).value()).is_some();
        let add = widgets::button("add-term", t(cx, "Add"), Look::Plain, ready, app).role(Role::Button);
        let add = add.when(ready, |button| button.on_click(cx.listener(|this, _, window, cx| this.add(window, cx))));
        let adder = h_flex().w_full().gap(px(8.)).child(div().flex_1().min_w_0().child(widgets::field(&self.term, app))).child(add);
        part(VOCABULARY, v_flex().w_full().max_w(LINE).gap(px(8.)).child(list).child(adder), last, app, cx)
    }

    fn disk(&self, status: &Status, free: bool, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let bytes = size(status.disk_bytes);
        let remove = widgets::button("remove-dictation", t(cx, REMOVE_ALL), Look::Danger, free, app).role(Role::Button);
        let asked = bytes.clone();
        let remove = remove.when(free, |button| {
            button.on_click(move |_, window, cx| {
                let (title, about) = REMOVE_QUESTION;
                let about = t_with(cx, about, &[("size", Arg::Str(&asked))]);
                let question = Question { title: t(cx, title), about, confirm: t(cx, "Remove"), look: ButtonVariant::Danger };
                confirm::ask(question, window, cx, |_, cx| Dictation::shared(cx).update(cx, |dictation, cx| dictation.remove("all", cx)));
            })
        });
        widgets::setting(t(cx, DISK), Some(bytes.into()), remove, true, app)
    }
}

/// A part of the card with its name over it.
fn part(name: &str, inside: Div, last: bool, app: &AppTheme, cx: &App) -> AnyElement {
    let part = v_flex().w_full().py(px(14.)).gap(px(8.)).when(!last, |part| part.border_b_1().border_color(app.border_muted));
    part.child(title(t(cx, name), app)).child(inside).into_any_element()
}

impl Render for Section {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let shared = Dictation::shared(cx);
        let (on, dictation) = (Dictation::is_on(cx), shared.read(cx));
        let (status, connected, free) = (dictation.status.clone(), dictation.core.is_some(), !dictation.is_busy());
        let switch = Switch::new("dictation").checked(on).disabled(!connected).on_click(|on: &bool, _, cx| {
            let on = *on;
            Dictation::shared(cx).update(cx, |dictation, cx| dictation.switch(on, cx));
        });
        // What is here can be removed also while the button is gone. Everything else is for whoever speaks.
        let takes_room = status.as_ref().is_some_and(|status| status.disk_bytes > 0);
        let spoken = status.as_ref().filter(|_| on);
        let mut rows = vec![widgets::setting(t(cx, SWITCH), None, switch, spoken.is_none() && !takes_room, &app)];
        if let Some(status) = spoken {
            let models = Dictation::models(&shared, At::Settings, &app, cx).map(|models| div().w_full().max_w(LINE).child(models));
            rows.extend(models.map(|models| part("Model", models, false, &app, cx)));
            rows.push(self.vocabulary(status, !takes_room, &app, cx));
        }
        rows.extend(status.as_ref().filter(|_| takes_room).map(|status| self.disk(status, free, &app, cx)));
        let led = self.led.is_some().then(|| widgets::shows_itself(self.scroll.clone()));
        div().relative().w_full().child(widgets::group(t(cx, NAME), None, rows, &app)).children(led)
    }
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

    use coy_i18n::{Locale, Strings};

    use super::super::status::Vocabulary;
    use super::{DISK, LEFT_OUT, NO_TERMS, REMOVE_ALL, REMOVE_QUESTION, SWITCH, VOCABULARY, added};

    #[test]
    fn a_term_goes_to_the_end_of_the_list_and_stands_there_once() {
        let terms = ["Coy".to_owned(), "WASAPI".to_owned()];
        assert_eq!(added(&terms, " 수파베이스 ").unwrap(), ["Coy", "WASAPI", "수파베이스"]);
        assert_eq!([added(&terms, "  "), added(&terms, "Coy")], [None, None]);
        assert_eq!(added(&terms, "coy").unwrap().len(), 3, "it is written as it is typed");
    }

    #[test]
    fn what_did_not_fit_is_marked() {
        let list = Vocabulary { terms: vec!["a".into(), "b".into()], dropped: vec!["b".into()] };
        assert_eq!(list.lines().map(|(_, fits)| fits).collect::<Vec<_>>(), [true, false]);
    }

    #[test]
    fn the_words_are_in_the_catalog() {
        let ko = Strings::new(Locale::Ko);
        for words in [SWITCH, VOCABULARY, NO_TERMS, LEFT_OUT, DISK, REMOVE_ALL, REMOVE_QUESTION.0, REMOVE_QUESTION.1, "Name or term", "Model"] {
            assert_ne!(ko.t(words), words);
        }
    }
}
