//! Settings, General, Task folders: whether a new task gets a folder of its own by itself, whether folders go by themselves once their work is
//! in the project, and all that there are, with what is in them and nowhere else. The core reads each of them for the list, which takes
//! a moment, so it is read when the page is shown and after something was done.

use std::path::Path;

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::{Value, json};

use super::calls::{self, Settings, Worker};
use super::clearing::{self, Target};
use super::refusal::Refusal;
use super::rules::{Holds, Row};
use crate::connection::Core;
use crate::fonts;
use crate::project;
use crate::shell;
use crate::strings::{I18n, size, t};
use crate::theme::AppTheme;
use crate::widgets::{self, Look, fact};
use crate::workbench::side::{reachable, small_button};

/// The core's settings that are shown: the title and what it does.
const BY_ITSELF: (&str, &str) =
    ("Start new tasks in a folder of their own", "What you chose last for a project comes first. A task of a project without Git works in the project folder.");
const CLEANUP: (&str, &str) = (
    "Delete folders that are no longer needed",
    "Only when all of the work is in the project: folders of deleted and archived tasks, those not used for long, and the oldest when there are many.",
);

pub struct TaskFolders {
    core: Option<Core>,
    settings: Option<Settings>,
    rows: Option<Vec<Row>>,
    error: Option<SharedString>,
    reading: Option<Task<()>>,
}

/// The folders of one project stand together, and those whose session is gone after the others. An entry of the core that has neither a
/// folder nor a session is left out: nobody can do anything with it, and the core does not let go of it.
fn ordered(mut rows: Vec<Row>) -> Vec<Row> {
    rows.retain(|row| row.sessions().next().is_some() || !matches!(Holds::of(row, [], []), Holds::Gone));
    rows.sort_by(|one, other| (&one.project_path, !one.retained, &one.id).cmp(&(&other.project_path, !other.retained, &other.id)));
    rows
}

impl TaskFolders {
    pub fn new(core: Option<Core>, cx: &mut Context<Self>) -> TaskFolders {
        let mut folders = TaskFolders { core: None, settings: None, rows: None, error: None, reading: None };
        folders.set_core(core, cx);
        folders
    }

    pub fn set_core(&mut self, core: Option<Core>, cx: &mut Context<Self>) {
        (self.core, self.rows, self.settings) = (core, None, None);
        self.read(cx);
    }

