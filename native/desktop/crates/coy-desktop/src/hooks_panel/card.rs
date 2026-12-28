//! The card over the message field that asks whether the hooks of the folder shall run (ADR 0053): in a conversation, and in a new task before
//! it begins, for a hook at its start runs only if the answer is there by then. Nothing waits for it, so it takes no keys and the conversation
//! goes on. Whoever has answered somewhere else sees it go.

use std::sync::Arc;

use coy_i18n::Arg;
use coy_presentation::hooks::{self, Card, Change, FolderAnswer, HooksFolder, Row, Switches};
use coy_presentation::settings::words as settings_words;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::state::{made, settle};
use super::{runs_line, words};
use crate::composer::Composer;
use crate::connection::Core;
use crate::fonts;
use crate::strings::{t, t_with};
use crate::theme::AppTheme;
use crate::widgets::{self, Look};
use crate::workbench::side::reachable;

/// So many hooks stand there before the person has asked for all.
const FIRST: usize = 3;

/// What the message field is for.
#[derive(Clone, Debug, PartialEq)]
enum Work {
    Conversation(String),
    /// A new task in this project.
    Task(String),
}

pub struct FolderCard {
    composer: WeakEntity<Composer>,
    core: Option<Core>,
    work: Option<Work>,
    /// What the core has said of the folder last.
    held: Option<HooksFolder>,
    /// The core is older than this card.
    missing: bool,
    switches: Switches,
    /// The person wants to see all of them.
    whole: bool,
    focus: FocusHandle,
}

impl FolderCard {
    pub fn new(composer: WeakEntity<Composer>, cx: &mut Context<Self>) -> FolderCard {
        FolderCard { composer, core: None, work: None, held: None, missing: false, switches: Switches::default(), whole: false, focus: cx.focus_handle() }
    }

    /// The conversation or, for a new task, the project that the message field is for now.
    pub fn set(&mut self, core: Option<&Core>, thread: Option<&str>, project: Option<&str>, cx: &mut Context<Self>) {
        let same_core = match (&self.core, core) {
            (Some(one), Some(other)) => Arc::ptr_eq(&one.client, &other.client),
            (one, other) => one.is_none() && other.is_none(),
        };
        let work = thread.map(|thread| Work::Conversation(thread.to_owned())).or_else(|| project.map(|project| Work::Task(project.to_owned())));
        if same_core && self.work == work {
            return;
        }
        // A task that has just begun still works in the folder that is asked about.
        let begins = matches!((&self.work, &work), (Some(Work::Task(_)), Some(Work::Conversation(_))));
        if !same_core || !begins {
            (self.held, self.whole) = (None, false);
            self.switches.forget();
        }
        if !same_core {
            (self.core, self.missing) = (core.cloned(), false);
        }
        self.work = work;
        self.read(cx);
        cx.notify();
    }

