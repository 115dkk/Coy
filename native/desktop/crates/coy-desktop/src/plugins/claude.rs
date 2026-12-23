//! What Claude Code has on this computer: its marketplaces and the plugins installed from them. The core reads Claude Code's two
//! lists when it is asked, which happens when the page is opened; the person chooses what Coy gets too. Claude Code's own files are
//! never changed.

use std::collections::{BTreeMap, BTreeSet};

use coy_i18n::Arg;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::{Disableable, Icon, IconName, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::{Value, json};

use super::catalogue::install_key;
use super::marketplaces::Marketplaces;
use super::words::told;
use super::{PluginsPanel, View};
use crate::account::error_text;
use crate::extensions::{button, call, head, text, title};
use crate::prefs::Prefs;
use crate::skills::back_button;
use crate::strings::{t, t_with};
use crate::theme::AppTheme;
use crate::widgets::{self, Look};

/// Claude Code's lists, as `plugins/listClaudePlugins` answers them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    /// The name of each marketplace, and its address where Claude Code has one that Coy can use.
    marketplaces: Vec<(String, Option<String>)>,
    /// The name of each plugin, and that of its marketplace.
    plugins: Vec<(String, String)>,
}

impl Found {
    pub fn read(answer: &Value) -> Found {
        let rows = |key: &str| answer[key].as_array().into_iter().flatten();
        let mut plugins: Vec<(String, String)> = Vec::new();
        // One that is installed for the person and for a project is there twice.
        for plugin in rows("plugins").map(|row| (text(row, "name"), text(row, "marketplace"))) {
            if !plugin.0.is_empty() && !plugins.contains(&plugin) {
                plugins.push(plugin);
            }
        }
        let marketplace = |row: &Value| (text(row, "name"), Some(text(row, "source")).filter(|source| !source.is_empty()));
        Found { marketplaces: rows("marketplaces").map(marketplace).filter(|(name, _)| !name.is_empty()).collect(), plugins }
    }

    /// What Coy does not have of it, by marketplace.
    pub fn missing(&self, known: &Marketplaces) -> Vec<Group> {
        let groups = self.marketplaces.iter().map(|(name, source)| {
            let here = source.as_ref().and_then(|source| known.from(source));
            let has = |plugin: &str| here.is_some_and(|here| here.entries.iter().any(|entry| entry.name == plugin && entry.installed.is_some()));
            let plugins = self.plugins.iter().filter(|(plugin, of)| of == name && !has(plugin)).map(|(plugin, _)| plugin.clone()).collect();
            Group { name: name.clone(), source: source.clone(), here: here.map(|here| here.id.clone()), plugins }
        });
        groups.filter(|group| group.here.is_none() || !group.plugins.is_empty()).collect()
    }
}

/// A marketplace of Claude Code, and its plugins that Coy does not have.
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    name: String,
    source: Option<String>,
    /// The name under which Coy has the marketplace already.
    here: Option<String>,
    plugins: Vec<String>,
}

/// How many marketplaces and plugins of `groups` can be brought over.
fn offered(groups: &[Group]) -> (usize, usize) {
    let usable = groups.iter().filter(|group| group.source.is_some());
    usable.fold((0, 0), |(marketplaces, plugins), group| (marketplaces + usize::from(group.here.is_none()), plugins + group.plugins.len()))
}

/// The marketplace of that place in the list, or the plugin of that place in it.
type Item = (usize, Option<usize>);

#[derive(Clone, Debug, PartialEq)]
enum Outcome {
    Waiting,
    Running,
    Done,
    Failed(SharedString),
}

/// What is brought over, from the choice to the last outcome. It stays when the person goes to another view meanwhile.
pub struct Bring {
    groups: Vec<Group>,
    left_out: BTreeSet<Item>,
    outcomes: BTreeMap<Item, Outcome>,
}

impl Bring {
    fn new(groups: Vec<Group>) -> Bring {
        Bring { groups, left_out: BTreeSet::new(), outcomes: BTreeMap::new() }
    }

