//! One marketplace opened: what it is, whether Coy updates from it by itself, and its plugins, to be searched, installed and updated.
//! The largest one lists more than three hundred.

use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use coy_i18n::Arg;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{InputEvent, InputState, MoveDown};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::{Icon, IconName, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::json;

use super::long_list::LongList;
use super::marketplaces::{Entry, Marketplace, counts, refresh_key, removal_key};
use super::words::told;
use super::{PluginsPanel, View, WARNING, update_key};
use crate::account::error_text;
use crate::extensions::{Phase, button, head, search_field, title};
use crate::skills::back_button;
use crate::strings::{t, t_with};
use crate::theme::AppTheme;
use crate::widgets::{self, Fact, Look, fact};

/// A marketplace that is open.
pub struct Catalogue {
    pub id: String,
    pub search: Entity<InputState>,
    /// The category that is chosen, of those that the marketplace has.
    category: Option<String>,
    list: LongList,
    /// The keys go from row to row by these, for the rows that were on the screen.
    handles: HashMap<String, FocusHandle>,
    /// The row that had the keys last.
    keys_at: Option<String>,
    _subscription: Subscription,
}

impl Catalogue {
    /// The places of the entries that are searched for.
    fn found(&self, marketplace: &Marketplace, cx: &App) -> Vec<usize> {
        let typed = self.search.read(cx).value();
        found(&marketplace.entries, &typed, self.category.as_deref())
    }

    /// The control of the row `name`. The arrow keys go to one that was never drawn.
    fn handle(&mut self, name: &str, cx: &App) -> FocusHandle {
        self.handles.entry(name.to_owned()).or_insert_with(|| cx.focus_handle().tab_index(0).tab_stop(true)).clone()
    }

    /// The row from which a plugin was opened, to come back to.
    pub fn left_at(&self) -> Option<FocusHandle> {
        self.handles.get(self.keys_at.as_ref()?).cloned()
    }

    pub fn has_keys(&self, window: &Window) -> bool {
        self.focused(window).is_some()
    }

    fn focused(&self, window: &Window) -> Option<&String> {
        self.handles.iter().find(|(_, handle)| handle.is_focused(window)).map(|(name, _)| name)
    }
}

fn found(entries: &[Entry], typed: &str, category: Option<&str>) -> Vec<usize> {
    let wanted = |entry: &Entry| category.is_none_or(|category| entry.category == category) && entry.matches(typed);
    entries.iter().enumerate().filter(|(_, entry)| wanted(entry)).map(|(at, _)| at).collect()
}

/// The categories of a marketplace, in the order of the alphabet.
fn categories(entries: &[Entry]) -> Vec<String> {
    let mut categories: Vec<String> = entries.iter().map(|entry| entry.category.clone()).filter(|category| !category.is_empty()).collect();
    categories.sort_unstable();
    categories.dedup();
    categories
}

pub fn install_key(marketplace: &str, plugin: &str) -> String {
    format!("install {marketplace}/{plugin}")
}

/// What a click on the control of an entry does.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Act {
    Install,
    Update,
    Open,
}

/// The words on the control of an entry, and what it does: nothing while the core has something to do for it.
fn control(entry: &Entry, phase: Phase) -> (&'static str, Option<Act>) {
    match (&entry.installed, phase) {
        (_, Phase::Waiting) => ("Waiting…", None),
        (None, Phase::Running) => ("Installing…", None),
        (Some(_), Phase::Running) => ("Updating…", None),
        (None, Phase::Idle) => ("Install", Some(Act::Install)),
        (Some(_), Phase::Idle) if entry.outdated => ("Update", Some(Act::Update)),
        (Some(_), Phase::Idle) => ("Installed", Some(Act::Open)),
    }
}

