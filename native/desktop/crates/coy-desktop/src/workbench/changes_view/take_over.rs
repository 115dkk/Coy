//! What the folder of a task has that its project does not, and the button that brings it there. The work goes into the branch that the
//! project's folder is on now, whatever that was when the task began: that is the one the core takes, and it is named on the button.
//!
//! The core takes commits alone. What is in no commit is committed first, once the person has said so and with a message that they can
//! change. With a conflict the core does nothing at all, so both sides are as they were, and the agent of the task can settle it here.

use std::sync::Arc;

use coy_i18n::{Arg, Strings};
use gpui_kit::component::input::{Textarea, TextareaState};
use gpui_kit::component::{Icon, IconName, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::json;

use super::git::Act;
use super::model::Commit;
use super::{ChangesView, Known};
use crate::shell;
use crate::strings::{I18n, t, t_with};
use crate::task_folder::calls::{self, TakenOver};
use crate::task_folder::refusal::Refusal;
use crate::task_folder::rules::{self, Own};
use crate::theme::AppTheme;
use crate::widgets::{self, Look, fact};
use crate::workbench::fs::GitStatus;
use crate::workbench::watch::{self, Asked};
use crate::workbench::{self, Folder, ForPrompt};

/// How many commits are read at once, which is as many as the core gives, and how often.
const PAGE: usize = 100;
const PAGES: usize = 5;
/// How many commits and files are named.
const NAMED: usize = 4;

/// What was read of the commits, for this branch of the project.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Brought {
    target: String,
    /// The first lines of the commits that it does not have, the newest first.
    subjects: Vec<String>,
    /// These are all of them.
    all: bool,
}

/// How the last press went.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Went {
    Over(String),
    Conflicts { target: String, files: Vec<String> },
    Not(Refusal),
}

/// What the card offers.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Offer {
    /// Something is not known yet.
    Wait,
    /// Nothing can be done now, for this reason.
    Not(&'static str),
    /// The branch of the folder was deleted, so nobody knows which commits are its own.
    Lost,
    /// All of it is there.
    Nothing(String),
    /// So many commits, at least so many when the last is not true, and so many files that are in none.
    Bring { target: String, commits: usize, all: bool, files: u64 },
}

/// `own` is what Git says of the task's folder, `project` what it says of the project's.
fn offer(own: &GitStatus, project: Option<&GitStatus>, brought: Option<&Brought>) -> Offer {
    // A task's folder begins at a commit, so a branch without one is a branch that is gone.
    if own.unborn {
        return Offer::Lost;
    }
    let Some(project) = project else { return Offer::Wait };
    if own.detached {
        return Offer::Not("This folder is on no branch. Switch to one above, then its work can be taken over.");
    }
    if project.detached {
        return Offer::Not("The project folder is on no branch, so nothing can be taken over. Switch it to a branch first.");
    }
    if !own.operation.is_empty() {
        return Offer::Not("A merge or a similar operation is not finished. Continue or abort it first.");
    }
    let Some(brought) = brought.filter(|brought| brought.target == project.branch) else { return Offer::Wait };
    let (commits, files) = (brought.subjects.len(), own.files.len() as u64 + own.untracked_omitted);
    match commits as u64 + files {
        0 if brought.all => Offer::Nothing(project.branch.clone()),
        // Not even the current commit was among those that were read.
        0 => Offer::Wait,
        _ => Offer::Bring { target: project.branch.clone(), commits, all: brought.all, files },
    }
}

pub(super) struct TakeOver {
    own: Arc<Own>,
    /// What Git says of the project's folder, while the changes are shown.
    project: Option<(Entity<watch::Repository>, [Subscription; 2])>,
    brought: Option<Brought>,
    reading: Option<Task<()>>,
    /// The message for what is in no commit, while it is asked for.
    message: Option<Entity<TextareaState>>,
    /// The branch that the work goes into as soon as the commit is made.
    then: Option<String>,
    doing: Option<Task<()>>,
    went: Option<Went>,
    /// What `went` was said of: the commits, and whether the project's folder had changes. It is read right after the answer.
    said_of: Option<(Brought, bool)>,
}

impl TakeOver {
    pub(super) fn of(folder: &Folder) -> Option<TakeOver> {
        let own = folder.own()?.clone();
        Some(TakeOver { own, project: None, brought: None, reading: None, message: None, then: None, doing: None, went: None, said_of: None })
    }