    fn chosen(&self, item: Item) -> bool {
        self.groups[item.0].source.is_some() && !self.left_out.contains(&item)
    }

    /// A plugin cannot come without its marketplace, so each takes the other along.
    fn choose(&mut self, item: Item, on: bool) {
        let (at, plugin) = item;
        match (plugin, on) {
            (None, true) => self.left_out.retain(|(group, _)| *group != at),
            (None, false) => self.left_out.extend([(at, None)].into_iter().chain((0..self.groups[at].plugins.len()).map(|plugin| (at, Some(plugin))))),
            (Some(_), true) => self.left_out.retain(|left| *left != item && *left != (at, None)),
            (Some(_), false) => _ = self.left_out.insert(item),
        }
    }

    /// What there is to do, a marketplace before its plugins.
    fn steps(&self) -> Vec<Item> {
        let of = |(at, group): (usize, &Group)| {
            let marketplace = group.here.is_none().then_some((at, None));
            marketplace.into_iter().chain((0..group.plugins.len()).map(move |plugin| (at, Some(plugin))))
        };
        self.groups.iter().enumerate().flat_map(of).filter(|item| self.chosen(*item)).collect()
    }

    fn began(&self) -> bool {
        !self.outcomes.is_empty()
    }

    fn runs(&self) -> bool {
        self.outcomes.values().any(|outcome| matches!(outcome, Outcome::Waiting | Outcome::Running))
    }

    /// `item` did not come. What needs it is not tried.
    fn failed(&mut self, item: Item, why: SharedString, without: SharedString) {
        if item.1.is_none() {
            for (other, outcome) in &mut self.outcomes {
                if other.0 == item.0 && *outcome == Outcome::Waiting {
                    *outcome = Outcome::Failed(without.clone());
                }
            }
        }
        self.outcomes.insert(item, Outcome::Failed(why));
    }
}

impl PluginsPanel {
    /// Asks for Claude Code's lists, once each time that the page is opened.
    pub(super) fn look_at_claude(&mut self, cx: &mut Context<Self>) {
        if self.looked || Prefs::get(cx).hide_claude_plugins {
            return;
        }
        let Some(core) = self.lists.read(cx).core().cloned() else { return };
        self.looked = true;
        let asked = core.spawn(call(core.client.clone(), "plugins/listClaudePlugins", json!({})));
        cx.spawn(async move |this, cx| {
            let answer = asked.await;
            let _ = this.update(cx, |panel, cx| match answer {
                Some(Ok(answer)) => {
                    panel.found = Found::read(&answer);
                    cx.notify();
                }
                Some(Err(error)) => log::warn!("reading Claude Code's plugins: {}", error_text(&error)),
                None => {}
            });
        })
        .detach();
    }

    fn open_claude(&mut self, cx: &mut Context<Self>) {
        if !self.bring.as_ref().is_some_and(Bring::runs) {
            let known = self.lists.read(cx).marketplaces.clone().unwrap_or_default();
            self.bring = Some(Bring::new(self.found.missing(&known)));
        }
        self.turn(View::Claude, cx);
    }