impl PluginsPanel {
    /// Shows the marketplace `id`; with `search`, the person came to choose from it, and types at once.
    pub(super) fn open_marketplace(&mut self, id: &str, search: bool, window: &mut Window, cx: &mut Context<Self>) {
        // The plugin that is open was opened from it: it is there as the person left it.
        if self.behind.as_ref().is_some_and(|behind| behind.id == id) {
            return self.back(cx);
        }
        let placeholder = t(cx, "Search plugins");
        let field = cx.new(|cx| InputState::new(window, cx).clean_on_escape().placeholder(placeholder));
        let _subscription = cx.subscribe(&field, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        let list = LongList::new(self.scroll.clone());
        let catalogue = Catalogue { id: id.to_owned(), search: field, category: None, list, handles: HashMap::new(), keys_at: None, _subscription };
        self.turn(View::Marketplace(Box::new(catalogue)), cx);
        self.search_first = search;
    }

    pub(super) fn install(&mut self, id: &str, name: &str, cx: &mut Context<Self>) {
        // What the page says above the list stays: the rows would move away under the pointer.
        let key = install_key(id, name);
        self.failed.remove(&key);
        let params = json!({ "marketplace": id, "plugin": name });
        let asked = self.lists.update(cx, |lists, cx| lists.queue(&key, None, "plugins/installMarketplacePlugin", params, cx));
        cx.spawn(async move |this, cx| {
            let answer = asked.await;
            let _ = this.update(cx, |panel, cx| {
                if let Some(Err(error)) = answer {
                    let why = told(&error_text(&error), cx);
                    panel.failed.insert(key, t_with(cx, "It was not installed. {{reason}}", &[("reason", Arg::Str(&why))]));
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// The keys go to the next row, or to the one before it. The search stands above the first.
    fn step(&mut self, down: bool, window: &mut Window, cx: &mut Context<Self>) {
        let app = AppTheme::global(cx).clone();
        let View::Marketplace(open) = &self.view else { return };
        let Some(marketplace) = self.lists.read(cx).marketplaces.as_ref().and_then(|known| known.get(&open.id)).cloned() else { return };
        // The last ones cannot be installed and have no control.
        let found: Vec<usize> = open.found(&marketplace, cx).into_iter().filter(|at| marketplace.entries[*at].obstacle.is_none()).collect();
        let now = open.focused(window).and_then(|name| found.iter().position(|at| marketplace.entries[*at].name == *name));
        let next = match (now, down) {
            (None, true) => 0,
            (Some(now), true) => now + 1,
            (Some(now), false) if now > 0 => now - 1,
            (_, false) => return window.focus(&open.search.focus_handle(cx), cx),
        };
        let Some(entry) = found.get(next).map(|at| &marketplace.entries[*at]) else { return };
        let View::Marketplace(open) = &mut self.view else { return };
        open.list.show(next, row_height(&app));
        let handle = open.handle(&entry.name, cx);
        window.focus(&handle, cx);
        cx.notify();
    }

    /// A row that the keys came to by Tab may stand outside the screen.
    fn follow_keys(&mut self, marketplace: &Marketplace, found: &[usize], app: &AppTheme, window: &Window) {
        let View::Marketplace(open) = &mut self.view else { return };
        // A menu that closes gives the keys back to the row they were at, and the page stays. So it does under the pointer: a row that
        // moves away between the press and the release is not clicked.
        let Some(name) = open.focused(window).filter(|name| open.keys_at.as_ref() != Some(*name)).cloned() else { return };
        if let Some(at) = found.iter().position(|at| marketplace.entries[*at].name == name)
            && window.last_input_was_keyboard()
        {
            open.list.show(at, row_height(app));
        }
        open.keys_at = Some(name);
    }

    // ── what is drawn ──

    pub(super) fn catalogue(&mut self, marketplace: &Rc<Marketplace>, app: &AppTheme, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let View::Marketplace(open) = &self.view else { return div().into_any_element() };
        let found = Rc::new(open.found(marketplace, cx));
        self.follow_keys(marketplace, &found, app, window);
        let View::Marketplace(open) = &self.view else { return div().into_any_element() };
        let (search, list, category) = (open.search.clone(), open.list.clone(), open.category.clone());
        let top = self.catalogue_head(marketplace, app, cx);
        let error = self.not_refreshed(marketplace, cx).map(|error| widgets::warning_notice(error, app));
        let described = (!marketplace.description.is_empty())
            .then(|| div().text_size(app.font_ui).line_height(app.line_ui).text_color(app.text).child(SharedString::from(&marketplace.description)));
        let about = v_flex().flex_1().min_w(px(220.)).gap(px(4.)).children(described).child(widgets::muted(&marketplace.source, app));
        // In a narrow window the switch goes below the words.
        let switch = self.auto_switch(marketplace, true, app, cx).flex_none().min_h(px(24.));
        let about = h_flex().w_full().flex_wrap().items_start().py(px(14.)).gap_x(px(24.)).gap_y(px(8.)).child(about).child(switch);
        let every = categories(&marketplace.entries);
        let filter = (!every.is_empty()).then(|| self.category_menu(every, category.clone(), app, cx));
        let searched = h_flex()
            .w_full()
            .gap(px(12.))
            .capture_action(cx.listener(|this, _: &MoveDown, window, cx| {
                cx.stop_propagation();
                this.step(true, window, cx);
            }))
            .child(search_field(&search, app).flex_1().min_w_0())
            .children(filter);
        let all = category.is_none() && search.read(cx).value().trim().is_empty();
        let count = if all { counts(marketplace, cx) } else { vec![t_with(cx, "{{count}} plugins", &[("count", Arg::Int(found.len() as i64))])] };
        let none = found.is_empty();
        let rows = match none {
            true => {
                let words = if all { "This marketplace has no plugins." } else { "No matching plugins." };
                div().py(px(20.)).child(widgets::muted(t(cx, words), app)).into_any_element()
            }
            false => {
                let (height, theme, marketplace, count) = (row_height(app), app.clone(), marketplace.clone(), found.len());
                let roomy = window.viewport_size().width >= px(900.);
                let make = cx.processor(move |this, range: Range<usize>, _, cx| {
                    let last = found.len();
                    range.map(|at| this.entry(&marketplace, &marketplace.entries[found[at]], at + 1 == last, roomy, &theme, cx)).collect::<Vec<_>>()
                });
                list.rows(count, height, make).into_any_element()
            }
        };
        let listed = v_flex()
            .w_full()
            .gap(px(8.))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                let key = event.keystroke.key.as_str();
                if ["down", "up"].contains(&key) && !event.keystroke.modifiers.modified() {
                    cx.stop_propagation();
                    this.step(key == "down", window, cx);
                }
            }))
            // One plugin alone needs no search.
            .children((marketplace.entries.len() > 1).then_some(searched))
            .children((!none).then(|| widgets::quiet(widgets::facts_in_lines(count.into_iter().map(fact)), app)))
            .child(widgets::card(vec![rows], app));
        v_flex()
            .w_full()
            .gap(px(16.))
            .child(top)
            .children(error)
            .child(widgets::card(vec![about.into_any_element()], app))
            .child(widgets::warning_notice(t(cx, WARNING), app))
            .child(listed)
            .into_any_element()
    }

    fn catalogue_head(&self, marketplace: &Marketplace, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let lists = self.lists.read(cx);
        let (id, connected) = (marketplace.id.clone(), lists.core().is_some());
        let refreshing = [refresh_key(Some(&id)), refresh_key(None)].iter().any(|key| lists.phase(key) != Phase::Idle);
        let removing = lists.phase(&removal_key(&id)) != Phase::Idle;
        let (refreshes, removes) = (connected && !refreshing && !removing, connected && !removing);
        let refresh = button("refresh-marketplace", t(cx, if refreshing { "Refreshing…" } else { "Refresh" }), Look::Plain, refreshes, app);
        let remove = button("remove-marketplace", t(cx, if removing { "Removing…" } else { "Remove" }), Look::Danger, removes, app);
        let again = id.clone();
        h_flex()
            .w_full()
            .gap(px(8.))
            .child(back_button(cx.listener(|this, _, _, cx| this.back(cx)), app, cx))
            .child(head(&id, app).flex_1())
            .child(refresh.when(refreshes, |button| button.on_click(cx.listener(move |this, _, _, cx| this.refresh(Some(&again), cx)))))
            .child(remove.when(removes, |button| button.on_click(cx.listener(move |this, _, window, cx| this.remove_marketplace(&id, window, cx)))))
    }

    fn category_menu(&self, every: Vec<String>, chosen: Option<String>, app: &AppTheme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let all = t(cx, "All categories");
        let shown = chosen.as_ref().map_or_else(|| all.clone(), SharedString::from);
        let panel = cx.entity().downgrade();
        Button::new("category")
            .ghost()
            .h(px(32.))
            .max_w(px(180.))
            .px(px(8.))
            .flex_none()
            .child(
                h_flex()
                    .min_w_0()
                    .gap(px(6.))
                    .text_size(app.font_ui)
                    .child(div().min_w_0().truncate().child(shown))
                    .child(Icon::new(IconName::ChevronDown).size(px(14.)).flex_none().text_color(app.icon_muted)),
            )
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                let item = |label: SharedString, category: Option<String>| {
                    let (panel, on) = (panel.clone(), category == chosen);
                    PopupMenuItem::new(label).checked(on).on_click(move |_, _, cx| {
                        let _ = panel.update(cx, |panel, cx| panel.choose_category(category.clone(), cx));
                    })
                };
                let menu = menu.scrollable(true).max_h(px(360.)).item(item(all.clone(), None));
                every.iter().fold(menu, |menu, category| menu.item(item(category.into(), Some(category.clone()))))
            })
    }

    fn choose_category(&mut self, category: Option<String>, cx: &mut Context<Self>) {
        if let View::Marketplace(open) = &mut self.view {
            open.category = category;
        }
        cx.notify();
    }

    /// A row. All are equally high, whether the description takes one line or two. Where there is no room for both, the reason why it
    /// cannot be installed goes before the description.
    fn entry(&mut self, marketplace: &Marketplace, entry: &Entry, last: bool, roomy: bool, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let View::Marketplace(open) = &mut self.view else { return div().into_any_element() };
        let handle = open.handle(&entry.name, cx);
        let keys: Vec<String> = [install_key(&marketplace.id, &entry.name)].into_iter().chain(entry.installed.as_deref().map(update_key)).collect();
        let lists = self.lists.read(cx);
        let phase = keys.iter().map(|key| lists.phase(key)).find(|phase| *phase != Phase::Idle);
        let failure = keys.iter().find_map(|key| self.failed.get(key)).cloned();
        let faint = entry.obstacle.is_some();
        let name = title(&entry.name, app).min_w_0().truncate().when(faint, |name| name.text_color(app.text_muted));
        // In a narrow window the name needs the room.
        let category = roomy.then_some(&entry.category);
        let about: Vec<Fact> = [Some(&entry.version), category].into_iter().flatten().filter(|text| !text.is_empty()).cloned().map(fact).collect();
        let about = (!about.is_empty()).then(|| widgets::quiet(widgets::facts(about), app).flex_none().max_w(relative(0.5)));
        let described = |lines: usize| widgets::muted(&entry.description, app).w_full().line_clamp(lines).text_ellipsis();
        let words = match (&failure, entry.obstacle) {
            (Some(failure), _) => vec![widgets::muted(failure.clone(), app).w_full().line_clamp(2).text_ellipsis().text_color(app.danger)],
            (None, Some(obstacle)) if roomy => vec![described(1), widgets::muted(t(cx, obstacle), app).w_full().truncate()],
            (None, Some(obstacle)) => vec![widgets::muted(t(cx, obstacle), app).w_full().line_clamp(2).text_ellipsis()],
            (None, None) => vec![described(2)],
        };
        let words = v_flex()
            .flex_1()
            .min_w_0()
            .gap(px(2.))
            .child(h_flex().w_full().min_w_0().gap(px(8.)).child(name).children(about))
            .child(v_flex().w_full().children(words));
        let control = (!faint).then(|| self.entry_control(marketplace, entry, phase.unwrap_or(Phase::Idle), &handle, app, cx));
        h_flex()
            .w_full()
            .h(row_height(app))
            .items_start()
            .py(px(10.))
            .gap(px(16.))
            .when(!last, |row| row.border_b_1().border_color(app.border_muted))
            .child(words)
            .children(control)
            .into_any_element()
    }

    fn entry_control(
        &self,
        marketplace: &Marketplace,
        entry: &Entry,
        phase: Phase,
        handle: &FocusHandle,
        app: &AppTheme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let (label, act) = control(entry, phase);
        let label = t(cx, label);
        let ring = app.border_strong;
        let connected = self.lists.read(cx).core().is_some();
        let free = entry.installed.as_ref().is_none_or(|plugin| !self.busy(plugin, cx));
        let act = act.filter(|act| connected && free || *act == Act::Open);
        let (id, name, plugin) = (marketplace.id.clone(), entry.name.clone(), entry.installed.clone());
        // It keeps the keys while it is busy, so that they are still there afterwards.
        widgets::action(SharedString::from(format!("entry-{name}")), label.clone(), Look::Plain, act.is_some(), app)
            .min_w(px(100.))
            .aria_label(format!("{label}: {name}"))
            .border_1()
            .border_color(transparent_black())
            .track_focus(handle)
            .focus_visible(move |style| style.border_color(ring))
            .when(act == Some(Act::Open), |button| button.bg(transparent_black()).text_color(app.text_muted))
            .when_some(act, |button, act| {
                button.on_click(cx.listener(move |this, _, _, cx| match (act, &plugin) {
                    (Act::Install, _) => this.install(&id, &name, cx),
                    (Act::Update, Some(plugin)) => this.update(plugin, cx),
                    (Act::Open, Some(plugin)) => this.open_plugin(plugin, cx),
                    _ => {}
                }))
            })
    }
}

/// The name and two lines below it, with the space around them, in the size of letters that is set.
fn row_height(app: &AppTheme) -> Pixels {
    app.line_ui + app.line_meta * 2. + px(23.)
}

#[cfg(test)]
mod tests {
    use super::super::marketplaces::{Marketplaces, tests::answer};
    use super::{Act, Phase, categories, control, found};

    #[test]
    fn the_list_is_searched_within_the_category_that_is_chosen() {
        let read = Marketplaces::read(&answer());
        let entries = &read.get("team-tools").unwrap().entries;
        assert_eq!(categories(entries), ["Writing"], "entries without one are in none");
        assert_eq!(found(entries, "", None), [0, 1, 2]);
        assert_eq!(found(entries, "", Some("Writing")), [0]);
        assert_eq!(found(entries, "mistakes", None), [1]);
        assert!(found(entries, "mistakes", Some("Writing")).is_empty());
    }

    #[test]
    fn the_control_of_an_entry_says_what_the_core_does_for_it() {
        let read = Marketplaces::read(&answer());
        let entries = &read.get("team-tools").unwrap().entries;
        let (outdated, new) = (&entries[0], &entries[1]);
        let mut current = outdated.clone();
        current.outdated = false;
        assert_eq!(control(new, Phase::Idle), ("Install", Some(Act::Install)));
        assert_eq!(control(outdated, Phase::Idle), ("Update", Some(Act::Update)));
        assert_eq!(control(&current, Phase::Idle), ("Installed", Some(Act::Open)));
        assert_eq!((control(new, Phase::Running), control(&current, Phase::Running)), (("Installing…", None), ("Updating…", None)));
        assert_eq!(control(new, Phase::Waiting), ("Waiting…", None), "another one is being installed");
    }
}
