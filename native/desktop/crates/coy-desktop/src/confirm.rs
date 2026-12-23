//! The question before something is lost or lasts: a session is deleted, a server removed, deletion by age turned on. All of them are
//! asked here, so that the keys mean the same in each. The focus starts on Cancel, Tab moves it, Escape cancels, and Enter presses the
//! button that has it. The Kit's own buttons of an alert dialog will not do: there Enter confirms wherever the focus is.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::component::WindowExt;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants};
use gpui_kit::component::dialog::DialogFooter;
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
    pub about: SharedString,
    pub more: Option<More>,
    /// What each button says, and how it looks.
    pub ways: Vec<(SharedString, ButtonVariant)>,
}

/// Asks, and runs `act` with the place of the way that the person has pressed.
pub fn ask_which(choice: Choice, window: &mut Window, cx: &mut App, act: impl FnOnce(usize, &mut Window, &mut App) + 'static) {
    let cancel = t(cx, "Cancel");
    // The first answer takes it: the buttons are still there while the dialog fades out.
    let act = Rc::new(Cell::new(Some(act)));
    window.open_alert_dialog(cx, move |alert, _, cx| {
        let press = |way: Option<usize>| {
            let act = act.clone();
            move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                let Some(act) = act.take() else { return };
                window.close_dialog(cx);
                if let Some(way) = way {
                    act(way, window, cx);
                }
            }
        };
        // The focus starts on the first of them.
        let ways = choice.ways.iter().enumerate();
        let ways = ways.map(|(at, (label, look))| Button::new(("confirm", at)).label(label.clone()).with_variant(*look).on_click(press(Some(at))));
        let buttons = DialogFooter::new().child(Button::new("cancel").label(cancel.clone()).on_click(press(None))).children(ways);
        let act = act.clone();
        alert
            .title(choice.title.clone())
            .description(choice.about.clone())
            .children(choice.more.as_ref().map(|more| more(cx)))
            .footer(buttons)
            // The dialog takes Enter before the buttons see it. It goes on to the one with the focus.
            .on_ok(|_, _, cx| {
                cx.propagate();
                false
            })
            .on_cancel(move |_, _, _| {
                act.take();
                true
            })
    });
}

#[cfg(test)]
mod tests {
    /// In a dialog of the Kit that is opened past `ask`, Enter confirms while the focus is on Cancel.
    #[test]
    fn every_question_is_asked_here() {
        let src = concat!(env!("CARGO_MANIFEST_DIR"), "/src");
        let folders = [src.to_owned(), format!("{src}/shell"), format!("{src}/transcript")];
        let files = folders.into_iter().flat_map(|folder| std::fs::read_dir(folder).unwrap()).map(|entry| entry.unwrap().path());
        let mut past: Vec<String> = Vec::new();
        for file in files.filter(|file| file.is_file() && !file.ends_with("confirm.rs")) {
            let opened = std::fs::read_to_string(&file).unwrap().matches("open_alert_dialog(").count();
            past.extend(std::iter::repeat_n(file.file_name().unwrap().to_string_lossy().into_owned(), opened));
        }
        // It asks for a session's name, and Enter in the name field is meant to rename.
        assert_eq!(past, ["session_panel.rs"]);
    }
}