    /// Asks the core how it stands with the folder: another conversation is shown, or the core has told of a change.
    pub fn read(&mut self, cx: &mut Context<Self>) {
        let (Some(core), Some(work)) = (self.core.clone().filter(|_| !self.missing), self.work.clone()) else { return };
        let number = self.switches.read();
        let asked = core.spawn({
            let (client, work) = (core.client.clone(), work.clone());
            async move {
                match work {
                    Work::Conversation(thread) => hooks::of_conversation(&*client, &thread).await,
                    Work::Task(project) => {
                        let list = hooks::list(&*client, Some(&project)).await?;
                        Ok(HooksFolder { folder: list.folder, hooks: list.hooks })
                    }
                }
            }
        });
        cx.spawn(async move |this, cx| {
            let answer = asked.await;
            let _ = this.update(cx, |this, cx| {
                let is_of_now = this.work.as_ref() == Some(&work) && this.core.as_ref().is_some_and(|now| Arc::ptr_eq(&now.client, &core.client));
                if !is_of_now || !this.switches.answered(number) {
                    return;
                }
                match answer {
                    Some(Ok(folder)) => this.held = Some(folder),
                    Some(Err(error)) if hooks::is_missing(&error) => (this.held, this.missing) = (None, true),
                    Some(Err(error)) => log::warn!("reading the hooks of a folder: {error}"),
                    None => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn answer(&mut self, path: String, answer: FolderAnswer, window: &mut Window, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else { return };
        let change = Change::Answer { path, answer };
        if !self.switches.begin(&change) {
            return;
        }
        // The button that was pressed by the keys goes with the card.
        if self.focus.contains_focused(window, cx) {
            let _ = self.composer.update(cx, |composer, cx| composer.focus(window, cx));
        }
        cx.notify();
        let asked = made(&core, &change);
        cx.spawn(async move |this, cx| {
            let answer = asked.await;
            let _ = this.update(cx, |this, cx| {
                settle(&mut this.switches, &change, answer);
                this.read(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn row(row: &Row, last: bool, app: &AppTheme, cx: &App) -> Div {
        let when = div().min_w_0().truncate().text_color(app.text).child(words::when(&row.moment, cx));
        let matcher = row.matcher.clone().map(|names| div().min_w_0().truncate().text_color(app.text_muted).child(names));
        v_flex()
            .w_full()
            .flex_none()
            .px(px(10.))
            .py(px(6.))
            .gap(px(2.))
            .when(!last, |line| line.border_b_1().border_color(app.border_muted))
            .child(h_flex().w_full().min_w_0().gap(px(8.)).text_size(app.font_meta).line_height(app.line_ui).child(when).children(matcher))
            .child(runs_line(row, app, cx))
    }

    fn card(&self, card: Card, app: &AppTheme, window: &Window, cx: &mut Context<Self>) -> Div {
        let count = card.rows.len();
        let shown = if self.whole { count } else { count.min(FIRST) };
        let rows = card.rows[..shown].iter().enumerate().map(|(at, row)| Self::row(row, at + 1 == shown, app, cx));
        let list = v_flex().id("folder-hooks").w_full().min_h_0().overflow_y_scroll().children(rows);
        // In a low window one of several is seen, and the others are scrolled to.
        let least = if shown > 1 { app.line_ui * 2.5 } else { px(0.) };
        let list = v_flex().w_full().min_h(least).rounded(app.radius_lg).bg(app.surface_plate).border_1().border_color(app.border_muted).child(list);
        let more = (shown < count).then(|| {
            let words = t_with(cx, "Show {{count}} more", &[("count", Arg::Int((count - shown) as i64))]);
            let more = reachable(div().id("more-hooks"), app).px(px(6.)).ml(px(-7.)).py(px(2.)).rounded(app.radius_md).cursor_pointer();
            let more = more.text_size(app.font_meta).line_height(app.line_meta).text_color(app.text_soft).hover(|style| style.bg(app.hover));
            more.child(words).on_click(cx.listener(|this, _, _, cx| {
                this.whole = true;
                cx.notify();
            }))
        });
        let ready = self.core.is_some() && !card.is_changing;
        let button = |id: &'static str, label: &'static str, answer: FolderAnswer, cx: &mut Context<Self>| {
            let path = card.path.clone();
            widgets::button(id, t(cx, label), Look::Plain, ready, app)
                // Whoever types goes on typing.
                .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                .when(ready, |button| button.on_click(cx.listener(move |this, _, window, cx| this.answer(path.clone(), answer, window, cx))))
        };
        let buttons = [button("leave-hooks", "Do not run", FolderAnswer::No, cx), button("run-hooks", "Run", FolderAnswer::Yes, cx)];
        // One line of what is asked beside the work, and no plate.
        let refused = card.refused.clone().map(|why| {
            let words = format!("{} {why}", t(cx, settings_words::THE_SETTING_COULD_NOT_BE_SAVED));
            widgets::muted(words, app).text_color(app.danger).line_clamp(2).text_ellipsis()
        });
        let about = t_with(
            cx,
            "This folder has {{count}} hooks. Hooks are programs that run on this computer by themselves at certain moments.",
            &[("count", Arg::Int(count as i64))],
        );
        let title = div().text_size(app.font_body).line_height(app.line_ui).font_weight(fonts::TITLE).child(t(cx, "Run this folder's hooks"));
        // It leaves the conversation its room.
        let most = window.viewport_size().height * 0.4;
        v_flex()
            .w_full()
            .max_h(most.max(app.line_ui * 11.))
            .p(px(14.))
            .gap(px(10.))
            .rounded(app.radius_xl)
            .border_1()
            .border_color(app.border_muted)
            .bg(app.bg_layer_1)
            .text_size(app.font_ui)
            .line_height(app.line_ui)
            .text_color(app.text)
            .child(v_flex().w_full().flex_none().gap(px(4.)).child(title).child(widgets::muted(about, app)))
            .child(list)
            .children(refused.map(|line| line.flex_none()))
            .child(h_flex().w_full().flex_none().flex_wrap().gap(px(8.)).children(more).child(div().flex_1()).children(buttons))
    }
}

impl Render for FolderCard {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let card = self.held.as_ref().and_then(|held| Card::read(held.folder.as_ref(), &held.hooks, &self.switches));
        let Some(card) = card else { return Empty.into_any_element() };
        let app = AppTheme::global(cx).clone();
        div().w_full().pt(px(8.)).track_focus(&self.focus).child(self.card(card, &app, window, cx)).into_any_element()
    }
}
