//! Settings, Skills and plugins, Hooks (docs/hooks.md, ADR 0053): the programs and rules that run by themselves when something happens in a
//! conversation. A person comes here because one of them refuses a command, is slow or costs a call each time, or to see what a plugin runs.
//! So a row says when it runs and what runs, and has the switch that stops it.
//!
//! - `state.rs` has the list and the changes on their way, `words.rs` what a moment is called.
//! - `card.rs` is the question about a folder, over the message field.
//!
//! What a row shows comes from `coy_presentation::hooks`, as on the phone.

pub mod card;
mod state;
mod words;

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use coy_i18n::Arg;
use coy_presentation::hooks::{Change, Folder, FolderAnswer, Group, HookProblem, Owner, Page, Row, Runs, Who};
use coy_presentation::settings::words as settings_words;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::text::TextViewState;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Disableable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use mixdog_protocol::SectionName;

use crate::allotment::Members;
use crate::extensions::{Extensions, button, fact, line, opener, search_field, title};
use crate::fonts::CodeText;
use crate::own_folders;
use crate::project;
use crate::provider_model::Tone;
use crate::strings::{I18n, t, t_with};
use crate::theme::AppTheme;
use crate::transcript::markdown_text;
use crate::widgets::{self, Look};

pub use self::state::Hooks;

/// A group as it is drawn.
struct Shown<'a> {
    page: &'a Page,
    /// `None` for a place that stays where nobody has a hook.
    group: Option<&'a Group>,
    /// Those of its hooks that the search has found.
    found: Vec<&'a Row>,
    /// Something is searched for, so nothing is folded away.
    searches: bool,
}

/// The person wants to see this plugin in its own list.
pub struct ToPlugin(pub String);

/// What the groups are folded by.
const OWN: &str = "own";
const PROJECT: &str = "project";

fn of_plugin(id: &str) -> String {
    format!("plugin {id}")
}

/// What runs, in one line. Where it is too long, what stands before the name of a program is cut first.
fn runs_line(row: &Row, app: &AppTheme, cx: &App) -> Div {
    let kind = words::kind(&row.runs).map(|kind| div().flex_none().max_w_full().truncate().text_color(app.text_soft).child(t(cx, kind)));
    let (before, rest) = row.runs.parts();
    let is_code = !matches!(row.runs, Runs::Question(_));
    let part = |text: &str| (!text.is_empty()).then(|| div().overflow_hidden().whitespace_nowrap().child(SharedString::from(text)));
    // The end of a path says more than its beginning, and so much of it stays that one sees that something was there.
    let least = app.font_code * 0.61 * before.chars().count().min(8) as f32;
    let before = part(before).map(|before| before.min_w(least).flex_shrink(1_000.).text_right().text_ellipsis_start());
    let rest = part(rest).map(|rest| rest.min_w_0().flex_shrink(1.).text_ellipsis());
    let what = h_flex().flex_1().min_w_0().children(before).children(rest).when(is_code, |what| what.text_size(app.font_code).code_font(cx));
    widgets::quiet(h_flex().w_full().min_w_0().gap(px(8.)), app).line_height(app.line_ui).children(kind).child(what)
}

/// What was not changed, with the core's words below.
fn refused(why: String, app: &AppTheme, cx: &App) -> Div {
    let line = widgets::muted(t(cx, settings_words::THE_SETTING_COULD_NOT_BE_SAVED), app).text_color(app.danger);
    v_flex().w_full().gap(px(2.)).child(line).child(widgets::muted(why, app))
}

/// Whether every word of `typed` is in something that the row shows, or in the name of its group.
fn is_found(typed: &str, shown: &[&str]) -> bool {
    let shown: Vec<String> = shown.iter().map(|text| text.to_lowercase()).collect();
    typed.to_lowercase().split_whitespace().all(|word| shown.iter().any(|text| text.contains(word)))
}

/// A line of code as a text that can be marked and copied. Its fence is longer than any in it.
fn as_code(line: &str) -> String {
    let (longest, _) = line.chars().fold((0, 0), |(longest, run), c| {
        let run = if c == '`' { run + 1 } else { 0 };
        (longest.max(run), run)
    });
    let fence = "`".repeat(longest.max(2) + 1);
    format!("{fence}\n{line}\n{fence}")
}

