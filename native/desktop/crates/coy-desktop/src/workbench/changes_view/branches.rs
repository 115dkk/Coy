//! The branches, behind the name of the current one: a field that filters them, one line for a new branch, those of this computer and then
//! those of the remote that are not here yet. It looks and takes keys as the list over the message field does (`palette.rs`), which knows
//! only what goes into that field: the arrows move the mark, Enter takes the marked line, F2 renames it and Shift+Delete deletes it, Escape
//! puts the list away.

use std::ops::Range;

use coy_i18n::Arg;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants};
use gpui_kit::component::input::{Escape, Input, InputEvent, InputState, MoveDown, MoveUp};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde::Deserialize;
use serde_json::json;

use super::git::{Act, Git, Refusal};
use super::model::{Commit, detached_at};
use crate::confirm::{self, Question};
use crate::connection::Core;
use crate::fonts;
use crate::strings::{t, t_with};
use crate::theme::AppTheme;
use crate::widgets::{self, Look};
use crate::workbench::folder::Folder;
use crate::workbench::fs::GitStatus;
use crate::workbench::side::small_button;

actions!(branches, [RenameMarked, DeleteMarked]);

/// The key context of the list.
const LIST: &str = "BranchList";

/// The keys that hold in the list alone.
pub fn keys() -> [KeyBinding; 2] {
    // The field in it deletes with this key too, and there Delete does the same.
    [KeyBinding::new("f2", RenameMarked, Some(LIST)), KeyBinding::new("shift-delete", DeleteMarked, Some("BranchList > Input"))]
}