    /// Adds the marketplaces and installs the plugins that are chosen, one after another.
    fn bring_over(&mut self, cx: &mut Context<Self>) {
        let Some(bring) = self.bring.as_mut().filter(|bring| !bring.began()) else { return };
        let steps = bring.steps();
        bring.outcomes = steps.iter().map(|item| (*item, Outcome::Waiting)).collect();
        let groups = bring.groups.clone();
        cx.spawn(async move |this, cx| {
            // The names that the marketplaces have in Coy.
            let mut here: Vec<Option<String>> = groups.iter().map(|group| group.here.clone()).collect();
            for item in steps {
                let (at, plugin) = item;
                let asked = this.update(cx, |panel, cx| {
                    let bring = panel.bring.as_mut()?;
                    // Its marketplace did not come.
                    if bring.outcomes.get(&item) != Some(&Outcome::Waiting) {
                        return None;
                    }
                    bring.outcomes.insert(item, Outcome::Running);
                    cx.notify();
                    let group = &groups[at];
                    let (key, method, params) = match plugin.map(|plugin| &group.plugins[plugin]) {
                        None => (format!("add {}", group.name), "plugins/addMarketplace", json!({ "source": group.source })),
                        Some(plugin) => {
                            let id = here[at].as_deref().unwrap_or(&group.name);
                            (install_key(id, plugin), "plugins/installMarketplacePlugin", json!({ "marketplace": id, "plugin": plugin }))
                        }
                    };
                    Some(panel.lists.update(cx, |lists, cx| lists.queue(&key, None, method, params, cx)))
                });
                let Ok(asked) = asked else { return };
                let Some(asked) = asked else { continue };
                let answer = asked.await;
                if plugin.is_none()
                    && let Some(Ok(answer)) = &answer
                {
                    here[at] = answer["marketplace"]["id"].as_str().map(str::to_owned);
                }
                let _ = this.update(cx, |panel, cx| {
                    let without = t(cx, "Its marketplace could not be added.");
                    let Some(bring) = panel.bring.as_mut() else { return };
                    match answer {
                        Some(Ok(_)) => _ = bring.outcomes.insert(item, Outcome::Done),
                        Some(Err(error)) => bring.failed(item, told(&error_text(&error), cx), without),
                        None => bring.failed(item, t(cx, "Not connected"), without),
                    }
                    cx.notify();
                });
            }
        })
        .detach();
        cx.notify();
    }

    // ── what is drawn ──

    /// One quiet line on the page, while Claude Code has something that Coy does not have.
    pub(super) fn claude_line(&self, app: &AppTheme, cx: &mut Context<Self>) -> Option<Div> {
        let known = self.lists.read(cx).marketplaces.as_ref()?;
        let (marketplaces, plugins) = offered(&self.found.missing(known));
        if (marketplaces, plugins) == (0, 0) || Prefs::get(cx).hide_claude_plugins {
            return None;
        }
        let count = |key: &str, count: usize| t_with(cx, key, &[("count", Arg::Int(count as i64))]);
        let (lists, installed) = (count("{{count}} marketplaces", marketplaces), count("{{count}} plugins", plugins));
        let words = match (marketplaces, plugins) {
            (0, _) => t_with(cx, "Claude Code on this computer also has {{what}}.", &[("what", Arg::Str(&installed))]),
            (_, 0) => t_with(cx, "Claude Code on this computer also has {{what}}.", &[("what", Arg::Str(&lists))]),
            _ => {
                let named = [("marketplaces", Arg::Str(lists.as_ref())), ("plugins", Arg::Str(installed.as_ref()))];
                t_with(cx, "Claude Code on this computer also has {{marketplaces}} and {{plugins}}.", &named)
            }
        };
        let hide = Button::new("hide-claude").ghost().size(px(28.)).icon(Icon::new(IconName::Close).size(px(14.)).text_color(app.icon_muted));
        let hide = hide.tooltip(t(cx, "Do not show this again")).on_click(cx.listener(|_, _, _, cx| {
            Prefs::update(cx, |prefs| prefs.hide_claude_plugins = true);
            cx.notify();
        }));
        let bring = button("open-claude", t(cx, "Bring them over"), Look::Plain, true, app).on_click(cx.listener(|this, _, _, cx| this.open_claude(cx)));
        Some(h_flex().w_full().gap(px(8.)).child(widgets::muted(words, app).flex_1().min_w_0()).child(bring).child(hide))
    }