pub struct HooksPanel {
    hooks: Entity<Hooks>,
    lists: Entity<Extensions>,
    /// Moves the page.
    scroll: ScrollHandle,
    filter: Entity<InputState>,
    /// The groups that the person has folded, or folded out.
    folds: BTreeMap<String, bool>,
    /// The row that is opened, by the name of its hook, and what runs there as a text to copy from.
    opened: Option<(String, Entity<TextViewState>)>,
    /// The new hooks that were on the screen, until the core knows of it.
    seen: Rc<RefCell<BTreeSet<String>>>,
    /// The project of the conversation that the window shows, and all that there are.
    work: Option<String>,
    projects: Rc<Vec<String>>,
    /// The group that the person was led to, until it is on the screen.
    led_to: Option<String>,
    _subscriptions: [Subscription; 2],
}

impl EventEmitter<ToPlugin> for HooksPanel {}

impl HooksPanel {
    pub fn new(hooks: Entity<Hooks>, lists: Entity<Extensions>, scroll: ScrollHandle, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let placeholder = t(cx, "Search");
        let filter = cx.new(|cx| InputState::new(window, cx).clean_on_escape().placeholder(placeholder));
        HooksPanel {
            _subscriptions: [
                cx.observe(&hooks, |_, _, cx| cx.notify()),
                cx.subscribe(&filter, |_, _, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        cx.notify();
                    }
                }),
            ],
            hooks,
            lists,
            scroll,
            filter,
            folds: BTreeMap::new(),
            opened: None,
            seen: Rc::default(),
            work: None,
            projects: Rc::default(),
            led_to: None,
        }
    }

    /// The project of the conversation that the window shows is the one to begin with. What the person has chosen here holds until that is another.
    pub fn set_work(&mut self, work: Option<String>, projects: Rc<Vec<String>>, cx: &mut Context<Self>) {
        let moved = work.is_some() && self.work != work;
        self.projects = projects;
        if moved || self.hooks.read(cx).project().is_none() {
            let project = work.clone().or_else(|| self.projects.first().cloned());
            self.choose(project, cx);
        }
        if work.is_some() {
            self.work = work;
        }
        cx.notify();
    }

    fn choose(&mut self, project: Option<String>, cx: &mut Context<Self>) {
        self.left(cx);
        self.opened = None;
        self.hooks.update(cx, |hooks, cx| hooks.choose(project, cx));
    }

    /// The page goes off the screen, or shows another project. What was new there is so no more once all of it was seen.
    pub fn left(&mut self, cx: &mut Context<Self>) {
        let seen = std::mem::take(&mut *self.seen.borrow_mut());
        let Some(page) = self.hooks.read(cx).page() else { return };
        let Some(folder) = page.folder.as_ref() else { return };
        let new: Vec<&Row> = page.groups.iter().flat_map(|group| &group.rows).filter(|row| row.is_new).collect();
        if !new.is_empty() && new.iter().all(|row| seen.contains(&row.name)) {
            let change = Change::Seen { path: folder.path.clone() };
            self.hooks.update(cx, |hooks, cx| hooks.make(change, cx));
        }
    }

    /// Shows the hooks of the plugin `id`, for whoever comes from its row.
    pub fn show_plugin(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.filter.update(cx, |filter, cx| filter.set_value("", window, cx));
        let key = of_plugin(id);
        self.folds.insert(key.clone(), true);
        self.led_to = Some(key);
        cx.notify();
    }

    fn make(&mut self, change: Change, cx: &mut Context<Self>) {
        self.hooks.update(cx, |hooks, cx| hooks.make(change, cx));
    }

    fn open(&mut self, row: &Row, cx: &mut Context<Self>) {
        let is_open = self.opened.as_ref().is_some_and(|(name, _)| *name == row.name);
        self.opened = (!is_open).then(|| {
            let text = as_code(row.runs.line().unwrap_or_default());
            (row.name.clone(), cx.new(|cx| TextViewState::markdown(&text, cx)))
        });
        cx.notify();
    }

    /// Whether the plugin is off, by the list of plugins where that is there: the hooks say it only while nothing else keeps them from running.
    fn is_plugin_off(&self, id: &str, group: Option<&Group>, cx: &App) -> bool {
        let lists = self.lists.read(cx);
        let plugin = lists.plugins.iter().flatten().find(|plugin| plugin.id == id);
        plugin.map_or_else(|| group.is_some_and(Group::is_plugin_off), |plugin| !lists.on(id, plugin.enabled))
    }

    // ── what is drawn ──

    /// The switch over all of them.
    fn all(&self, page: &Page, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let label = t(cx, "Run hooks");
        let ready = self.hooks.read(cx).core().is_some() && !page.all.is_changing;
        let switch = Switch::new("all-hooks").checked(page.all.on).accessibility_label(&label).disabled(!ready);
        let switch = switch.on_change(cx.listener(|this, on: &bool, _, cx| this.make(Change::All { on: *on }, cx)));
        let off = (!page.all.on).then(|| t(cx, "No hook runs."));
        let refused = page.all.refused.clone().map(|why| refused(why, app, cx).pb(px(14.)));
        widgets::card(vec![widgets::setting(label, off, switch, true, app)], app).children(refused)
    }

    fn row(&self, row: &Row, all_on: bool, last: bool, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let works = row.switch.on && row.quiet.is_none();
        let when = words::when(&row.moment, cx);
        let open = self.opened.as_ref().filter(|(name, _)| *name == row.name).map(|(_, text)| text.clone());
        let name = title(when.clone(), app).min_w_0().truncate().when(!works, |name| name.text_color(app.text_muted));
        let matcher = row.matcher.clone().map(|names| widgets::muted(names, app).line_height(app.line_ui).text_color(app.text_soft).min_w_0().truncate());
        let new = row.is_new.then(|| {
            // It was seen once it stands on the screen, and not when the page has only been opened above it.
            let (seen, name) = (self.seen.clone(), row.name.clone());
            let look = move |place: Bounds<Pixels>, window: &mut Window, _: &mut App| {
                if window.content_mask().bounds.intersects(&place) {
                    seen.borrow_mut().insert(name.clone());
                }
            };
            let pill = widgets::pill(t(cx, "New hook"), Tone::Neutral, app);
            pill.relative().child(canvas(look, |_, _, _, _| {}).absolute().size_full())
        });
        let quiet = row.quiet.and_then(words::quiet).map(|why| widgets::muted(t(cx, why), app).text_color(app.text_soft));
        let refused = row.switch.refused.clone().map(|why| refused(why, app, cx));
        let whole: SharedString = match row.runs.line() {
            Some(line) => format!("{}\n{line}", row.event).into(),
            None => row.event.clone().into(),
        };
        let opens = opener(SharedString::from(format!("hook-{}", row.name)), app)
            .role(Role::Button)
            .aria_label(words::heard(row, cx))
            .aria_expanded(open.is_some())
            // An opened row has all of it below.
            .when(open.is_none(), |opens| {
                opens.tooltip(move |window, cx| {
                    let whole = whole.clone();
                    Tooltip::element(move |_, _| div().max_w(px(480.)).child(whole.clone())).build(window, cx)
                })
            })
            .child(h_flex().w_full().min_w_0().gap(px(8.)).child(name).children(matcher).children(new))
            .child(runs_line(row, app, cx))
            .children(quiet)
            .children(refused)
            .on_click({
                let row = row.clone();
                cx.listener(move |this, _, _, cx| this.open(&row, cx))
            });
        let ready = all_on && self.hooks.read(cx).core().is_some() && !row.switch.is_changing;
        let hook = row.name.clone();
        let switch = Switch::new(SharedString::from(format!("hook-on-{hook}")))
            .checked(row.switch.on)
            // The accent says that the hook runs. One that only stands on is as quiet as its title.
            .when(!works, |switch| switch.color(app.text_muted.opacity(0.45)))
            .accessibility_label(words::heard(row, cx))
            .disabled(!ready)
            .on_change(cx.listener(move |this, on: &bool, _, cx| this.make(Change::Switch { name: hook.clone(), on: *on }, cx)));
        v_flex()
            .w_full()
            .when(!last, |line| line.border_b_1().border_color(app.border_muted))
            .child(line(opens, Some(switch.into_any_element()), true, app))
            .children(open.map(|text| self.details(row, &text, app, cx)))
            .into_any_element()
    }

    /// What the row has no room for, with the names that stand in the file.
    fn details(&self, row: &Row, text: &Entity<TextViewState>, app: &AppTheme, cx: &App) -> Div {
        let code = |text: &str| div().w_full().text_size(app.font_code).code_font(cx).child(SharedString::from(text));
        let what = row.runs.line().is_some().then(|| div().w_full().text_size(app.font_ui).line_height(app.line_ui).child(markdown_text(text, cx)));
        let event = fact(t(cx, "Event"), code(&row.event), app);
        let matcher = row.matcher.as_ref().map(|names| fact(t(cx, "Only for"), code(names), app));
        v_flex().w_full().pt(px(4.)).pb(px(14.)).gap(px(10.)).children(what).child(event).children(matcher)
    }

    /// The name of a group, which folds it, what stands beside that and what stands at its right end.
    fn heading(&self, key: &str, name: SharedString, open: bool, app: &AppTheme, cx: &mut Context<Self>) -> Stateful<Div> {
        let (id, key) = (SharedString::from(format!("fold-{key}")), key.to_owned());
        let fold = widgets::fold(id, name.clone(), open, app).min_w_0().role(Role::Button).aria_label(name).aria_expanded(open);
        fold.on_click(cx.listener(move |this, _, _, cx| {
            this.folds.insert(key.clone(), !open);
            cx.notify();
        }))
    }

    fn is_open(&self, key: &str, by_itself: bool, shown: &Shown) -> bool {
        shown.searches || self.folds.get(key).copied().unwrap_or(by_itself)
    }

    /// How many hooks a folded group holds, and how many of them are new.
    fn count(group: Option<&Group>, open: bool, app: &AppTheme, cx: &App) -> Vec<Div> {
        let Some(group) = group.filter(|_| !open) else { return Vec::new() };
        let count = |key: &str, count: usize| widgets::muted(t_with(cx, key, &[("count", Arg::Int(count as i64))]), app).flex_none();
        let new = group.count_new();
        [Some(count("{{count}} hooks", group.rows.len())), (new > 0).then(|| count("{{count}} new hooks", new))].into_iter().flatten().collect()
    }

    fn rows(&self, shown: &Shown, app: &AppTheme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let (rows, all_on) = (shown.found.iter().enumerate(), shown.page.all.on);
        rows.map(|(at, row)| self.row(row, all_on, at + 1 == shown.found.len(), app, cx)).collect()
    }

    fn nothing(words: SharedString, app: &AppTheme) -> AnyElement {
        div().py(px(16.)).child(widgets::muted(words, app)).into_any_element()
    }

    /// The person's own, or the one file that stands in their place.
    fn own(&self, shown: &Shown, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let is_env = shown.group.is_some_and(|group| group.owner == Owner::Env);
        let open = self.is_open(OWN, true, shown);
        let name = if is_env { t(cx, "Hooks from COY_HOOKS_FILE") } else { t(cx, "Your hooks") };
        let fold = self.heading(OWN, name, open, app, cx);
        let folder = (!is_env).then(own_folders::with_hooks).flatten();
        let file =
            folder.map(|folder| button("hooks-folder", t(cx, "Open folder"), Look::Plain, true, app).on_click(move |_, _, cx| cx.open_with_system(&folder)));
        let head = h_flex()
            .w_full()
            .min_h(px(28.))
            .gap(widgets::BETWEEN)
            .child(fold)
            .children(Self::count(shown.group, open, app, cx))
            .child(div().flex_1())
            .children(file);
        let rows = if shown.found.is_empty() { vec![Self::nothing(t(cx, "No hooks"), app)] } else { self.rows(shown, app, cx) };
        v_flex().w_full().gap(px(10.)).child(head).children(open.then(|| widgets::card(rows, app)))
    }

    fn plugin(&self, id: &str, name: &str, shown: &Shown, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let (key, off) = (of_plugin(id), self.is_plugin_off(id, shown.group, cx));
        let open = self.is_open(&key, !off, shown);
        let fold = self.heading(&key, SharedString::from(name.to_owned()), open, app, cx);
        let of = widgets::muted(t(cx, if off { "Plugin is off" } else { "Plugin" }), app).flex_none();
        let to = id.to_owned();
        let link = widgets::text_link(SharedString::from(format!("to-plugin-{id}")), t(cx, "Show plugin"), app);
        let link = link.on_click(cx.listener(move |_, _, _, cx| cx.emit(ToPlugin(to.clone()))));
        let head = h_flex().w_full().min_h(px(28.)).gap(widgets::BETWEEN).child(fold).child(of);
        let head = head.children(Self::count(shown.group, open, app, cx)).child(div().flex_1()).child(link);
        // A plugin is given to agents and to models as a whole, so what holds for one of its hooks holds for all of them.
        let whom = shown.group.and_then(|group| self.whom(id, group, app, cx));
        let reveal = (self.led_to.as_deref() == Some(&key)).then(|| widgets::shows_itself(self.scroll.clone()));
        let card = open.then(|| widgets::card(self.rows(shown, app, cx), app));
        v_flex().relative().w_full().gap(px(10.)).child(v_flex().w_full().gap(px(2.)).child(head).children(whom)).children(card).children(reveal)
    }

    /// For which agents and which models alone the hooks of a plugin run.
    fn whom(&self, plugin: &str, group: &Group, app: &AppTheme, cx: &App) -> Option<Div> {
        let row = group.rows.first().filter(|row| !row.is_for_all())?;
        let lists = self.lists.read(cx);
        let agents = (row.who != Who::Everybody).then(|| {
            let section = lists.core().and_then(|core| core.section(SectionName::Agents, None));
            let members = Members::read(section.as_ref(), &cx.global::<I18n>().0);
            let names = match (&members, &row.who) {
                (Some(members), who) => members.in_short(who, false, &cx.global::<I18n>().0),
                (None, Who::These(ids)) => ids.join(", "),
                (None, Who::Everybody) => String::new(),
            };
            match names.is_empty() || names == t(cx, "No agent").as_ref() {
                true => t(cx, "No agent has this plugin"),
                false => t_with(cx, "Runs only for {{names}}", &[("names", Arg::Str(&names))]),
            }
        });
        let models = row.by_model.then(|| lists.models_of(plugin, cx)).flatten();
        let models = models.map(|models| t_with(cx, "Models: {{names}}", &[("names", Arg::Str(&models))]));
        // Under the name, which stands behind its mark.
        Some(widgets::quiet(widgets::facts(agents.into_iter().chain(models).map(widgets::fact)), app).pl(px(20.)))
    }

    /// The hooks of one project, which another can be chosen for, and whether they run.
    fn project(&self, shown: &Shown, app: &AppTheme, cx: &mut Context<Self>) -> Option<Div> {
        let hooks = self.hooks.read(cx);
        let (chosen, is_read) = (hooks.project()?.to_owned(), hooks.has_project());
        let open = self.is_open(PROJECT, true, shown);
        let fold = self.heading(PROJECT, t(cx, "Project"), open, app, cx);
        let panel = cx.weak_entity();
        let choice = project::chooser("hooks-project", &chosen, &self.projects, app, move |folder, _, cx| {
            let _ = panel.update(cx, |panel, cx| panel.choose(Some(folder), cx));
        });
        let answer = shown.page.folder.as_ref().filter(|_| is_read).map(|folder| self.answer(folder, app, cx));
        let name =
            h_flex().min_w_0().gap(px(4.)).child(fold.flex_none()).child(div().min_w_0().child(choice)).children(Self::count(shown.group, open, app, cx));
        // In a narrow window the answer goes below the name.
        let head = h_flex().w_full().min_h(px(28.)).flex_wrap().gap_x(px(16.)).gap_y(px(8.)).child(name.flex_1().min_w(px(200.))).children(answer);
        let refused = shown.page.folder.as_ref().and_then(|folder| folder.refused.clone()).map(|why| refused(why, app, cx));
        let rows = match (is_read, shown.found.is_empty()) {
            (false, _) => vec![Self::nothing(t(cx, "Loading hooks…"), app)],
            (true, true) => vec![Self::nothing(t(cx, "No hooks in this project"), app)],
            (true, false) => self.rows(shown, app, cx),
        };
        Some(v_flex().w_full().gap(px(10.)).child(head).children(refused).children(open.then(|| widgets::card(rows, app))))
    }

    /// Whether the hooks of the folder run, and the way to change it.
    fn answer(&self, folder: &Folder, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let ready = self.hooks.read(cx).core().is_some() && !folder.is_changing;
        let (path, again) = (folder.path.clone(), folder.path.clone());
        let chosen = match folder.answer {
            FolderAnswer::Yes => Some(0),
            FolderAnswer::No => Some(1),
            FolderAnswer::None => None,
        };
        let tabs = TabBar::new("hooks-of-folder").segmented().when_some(chosen, |tabs, chosen| tabs.selected_index(chosen));
        let tabs = tabs.on_click(cx.listener(move |this, index: &usize, _, cx| {
            let answer = if *index == 0 { FolderAnswer::Yes } else { FolderAnswer::No };
            if ready && chosen != Some(*index) {
                this.make(Change::Answer { path: path.clone(), answer }, cx);
            }
        }));
        let tabs = tabs.children(["Run", "Do not run"].map(|label| Tab::new().label(t(cx, label)).disabled(!ready)));
        let left = match chosen {
            None => widgets::pill(t(cx, "Not answered"), Tone::Warning, app).into_any_element(),
            Some(_) => widgets::text_link("ask-about-hooks", t(cx, "Ask again"), app)
                .when(ready, |link| {
                    link.on_click(cx.listener(move |this, _, _, cx| this.make(Change::Answer { path: again.clone(), answer: FolderAnswer::None }, cx)))
                })
                .into_any_element(),
        };
        h_flex().flex_none().gap(px(12.)).child(left).child(tabs)
    }

    /// The files that the core could not read, or something in them.
    fn problems(problems: &[HookProblem], app: &AppTheme, cx: &App) -> Option<Div> {
        let last = problems.len().checked_sub(1)?;
        let rows = problems.iter().enumerate().map(|(at, problem)| {
            let file = std::path::PathBuf::from(&problem.file);
            let path = div().w_full().text_size(app.font_code).line_height(app.line_ui).code_font(cx).text_color(app.text_soft).child(problem.file.clone());
            let open = button(("problem", at), t(cx, "Open folder"), Look::Plain, true, app).on_click(move |_, _, cx| cx.reveal_path(&file));
            let words = v_flex().flex_1().min_w_0().gap(px(2.)).child(path).child(widgets::muted(problem.text.clone(), app));
            let row = h_flex().w_full().py(px(12.)).gap(px(24.)).when(at != last, |row| row.border_b_1().border_color(app.border_muted));
            row.child(words).child(open).into_any_element()
        });
        Some(widgets::group(t(cx, "Problems in hooks files"), None, rows.collect(), app).gap(px(10.)))
    }

    /// What stands there while nobody has a hook, but for the project.
    fn first(&self, app: &AppTheme, cx: &App) -> Div {
        let about = "They come from your own hooks.json, from plugins, and from the folder of a project.";
        let words = v_flex().gap(px(4.)).child(title(t(cx, "No hooks"), app)).child(widgets::muted(t(cx, about), app));
        let open = own_folders::with_hooks().map(|folder| {
            h_flex().child(button("hooks-folder", t(cx, "Open folder"), Look::Plain, true, app).on_click(move |_, _, cx| cx.open_with_system(&folder)))
        });
        widgets::card(vec![v_flex().w_full().py(px(20.)).gap(px(14.)).child(words).children(open).into_any_element()], app)
    }

    fn list(&self, page: &Page, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let typed = self.filter.read(cx).value().trim().to_owned();
        let searches = !typed.is_empty();
        let find = |group: &Group, name: &str, cx: &App| -> Vec<usize> {
            let shows = |row: &Row| {
                let kind = words::kind(&row.runs).map(|kind| t(cx, kind)).unwrap_or_default();
                let (when, line) = (words::when(&row.moment, cx), row.runs.line().unwrap_or_default());
                is_found(&typed, &[when.as_ref(), &row.event, row.matcher.as_deref().unwrap_or_default(), line, kind.as_ref(), name])
            };
            (0..group.rows.len()).filter(|at| shows(&group.rows[*at])).collect()
        };
        let others = page.groups.iter().any(|group| !matches!(group.owner, Owner::Project { .. }));
        let any = !page.groups.is_empty();
        let empty = Shown { page, group: None, found: Vec::new(), searches };
        let mut groups: Vec<Div> = Vec::new();
        if !others && !searches {
            groups.push(self.first(app, cx));
        } else if !searches && !page.groups.iter().any(|group| matches!(group.owner, Owner::Own | Owner::Env)) {
            groups.push(self.own(&empty, app, cx));
        }
        let mut has_project = false;
        for group in &page.groups {
            let name = match &group.owner {
                Owner::Own => t(cx, "Your hooks").to_string(),
                Owner::Env => "COY_HOOKS_FILE".to_owned(),
                Owner::Plugin { title, .. } => title.clone(),
                Owner::Project { path } => project::name(path),
            };
            let found: Vec<&Row> = find(group, &name, cx).into_iter().map(|at| &group.rows[at]).collect();
            if found.is_empty() {
                continue;
            }
            let shown = Shown { group: Some(group), found, ..empty };
            match &group.owner {
                Owner::Own | Owner::Env => groups.push(self.own(&shown, app, cx)),
                Owner::Plugin { id, title } => groups.push(self.plugin(id, title, &shown, app, cx)),
                Owner::Project { .. } => {
                    has_project = true;
                    groups.extend(self.project(&shown, app, cx));
                }
            }
        }
        if !has_project && !searches {
            groups.extend(self.project(&empty, app, cx));
        }
        if groups.is_empty() {
            groups.push(widgets::card(vec![Self::nothing(t(cx, "No matching hooks"), app)], app));
        }
        let about = t(cx, "A hook runs by itself when something happens in a conversation, such as before a tool runs. It can refuse what the agent does.");
        let top = v_flex().w_full().gap(px(12.)).child(widgets::muted(about, app));
        // Without a hook there is nothing to switch off, unless that is what was done.
        let top = top.children((any || !page.all.on).then(|| self.all(page, app, cx))).children(any.then(|| search_field(&self.filter, app).w_full()));
        let problems = (!searches).then(|| Self::problems(&page.problems, app, cx)).flatten();
        v_flex().w_full().gap(px(24.)).child(top).children(groups).children(problems)
    }
}