    /// Why nothing was taken over is no news any more once the commits are others, or the project's folder is.
    fn outlived(&mut self, brought: &Brought, changed: bool) {
        match &self.said_of {
            _ if matches!(self.went, None | Some(Went::Over(_))) => {}
            None => self.said_of = Some((brought.clone(), changed)),
            // The core may have seen the changes there before this window did.
            Some((then, was)) if then == brought && (changed || !was) => self.said_of = Some((brought.clone(), changed)),
            Some(_) => (self.went, self.said_of) = (None, None),
        }
    }
}

impl ChangesView {
    /// The changes are shown, or not any more: only then the project is looked at.
    pub(super) fn follow_project(&mut self, shown: bool, cx: &mut Context<Self>) {
        let Some(over) = &mut self.over else { return };
        over.project = shown.then(|| {
            let project = watch::repository(&Folder::new(over.own.project.clone(), None), cx);
            // A commit changes no file, but Git is asked anew.
            let hears = [cx.observe(&project, |this, _, cx| this.read_brought(cx)), cx.subscribe(&project, |this, _, _: &Asked, cx| this.read_brought(cx))];
            (project, hears)
        });
        if shown {
            self.read_brought(cx);
        }
    }

    fn project_status(&self, cx: &App) -> Option<Arc<GitStatus>> {
        let (project, _) = self.over.as_ref()?.project.as_ref()?;
        project.read(cx).status().cloned()
    }

    /// Reads which commits the project's branch does not have.
    pub(super) fn read_brought(&mut self, cx: &mut Context<Self>) {
        let (Some(git), Some(project)) = (self.git(), self.project_status(cx).filter(|project| !project.detached)) else { return };
        let Some(over) = &mut self.over else { return };
        let target = project.branch.clone();
        over.reading = Some(cx.spawn(async move |this, cx| {
            let mut commits: Vec<Commit> = Vec::new();
            let mut brought = Brought { target: target.clone(), subjects: Vec::new(), all: false };
            for page in 0..PAGES {
                let Ok(part) = git.ask("git/log", json!({ "skip": page * PAGE, "limit": PAGE })).await else { return };
                let part: Vec<Commit> = serde_json::from_value(part).unwrap_or_default();
                let ended = part.len() < PAGE;
                commits.extend(part);
                let (missing, all) = rules::brought(&commits, &target);
                brought.subjects = missing.into_iter().map(|commit| commit.subject.clone()).collect();
                brought.all = all;
                if all || ended {
                    break;
                }
            }
            let _ = this.update(cx, |this, cx| {
                let changed = this.project_status(cx).is_some_and(|project| !project.files.is_empty());
                let Some(over) = &mut this.over else { return };
                let said = over.went.is_some();
                over.outlived(&brought, changed);
                if over.brought.as_ref() != Some(&brought) || over.went.is_some() != said {
                    over.brought = Some(brought);
                    cx.notify();
                }
            });
        }));
    }

    /// The button: brings the commits over, or asks for the message of the one that has to be made first.
    fn press_over(&mut self, target: String, files: u64, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.typed(cx);
        let title = self.over.as_ref().and_then(|over| shell::title_of_folder(&over.own.entry, cx));
        let Some(over) = &mut self.over else { return };
        over.went = None;
        if files == 0 {
            return self.bring_over(target, window, cx);
        }
        // What was typed for a commit below is meant for the same changes.
        let proposed = if typed.is_empty() { title.or_else(|| over.own.branch.clone()).unwrap_or_default() } else { typed };
        let message = cx.new(|cx| {
            let mut field = TextareaState::new(window, cx).auto_grow(1, 6);
            field.set_value(proposed, window, cx);
            field
        });
        message.update(cx, |field, cx| field.focus(window, cx));
        over.message = Some(message);
        cx.notify();
    }

    /// Commits all that is in no commit, and brings it over once that is done.
    fn commit_over(&mut self, target: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(over) = &mut self.over else { return };
        let message = over.message.as_ref().map(|message| message.read(cx).value().trim().to_owned()).unwrap_or_default();
        if message.is_empty() || self.doing.is_some() {
            return;
        }
        (over.message, over.then) = (None, Some(target));
        self.make_commit(Act::Commit { message, all: true, push: false }, window, cx);
    }

