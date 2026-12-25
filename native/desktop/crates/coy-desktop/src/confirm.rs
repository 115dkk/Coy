//! The question before something is lost or lasts: a session is deleted, a server removed, deletion by age turned on. All of them are
//! asked here, so that the keys mean the same in each. The focus starts on Cancel, Tab moves it, Escape cancels, and Enter presses the
//! button that has it. The Kit's own buttons of an alert dialog will not do: there Enter confirms wherever the focus is.
//!
//! A new name for a session or a phone is asked for here too: there Enter in the field means it.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::component::WindowExt;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::*;

use crate::strings::t;

pub struct Question {
    pub title: SharedString,
    pub about: SharedString,
    /// What the button that goes ahead says, and how it looks: red where something is lost.
    pub confirm: SharedString,
    pub look: ButtonVariant,
}

/// Asks, and runs `act` once the person has pressed the button that goes ahead.
pub fn ask(question: Question, window: &mut Window, cx: &mut App, act: impl FnOnce(&mut Window, &mut App) + 'static) {
    let Question { title, about, confirm, look } = question;
    ask_which(Choice { title, about, more: None, ways: vec![(confirm, look)] }, window, cx, move |_, window, cx| act(window, cx));
}

/// Draws what stands below the sentence of a question.
pub type More = Rc<dyn Fn(&mut App) -> AnyElement>;

/// A question with more than one way to go ahead.
pub struct Choice {
    pub title: SharedString,
    /// Empty where all is said by `more`.
    pub about: SharedString,
    pub more: Option<More>,
    /// What each button says, and how it looks.
    pub ways: Vec<(SharedString, ButtonVariant)>,
}

/// Asks, and runs `act` with the place of the way that the person has pressed.
pub fn ask_which(choice: Choice, window: &mut Window, cx: &mut App, act: impl FnOnce(usize, &mut Window, &mut App) + 'static) {
    ask_for(choice, window, cx, move |way, window, cx| {
        if let Some(way) = way {
            act(way, window, cx);
        }
    });
}

/// The same, and `act` hears as well when the person goes no way.
pub fn ask_for(choice: Choice, window: &mut Window, cx: &mut App, act: impl FnOnce(Option<usize>, &mut Window, &mut App) + 'static) {
    let cancel = t(cx, "Cancel");
    // The first answer takes it: the buttons are still there while the dialog fades out.
    let act = Rc::new(Cell::new(Some(act)));
    window.open_alert_dialog(cx, move |alert, _, cx| {
        let press = |way: Option<usize>| {
            let act = act.clone();
            move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                let Some(act) = act.take() else { return };
                window.close_dialog(cx);
                act(way, window, cx);
            }
        };
        // The focus starts on the first of them.
        let ways = choice.ways.iter().enumerate();
        let ways = ways.map(|(at, (label, look))| Button::new(("confirm", at)).label(label.clone()).with_variant(*look).on_click(press(Some(at))));
        let buttons = DialogFooter::new().child(Button::new("cancel").label(cancel.clone()).on_click(press(None))).children(ways);
        let act = act.clone();
        let alert = alert.title(choice.title.clone());
        let alert = if choice.about.is_empty() { alert } else { alert.description(choice.about.clone()) };
        alert
            .children(choice.more.as_ref().map(|more| more(cx)))
            .footer(buttons)
            // The dialog takes Enter before the buttons see it. It goes on to the one with the focus.
            .on_ok(|_, _, cx| {
                cx.propagate();
                false
            })
            .on_cancel(move |_, window, cx| {
                if let Some(act) = act.take() {
                    act(None, window, cx);
                }
                true
            })
    });
}

/// Asks for another name in the place of `name`, and runs `act` with it. A blank one changes nothing.
pub fn ask_name(title: SharedString, name: SharedString, window: &mut Window, cx: &mut App, act: impl Fn(String, &mut Window, &mut App) + 'static) {
    let field = cx.new(|cx| InputState::new(window, cx).default_value(name));
    field.update(cx, |field, cx| {
        field.select_all(window, cx);
        field.focus(window, cx);
    });
    let (ok, cancel) = (t(cx, "Rename"), t(cx, "Cancel"));
    let named = field.clone();
    let rename = Rc::new(move |window: &mut Window, cx: &mut App| {
        let name = named.read(cx).value().trim().to_owned();
        if !name.is_empty() {
            act(name, window, cx);
        }
    });
    window.open_alert_dialog(cx, move |alert, _, _| {
        let (pressed, entered, field) = (rename.clone(), rename.clone(), field.clone());
        let buttons = DialogFooter::new().child(Button::new("cancel").label(cancel.clone()).on_click(|_, window, cx| window.close_dialog(cx))).child(
            Button::new("rename").label(ok.clone()).primary().on_click(move |_, window, cx| {
                window.close_dialog(cx);
                pressed(window, cx);
            }),
        );
        // The dialog takes Enter before the buttons see it. Only in the name field does it rename; else it goes on to the button.
        alert.title(title.clone()).child(Input::new(&field)).footer(buttons).on_ok(move |_, window, cx| {
            if field.focus_handle(cx).is_focused(window) {
                entered(window, cx);
                return true;
            }
            cx.propagate();
            false
        })
    });
}

#[allow(clippy::disallowed_methods, reason = "a test may wait")]
#[cfg(test)]
mod tests {
    /// In a dialog of the Kit that is opened past `ask`, Enter confirms while the focus is on Cancel.
    #[test]
    fn every_question_is_asked_here() {
        let src = concat!(env!("CARGO_MANIFEST_DIR"), "/src");
        let files = crate::sources(src.as_ref());
        let mut past: Vec<String> = Vec::new();
        for file in files.into_iter().filter(|file| !file.ends_with("confirm.rs")) {
            let opened = std::fs::read_to_string(&file).unwrap().matches("open_alert_dialog(").count();
            past.extend(std::iter::repeat_n(file.file_name().unwrap().to_string_lossy().into_owned(), opened));
        }
        assert!(past.is_empty(), "{past:?}");
    }
}