impl Render for HooksPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let hooks = self.hooks.read(cx);
        let Some(page) = hooks.page() else {
            let error = hooks.error().cloned();
            let waiting = if hooks.core().is_some() { "Loading hooks…" } else { settings_words::NOT_CONNECTED };
            return match error {
                Some(why) => widgets::error_notice(t(cx, "Couldn't load the hooks."), Some(why), &app),
                None => widgets::card(vec![div().py(px(20.)).child(widgets::muted(t(cx, waiting), &app)).into_any_element()], &app),
            };
        };
        let list = self.list(&page, &app, cx);
        // The place is known once it was drawn.
        if self.led_to.is_some() {
            cx.on_next_frame(window, |this, _, _| this.led_to = None);
        }
        list
    }
}

#[cfg(test)]
mod tests {
    // `gpui_kit` has a `test` of its own.
    use super::{as_code, is_found};

    #[test]
    fn a_search_finds_every_word_somewhere_in_the_row() {
        let shown = ["Before a tool runs", "PreToolUse", "Bash, Edit", "C:/hooks/guard.exe --strict", "Your hooks"];
        for typed in ["", "guard", "GUARD bash", "pretool strict", "your guard"] {
            assert!(is_found(typed, &shown), "{typed}");
        }
        assert!(!is_found("guard stop", &shown), "one word is nowhere");
    }

    #[test]
    fn a_line_is_shown_as_it_stands_whatever_is_in_it() {
        assert_eq!(as_code("guard now"), "```\nguard now\n```");
        assert_eq!(as_code("echo ```x``` `y`"), "````\necho ```x``` `y`\n````");
    }
}