    /// An act of this view came to its end. `committed`: the commit was made.
    pub(super) fn go_on_over(&mut self, committed: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(target) = self.over.as_mut().and_then(|over| over.then.take()).filter(|_| committed) {
            self.bring_over(target, window, cx);
        }
    }

    fn bring_over(&mut self, target: String, window: &mut Window, cx: &mut Context<Self>) {
        // Another session of the folder may be shown than the one that this was made for.
        let shown = workbench::here(cx).filter(|here| here.id() == self.folder.id());
        let thread = shown.as_ref().unwrap_or(&self.folder).thread().map(str::to_owned);
        let (Some(core), Some(thread), Some(over)) = (self.core.clone(), thread, &mut self.over) else { return };
        let bringing = core.spawn(calls::take_over(core.client.clone(), thread, target.clone()));
        over.went = None;
        over.doing = Some(cx.spawn_in(window, async move |this, cx| {
            let answer = bringing.await;
            let _ = this.update(cx, |this, cx| {
                let Some(over) = &mut this.over else { return };
                (over.doing, over.said_of) = (None, None);
                over.went = answer.map(|answer| match answer {
                    Ok(TakenOver::Into(target)) => Went::Over(target),
                    Ok(TakenOver::Conflicts(files)) => Went::Conflicts { target, files },
                    Err(refusal) => Went::Not(refusal),
                });
                this.read_brought(cx);
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// The card over the list of the changes.
    pub(super) fn over_card(&self, status: &GitStatus, app: &AppTheme, cx: &mut Context<Self>) -> Option<Div> {
        let over = self.over.as_ref()?;
        let project = self.project_status(cx);
        let offer = offer(status, project.as_deref(), over.brought.as_ref());
        let strings = cx.global::<I18n>().0;
        let muted = |words: SharedString| widgets::muted(words, app);
        let free = self.doing.is_none() && over.doing.is_none() && over.then.is_none();
        let card = v_flex().flex_none().w_full().p(px(10.)).gap(px(8.)).rounded(app.radius_lg).bg(app.surface_plate).border_1().border_color(app.border_muted);
        let done = matches!(over.went, Some(Went::Over(_)));
        // What was taken over is no news beside what has been done since.
        let went = over.went.as_ref().filter(|_| !(done && matches!(offer, Offer::Bring { .. }))).map(|went| self.went(went, app, cx));
        let body = match &offer {
            Offer::Wait => return went.map(|went| card.child(went)),
            Offer::Lost => return Some(card.child(self.went(&Went::Not(Refusal::BranchGone), app, cx))),
            Offer::Not(why) => v_flex().w_full().child(muted(t(cx, why))),
            Offer::Nothing(target) => {
                let words = t_with(cx, "All of this task’s work is in {{branch}}.", &[("branch", Arg::Str(target))]);
                let delete = widgets::button("over-delete", t(cx, "Delete the folder…"), Look::Plain, free, app).when(free, |button| {
                    button.on_click(cx.listener(|this, _, window, cx| {
                        if let Some(thread) = this.over.as_ref().and_then(|over| shell::session_in(&over.own.entry, cx)) {
                            window.defer(cx, move |window, cx| shell::delete_task_folder(thread, window, cx));
                        }
                    }))
                });
                v_flex().w_full().gap(px(8.)).children((!done).then(|| muted(words))).child(h_flex().child(delete))
            }
            Offer::Bring { target, commits, all, files } => {
                let subjects = over.brought.as_ref().map(|brought| &brought.subjects[..]).unwrap_or_default();
                let lines = subjects.iter().take(NAMED).map(|subject| {
                    let mark = div().size(px(4.)).flex_none().rounded_full().bg(app.icon_muted);
                    let words = div().min_w_0().truncate().child(subject.clone());
                    h_flex()
                        .w_full()
                        .gap(px(8.))
                        .pl(px(2.))
                        .text_size(app.font_meta)
                        .line_height(app.line_meta)
                        .text_color(app.text_soft)
                        .child(mark)
                        .child(words)
                });
                let lines: Vec<_> = lines.collect();
                let rest = (*commits > NAMED).then(|| t_with(cx, "and {{n}} more", &[("n", Arg::Int((*commits - NAMED) as i64))]));
                let moved = over.own.from.as_ref().filter(|from| *from != target).map(|from| {
                    let args = [("from", Arg::Str(from)), ("branch", Arg::Str(target))];
                    muted(t_with(cx, "This task began at {{from}}. The project folder is on {{branch}} now.", &args)).text_color(app.warning)
                });
                let title = widgets::facts_in_lines(brings(&strings, target, *commits, *all, *files).into_iter().map(fact));
                let title = title.text_size(app.font_ui).line_height(app.line_ui).text_color(app.text);
                let frame = v_flex().w_full().gap(px(4.)).child(title).children(lines).children(rest.map(|rest| muted(rest).pl(px(14.)))).children(moved);
                let button = match &over.message {
                    Some(message) => self.ask_message(message, target, free, app, cx),
                    None => {
                        let label = if over.doing.is_some() || over.then.is_some() { t(cx, "Taking over…") } else { over_into(cx, target) };
                        let (target, files) = (target.clone(), *files);
                        let button = widgets::button("over", label, Look::Primary, free, app)
                            .max_w_full()
                            .when(free, |button| button.on_click(cx.listener(move |this, _, window, cx| this.press_over(target.clone(), files, window, cx))));
                        h_flex().child(button)
                    }
                };
                v_flex().w_full().gap(px(8.)).child(frame).child(button)
            }
        };
        Some(card.children(went).child(body))
    }

    /// The message for the commit that is made first.
    fn ask_message(&self, message: &Entity<TextareaState>, target: &str, free: bool, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let into = target.to_owned();
        let go = widgets::button("over-commit", t(cx, "Commit and take over"), Look::Primary, free, app)
            .when(free, |button| button.on_click(cx.listener(move |this, _, window, cx| this.commit_over(into.clone(), window, cx))));
        let cancel = widgets::button("over-cancel", t(cx, "Cancel"), Look::Plain, true, app).on_click(cx.listener(|this, _, _, cx| {
            if let Some(over) = &mut this.over {
                over.message = None;
            }
            cx.notify();
        }));
        let field = Textarea::new(message).appearance(false).bordered(false).text_size(app.font_ui).line_height(app.line_ui);
        let plate = div().w_full().px(px(8.)).py(px(4.)).rounded(app.radius_md).bg(app.bg_base).border_1().border_color(app.border).child(field);
        let words = widgets::muted(t(cx, "What is in no commit is committed first, with this message:"), app);
        v_flex().w_full().gap(px(6.)).child(words).child(plate).child(h_flex().flex_wrap().gap(px(6.)).child(go).child(cancel))
    }

    /// How it went, with the files that it is about and what helps.
    fn went(&self, went: &Went, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let strings = cx.global::<I18n>().0;
        let (icon, ink, words, detail) = match went {
            Went::Over(target) => (IconName::Check, app.success, t_with(cx, "Taken over into {{branch}}.", &[("branch", Arg::Str(target))]), None),
            Went::Conflicts { .. } => {
                let words = t(cx, "Both sides changed the same places in these files, so nothing was taken over. Both are as they were.");
                (IconName::TriangleAlert, app.warning, words, None)
            }
            Went::Not(refusal) => {
                let (words, detail) = refusal.words(&strings);
                (IconName::TriangleAlert, app.warning, words, detail)
            }
        };
        let files: &[String] = if let Went::Conflicts { files, .. } = went {
            files
        } else if let Went::Not(refusal) = went {
            refusal.files()
        } else {
            &[]
        };
        let named = files.iter().take(NAMED * 2).map(|file| div().w_full().truncate().text_color(app.text_soft).child(file.clone()));
        let rest = files.len().saturating_sub(NAMED * 2);
        let rest = (rest > 0).then(|| div().text_color(app.text_muted).child(t_with(cx, "and {{n}} more", &[("n", Arg::Int(rest as i64))])));
        let helps = match went {
            Went::Conflicts { target, files } => Some((t(cx, "Have the agent settle it"), to_settle(&strings, target, files))),
            Went::Not(Refusal::BranchGone) => {
                let branch = self.over.as_ref().and_then(|over| over.own.branch.clone()).unwrap_or_default();
                Some((t(cx, "Have the agent settle it"), strings.t_with(BRING_BACK, &[("branch", Arg::Str(&branch))])))
            }
            _ => None,
        };
        let helps = helps.map(|(label, prompt)| {
            // It is written into the message, and the person sends it.
            let button = widgets::button("over-agent", label, Look::Plain, true, app);
            button.on_click(move |_, window, cx| workbench::to_prompt(ForPrompt::Lines(prompt.clone()), window, cx)).into_any_element()
        });
        let project = matches!(went, Went::Not(Refusal::ProjectChanged(_) | Refusal::NoBranch | Refusal::ProjectMoved(_))).then(|| {
            let project = self.over.as_ref().map(|over| over.own.project.clone()).unwrap_or_default();
            let button = widgets::button("over-project", t(cx, "Show the project folder"), Look::Plain, true, app);
            button.on_click(move |_, window, cx| shell::look_at_project(project.clone(), window, cx)).into_any_element()
        });
        let buttons: Vec<_> = helps.into_iter().chain(project).collect();
        let sign = div().h(app.line_meta).flex().items_center().flex_none().child(Icon::new(icon).size(px(13.)).text_color(ink));
        let copy = v_flex().flex_1().min_w_0().gap(px(3.)).child(div().text_color(app.text).child(words)).children(named).children(rest);
        let copy = copy.children(detail.map(|detail| div().text_color(app.text_muted).child(detail)));
        let copy = copy.when(!buttons.is_empty(), |copy| copy.child(h_flex().flex_wrap().gap(px(6.)).pt(px(4.)).children(buttons)));
        h_flex().w_full().items_start().gap(px(7.)).text_size(app.font_meta).line_height(app.line_meta).child(sign).child(copy)
    }

    /// The folder of a task is gone, and not without a repository.
    pub(super) fn is_gone(&self) -> bool {
        self.over.is_some() && matches!(self.known, Known::None) && !self.without_git
    }
}

const BRING_BACK: &str = "The branch {{branch}} of this folder was deleted. Create it again at the last commit that this folder was on, which Git's \
    reflog has, and leave the files as they are.";

fn over_into(cx: &App, target: &str) -> SharedString {
    t_with(cx, "Take over into {{branch}}", &[("branch", Arg::Str(target))])
}

/// What the work of the task is.
fn brings(strings: &Strings, target: &str, commits: usize, all: bool, files: u64) -> Vec<String> {
    let args = [("target", Arg::Str(target)), ("count", Arg::Int(commits as i64))];
    let commits = (commits > 0).then(|| {
        let key = if all { "Commits not in {{target}}: {{count}}" } else { "Commits not in {{target}}: {{count}} or more" };
        strings.t_with(key, &args)
    });
    let files = (files > 0).then(|| strings.t_with("Uncommitted files: {{count}}", &[("count", Arg::Int(files as i64))]));
    commits.into_iter().chain(files).collect()
}

/// What the agent is asked for when both sides changed the same places.
fn to_settle(strings: &Strings, target: &str, files: &[String]) -> String {
    let ask = strings.t_with(
        "Merge the branch {{target}} into the branch of this folder and settle the conflicts in the files below, so that what both sides wanted is \
        there. Commit the result. Do not touch the project folder.",
        &[("target", Arg::Str(target))],
    );
    format!("{ask}\n\n{}", files.iter().map(|file| format!("- {file}")).collect::<Vec<_>>().join("\n"))
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

    use coy_i18n::Locale;
    use serde_json::{Value, json};

    use super::*;
    use crate::strings::tests::untranslated;

    fn status(branch: &str, more: Value) -> GitStatus {
        let mut value = json!({ "repository": true, "root": "/w", "branch": branch, "files": [] });
        for (key, field) in more.as_object().into_iter().flatten() {
            value[key] = field.clone();
        }
        serde_json::from_value(value).unwrap()
    }

    fn brought(target: &str, subjects: &[&str]) -> Brought {
        Brought { target: target.into(), subjects: subjects.iter().map(|it| (*it).to_owned()).collect(), all: true }
    }

    #[test]
    fn the_card_offers_what_the_projects_branch_does_not_have() {
        let (own, main) = (status("fix", json!({})), status("main", json!({})));
        let (none, two) = (brought("main", &[]), brought("main", &["b", "a"]));
        assert_eq!(offer(&own, None, Some(&two)), Offer::Wait, "nobody knows where it would go");
        assert_eq!(offer(&own, Some(&main), None), Offer::Wait);
        assert_eq!(offer(&own, Some(&main), Some(&none)), Offer::Nothing("main".into()));
        assert_eq!(offer(&own, Some(&main), Some(&two)), Offer::Bring { target: "main".into(), commits: 2, all: true, files: 0 });
        let changed = status("fix", json!({ "files": [{ "path": "a", "index": " ", "worktree": "M" }], "untrackedOmitted": 2 }));
        assert_eq!(offer(&changed, Some(&main), Some(&none)), Offer::Bring { target: "main".into(), commits: 0, all: true, files: 3 });
        let gone = status("fix", json!({ "unborn": true, "files": [{ "path": "a", "index": "A", "worktree": " " }] }));
        assert_eq!(offer(&gone, Some(&main), Some(&two)), Offer::Lost, "its files are not committed as if they were the first");
        // The project went to another branch, and what was read is of the first.
        assert_eq!(offer(&own, Some(&status("next", json!({}))), Some(&two)), Offer::Wait);
        let unread = Brought { all: false, ..none };
        assert_eq!(offer(&own, Some(&main), Some(&unread)), Offer::Wait, "that is not nothing");
    }

    #[test]
    fn a_reason_goes_with_what_it_was_said_of() {
        let own = Own { entry: "e".into(), folder: "/w".into(), branch: Some("fix".into()), from: Some("main".into()), project: "/p".into() };
        let (one, two) = (brought("main", &["a"]), brought("main", &["merged", "a"]));
        let after = |went: Went, reads: &[(&Brought, bool)]| {
            let mut over = TakeOver {
                own: Arc::new(own.clone()),
                project: None,
                brought: None,
                reading: None,
                message: None,
                then: None,
                doing: None,
                went: Some(went),
                said_of: None,
            };
            reads.iter().for_each(|(brought, changed)| over.outlived(brought, *changed));
            over.went.is_some()
        };
        let conflicts = || Went::Conflicts { target: "main".into(), files: vec!["a".into()] };
        assert!(after(conflicts(), &[(&one, false), (&one, false)]), "nothing has happened since");
        assert!(!after(conflicts(), &[(&one, false), (&two, false)]), "the agent has settled it");
        let dirty = || Went::Not(Refusal::ProjectChanged(vec!["b".into()]));
        assert!(after(dirty(), &[(&one, false), (&one, true)]), "this window sees the changes later than the core");
        assert!(!after(dirty(), &[(&one, false), (&one, true), (&one, false)]), "they were committed or stashed");
        assert!(after(Went::Over("main".into()), &[(&one, false), (&two, true)]), "that is true for good");
    }

    #[test]
    fn the_card_says_why_nothing_can_be_taken_over() {
        let (own, main) = (status("fix", json!({})), status("main", json!({})));
        let detached = |branch: &str| status(branch, json!({ "detached": true }));
        let read = brought("main", &["a"]);
        let why = |own: &GitStatus, project: &GitStatus| match offer(own, Some(project), Some(&read)) {
            Offer::Not(why) => why,
            other => panic!("{other:?}"),
        };
        let reasons = [why(&detached("HEAD (1a2b)"), &main), why(&own, &detached("HEAD (1a2b)")), why(&status("fix", json!({ "operation": "merge" })), &main)];
        assert!(reasons[0].starts_with("This folder is on no branch") && reasons[1].starts_with("The project folder is on no branch"));
        assert!(untranslated(reasons).is_empty());
    }

    #[test]
    fn the_line_counts_commits_and_files() {
        let strings = Strings::new(Locale::En);
        assert_eq!(brings(&strings, "main", 2, true, 3), ["Commits not in main: 2", "Uncommitted files: 3"]);
        assert_eq!(brings(&strings, "main", 0, true, 1), ["Uncommitted files: 1"]);
        assert_eq!(brings(&strings, "main", 500, false, 0), ["Commits not in main: 500 or more"]);
        assert!(to_settle(&strings, "main", &["a.txt".into(), "b.txt".into()]).ends_with("project folder.\n\n- a.txt\n- b.txt"));
        assert!(untranslated([BRING_BACK, "Commits not in {{target}}: {{count}}", "Commits not in {{target}}: {{count}} or more"]).is_empty());
    }
}
