//! Where a new task works, beside the project over the message field: in the project's folder, or in one of its own on a new branch. What
//! the project cannot do is not offered, and a press on the button says why. What a project's last task had, its next one has too; for a
//! project without one the core's setting for new tasks holds.

use std::sync::Arc;

use coy_i18n::Arg;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{Disableable, Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::json;

use super::calls::{self, Settings};
use super::rules::{self, Footing, Ground, Wanted, Why};
use crate::composer::Composer;
use crate::connection::Core;
use crate::fonts;
use crate::project;
use crate::strings::{t, t_with};
use crate::theme::AppTheme;
use crate::widgets::{self, Look};
use crate::workbench::changes_view::branches::as_name;
use crate::workbench::watch::{self, Known};
use crate::workbench::{self, BenchPrefs, Folder, Side};

pub struct FolderChoice {
    composer: WeakEntity<Composer>,
    core: Option<Core>,
    /// The project of the new task; `None` for a session, and for a task without one.
    project: Option<String>,
    /// What Git says of the project's folder.
    repository: Option<(Entity<watch::Repository>, Subscription)>,
    /// Whether Git is installed. It is asked only where it says of no repository.
    git: Option<bool>,
    far: bool,
    settings: Settings,
    branches: Vec<String>,
    /// What was pressed for this very task.
    own: Option<bool>,
    /// The task goes on with this branch, which has a folder already.
    branch: Option<String>,
    carry: bool,
    /// The person knows that the folder takes much room.
    large: bool,
    name: Entity<InputState>,
    /// The name was typed, and is not the one that was proposed.
    typed: bool,
    open: bool,
    asking: Vec<Task<()>>,
    _hears: Subscription,
}

/// What the person has chosen for one task.
#[derive(Clone, Debug, Default)]
pub struct Picks {
    own: Option<bool>,
    branch: Option<String>,
    carry: bool,
    large: bool,
    name: Option<String>,
}

impl Picks {
    /// The task goes on in a folder that was there before it.
    pub fn goes_on(&self) -> bool {
        self.branch.is_some()
    }

    #[cfg(test)]
    pub fn on(branch: &str) -> Picks {
        Picks { own: Some(true), branch: Some(branch.into()), ..Picks::default() }
    }
}

impl FolderChoice {
    pub fn new(composer: WeakEntity<Composer>, window: &mut Window, cx: &mut Context<Self>) -> FolderChoice {
        let name = cx.new(|cx| InputState::new(window, cx));
        let hears = cx.subscribe_in(&name, window, |this, field, event: &InputEvent, window, cx| match event {
            InputEvent::Change => {
                // An emptied field asks for the proposal again. What this writes itself is not told as a change.
                this.typed = !field.read(cx).value().trim().is_empty();
                cx.notify();
            }
            InputEvent::PressEnter { .. } => this.set_open(false, window, cx),
            _ => {}
        });
        FolderChoice {
            composer,
            core: None,
            project: None,
            repository: None,
            git: None,
            far: false,
            settings: Settings::default(),
            branches: Vec::new(),
            own: None,
            branch: None,
            carry: false,
            large: false,
            name,
            typed: false,
            open: false,
            asking: Vec::new(),
            _hears: hears,
        }
    }

    /// The project of the new task. Another one is another choice.
    pub fn set(&mut self, core: Option<&Core>, project: Option<&str>, cx: &mut Context<Self>) {
        let same_core = match (&self.core, core) {
            (Some(one), Some(other)) => Arc::ptr_eq(&one.client, &other.client),
            (one, other) => one.is_none() && other.is_none(),
        };
        if same_core && self.project.as_deref() == project {
            return;
        }
        if self.project.as_deref() != project {
            (self.own, self.branch) = (None, None);
            (self.carry, self.large, self.typed, self.far, self.open) = (false, false, false, false, false);
            self.branches.clear();
        }
        (self.core, self.project, self.git) = (core.cloned(), project.map(str::to_owned), None);
        self.repository = self.project.clone().map(|project| {
            let repository = watch::repository(&Folder::new(project, None), cx);
            let hears = cx.observe(&repository, |this, _, cx| this.look_for_git(cx));
            (repository, hears)
        });
        self.asking.clear();
        self.look_for_git(cx);
        if let Some(core) = self.core.clone().filter(|_| self.project.is_some()) {
            self.read_settings(&core, cx);
        }
        if let Some(folder) = self.project.clone() {
            let looking = cx.background_spawn(async move { calls::is_far(&folder) });
            self.asking.push(cx.spawn(async move |this, cx| {
                let far = looking.await;
                let _ = this.update(cx, |this, cx| {
                    this.far = far;
                    cx.notify();
                });
            }));
        }
        cx.notify();
    }

    /// The settings were changed on their page.
    pub fn read_again(&mut self, cx: &mut Context<Self>) {
        if let Some(core) = self.core.clone().filter(|_| self.project.is_some()) {
            self.read_settings(&core, cx);
        }
    }

    fn read_settings(&mut self, core: &Core, cx: &mut Context<Self>) {
        let reading = core.spawn(calls::settings(core.client.clone(), None));
        self.asking.push(cx.spawn(async move |this, cx| {
            let Some(Ok(settings)) = reading.await else { return };
            let _ = this.update(cx, |this, cx| {
                this.settings = settings;
                cx.notify();
            });
        }));
    }

    /// The core says of every folder that it is no repository when there is no Git.
    fn look_for_git(&mut self, cx: &mut Context<Self>) {
        let none = self.repository.as_ref().is_some_and(|(repository, _)| matches!(repository.read(cx).known(), Known::None));
        if let Some(core) = self.core.clone().filter(|_| none && self.git.is_none()) {
            let client = core.client.clone();
            let asking = core.spawn(async move {
                use mixdog_app_server_client::{CallOptions, ProtocolClient};
                client.call_raw("git/cliStatus", json!({}), CallOptions::default()).await
            });
            self.asking.push(cx.spawn(async move |this, cx| {
                let Some(Ok(answer)) = asking.await else { return };
                let _ = this.update(cx, |this, cx| {
                    this.git = Some(answer["installed"] != false);
                    cx.notify();
                });
            }));
        }
        cx.notify();
    }

    fn footing(&self, cx: &App) -> Footing {
        let Some((repository, _)) = &self.repository else { return Footing::Unknown };
        match (repository.read(cx).known(), self.git) {
            _ if self.far => Footing::No(Why::Network),
            (Known::Status(status), _) => Footing::of(status, true, false),
            (Known::None, Some(git)) => Footing::of(&Default::default(), git, false),
            _ => Footing::Unknown,
        }
    }

    /// Whether the task has a folder of its own as it stands.
    pub fn is_own(&self, cx: &App) -> bool {
        let Some(project) = &self.project else { return false };
        let last = || BenchPrefs::get(cx).task_folders.get(&project::identity(project, cfg!(windows))).copied();
        !matches!(self.footing(cx), Footing::No(_)) && self.own.or_else(last).unwrap_or_else(|| self.settings.by_itself())
    }

    /// How the task is to begin, when that is in a folder of its own.
    pub fn wanted(&self, cx: &App) -> Option<Wanted> {
        self.is_own(cx).then(|| Wanted {
            name: as_name(&self.name.read(cx).value()).filter(|_| self.typed),
            carry: self.carry,
            by_itself: self.own.is_none(),
            branch: self.branch.clone(),
            large: self.large,
        })
    }

    pub fn picks(&self, cx: &App) -> Picks {
        let name = self.typed.then(|| self.name.read(cx).value().to_string());
        Picks { own: self.own, branch: self.branch.clone(), carry: self.carry, large: self.large, name }
    }

    /// The task is a new one again, and stands as it did.
    pub fn pick_again(&mut self, picks: Picks, window: &mut Window, cx: &mut Context<Self>) {
        (self.own, self.branch, self.carry, self.large) = (picks.own, picks.branch, picks.carry, picks.large);
        self.typed = picks.name.is_some();
        if let Some(name) = picks.name {
            self.name.update(cx, |field, cx| field.set_value(name, window, cx));
        }
        cx.notify();
    }

    /// The person was asked, and wants the folder as large as it is.
    pub fn allow_large(&mut self) {
        self.large = true;
    }

    /// The task has begun as it stands, and the next one of the project begins in the same way.
    pub fn remember(&self, cx: &mut Context<Self>) {
        // What nobody chose is not kept: it is what the setting says, and that may be another one tomorrow.
        if let (Some(project), Some(own)) = (&self.project, self.own) {
            let project = project::identity(project, cfg!(windows));
            BenchPrefs::update(cx, |prefs| {
                prefs.task_folders.insert(project, own);
            });
        }
    }

    /// Has the task go on with a branch of the project, in the folder that has it.
    pub fn go_on_with(&mut self, branch: String, cx: &mut Context<Self>) {
        (self.own, self.branch) = (Some(true), Some(branch));
        cx.notify();
    }

    /// Shows the choice, for whoever is told that the name will not do.
    pub fn set_open(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.open == open {
            return;
        }
        self.open = open;
        if open {
            if let Some(core) = self.core.clone() {
                self.read_settings(&core, cx);
                self.read_branches(&core, window, cx);
            }
            self.propose(window, cx);
            // The name is what can be typed here. The popover takes the keys itself first.
            cx.defer_in(window, |this, window, cx| {
                if this.open && this.is_own(cx) && this.branch.is_none() {
                    this.take_keys(window, cx);
                }
            });
        } else {
            // The keys go back to the message, unless a click beside this has given them to something else.
            let composer = self.composer.clone();
            cx.defer_in(window, move |this, window, cx| {
                if this.name.focus_handle(cx).is_focused(window) {
                    let _ = composer.update(cx, |composer, cx| composer.focus(window, cx));
                }
            });
        }
        cx.notify();
    }

    fn read_branches(&mut self, core: &Core, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.project.clone() else { return };
        let client = core.client.clone();
        let reading = core.spawn(async move { calls::branches(&client, &project).await });
        self.asking.push(cx.spawn_in(window, async move |this, cx| {
            let Some(Ok(branches)) = reading.await else { return };
            let _ = this.update_in(cx, |this, window, cx| {
                this.branches = branches;
                this.propose(window, cx);
            });
        }));
    }

    /// Writes the name into the field that the branch gets when nobody types another.
    fn propose(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.typed {
            return cx.notify();
        }
        let message = self.composer.upgrade().map(|composer| composer.read(cx).text(cx)).unwrap_or_default();
        let name = rules::proposed(&message, &self.settings.branch_prefix, &self.branches, self.carry);
        self.name.update(cx, |field, cx| field.set_value(name, window, cx));
        cx.notify();
    }

    fn take_keys(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.name.update(cx, |field, cx| {
            field.focus(window, cx);
            field.select_all(window, cx);
        });
    }

    fn choose(&mut self, own: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.own = Some(own);
        self.branch = None;
        if own {
            self.take_keys(window, cx);
        } else {
            self.set_open(false, window, cx);
            let composer = self.composer.clone();
            cx.defer_in(window, move |_, window, cx| {
                let _ = composer.update(cx, |composer, cx| composer.focus(window, cx));
            });
        }
        cx.notify();
    }

    /// One of the two ways: its name, and a line about it.
    fn way(&self, own: bool, chosen: bool, about: SharedString, app: &AppTheme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let label = t(cx, if own { "Work in a folder of its own" } else { "Work in this folder" });
        let ring = app.border_strong;
        let mark = div().size(px(14.)).mt(px(3.)).flex_none().rounded_full().border_1().border_color(if chosen { app.accent_bg } else { app.border_strong });
        let mark = mark.flex().items_center().justify_center().when(chosen, |mark| mark.child(div().size(px(8.)).rounded_full().bg(app.accent_bg)));
        let words = v_flex().flex_1().min_w_0().child(div().text_size(app.font_ui).line_height(app.line_ui).text_color(app.text).child(label.clone()));
        h_flex()
            .id(if own { "own-folder" } else { "this-folder" })
            .role(Role::RadioButton)
            .aria_label(label)
            .w_full()
            .items_start()
            .gap(px(10.))
            .px(px(8.))
            .py(px(6.))
            .rounded(app.radius_md)
            .border_1()
            .border_color(transparent_black())
            .tab_index(0)
            .focus_visible(move |style| style.border_color(ring))
            .cursor_pointer()
            .hover(|style| style.bg(app.hover))
            .child(mark)
            .child(words.child(widgets::muted(about, app)))
            .on_click(cx.listener(move |this, _, window, cx| this.choose(own, window, cx)))
    }

    /// The name of the branch, where it begins, and what becomes of the project's changes.
    fn details(&self, ground: &Ground, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let typed = self.name.read(cx).value().trim().to_owned();
        let prefix = &self.settings.branch_prefix;
        let moves = self.carry && ground.changed > 0;
        let named = match as_name(&typed) {
            Some(name) if moves => Some(format!("{prefix}{}", rules::plain(&name, prefix))),
            named => named,
        };
        // What it will be called, or that it cannot be.
        let taken = |name: &str| format!("{name}: {}", t(cx, "There is already something with that name."));
        let note = match &named {
            Some(name) if rules::is_taken(name, &self.branches) => Some((IconName::TriangleAlert, SharedString::from(taken(name)))),
            Some(name) if *name != typed => Some((IconName::ArrowRight, name.clone().into())),
            _ => None,
        };
        let line = |icon: IconName, words: SharedString| {
            let line = h_flex().w_full().items_start().gap(px(6.)).text_size(app.font_meta).line_height(app.line_meta).text_color(app.text_muted);
            line.child(Icon::new(icon).size(px(12.)).mt(px(2.)).flex_none()).child(div().flex_1().min_w_0().child(words))
        };
        let begins = match &ground.at {
            Ok(branch) => t_with(cx, "It begins at {{branch}}, where this folder is now.", &[("branch", Arg::Str(branch))]),
            Err(commit) => t_with(cx, "It begins at the commit {{commit}}, where this folder is now.", &[("commit", Arg::Str(commit))]),
        };
        let plain = moves.then(|| widgets::muted(t(cx, "When changes move along, the name can only have small English letters, digits and hyphens."), app));
        let changes = (ground.changed > 0).then(|| {
            let count = [("count", Arg::Int(ground.changed as i64))];
            let label = t(cx, "Move them there. They are then no longer here.");
            let carry = Checkbox::new("carry").small().label(label).checked(self.carry).on_change(cx.listener(|this, on: &bool, window, cx| {
                this.carry = *on;
                this.propose(window, cx);
            }));
            let words = match self.carry {
                true => t_with(cx, "Uncommitted files: {{count}}", &count),
                false => t_with(cx, "Files with uncommitted changes in this folder: {{count}}. The task does not get them.", &count),
            };
            v_flex().w_full().gap(px(6.)).pt(px(8.)).border_t_1().border_color(app.border_muted).child(widgets::muted(words, app)).child(carry)
        });
        let label = div().text_size(app.font_meta).line_height(app.line_meta).font_weight(fonts::LABEL).text_color(app.text_soft);
        v_flex()
            .w_full()
            .gap(px(6.))
            .pl(px(33.))
            .pr(px(9.))
            .pb(px(6.))
            .child(label.child(t(cx, "New branch name")))
            .child(Input::new(&self.name).small())
            .children(note.map(|(icon, words)| line(icon, words)))
            .children(plain)
            .child(widgets::muted(begins, app))
            .children(changes)
    }

    fn content(&self, footing: &Footing, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let own = self.is_own(cx);
        let here = self.project.as_deref().map(project::name).unwrap_or_default();
        let list = v_flex().w(px(340.)).gap(px(2.)).p(px(2.)).child(self.way(false, !own, here.into(), app, cx));
        match footing {
            Footing::No(why) => {
                // It cannot be chosen, so there is nothing to press but what would help.
                let changes = why.is_for_changes().then(|| {
                    widgets::button("to-changes", t(cx, "Show changes"), Look::Plain, true, app).on_click(cx.listener(|this, _, window, cx| {
                        this.set_open(false, window, cx);
                        workbench::show_side(Side::Changes, window, cx);
                    }))
                });
                let words = widgets::muted(t(cx, why.key()), app);
                list.child(v_flex().w_full().gap(px(8.)).pl(px(33.)).pr(px(9.)).py(px(6.)).child(words).children(changes.map(|button| h_flex().child(button))))
            }
            footing => {
                let about = t(cx, "On a new branch. The files of other tasks stay as they are.");
                let details = match (footing, &self.branch) {
                    (_, Some(branch)) if own => {
                        let words = t_with(cx, "It goes on with the branch {{branch}}.", &[("branch", Arg::Str(branch))]);
                        Some(div().pl(px(33.)).pr(px(9.)).pb(px(6.)).child(widgets::muted(words, app)))
                    }
                    (Footing::Yes(ground), None) if own => Some(self.details(ground, app, cx)),
                    _ => None,
                };
                list.child(self.way(true, own, about, app, cx)).children(details)
            }
        }
    }
}

impl Render for FolderChoice {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.project.is_none() {
            return Empty.into_any_element();
        }
        let app = AppTheme::global(cx).clone();
        let (own, footing) = (self.is_own(cx), self.footing(cx));
        let label = match &self.branch {
            // It goes on with work that is there already.
            Some(branch) if own => SharedString::from(branch.clone()),
            _ => t(cx, if own { "Work in a folder of its own" } else { "Work in this folder" }),
        };
        let words = h_flex()
            .min_w_0()
            .gap(px(4.))
            .text_size(app.font_ui)
            .text_color(app.text)
            .when(own, |words| words.child(Icon::new(Lucide::FolderGit2).size(px(14.)).flex_none().text_color(app.icon_muted)))
            .child(div().min_w_0().truncate().child(label.clone()))
            .child(Icon::new(IconName::ChevronDown).size(px(14.)).flex_none());
        let trigger = Button::new("folder-choice").ghost().h(px(28.)).px(px(8.)).accessibility_label(label).disabled(self.core.is_none()).child(words);
        let popover = Popover::new("folder-choices")
            .anchor(Anchor::BottomLeft)
            .trigger_style(StyleRefinement::default().min_w_0())
            .open(self.open)
            .on_open_change(cx.listener(|this, open: &bool, window, cx| this.set_open(*open, window, cx)))
            .trigger(trigger);
        popover.when(self.open, |popover| popover.child(self.content(&footing, &app, cx))).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use crate::strings::tests::untranslated;

    #[test]
    fn the_two_ways_are_in_the_catalogs() {
        let missing = untranslated(["Work in a folder of its own", "Work in this folder"]);
        assert!(missing.is_empty(), "{missing:#?}");
    }
}
