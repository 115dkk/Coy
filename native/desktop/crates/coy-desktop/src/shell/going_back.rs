//! Going back in a conversation: the question before it, the call, and what is shown of it over the message field until the person
//! has read it; going on from a message in a new task; and what came of taking a turn's changes back. What is said is decided
//! in `rewind.rs`.

use std::time::Duration;

use gpui_kit::component::Disableable;
use gpui_kit::component::button::{Button, ButtonVariants};
use mixdog_app_protocol::v2::thread::{ThreadUndoResponse, UndoOutcome, UndoPromptOffer};

use super::*;
use crate::confirm::{Choice, More, ask_which};
use crate::rewind::{self, About, Asked, Back, Latest, Left, Outlook, Point, Told, Way, Went};
use crate::widgets;

/// What is on its way for a session, for as long as nothing else may be asked of it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Doing {
    Undo,
    Branch,
    Change,
}

/// For how long the core may look what going back takes along before something shows that it does.
const PATIENCE: Duration = Duration::from_millis(400);

#[derive(Default)]
pub(super) struct GoingBack {
    latest: Latest,
    /// The last question that is on its way, and whether it takes longer than [`PATIENCE`].
    looking: Option<(u64, bool)>,
    doing: HashMap<String, Doing>,
    /// The last undo of a session, by its operation, that the core has not kept: it did nothing.
    answered: HashMap<String, ThreadUndoResponse>,
    /// Why the core refused what was last asked of an undo that stands still.
    refused: HashMap<String, Told>,
    /// The operations whose outcome the person has closed.
    read: HashSet<String>,
}

impl GoingBack {
    /// A new link knows nothing of what was on its way on the last one.
    pub(super) fn forget(&mut self) {
        *self = GoingBack { read: std::mem::take(&mut self.read), latest: std::mem::take(&mut self.latest), ..GoingBack::default() };
    }
}

impl Shell {
    /// An undo goes on in the session or waits for the person: nothing is sent to it meanwhile.
    pub(super) fn undoing(&self, thread: &str, cx: &App) -> Option<SharedString> {
        let undo = self.core.as_ref()?.model.undo(thread).filter(|undo| rewind::unfinished(undo));
        let goes = self.going_back.doing.get(thread) == Some(&Doing::Undo) || undo.as_deref().is_some_and(rewind::goes_on);
        match goes {
            true => Some(t(cx, "Undoing…")),
            false => undo.map(|_| t(cx, "Unavailable while undoing")),
        }
    }

    /// Why nothing in the session can be gone back on now: also while it is copied, or while a turn's files are taken back, which
    /// this window has asked for itself.
    pub(super) fn locked(&self, thread: &str, cx: &App) -> Option<SharedString> {
        let runs = || self.core.as_ref().is_some_and(|core| core.model.activity(thread).is_some());
        self.blocked_reason(cx)
            .or_else(|| self.undoing(thread, cx).map(|_| t(cx, "Unavailable while undoing")))
            .or_else(|| (self.going_back.doing.contains_key(thread) || runs()).then(|| t(cx, "Unavailable while the session is busy")))
    }

    /// The core, when nothing is on its way for the session. Else the person is told why `what` they asked for did not happen: the
    /// buttons go out then, and what is asked in a dialog can still come late.
    fn free(&mut self, thread: &str, what: &str, cx: &mut Context<Self>) -> Option<Core> {
        let free = self.core.clone().filter(|_| !self.going_back.doing.contains_key(thread));
        if free.is_none() {
            let why = self.locked(thread, cx).unwrap_or_else(|| t(cx, "Not connected"));
            self.say(&Told { line: t(cx, what).into(), why: Some(why.into()), about: Vec::new() }, cx);
        }
        free
    }

    fn strings(cx: &App) -> coy_i18n::Strings {
        cx.global::<I18n>().0
    }

    fn say(&mut self, told: &Told, cx: &mut Context<Self>) {
        self.notice = Some(told.short().into());
        cx.notify();
    }