/// How tall a line is, and how many are seen at once.
const LINE: f32 = 32.;
const SEEN: usize = 10;

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Branch {
    pub name: String,
    pub current: bool,
    pub remote: bool,
    pub upstream: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Line {
    /// Makes a branch with the name that was typed, or asks for one.
    New(Option<String>),
    Heading(&'static str),
    Branch(usize),
}

/// What was typed as a name that Git takes for a branch: spaces and the signs that it does not take become hyphens. `None` when nothing is
/// left. The rules are those of `git check-ref-format --branch`.
pub(crate) fn as_name(typed: &str) -> Option<String> {
    let taken = |sign: char| !sign.is_whitespace() && !sign.is_control() && !"~^:?*[\\".contains(sign);
    let part = |part: &str| {
        let words: Vec<&str> = part.split(|sign| !taken(sign)).filter(|word| !word.is_empty()).collect();
        let mut name = words.join("-").replace("@{", "@-");
        while name.contains("..") {
            name = name.replace("..", ".");
        }
        let mut name = name.as_str();
        while let Some(shorter) = name.strip_prefix('.').or_else(|| name.strip_suffix('.')).or_else(|| name.strip_suffix(".lock")) {
            name = shorter;
        }
        name.to_owned()
    };
    let parts: Vec<String> = typed.split('/').map(part).filter(|part| !part.is_empty()).collect();
    let name = parts.join("/").trim_start_matches(['-', '/']).to_owned();
    (!["", "@", "HEAD"].contains(&name.as_str())).then_some(name)
}

/// There is a branch of that name on this computer.
fn is_taken(branches: &[Branch], name: &str) -> bool {
    branches.iter().any(|branch| !branch.remote && branch.name == name)
}

/// The lines for what was typed. A branch of the remote is there only while none here follows it or has its name.
fn lines(branches: &[Branch], typed: &str) -> Vec<Line> {
    let typed = typed.trim();
    let named = as_name(typed);
    let wanted = [Some(typed), named.as_deref()].map(|words| words.map(str::to_lowercase));
    let fits = |branch: &Branch| wanted.iter().flatten().any(|wanted| branch.name.to_lowercase().contains(wanted));
    let here = |name: &str| {
        let short = name.split_once('/').map_or(name, |(_, short)| short);
        branches.iter().any(|branch| !branch.remote && (branch.name == short || branch.upstream == name))
    };
    let of = |remote: bool| (0..branches.len()).filter(move |at| branches[*at].remote == remote && fits(&branches[*at])).map(Line::Branch);
    let local: Vec<Line> = of(false).collect();
    let remote: Vec<Line> = of(true).filter(|line| !matches!(line, Line::Branch(at) if here(&branches[*at].name))).collect();
    let new = if typed.is_empty() { Some(Line::New(None)) } else { named.filter(|name| !is_taken(branches, name)).map(|name| Line::New(Some(name))) };
    // What fits what was typed is meant sooner than a new one.
    let (first, last) = if typed.is_empty() || local.is_empty() && remote.is_empty() { (new, None) } else { (None, new) };
    let heading = (!remote.is_empty()).then_some(Line::Heading("Remote"));
    first.into_iter().chain(local).chain(heading).chain(remote).chain(last).collect()
}

/// The next line that can have the mark, around the ends.
fn step(lines: &[Line], from: usize, down: bool) -> usize {
    let count = lines.len();
    let next = (1..=count).map(|by| if down { (from + by) % count } else { (from + count - by) % count });
    next.into_iter().find(|at| !matches!(lines[*at], Line::Heading(_))).unwrap_or(0)
}

/// A name that is asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Naming {
    /// A new branch, from this commit or from where one is.
    New(Option<Commit>),
    Rename(String),
}

pub enum BranchEvent {
    Do(Act),
    /// The list went away, and the keys go back.
    Closed,
}

pub struct BranchList {
    folder: Folder,
    core: Option<Core>,
    open: bool,
    field: Entity<InputState>,
    branches: Vec<Branch>,
    refused: Option<Refusal>,
    /// They were read since the list was opened.
    known: bool,
    marked: usize,
    naming: Option<Naming>,
    scroll: UniformListScrollHandle,
    reading: Option<Task<()>>,
    _hears: Subscription,
}

impl EventEmitter<BranchEvent> for BranchList {}

impl BranchList {
    pub fn new(folder: Folder, core: Option<Core>, window: &mut Window, cx: &mut Context<Self>) -> BranchList {
        let field = cx.new(|cx| InputState::new(window, cx));
        let hears = cx.subscribe_in(&field, window, |this, _, event: &InputEvent, window, cx| match event {
            InputEvent::Change => {
                this.mark_first(cx);
                cx.notify();
            }
            InputEvent::PressEnter { .. } => this.enter(window, cx),
            _ => {}
        });
        BranchList {
            folder,
            core,
            open: false,
            field,
            branches: Vec::new(),
            refused: None,
            known: false,
            marked: 0,
            naming: None,
            scroll: UniformListScrollHandle::new(),
            reading: None,
            _hears: hears,
        }
    }

    pub fn set_core(&mut self, core: Option<Core>) {
        self.core = core;
    }

    fn typed(&self, cx: &App) -> String {
        self.field.read(cx).value().trim().to_owned()
    }

    fn lines(&self, cx: &App) -> Vec<Line> {
        lines(&self.branches, &self.typed(cx))
    }

    fn mark_first(&mut self, cx: &App) {
        // Without a filter Enter on the first line would ask for a new branch, so the mark begins at the current one.
        let lines = self.lines(cx);
        self.marked = lines.iter().position(|line| matches!(line, Line::Branch(_))).unwrap_or(0);
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
    }

    fn set_open(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.open == open {
            return;
        }
        self.open = open;
        self.naming = None;
        if open {
            self.ask_for(None, String::new(), window, cx);
            self.read(cx);
        } else {
            // A click beside the list has given the keys to something else, and it keeps them.
            cx.defer_in(window, |this, window, cx| {
                if !this.open && this.field.focus_handle(cx).is_focused(window) {
                    cx.emit(BranchEvent::Closed);
                }
            });
        }
        cx.notify();
    }

    /// Asks for the name of a branch that begins at this commit.
    pub fn name_new(&mut self, at: Option<Commit>, window: &mut Window, cx: &mut Context<Self>) {
        self.open = true;
        self.ask_for(Some(Naming::New(at)), String::new(), window, cx);
        // To know which names are taken.
        self.read(cx);
    }

    /// The name that was typed, when a branch can have it.
    fn named(&self, cx: &App) -> Option<String> {
        as_name(&self.typed(cx)).filter(|name| !is_taken(&self.branches, name))
    }

    fn ask_for(&mut self, naming: Option<Naming>, value: String, window: &mut Window, cx: &mut Context<Self>) {
        let placeholder = t(cx, if naming.is_some() { "New branch name" } else { "Filter branches" });
        self.naming = naming;
        self.field.update(cx, |field, cx| {
            field.set_placeholder(placeholder, window, cx);
            field.set_value(value, window, cx);
            field.select_all(window, cx);
            field.focus(window, cx);
        });
        self.mark_first(cx);
        cx.notify();
    }

    fn read(&mut self, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else { return };
        self.known = false;
        let reading = Git::new(core, self.folder.clone()).ask("git/branches", json!({}));
        self.reading = Some(cx.spawn(async move |this, cx| {
            let answer = reading.await;
            let _ = this.update(cx, |this, cx| {
                this.known = true;
                match answer {
                    Ok(branches) => (this.branches, this.refused) = (serde_json::from_value(branches).unwrap_or_default(), None),
                    Err(refusal) => this.refused = Some(refusal),
                }
                this.mark_first(cx);
                cx.notify();
            });
        }));
    }

    fn act(&mut self, act: Act, cx: &mut Context<Self>) {
        (self.open, self.naming) = (false, None);
        cx.emit(BranchEvent::Do(act));
        cx.emit(BranchEvent::Closed);
        cx.notify();
    }

    fn enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match (self.naming.clone(), self.named(cx)) {
            (Some(Naming::Rename(from)), _) if from == self.typed(cx) => self.ask_for(None, String::new(), window, cx),
            (Some(_), None) => {}
            (Some(Naming::New(at)), Some(name)) => self.act(Act::NewBranch { name, at: at.map(|at| at.hash), carry: false }, cx),
            (Some(Naming::Rename(from)), Some(to)) => self.act(Act::RenameBranch { from, to }, cx),
            (None, _) => {
                let lines = self.lines(cx);
                if let Some(line) = lines.get(self.marked).cloned() {
                    self.take(line, window, cx);
                }
            }
        }
    }

    fn take(&mut self, line: Line, window: &mut Window, cx: &mut Context<Self>) {
        match line {
            Line::Heading(_) => {}
            Line::New(None) => self.ask_for(Some(Naming::New(None)), String::new(), window, cx),
            Line::New(Some(name)) => self.act(Act::NewBranch { name, at: None, carry: false }, cx),
            Line::Branch(at) => match self.branches.get(at).cloned() {
                Some(branch) if branch.current => self.set_open(false, window, cx),
                Some(branch) => self.act(Act::Switch { branch: branch.name, remote: branch.remote, stash: false }, cx),
                None => {}
            },
        }
    }

    /// Escape goes back to the list, and from there out of it.
    fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        match self.naming {
            Some(Naming::Rename(_)) => self.ask_for(None, String::new(), window, cx),
            _ => self.set_open(false, window, cx),
        }
    }

    fn step(&mut self, down: bool, cx: &mut Context<Self>) {
        let lines = self.lines(cx);
        if self.naming.is_none() && !lines.is_empty() {
            self.marked = step(&lines, self.marked, down);
            self.scroll.scroll_to_item(self.marked, ScrollStrategy::Nearest);
            cx.notify();
        }
        cx.stop_propagation();
    }

    /// The branch of this computer that has the mark.
    fn branch_marked(&self, cx: &App) -> Option<&Branch> {
        let Line::Branch(at) = *self.lines(cx).get(self.marked).filter(|_| self.naming.is_none())? else { return None };
        self.branches.get(at).filter(|branch| !branch.remote)
    }

    fn rename_marked(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(name) = self.branch_marked(cx).map(|branch| branch.name.clone()) {
            self.ask_for(Some(Naming::Rename(name.clone())), name, window, cx);
        }
    }

    fn delete_marked(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(name) = self.branch_marked(cx).filter(|branch| !branch.current).map(|branch| branch.name.clone()) {
            self.delete(name, window, cx);
        }
    }

    fn delete(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        (self.open, self.naming) = (false, None);
        cx.emit(BranchEvent::Closed);
        cx.notify();
        let title = t_with(cx, "Delete local branch \"{{branch}}\"?", &[("branch", Arg::Str(&name))]);
        let about = t(cx, "If it has commits that are in no other branch, you are asked once more.");
        let this = cx.weak_entity();
        let question = Question { title, about, confirm: t(cx, "Delete"), look: ButtonVariant::Danger };
        // After the changes have the keys back, or they would take them from the question.
        window.defer(cx, move |window, cx| {
            confirm::ask(question, window, cx, move |_, cx| {
                let _ = this.update(cx, |_, cx| cx.emit(BranchEvent::Do(Act::DeleteBranch { branch: name, force: false })));
            });
        });
    }

    fn line(&self, at: usize, line: &Line, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let row = h_flex().id(("branch", at)).group("branch").w_full().h(px(LINE)).px(px(10.)).gap(px(8.)).rounded(app.radius_md).text_size(app.font_ui);
        let icon = |icon: Icon| icon.size(px(14.)).flex_none().text_color(app.icon_muted);
        let (words, sign, branch) = match line {
            Line::Heading(words) => {
                return h_flex().h(px(LINE)).px(px(10.)).pt(px(8.)).text_size(app.font_meta).text_color(app.text_muted).child(t(cx, words)).into_any_element();
            }
            Line::New(None) => (t(cx, "New branch…"), icon(IconName::Plus.into()), None),
            Line::New(Some(name)) => (t_with(cx, "Create branch \"{{name}}\"", &[("name", Arg::Str(name))]), icon(IconName::Plus.into()), None),
            Line::Branch(at) => {
                let Some(branch) = self.branches.get(*at) else { return Empty.into_any_element() };
                (branch.name.clone().into(), icon(Lucide::GitBranch.into()), Some(branch))
            }
        };
        let taken = line.clone();
        let tools = branch.filter(|branch| !branch.remote).map(|branch| {
            let (renamed, deleted) = (branch.name.clone(), branch.name.clone());
            let rename = small_button(("rename", at), Lucide::Pencil, t(cx, "Rename branch"), true, app).on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.ask_for(Some(Naming::Rename(renamed.clone())), renamed.clone(), window, cx);
            }));
            let delete = (!branch.current).then(|| {
                small_button(("delete", at), IconName::Delete, t(cx, "Delete branch"), true, app).on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.delete(deleted.clone(), window, cx);
                }))
            });
            h_flex().flex_none().invisible().group_hover("branch", |style| style.visible()).child(rename).children(delete)
        });
        let current = branch.is_some_and(|branch| branch.current);
        row.cursor_pointer()
            .when(self.marked == at, |row| row.bg(app.pressed))
            .hover(|style| style.bg(app.hover))
            .child(sign)
            .child(div().flex_1().min_w_0().truncate().text_color(app.text).when(current, |name| name.font_weight(fonts::TITLE)).child(words))
            .children(tools)
            .when(current, |row| row.child(icon(IconName::Check.into())))
            .on_click(cx.listener(move |this, _, window, cx| this.take(taken.clone(), window, cx)))
            .into_any_element()
    }

    fn content(&self, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let field = Input::new(&self.field).small();
        let frame = v_flex()
            .w(px(320.))
            .gap(px(6.))
            .key_context(LIST)
            .on_action(cx.listener(|this, _: &RenameMarked, window, cx| this.rename_marked(window, cx)))
            .on_action(cx.listener(|this, _: &DeleteMarked, window, cx| this.delete_marked(window, cx)))
            // Before the field, for which these keys are its own.
            .capture_action(cx.listener(|this, _: &MoveDown, _, cx| this.step(true, cx)))
            .capture_action(cx.listener(|this, _: &MoveUp, _, cx| this.step(false, cx)))
            .capture_action(cx.listener(|this, _: &Escape, window, cx| this.back(window, cx)));
        let says = |words: SharedString| div().px(px(10.)).py(px(6.)).text_size(app.font_ui).text_color(app.text_muted).child(words);
        if let Some(naming) = &self.naming {
            let (words, does) = match naming {
                Naming::New(Some(commit)) => (t_with(cx, "New branch from {{base}}", &[("base", Arg::Str(&commit.short_hash))]), "Create"),
                Naming::New(None) => (t(cx, "New branch from here"), "Create"),
                Naming::Rename(name) => (t_with(cx, "Rename branch {{value0}}", &[("value0", Arg::Str(name))]), "Rename"),
            };
            let (typed, named) = (self.typed(cx), self.named(cx));
            let same = matches!(naming, Naming::Rename(from) if *from == typed);
            // What it will be called, or that it cannot be.
            let note = match as_name(&typed) {
                Some(_) if same => None,
                Some(name) if named.is_none() => Some((IconName::TriangleAlert, format!("{name}: {}", t(cx, "There is already something with that name.")))),
                Some(name) if name != typed => Some((IconName::ArrowRight, name)),
                _ => None,
            };
            let note = note.map(|(icon, words)| {
                let line = h_flex().px(px(4.)).gap(px(6.)).text_size(app.font_meta).text_color(app.text_muted);
                line.child(Icon::new(icon).size(px(12.)).flex_none()).child(div().min_w_0().child(words))
            });
            let button =
                widgets::button("named", t(cx, does), Look::Primary, named.is_some(), app).on_click(cx.listener(|this, _, window, cx| this.enter(window, cx)));
            let title = div().px(px(4.)).text_size(app.font_ui).text_color(app.text).font_weight(fonts::LABEL).child(words);
            return frame.p(px(4.)).child(title).child(field).children(note).child(h_flex().justify_end().child(button));
        }
        let lines = self.lines(cx);
        let count = lines.len();
        let theme = app.clone();
        let list = uniform_list(
            "branch-lines",
            count,
            cx.processor(move |this, range: Range<usize>, _, cx| range.filter_map(|at| Some(this.line(at, lines.get(at)?, &theme, cx))).collect::<Vec<_>>()),
        );
        let field = field.prefix(Icon::new(IconName::Search).size(px(14.)).text_color(app.icon_muted));
        let refused = self.refused.as_ref().map(|refusal| says(refusal.words(cx).0));
        let loading = (!self.known && self.branches.is_empty()).then(|| says(t(cx, "Loading branches…")));
        frame.child(field).child(list.track_scroll(&self.scroll).h(px(count.min(SEEN) as f32 * LINE))).children(refused).children(loading)
    }

    /// The name of the current branch, which opens the list.
    pub fn button(&self, status: &GitStatus, enabled: bool, app: &AppTheme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let name: SharedString = match status.detached {
            true => t_with(cx, "{{commit}}, on no branch", &[("commit", Arg::Str(detached_at(&status.branch)))]),
            false => status.branch.clone().into(),
        };
        let words = h_flex()
            .min_w_0()
            .gap(px(6.))
            .text_size(app.font_ui)
            .child(Icon::new(Lucide::GitBranch).size(px(14.)).flex_none().text_color(app.icon_muted))
            .child(div().min_w_0().truncate().text_color(app.text).font_weight(fonts::LABEL).child(name))
            .child(Icon::new(IconName::ChevronDown).size(px(12.)).flex_none().text_color(app.icon_muted));
        use gpui_kit::component::Disableable;
        let trigger = Button::new("branch").ghost().h(px(28.)).px(px(6.)).tooltip(t(cx, "Switch branch")).disabled(!enabled).child(words);
        Popover::new("branches")
            .trigger_style(StyleRefinement::default().min_w_0())
            .track_focus(&self.field.focus_handle(cx))
            .open(self.open)
            .on_open_change(cx.listener(|this, open: &bool, window, cx| this.set_open(*open, window, cx)))
            .trigger(trigger)
            .when(self.open, |popover| popover.child(self.content(app, cx)))
    }
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

    use super::*;

    fn branch(name: &str, remote: bool) -> Branch {
        Branch { name: name.into(), remote, current: name == "main", ..Branch::default() }
    }

    #[test]
    fn a_remote_branch_is_there_until_one_here_follows_it() {
        let mut branches = vec![branch("main", false), branch("fix", false), branch("origin/main", true), branch("origin/other", true)];
        assert_eq!(lines(&branches, ""), [Line::New(None), Line::Branch(0), Line::Branch(1), Line::Heading("Remote"), Line::Branch(3)]);
        branches[1].upstream = "origin/other".into();
        assert_eq!(lines(&branches, ""), [Line::New(None), Line::Branch(0), Line::Branch(1)]);
    }

    #[test]
    fn what_was_typed_is_looked_for_and_offered_as_a_new_name() {
        let branches = [branch("main", false), branch("maintenance", false), branch("origin/feature", true)];
        assert_eq!(lines(&branches, " MAIN "), [Line::Branch(0), Line::Branch(1), Line::New(Some("MAIN".into()))]);
        assert_eq!(lines(&branches, "main"), [Line::Branch(0), Line::Branch(1)], "there is one with that name");
        assert_eq!(lines(&branches, "nothing"), [Line::New(Some("nothing".into()))]);
    }

    #[test]
    fn what_was_typed_becomes_a_name_that_git_takes() {
        for name in ["feature/a-1", "기능/검색", "v1.2", "user@host", "a{b}", "x-", "a.b/c.d", "UPPER_case"] {
            assert_eq!(as_name(name).as_deref(), Some(name));
        }
        for (typed, name) in [
            ("my new idea", "my-new-idea"),
            ("새 기능 / 찾기", "새-기능/찾기"),
            ("fix: a [b] *", "fix-a-b]"),
            ("--force", "force"),
            ("a..b...c", "a.b.c"),
            ("/.a/./b.lock/", "a/b"),
            ("x.lock.lock.", "x"),
            ("a@{1}", "a@-1}"),
        ] {
            assert_eq!(as_name(typed).as_deref(), Some(name), "{typed}");
        }
        assert_eq!(["", " ", "@", "HEAD", "//", "..", "~^", "-"].map(as_name), [const { None }; 8]);
    }

    #[test]
    fn a_new_branch_is_offered_by_the_name_that_it_gets() {
        let branches = [branch("main", false), branch("my-idea", false)];
        assert_eq!(lines(&branches, "my new"), [Line::New(Some("my-new".into()))]);
        assert_eq!(lines(&branches, "my idea"), [Line::Branch(1)], "there is one with the name that it would get");
        assert!(lines(&branches, "?").is_empty(), "no branch can be called that");
    }

    #[test]
    fn the_mark_goes_around_and_over_the_heading() {
        let lines = [Line::New(None), Line::Branch(0), Line::Heading("Remote"), Line::Branch(3)];
        assert_eq!((step(&lines, 1, true), step(&lines, 3, true), step(&lines, 3, false), step(&lines, 0, false)), (3, 0, 1, 3));
    }
}