    pub fn read(&mut self, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else { return cx.notify() };
        let (one, other) = (core.client.clone(), core.client.clone());
        let settings = core.spawn(calls::settings(one, None));
        let rows = core.spawn(async move { calls::list(&other).await });
        self.reading = Some(cx.spawn(async move |this, cx| {
            let settings = settings.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(Ok(settings)) = settings {
                    this.settings = Some(settings);
                }
                cx.notify();
            });
            let Some(rows) = rows.await else { return };
            let _ = this.update(cx, |this, cx| {
                this.reading = None;
                match rows {
                    Ok(rows) => this.rows = Some(ordered(rows)),
                    Err(refusal) => this.fail(&refusal, cx),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn fail(&mut self, refusal: &Refusal, cx: &App) {
        let (words, detail) = refusal.words(&cx.global::<I18n>().0);
        self.error = Some(detail.map_or(words.clone(), |detail| format!("{words} {detail}").into()));
    }

    fn change(&mut self, changed: Value, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else { return };
        let changing = core.spawn(calls::settings(core.client.clone(), Some(changed)));
        self.error = None;
        cx.spawn(async move |this, cx| {
            let answer = changing.await;
            let _ = this.update(cx, |this, cx| {
                match answer {
                    Some(Ok(settings)) => {
                        this.settings = Some(settings);
                        cx.defer(shell::folder_settings_changed);
                    }
                    Some(Err(refusal)) => this.fail(&refusal, cx),
                    None => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn delete(&mut self, row: &Row, window: &mut Window, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else { return };
        let worker = match (row.sessions().next(), &row.branch) {
            (Some(owner), _) if row.retained => shell::worker_of(owner, &row.id, cx),
            (Some(later), Some(branch)) => Some(Worker { thread: later.clone(), branch: branch.clone() }),
            _ => None,
        };
        let target = Target { entry: row.id.clone(), folder: row.path.clone(), branch: row.branch.clone(), worker };
        self.error = None;
        let this = cx.weak_entity();
        let done = move |deleted: calls::Answer<()>, _: &mut Window, cx: &mut App| {
            let _ = this.update(cx, |this, cx| {
                if let Err(refusal) = &deleted {
                    this.fail(refusal, cx);
                }
                this.read(cx);
            });
        };
        clearing::ask(core, target, std::rc::Rc::new(done), window, cx);
        cx.notify();
    }

    fn row(&self, at: usize, row: &Row, last: bool, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let holds = Holds::of(row, [], []);
        let session = row.sessions().next().cloned();
        let title = match row.owner_title.clone().filter(|_| row.retained).or_else(|| shell::title_of_folder(&row.id, cx)) {
            _ if session.is_none() => t(cx, "The session was deleted"),
            Some(title) if !title.trim().is_empty() => SharedString::from(title),
            _ => t(cx, "Untitled session"),
        };
        let title = div().min_w_0().truncate().text_size(app.font_ui).line_height(app.line_ui).font_weight(fonts::LABEL).child(title);
        let title = title.text_color(if session.is_some() { app.text } else { app.text_muted });
        let archived = (row.retained && row.owner_archived == Some(true)).then(|| widgets::muted(t(cx, "Archived"), app));
        let room = row.size_bytes.map(|bytes| if row.size_complete { size(bytes) } else { format!("{} +", size(bytes)) });
        let branch = row.branch.clone().map(|branch| fact(branch).gives_way());
        let about = widgets::facts([fact(project::name(&row.project_path))].into_iter().chain(branch).chain(room.map(fact)));
        let state = widgets::quiet(widgets::facts_in_lines(holds.short(&cx.global::<I18n>().0).into_iter().map(fact)), app);
        let state = state.when(!holds.is_done_with(), |state| state.text_color(app.text_soft));
        // What was done there is not lost with its session: another task can go on with it.
        let go_on = match (session, &row.branch) {
            (Some(session), _) => Some((
                "Open the session",
                Box::new(move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                    shell::open_session(session.clone(), window, cx);
                }) as Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>,
            )),
            (None, Some(branch)) if row.size_bytes.is_some() => {
                let (project, branch) = (row.project_path.clone(), branch.clone());
                Some((
                    "Go on in a new task",
                    Box::new(move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                        shell::go_on_with(project.clone(), branch.clone(), window, cx);
                    }) as Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>,
                ))
            }
            _ => None,
        };
        let go_on = go_on.map(|(label, act)| widgets::button(("folder-go-on", at), t(cx, label), Look::Plain, true, app).on_click(act));
        let folder = Path::new(&row.path).join("");
        let open = row.size_bytes.is_some().then(|| {
            reachable(small_button(("folder-show", at), Lucide::FolderOpen, t(cx, "Open folder"), true, app), app)
                .on_click(move |_, _, cx| cx.open_with_system(&folder))
        });
        let deleted = row.clone();
        let delete = widgets::button(("folder-delete", at), t(cx, "Delete…"), Look::Danger, true, app)
            .on_click(cx.listener(move |this, _, window, cx| this.delete(&deleted, window, cx)));
        let words = v_flex().flex_1().min_w_0().gap(px(2.)).child(h_flex().w_full().gap(px(8.)).child(title).children(archived));
        h_flex()
            .w_full()
            .py(px(12.))
            .gap(px(16.))
            .when(!last, |row| row.border_b_1().border_color(app.border_muted))
            .child(words.child(widgets::quiet(about, app)).child(state))
            .child(h_flex().flex_none().gap(px(6.)).children(open).children(go_on).child(delete))
            .into_any_element()
    }
}

impl Render for TaskFolders {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let settings = self.settings.clone();
        let by_itself = Switch::new("folders-by-itself")
            .checked(settings.as_ref().is_some_and(Settings::by_itself))
            .disabled(settings.is_none())
            .on_click(cx.listener(|this, on: &bool, _, cx| this.change(json!({ "newTaskDefault": if *on { "worktree" } else { "branch" } }), cx)));
        let cleanup = Switch::new("folders-cleanup")
            .checked(settings.as_ref().is_some_and(|settings| settings.auto_cleanup))
            .disabled(settings.is_none())
            .on_click(cx.listener(|this, on: &bool, _, cx| this.change(json!({ "autoCleanup": on }), cx)));
        let switches = vec![
            widgets::setting(t(cx, BY_ITSELF.0), Some(t(cx, BY_ITSELF.1)), by_itself, false, &app),
            widgets::setting(t(cx, CLEANUP.0), Some(t(cx, CLEANUP.1)), cleanup, true, &app),
        ];
        let rows = self.rows.clone();
        let list = match &rows {
            Some(rows) if !rows.is_empty() => {
                let rows = rows.iter().enumerate().map(|(at, row)| self.row(at, row, at + 1 == rows.len(), &app, cx)).collect();
                widgets::card(rows, &app)
            }
            Some(_) => div().px(px(4.)).child(widgets::muted(t(cx, "No task has a folder of its own now."), &app)),
            None if self.reading.is_some() => div().px(px(4.)).child(widgets::muted(t(cx, "Loading…"), &app)),
            None => div(),
        };
        v_flex()
            .w_full()
            .gap(px(12.))
            .children(self.error.clone().map(|words| widgets::error_notice(words, None, &app)))
            .child(widgets::group(t(cx, "Task folders"), None, switches, &app))
            .child(list)
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: the Kit's glob brings GPUI's own `test` attribute, which would shadow Rust's.
    use super::{BY_ITSELF, CLEANUP, Row, ordered};
    use crate::strings::tests::untranslated;

    #[test]
    fn the_folders_of_a_project_stand_together() {
        let row = |project: &str, id: &str, retained: bool| Row {
            project_path: project.into(),
            id: id.into(),
            state: "ready".into(),
            owner_session_id: Some("s".into()),
            retained,
            size_bytes: Some(1),
            ..Row::default()
        };
        let rows = ordered(vec![row("/b", "x", true), row("/a", "left", false), row("/b", "a", true), row("/a", "z", true)]);
        assert_eq!(rows.iter().map(|row| row.id.as_str()).collect::<Vec<_>>(), ["z", "left", "a", "x"]);
        let gone = |retained: bool| Row { size_bytes: None, ..row("/a", "gone", retained) };
        assert_eq!(ordered(vec![gone(true), gone(false)]), [gone(true)], "its session can be told what became of its folder");
    }

    #[test]
    fn the_words_kept_here_are_in_the_catalogs() {
        let missing = untranslated([BY_ITSELF.0, BY_ITSELF.1, CLEANUP.0, CLEANUP.1, "Open the session", "Go on in a new task"]);
        assert!(missing.is_empty(), "{missing:#?}");
    }
}