    pub(super) fn claude(&self, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let Some(bring) = &self.bring else { return div().into_any_element() };
        let (began, runs) = (bring.began(), bring.runs());
        let ready = !began && self.lists.read(cx).core().is_some() && !bring.steps().is_empty();
        let action = match (began, runs) {
            (true, false) => button("claude-done", t(cx, "Done"), Look::Primary, true, app).on_click(cx.listener(|this, _, _, cx| this.back(cx))),
            _ => button("bring-over", t(cx, if runs { "Installing…" } else { "Bring over" }), Look::Primary, ready, app)
                .when(ready, |button| button.on_click(cx.listener(|this, _, _, cx| this.bring_over(cx)))),
        };
        let top = h_flex()
            .w_full()
            .gap(px(8.))
            .child(back_button(cx.listener(|this, _, _, cx| this.back(cx)), app, cx))
            .child(head(t(cx, "From Claude Code"), app).flex_1())
            .child(action);
        let about =
            "Coy adds the marketplaces and installs the plugins for itself. Their hooks and MCP servers then run in Coy too. Nothing changes in Claude Code.";
        let rows: Vec<_> = (0..bring.groups.len()).map(|at| self.claude_group(bring, at, app, cx)).collect();
        v_flex().w_full().gap(px(16.)).child(top).child(widgets::muted(t(cx, about), app)).child(widgets::card(rows, app)).into_any_element()
    }

    fn claude_group(&self, bring: &Bring, at: usize, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let group = &bring.groups[at];
        let under = match (&group.source, &group.here) {
            (None, _) => t(cx, "Claude Code does not say where it comes from, so it cannot be added here."),
            (Some(_), Some(_)) => t(cx, "This marketplace is already in Coy."),
            (Some(source), None) => source.into(),
        };
        let lines = (0..group.plugins.len()).map(|plugin| self.claude_item(bring, (at, Some(plugin)), &group.plugins[plugin], None, app, cx));
        let lines: Vec<_> = lines.collect();
        v_flex()
            .w_full()
            .py(px(12.))
            .gap(px(6.))
            .when(at + 1 < bring.groups.len(), |group| group.border_b_1().border_color(app.border_muted))
            .child(self.claude_item(bring, (at, None), &group.name, Some(under), app, cx))
            .children(lines)
            .into_any_element()
    }