    fn done(&mut self, thread: &str, cx: &mut Context<Self>) {
        self.going_back.doing.remove(thread);
        self.sync_composers(cx);
        cx.notify();
    }

    fn doing(&mut self, thread: &str, doing: Doing, cx: &mut Context<Self>) {
        self.going_back.doing.insert(thread.to_owned(), doing);
        self.notice = None;
        self.sync_composers(cx);
        cx.notify();
    }

    /// Asks the core what going back to before a message takes along, and then the person. `changed`: they said yes, and the
    /// conversation had gone on meanwhile.
    pub(super) fn go_back(&mut self, thread: String, point: Point, changed: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(core) = self.free(&thread, "Couldn’t undo", cx) else { return };
        let asked = self.going_back.latest.ask();
        self.going_back.looking = Some((asked, false));
        let looking = core.spawn(Core::outlook(core.client.clone(), thread.clone(), point.clone()));
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PATIENCE).await;
            let _ = this.update(cx, |shell, cx| {
                if shell.going_back.looking == Some((asked, false)) {
                    shell.going_back.looking = Some((asked, true));
                    cx.notify();
                }
            });
        })
        .detach();
        cx.spawn_in(window, async move |this, cx| {
            let Some(outlook) = looking.await else { return };
            let _ = this.update_in(cx, |shell, window, cx| {
                // The person has asked for another message since.
                if !shell.going_back.latest.is(asked) {
                    return;
                }
                shell.going_back.looking = None;
                cx.notify();
                // Or has gone to another session, or pressed another button here: the answer is then about what was before that.
                if !shell.shows(&thread) || shell.going_back.doing.contains_key(&thread) {
                    return;
                }
                let strings = Self::strings(cx);
                let question = match &outlook {
                    Ok(outlook) => rewind::question(&strings, outlook, changed),
                    Err(error) => Err(rewind::undo_refused(&strings, error)),
                };
                match (question, outlook) {
                    (Ok(question), Ok(outlook)) => shell.ask_to_go_back(thread, point, outlook, question, window, cx),
                    (Err(told), _) => shell.say(&told, cx),
                    _ => {}
                }
            });
        })
        .detach();
    }

    fn ask_to_go_back(&mut self, thread: String, point: Point, outlook: Outlook, asked: Asked, window: &mut Window, cx: &mut Context<Self>) {
        let ways = asked.ways.clone();
        let look = |way: Way| if way == Way::KeepFiles { ButtonVariant::Default } else { ButtonVariant::Danger };
        let choice = Choice {
            title: t(cx, "Edit message"),
            about: t(
                cx,
                "Everything after this message is removed from the conversation. The message goes back into the message field, where you can change it and \
                send it again.",
            ),
            more: more(asked),
            ways: ways.iter().map(|way| (t(cx, way.label()), look(*way))).collect(),
        };
        let shell = cx.entity().downgrade();
        ask_which(choice, window, cx, move |way, window, cx| {
            let back = match &outlook {
                Outlook::Undo(preview) => {
                    Back::Undo { position: preview.position.clone(), token: preview.preview_token.clone(), files: ways.get(way) == Some(&Way::UndoFiles) }
                }
                Outlook::ConversationOnly => Back::ConversationOnly { position: point.position.clone() },
            };
            let _ = shell.update(cx, |shell, cx| shell.do_go_back(thread, point, back, window, cx));
        });
    }

    fn do_go_back(&mut self, thread: String, point: Point, back: Back, window: &mut Window, cx: &mut Context<Self>) {
        let Some(core) = self.free(&thread, "Couldn’t undo", cx) else { return };
        let going = core.spawn(Core::go_back(core.client.clone(), thread.clone(), back));
        self.stays_a_session(&thread);
        self.going_back.answered.remove(&thread);
        self.doing(&thread, Doing::Undo, cx);
        cx.spawn_in(window, async move |this, cx| {
            let Some(went) = going.await else { return };
            let _ = this.update_in(cx, |shell, window, cx| {
                shell.done(&thread, cx);
                match went {
                    Ok(Went::Undone(answer)) if answer.outcome == UndoOutcome::ScopeChanged => shell.go_back(thread, point, true, window, cx),
                    Ok(went) => shell.went(&thread, went, window, cx),
                    Err(error) => shell.say(&rewind::undo_refused(&Self::strings(cx), &error), cx),
                }
            });
        })
        .detach();
    }

    fn went(&mut self, thread: &str, went: Went, window: &mut Window, cx: &mut Context<Self>) {
        match went {
            Went::Rewound(prompt) => {
                // It is nowhere else any more. Its tab comes back when it was closed meanwhile.
                if self.composer_of(thread).is_none() {
                    self.open_behind(thread.to_owned(), window, cx);
                }
                if let Some(composer) = self.composer_of(thread) {
                    self.give_back(&composer, prompt, window, cx);
                }
            }
            Went::Undone(answer) => {
                if let Some(offer) = &answer.restored_prompt {
                    self.take_undone(thread, offer, window, cx);
                }
                // One that did nothing is known from this answer alone.
                if matches!(answer.outcome, UndoOutcome::Abandoned { .. }) {
                    self.going_back.answered.insert(thread.to_owned(), *answer);
                }
            }
        }
        cx.notify();
    }

    /// The person sees the session.
    fn shows(&self, thread: &str) -> bool {
        self.page == Page::Sessions && self.active_thread() == Some(thread)
    }

    /// Opens a tab for the session and leaves the person where they are, with the keys in the field they type in.
    fn open_behind(&mut self, thread: String, window: &mut Window, cx: &mut Context<Self>) {
        let tab = self.make_tab(Some(thread.clone()), window, cx);
        self.tabs.push(tab);
        self.open_thread(thread, window, cx);
        self.sync_composers(cx);
        cx.notify();
    }

    fn composer_of(&self, thread: &str) -> Option<Entity<Composer>> {
        self.tabs.iter().find(|tab| tab.thread_id.as_deref() == Some(thread)).map(|tab| tab.composer.clone())
    }

    /// Puts the message that an undo took out of the conversation into the field, once: the answer brings it, and so does the
    /// session's state, also to the next run of the app when this one ended before the answer came.
    fn take_undone(&mut self, thread: &str, offer: &UndoPromptOffer, window: &mut Window, cx: &mut Context<Self>) {
        let Some(composer) = self.composer_of(thread) else { return };
        let operation = offer.op_id.0.clone();
        if offer.device != DEVICE || Prefs::get(cx).prompts_back.contains(&operation) {
            return;
        }
        Prefs::update(cx, |prefs| prefs.note_prompt_back(operation));
        self.give_back(&composer, rewind::prompt_of(offer), window, cx);
    }

    /// The messages that the sessions' states say an undo took out.
    pub(super) fn take_all_undone(&mut self, core: &Core, window: &mut Window, cx: &mut Context<Self>) {
        for thread in self.tabs.iter().filter_map(|tab| tab.thread_id.clone()).collect::<Vec<_>>() {
            if let Some(undo) = core.model.undo(&thread)
                && let Some(offer) = undo.receipt.as_ref().and_then(|receipt| receipt.restored_prompt.as_ref())
            {
                self.take_undone(&thread, offer, window, cx);
            }
            // What an undo that did nothing said is old once the conversation goes on.
            if core.model.activity(&thread).is_some() {
                self.going_back.answered.remove(&thread);
            }
        }
    }

    /// Goes on with an undo that stands still, or gives it up.
    fn settle_undo(&mut self, thread: String, operation: String, go_on: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(core) = self.free(&thread, if go_on { "Couldn’t finish the undo" } else { "Couldn’t cancel the undo" }, cx) else { return };
        let settling = core.spawn(Core::settle_undo(core.client.clone(), thread.clone(), operation, go_on));
        self.going_back.refused.remove(&thread);
        self.doing(&thread, Doing::Undo, cx);
        cx.spawn_in(window, async move |this, cx| {
            let Some(went) = settling.await else { return };
            let _ = this.update_in(cx, |shell, window, cx| {
                shell.done(&thread, cx);
                match went {
                    Ok(went) => shell.went(&thread, went, window, cx),
                    Err(error) => {
                        let strings = Self::strings(cx);
                        let told = if go_on { rewind::undo_refused(&strings, &error) } else { rewind::cancel_refused(&strings, &error) };
                        shell.going_back.refused.insert(thread, told);
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    /// What the last undo of the session left for the person to know or to decide, over the message field.
    pub(super) fn undo_band(&self, thread: &str, app: &AppTheme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let strings = Self::strings(cx);
        let kept = self.core.as_ref()?.model.undo(thread);
        let (operation, left) = match (self.going_back.answered.get(thread), kept) {
            (Some(answer), _) => (String::new(), rewind::left(&strings, answer)?),
            (None, Some(undo)) => (undo.op_id.0.clone(), rewind::kept(&strings, &undo)?),
            (None, None) => return None,
        };
        if self.going_back.read.contains(&operation) {
            return None;
        }
        let band = |told: &Told, buttons: Div| {
            let plate = widgets::told(told, app).child(buttons.flex_none().gap(px(6.)));
            let plate = plate.px(px(12.)).py(px(6.)).rounded(app.radius_lg).border_1().border_color(app.border_muted).bg(app.surface_plate);
            Some(div().w_full().pt(px(8.)).child(plate).into_any_element())
        };
        match left {
            Left::Over(told) => {
                let (label, thread) = (t(cx, "Dismiss"), thread.to_owned());
                let close =
                    Button::new("undo-read").ghost().with_size(px(12. / 0.75)).size(px(24.)).icon(Icon::new(IconName::Close).text_color(app.icon_muted));
                let close = close.tooltip(label.clone()).accessibility_label(label).on_click(cx.listener(move |this, _, _, cx| {
                    this.going_back.answered.remove(&thread);
                    if !operation.is_empty() {
                        this.going_back.read.insert(operation.clone());
                    }
                    cx.notify();
                }));
                band(&told, h_flex().child(close))
            }
            Left::Stuck(told) => {
                let free = self.blocked_reason(cx).is_none() && !self.going_back.doing.contains_key(thread);
                let button = |id: &'static str, words: &str, go_on: bool| {
                    let (thread, operation) = (thread.to_owned(), operation.clone());
                    Button::new(id)
                        .ghost()
                        .h(px(26.))
                        .px(px(8.))
                        .disabled(!free)
                        .label(t(cx, words))
                        .text_size(app.font_meta)
                        .on_click(cx.listener(move |this, _, window, cx| this.settle_undo(thread.clone(), operation.clone(), go_on, window, cx)))
                };
                let buttons = h_flex().child(button("undo-go-on", "Retry", true)).child(button("undo-give-up", "Cancel undo", false));
                let told = match self.going_back.refused.get(thread) {
                    Some(refused) => Told { line: refused.short(), why: None, about: told.about },
                    None => told,
                };
                band(&told, buttons)
            }
        }
    }

    /// Opens a new task that goes on from a message: the conversation up to it, and the message in the field. The copy of a long
    /// conversation takes a while, and a person who has gone elsewhere by then, or types here, stays where they are.
    pub(super) fn branch_off(&mut self, thread: String, point: Point, window: &mut Window, cx: &mut Context<Self>) {
        let Some(core) = self.free(&thread, "Couldn’t continue in a new task", cx) else { return };
        let folder = self.sessions.get(&thread).and_then(listing::folder_of).map(str::to_owned);
        let on = self.picked.get(&thread).cloned().or_else(|| {
            let route = core.model.route(&thread)?;
            Some(RoutePick { provider: route.provider?, model: route.model?, effort: route.effort, parameters: Some(route.parameters) })
        });
        let typed = |shell: &Self, thread: &str, cx: &App| shell.composer_of(thread).map(|composer| composer.read(cx).text(cx));
        let before = typed(self, &thread, cx);
        let (route, ultracode) = (on.as_ref().map(RoutePick::value), self.ultracode_in(&thread));
        let branching = core.spawn(Core::branch_off(core.client.clone(), thread.clone(), point.position, folder, route, ultracode));
        self.doing(&thread, Doing::Branch, cx);
        cx.spawn_in(window, async move |this, cx| {
            let Some(branch) = branching.await else { return };
            let _ = this.update_in(cx, |shell, window, cx| {
                shell.done(&thread, cx);
                match branch {
                    Ok((summary, prompt)) => {
                        let new = summary.id.0.clone();
                        shell.sessions.upsert(summary);
                        if shell.shows(&thread) && typed(shell, &thread, cx) == before {
                            shell.show_session(new.clone(), window, cx);
                        } else {
                            shell.open_behind(new.clone(), window, cx);
                        }
                        if let Some(composer) = shell.composer_of(&new) {
                            shell.give_back(&composer, prompt, window, cx);
                        }
                    }
                    Err(why) => shell.say(&rewind::branch_refused(&Self::strings(cx), &why), cx),
                }
            });
        })
        .detach();
    }

    /// What is on its way and has nothing else to show for it.
    pub(super) fn under_way(&self) -> Option<&'static str> {
        let branching = self.going_back.doing.values().any(|doing| *doing == Doing::Branch);
        let looking = matches!(self.going_back.looking, Some((_, true)));
        if branching { Some("Opening…") } else { looking.then_some("Checking…") }
    }

    /// Takes back what a turn did to files, or does it `again`, and says at the turn's end what could not be done.
    pub(super) fn change_turn(&mut self, thread: String, end: String, checkpoint: String, again: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(core) = self.free(&thread, if again { "Couldn’t reapply" } else { "Couldn’t undo" }, cx) else { return };
        let changing = core.spawn(Core::change_turn(core.client.clone(), thread.clone(), checkpoint, again));
        self.doing(&thread, Doing::Change, cx);
        self.tell_turn(&thread, &end, None, cx);
        cx.spawn_in(window, async move |this, cx| {
            let Some(changed) = changing.await else { return };
            let _ = this.update_in(cx, |shell, _, cx| {
                shell.done(&thread, cx);
                let Some(told) = rewind::turn_told(&Self::strings(cx), again, &changed) else { return };
                // Its tab may be closed by now, and the person is to hear of it all the same.
                if !shell.tell_turn(&thread, &end, Some(told.clone()), cx) {
                    shell.say(&told, cx);
                }
            });
        })
        .detach();
    }

    /// Puts back into the head's context what it took out of it. The core tells of it as a change of the edit's row.
    pub(super) fn put_back(&mut self, thread: String, edit: String, window: &mut Window, cx: &mut Context<Self>) {
        const FAILED: &str = "Couldn’t put it back";
        let Some(core) = self.free(&thread, FAILED, cx) else { return };
        let putting = core.spawn(Core::undo_context_edit(core.client.clone(), thread.clone(), edit.clone()));
        // Asked before the core's answer, after which the row stands for an undone edit and lists nothing.
        let total = self.transcript_of(&thread).map_or(0, |transcript| transcript.read(cx).parts_taken_out(&edit));
        self.doing(&thread, Doing::Change, cx);
        cx.spawn_in(window, async move |this, cx| {
            let Some(answer) = putting.await else { return };
            let _ = this.update_in(cx, |shell, _, cx| {
                shell.done(&thread, cx);
                match answer {
                    Ok(answer) if answer.undone => {
                        if let Some(line) = partly_back(&Self::strings(cx), answer.restored, total) {
                            shell.say(&Told { line, ..Told::default() }, cx);
                        }
                    }
                    Ok(_) => {
                        if let Some(transcript) = shell.transcript_of(&thread) {
                            transcript.update(cx, |transcript, cx| transcript.edit_is_replaced(&edit, cx));
                        }
                    }
                    Err(error) => {
                        log::warn!("thread/contextEdit/undo: {error}");
                        let why = Some(crate::account::error_text(&error));
                        shell.say(&Told { line: t(cx, FAILED).into(), why, about: Vec::new() }, cx);
                    }
                }
            });
        })
        .detach();
    }

    fn transcript_of(&self, thread: &str) -> Option<Entity<TranscriptView>> {
        self.tabs.iter().find(|tab| tab.thread_id.as_deref() == Some(thread)).and_then(|tab| tab.transcript.clone())
    }

    fn tell_turn(&self, thread: &str, end: &str, told: Option<Told>, cx: &mut Context<Self>) -> bool {
        self.transcript_of(thread).is_some_and(|transcript| transcript.update(cx, |transcript, cx| transcript.tell(end, told, cx)))
    }
}

/// What to say of an undo that brought back only what a compaction had left of the edit. An answer of none is one of an edit that had
/// been undone before.
fn partly_back(strings: &coy_i18n::Strings, back: u64, total: usize) -> Option<String> {
    let (back, total) = (i64::try_from(back).ok()?, i64::try_from(total).ok()?);
    let args = [("back", Arg::Int(back)), ("total", Arg::Int(total))];
    (0 < back && back < total).then(|| strings.t_with("Back in the context: {{back}} of {{total}} parts. The rest was compacted.", &args))
}

/// What stands below the question's sentence: the files that were changed since, what ends with the turns, and what to know.
fn more(asked: Asked) -> Option<More> {
    let Asked { files, ends, notes, .. } = asked;
    if files.is_empty() && ends.is_empty() && notes.is_empty() {
        return None;
    }
    Some(Rc::new(move |cx| {
        let app = AppTheme::global(cx).clone();
        let line = |it: &About, file: bool| {
            // A file that was renamed is two paths, and work goes by any words.
            let (name, folder) = if file && !it.name.contains(rewind::RENAMED) { crate::rows::file_and_folder(&it.name) } else { (it.name.as_str(), "") };
            let mut folder = div().min_w_0().truncate().text_color(app.text_muted).child(folder.to_owned());
            folder.style().flex_shrink = Some(100.);
            let tag = it.tag.clone().map(|tag| div().flex_none().text_size(app.font_meta).text_color(app.text_muted).child(tag));
            h_flex()
                .w_full()
                .min_h(px(24.))
                .gap(px(8.))
                .child(div().min_w_0().truncate().text_color(app.text_soft).child(name.to_owned()))
                .child(folder)
                .child(div().flex_1())
                .children(tag)
        };
        let group = |id: &'static str, title: Option<SharedString>, lines: &[About]| {
            let files = title.is_some();
            let list = v_flex().id(id).w_full().max_h(px(166.)).overflow_y_scroll().px(px(10.)).py(px(4.)).children(lines.iter().map(|it| line(it, files)));
            let list = list.rounded(app.radius_md).border_1().border_color(app.border_muted).bg(app.surface_plate).text_size(app.font_code);
            let title = title.map(|title| div().text_size(app.font_meta).text_color(app.text_muted).child(title));
            (!lines.is_empty()).then(|| v_flex().w_full().gap(px(6.)).children(title).child(list))
        };
        let notes = notes.iter().map(|note| widgets::muted(note.clone(), &app));
        v_flex()
            .w_full()
            .gap(px(12.))
            .children(group("changed-files", Some(t(cx, "Files changed since then")), &files))
            .children(group("ending-work", None, &ends))
            .children((notes.len() > 0).then(|| v_flex().w_full().gap(px(4.)).children(notes)))
            .into_any_element()
    }))
}

#[cfg(test)]
mod tests {
    use super::partly_back;

    #[test]
    fn an_undo_says_when_a_compaction_had_taken_a_part_of_the_edit() {
        let en = coy_i18n::Strings::new(coy_i18n::Locale::En);
        assert_eq!(partly_back(&en, 2, 5).as_deref(), Some("Back in the context: 2 of 5 parts. The rest was compacted."));
        assert_eq!(partly_back(&en, 5, 5), None, "the row says it");
        assert_eq!(partly_back(&en, 0, 5), None, "it was undone before");
    }
}
