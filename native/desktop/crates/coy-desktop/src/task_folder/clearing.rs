//! Before the folder of a task is deleted the person reads what is in it that is nowhere else, and presses a button that says so. What was
//! read is what is deleted: when there is something else in the folder by then, the question comes once more.

use std::rc::Rc;

use gpui_kit::component::button::ButtonVariant;
use gpui_kit::component::v_flex;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::calls::{self, Answer, Worker};
use super::refusal::Refusal;
use super::rules::{Holds, Names};
use crate::confirm::{self, Choice, More};
use crate::connection::Core;
use crate::strings::{I18n, t, t_with};
use crate::theme::AppTheme;
use crate::workbench::{self, Folder};
use coy_i18n::Arg;

/// A folder that is to go.
#[derive(Clone, Debug)]
pub struct Target {
    /// The core's name of it.
    pub entry: String,
    pub folder: String,
    pub branch: Option<String>,
    /// The session that works in it, and goes on in the project's folder.
    pub worker: Option<Worker>,
}

pub type Done = Rc<dyn Fn(Answer<()>, &mut Window, &mut App)>;

/// What is in the folder, for a question: a sentence each, with the files below it.
pub fn told(holds: &Holds, target: &Target, cx: &App) -> Vec<(String, Names)> {
    let mut told = holds.told(target.branch.as_deref(), &cx.global::<I18n>().0);
    let unsaved = unsaved(target, cx);
    if !unsaved.is_empty() {
        let more = unsaved.len().saturating_sub(8) as u64;
        let names = Names { names: unsaved.into_iter().take(8).collect(), more };
        told.insert(0, (t(cx, "These files have changes in an editor that were not saved, and they are lost:").to_string(), names));
    }
    told
}

/// The files of the folder that are open here with something that was not saved.
fn unsaved(target: &Target, cx: &App) -> Vec<String> {
    workbench::unsaved_files(&Folder::new(target.folder.clone(), None), cx).iter().map(|path| path.as_str().to_owned()).collect()
}

pub fn drawn(told: Vec<(String, Names)>) -> More {
    Rc::new(move |cx| {
        let app = AppTheme::global(cx).clone();
        let parts = told.iter().map(|(sentence, names)| {
            let line = |words: SharedString| div().w_full().truncate().child(words);
            let rest = (names.more > 0 && !names.names.is_empty()).then(|| t_with(cx, "and {{n}} more", &[("n", Arg::Int(names.more as i64))]));
            // Nobody knows the names, or not all, but how many there are.
            let count = (names.more > 0 && names.names.is_empty()).then(|| t_with(cx, "{{count}} files", &[("count", Arg::Int(names.more as i64))]));
            let list = v_flex().w_full().pl(px(10.)).text_size(app.font_meta).line_height(app.line_meta).text_color(app.text_soft);
            let list = list.children(names.names.iter().map(|name| line(name.clone().into()))).children(rest.or(count).map(line));
            v_flex()
                .w_full()
                .gap(px(2.))
                .child(div().text_size(app.font_ui).line_height(app.line_ui).text_color(app.text).child(sentence.clone()))
                .when(names.count() > 0, |part| part.child(list))
        });
        // A long list does not push the buttons out of the window.
        div().id("in-the-folder").w_full().max_h(px(320.)).overflow_y_scroll().child(v_flex().w_full().gap(px(10.)).children(parts)).into_any_element()
    })
}

/// Reads what is in the folder, asks, and deletes it. `done` hears how it went, and nothing when the person thinks better of it.
pub fn ask(core: Core, target: Target, done: Done, window: &mut Window, cx: &mut App) {
    ask_again(core, target, false, done, window, cx);
}

fn ask_again(core: Core, target: Target, changed: bool, done: Done, window: &mut Window, cx: &mut App) {
    let looking = core.spawn(calls::look_up(core.client.clone(), target.entry.clone()));
    window
        .spawn(cx, async move |cx| {
            let Some(looked) = looking.await else { return };
            let _ = cx.update(|window, cx| match looked {
                Ok((_, holds)) => question(core, target, holds, changed, done, window, cx),
                Err(refusal) => done(Err(refusal), window, cx),
            });
        })
        .detach();
}

fn question(core: Core, target: Target, holds: Holds, changed: bool, done: Done, window: &mut Window, cx: &mut App) {
    let told = told(&holds, &target, cx);
    let files = holds.loses_files() || !unsaved(&target, cx).is_empty();
    // Without a session there is no name that the person knows but the branch.
    let whose = match target.worker {
        Some(_) => t(cx, "The task goes on in the project folder.").to_string(),
        None => target.branch.clone().unwrap_or_else(|| target.folder.clone()),
    };
    let changed = changed.then(|| t(cx, "The folder has changed meanwhile. Look at it once more.").to_string());
    let choice = Choice {
        title: t(cx, "Delete the folder of the task"),
        about: changed.into_iter().chain([whose]).collect::<Vec<_>>().join(" ").into(),
        more: Some(drawn(told)),
        ways: vec![(t(cx, if files { "Delete with these files" } else { "Delete the folder" }), ButtonVariant::Danger)],
    };
    confirm::ask_which(choice, window, cx, move |_, window, cx| {
        let deleting = core.spawn(calls::delete(core.client.clone(), target.entry.clone(), target.worker.clone(), holds));
        window
            .spawn(cx, async move |cx| {
                let Some(deleted) = deleting.await else { return };
                let _ = cx.update(|window, cx| match deleted {
                    Err(Refusal::ChangedSince) => ask_again(core, target, true, done, window, cx),
                    deleted => done(deleted, window, cx),
                });
            })
            .detach();
    });
}

#[cfg(test)]
mod tests {
    use crate::strings::tests::untranslated;

    #[test]
    fn what_the_button_says_is_in_the_catalogs() {
        let missing = untranslated(["Delete with these files", "Delete the folder"]);
        assert!(missing.is_empty(), "{missing:#?}");
    }
}