    /// A marketplace or a plugin with its tick, and once it is brought over with what became of it.
    fn claude_item(&self, bring: &Bring, item: Item, name: &str, under: Option<SharedString>, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let group = &bring.groups[item.0];
        let is_plugin = item.1.is_some();
        let (words, ink) = match bring.outcomes.get(&item) {
            None => (None, app.text_muted),
            Some(Outcome::Waiting) => (Some(t(cx, "Waiting…")), app.text_muted),
            Some(Outcome::Running) => (Some(t(cx, if is_plugin { "Installing…" } else { "Adding…" })), app.text_muted),
            Some(Outcome::Done) => (Some(t(cx, if is_plugin { "Installed" } else { "Added" })), app.success),
            Some(Outcome::Failed(why)) => (Some(why.clone()), app.danger),
        };
        let failed = matches!(bring.outcomes.get(&item), Some(Outcome::Failed(_)));
        let told = words.map(|words| widgets::muted(words, app).text_color(ink));
        // One that is here already, or that cannot come, has nothing to choose.
        let choice = group.source.is_some() && (is_plugin || group.here.is_none());
        let tick = Checkbox::new(SharedString::from(format!("claude-{}-{:?}", item.0, item.1)))
            .checked(bring.chosen(item))
            .accessibility_label(name.to_owned())
            .disabled(bring.began())
            .on_change(cx.listener(move |this, on: &bool, _, cx| {
                if let Some(bring) = &mut this.bring {
                    bring.choose(item, *on);
                }
                cx.notify();
            }));
        let label = title(name.to_owned(), app).min_w_0().truncate().when(group.source.is_none(), |label| label.text_color(app.text_muted));
        let (beside, below) = if failed { (None, told) } else { (told, None) };
        let words = v_flex()
            .flex_1()
            .min_w_0()
            .gap(px(2.))
            .child(h_flex().w_full().min_w_0().gap(px(8.)).child(label).children(beside.map(|told| told.flex_none())))
            .children(under.map(|under| widgets::muted(under, app)))
            .children(below);
        h_flex()
            .w_full()
            .min_h(px(24.))
            .items_start()
            .gap(px(8.))
            .when(is_plugin, |row| row.pl(px(24.)))
            .child(div().w(px(16.)).h(app.line_ui).flex().items_center().flex_none().children(choice.then_some(tick)))
            .child(words)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::super::marketplaces::{Marketplaces, tests::answer};
    use super::{Bring, Found, Group, Outcome, offered};

    fn found() -> Found {
        Found::read(&json!({
            "marketplaces": [{ "name": "official", "source": "anthropics/official" }, { "name": "tools", "source": "https://github.com/acme/team-tools.git" },
                { "name": "odd", "source": null }],
            "plugins": [{ "name": "github", "marketplace": "official", "scope": "user" }, { "name": "github", "marketplace": "official", "scope": "project" },
                { "name": "writing", "marketplace": "tools" }, { "name": "review", "marketplace": "tools" }, { "name": "lost", "marketplace": "odd", "source": "/b" }] }))
    }

    #[test]
    fn only_what_coy_does_not_have_is_offered() {
        let groups = found().missing(&Marketplaces::read(&answer()));
        let group = |name: &str, source: Option<&str>, here: Option<&str>, plugins: &[&str]| Group {
            name: name.into(),
            source: source.map(str::to_owned),
            here: here.map(str::to_owned),
            plugins: plugins.iter().map(|plugin| (*plugin).to_owned()).collect(),
        };
        assert_eq!(
            groups,
            [
                group("official", Some("anthropics/official"), None, &["github"]),
                // Its repository is here under another name, and one of its plugins too.
                group("tools", Some("https://github.com/acme/team-tools.git"), Some("team-tools"), &["review"]),
                group("odd", None, None, &["lost"]),
            ]
        );
        assert_eq!(offered(&groups), (1, 2), "what has no address cannot come, and is not counted");
        assert_eq!(offered(&Found::default().missing(&Marketplaces::default())), (0, 0));
    }

    #[test]
    fn a_plugin_and_its_marketplace_take_each_other_along() {
        let mut bring = Bring::new(found().missing(&Marketplaces::default()));
        assert_eq!(bring.steps(), [(0, None), (0, Some(0)), (1, None), (1, Some(0)), (1, Some(1))], "all at first, but for those without an address");
        bring.choose((1, None), false);
        assert_eq!(bring.steps(), [(0, None), (0, Some(0))]);
        bring.choose((1, Some(1)), true);
        assert_eq!(bring.steps(), [(0, None), (0, Some(0)), (1, None), (1, Some(1))]);
        bring.choose((1, Some(1)), false);
        assert_eq!(bring.steps(), [(0, None), (0, Some(0)), (1, None)], "a marketplace may come without its plugins");
        bring.choose((1, None), true);
        assert_eq!(bring.steps().len(), 5);
    }

    #[test]
    fn what_needs_a_marketplace_that_did_not_come_is_not_tried() {
        let mut bring = Bring::new(found().missing(&Marketplaces::default()));
        bring.outcomes = bring.steps().into_iter().map(|item| (item, Outcome::Waiting)).collect();
        bring.failed((1, None), "no connection".into(), "without it".into());
        assert_eq!(bring.outcomes[&(1, Some(0))], Outcome::Failed("without it".into()));
        assert!(bring.runs() && bring.outcomes[&(0, Some(0))] == Outcome::Waiting, "the others go on");
        bring.outcomes.insert((0, None), Outcome::Done);
        bring.failed((0, Some(0)), "it is too large".into(), "without it".into());
        assert!(!bring.runs() && bring.began());
        assert_eq!(bring.outcomes[&(0, None)], Outcome::Done, "a plugin that fails leaves its marketplace");
    }
}
