//! The marketplaces on the page Plugins: lists of plugins that somebody publishes, most often in a Git repository, and that Claude
//! Code knows as well. The core keeps them; the page says for each where it comes from and how many of its plugins are here, and
//! whether Coy may update those by itself.

use std::cell::Cell;
use std::rc::Rc;

use coy_i18n::Arg;
use gpui_kit::component::button::ButtonVariant;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::{Value, json};

use super::words::{cannot_be_installed, told, told_of};
use super::{Plugin, PluginsPanel};
use crate::account::error_text;
use crate::confirm::{Choice, More, ask_which};
use crate::extensions::{Phase, button, line, opener, text, title};
use crate::strings::{I18n, local_time, t, t_with};
use crate::theme::AppTheme;
use crate::widgets::{self, Look, fact};

/// A plugin as a marketplace lists it.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub name: String,
    pub description: String,
    pub category: String,
    pub version: String,
    /// The id under which it is installed.
    pub installed: Option<String>,
    /// The installed one is another version than the marketplace has.
    pub outdated: bool,
    /// The catalog key for why it cannot be installed.
    pub obstacle: Option<&'static str>,
    /// What the search looks through, in small letters.
    words: String,
}

impl Entry {
    fn read(row: &Value) -> Entry {
        let (name, description, category) = (text(row, "name"), text(row, "description"), text(row, "category"));
        Entry {
            words: format!("{name}\n{description}\n{category}").to_lowercase(),
            version: text(row, "version"),
            installed: Some(text(row, "pluginId")).filter(|id| row["installed"] == true && !id.is_empty()),
            outdated: row["updateAvailable"] == true,
            obstacle: (row["installable"] == false).then(|| cannot_be_installed(row["reason"].as_str().unwrap_or_default())),
            // A description of several lines would hide the end of the first behind the next.
            description: description.split_whitespace().collect::<Vec<_>>().join(" "),
            name,
            category,
        }
    }

    /// Whether every word of `typed` is in what is shown of it.
    pub fn matches(&self, typed: &str) -> bool {
        typed.to_lowercase().split_whitespace().all(|word| self.words.contains(word))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Marketplace {
    /// Its name, by which the core knows it.
    pub id: String,
    pub description: String,
    pub source: String,
    pub auto_update: bool,
    /// Why the last refresh failed, in the core's words.
    pub error: Option<String>,
    /// Those that cannot be installed last, else as the marketplace has them.
    pub entries: Vec<Entry>,
}

impl Marketplace {
    fn read(row: &Value) -> Option<Marketplace> {
        let mut entries: Vec<Entry> = row["plugins"].as_array().into_iter().flatten().map(Entry::read).collect();
        entries.sort_by_key(|entry| entry.obstacle.is_some());
        Some(Marketplace {
            id: Some(text(row, "id")).filter(|id| !id.is_empty())?,
            description: text(row, "description"),
            source: text(row, "source"),
            auto_update: row["autoUpdate"] == true,
            error: Some(text(row, "updateError")).filter(|error| !error.is_empty()),
            entries,
        })
    }

    pub fn installed(&self) -> usize {
        self.entries.iter().filter(|entry| entry.installed.is_some()).count()
    }
}

/// The marketplaces as the core has them at one time.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Marketplaces {
    pub all: Vec<Rc<Marketplace>>,
    /// When the core looked for updates by itself the last time.
    pub last_check: Option<i64>,
}

impl Marketplaces {
    pub fn read(answer: &Value) -> Marketplaces {
        let rows = answer["marketplaces"].as_array().into_iter().flatten();
        Marketplaces { all: rows.filter_map(Marketplace::read).map(Rc::new).collect(), last_check: answer["lastCheck"].as_i64() }
    }

    pub fn get(&self, id: &str) -> Option<&Rc<Marketplace>> {
        self.all.iter().find(|marketplace| marketplace.id == id)
    }

    /// The marketplace that comes from `source`, however that is written.
    pub fn from(&self, source: &str) -> Option<&Rc<Marketplace>> {
        self.all.iter().find(|marketplace| same_source(&marketplace.source, source))
    }
}

/// `owner/name`, `https://github.com/owner/name` and the same with `.git` are one repository, and the core takes them for three.
fn same_source(one: &str, other: &str) -> bool {
    let plain = |source: &str| {
        let (address, branch) = source.trim().split_once('#').unwrap_or((source.trim(), ""));
        let address = address.trim_end_matches('/');
        let github = ["https://github.com/", "git@github.com:", "ssh://git@github.com/"].iter().find_map(|host| address.strip_prefix(host));
        let short = github.unwrap_or(address);
        let short = short.strip_suffix(".git").unwrap_or(short);
        // Names on GitHub are the same in small and in capital letters. Folders are not.
        let on_github = github.is_some() || (short.split('/').count() == 2 && !super::is_path(short));
        (if on_github { short.to_lowercase() } else { short.to_owned() }, branch.to_owned())
    };
    plain(one) == plain(other)
}

/// The keys under which the page waits for the core.
pub fn refresh_key(id: Option<&str>) -> String {
    id.map_or_else(|| "refresh".to_owned(), |id| format!("refresh {id}"))
}

fn auto_key(id: &str) -> String {
    format!("updates of {id}")
}

pub fn removal_key(id: &str) -> String {
    format!("marketplace {id}")
}

/// What an update brought that runs by itself, as `plugins/pluginsStatus` names it: `hook:Stop`, `mcp:search`.
pub fn added(names: &[String], cx: &App) -> SharedString {
    let named = names.iter().map(|name| match name.split_once(':') {
        Some(("hook", event)) => t_with(cx, "hook {{name}}", &[("name", Arg::Str(event))]),
        Some(("mcp", server)) => t_with(cx, "MCP server {{name}}", &[("name", Arg::Str(server))]),
        _ => name.into(),
    });
    let named = named.map(String::from).collect::<Vec<_>>().join(", ");
    t_with(cx, "The last update added programs that run by themselves: {{names}}.", &[("names", Arg::Str(&named))])
}

impl PluginsPanel {
    pub(super) fn market(&self, id: &str, cx: &App) -> Option<Rc<Marketplace>> {
        self.lists.read(cx).marketplaces.as_ref()?.get(id).cloned()
    }

    /// The marketplace that `plugin` came from was removed: the core has nowhere to look for updates.
    pub(super) fn orphan(&self, plugin: &Plugin, cx: &App) -> bool {
        let known = self.lists.read(cx).marketplaces.as_ref();
        plugin.marketplace.as_ref().is_some_and(|id| known.is_some_and(|known| known.get(id).is_none()))
    }

    /// Whether there is a newer version of `plugin` that can be fetched.
    pub(super) fn outdated(&self, plugin: &Plugin, cx: &App) -> bool {
        let listed = || {
            let marketplace = plugin.marketplace.as_ref().and_then(|id| self.market(id, cx))?;
            Some(marketplace.entries.iter().any(|entry| entry.outdated && entry.installed.as_ref() == Some(&plugin.id)))
        };
        !plugin.gone && !self.orphan(plugin, cx) && (plugin.outdated || listed().unwrap_or_default())
    }

    // ── changes ──

    /// Looks for newer versions in every marketplace, or in the one that is named. What fails is told where it belongs, by the
    /// marketplace's own row.
    pub(super) fn refresh(&mut self, id: Option<&str>, cx: &mut Context<Self>) {
        self.done = None;
        let params = id.map_or_else(|| json!({}), |id| json!({ "marketplace": id }));
        let asked = self.lists.update(cx, |lists, cx| lists.queue(&refresh_key(id), None, "plugins/refreshMarketplaces", params, cx));
        let all = id.is_none();
        cx.spawn(async move |this, cx| {
            let answer = asked.await;
            let _ = this.update(cx, |panel, cx| {
                match answer {
                    Some(Ok(_)) if all => panel.checked = Some(chrono::Utc::now().timestamp_millis()),
                    Some(Err(error)) => {
                        let why = told(&error_text(&error), cx);
                        panel.lists.update(cx, |lists, cx| lists.fail(t(cx, "Couldn't check for updates"), Some(why), cx));
                    }
                    _ => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn set_auto_update(&mut self, id: &str, on: bool, cx: &mut Context<Self>) {
        self.auto_update(&auto_key(id), json!({ "marketplace": id, "enabled": on }), on, cx);
    }

    /// Whether Coy updates by itself, for what `params` name.
    pub(super) fn auto_update(&mut self, key: &str, params: Value, on: bool, cx: &mut Context<Self>) {
        self.done = None;
        let asked = self.lists.update(cx, |lists, cx| lists.queue(key, Some(on), "plugins/setAutoUpdate", params, cx));
        self.tell_failure(asked, "The setting could not be saved.", cx);
    }

    /// The question before a marketplace goes. Its plugins stay, unless the person ticks that they go too.
    pub(super) fn remove_marketplace(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(marketplace) = self.market(id, cx) else { return };
        let (installed, too) = (marketplace.installed() as i64, Rc::new(Cell::new(false)));
        let ticked = too.clone();
        let more: More = Rc::new(move |cx| {
            let label = t_with(cx, "Remove its {{count}} plugins too", &[("count", Arg::Int(installed))]);
            let set = ticked.clone();
            // After the buttons: the keys begin on Cancel, as in every question.
            let tick = Checkbox::new("plugins-too").tab_index(1).label(label).checked(ticked.get()).on_change(move |on, window, _| {
                set.set(*on);
                window.refresh();
            });
            div().w_full().pt(px(4.)).child(tick).into_any_element()
        });
        let about = match installed {
            0 => "{{name}} and its list of plugins will be removed.",
            _ => "{{name}} and its list of plugins will be removed. The plugins that you installed from it stay, but get no more updates.",
        };
        let choice = Choice {
            title: t(cx, "Remove marketplace?"),
            about: t_with(cx, about, &[("name", Arg::Str(id))]),
            more: (installed > 0).then_some(more),
            ways: vec![(t(cx, "Remove"), ButtonVariant::Danger)],
        };
        let (panel, id) = (cx.entity().downgrade(), id.to_owned());
        ask_which(choice, window, cx, move |_, _, cx| {
            let _ = panel.update(cx, |panel, cx| panel.marketplace_goes(&id, too.get(), cx));
        });
    }

    fn marketplace_goes(&mut self, id: &str, plugins_too: bool, cx: &mut Context<Self>) {
        self.done = None;
        let params = json!({ "marketplace": id, "removePlugins": plugins_too });
        let asked = self.lists.update(cx, |lists, cx| lists.queue(&removal_key(id), None, "plugins/removeMarketplace", params, cx));
        self.tell_failure(asked, "The marketplace could not be removed.", cx);
    }

    // ── what is drawn ──

    /// The section below the installed plugins.
    pub(super) fn marketplaces(&self, app: &AppTheme, cx: &mut Context<Self>) -> Option<Div> {
        let lists = self.lists.read(cx);
        let known = lists.marketplaces.clone()?;
        let (connected, checking) = (lists.core().is_some(), lists.phase(&refresh_key(None)) != Phase::Idle);
        let any = !known.all.is_empty();
        let mut rows: Vec<_> =
            known.all.iter().enumerate().map(|(at, marketplace)| self.marketplace_row(marketplace, at + 1 == known.all.len(), app, cx)).collect();
        if !any {
            let none = t(cx, "No marketplaces. Add the address of one to choose plugins from its list.");
            rows.push(div().py(px(16.)).child(widgets::muted(none, app)).into_any_element());
        }
        let checked = self.checked.max(known.last_check).and_then(|at| checked_at(at, chrono::Utc::now().timestamp_millis(), cx));
        let checked = checked.map(|at| widgets::muted(t_with(cx, "Last checked: {{time}}", &[("time", Arg::Str(&at))]), app).min_w_0().truncate());
        let ready = connected && !checking;
        let check = button("check-updates", t(cx, if checking { "Checking…" } else { "Check for updates" }), Look::Plain, ready, app)
            .when(ready, |button| button.on_click(cx.listener(|this, _, _, cx| this.refresh(None, cx))));
        let heading = title(t(cx, "Marketplaces"), app).text_size(app.font_body).font_weight(crate::fonts::TITLE);
        let heading = h_flex().w_full().min_h(px(28.)).gap(px(12.)).child(heading.flex_none()).child(div().flex_1());
        let heading = heading.when(any, |heading| heading.children(checked).child(check));
        let about = "A marketplace is a list of plugins that somebody publishes. With automatic updates on, Coy updates the plugins that you installed from \
            it once a day, while no task runs.";
        let head = v_flex().w_full().gap(px(4.)).child(heading).child(widgets::muted(t(cx, about), app));
        Some(v_flex().w_full().gap(px(10.)).child(head).child(widgets::card(rows, app)))
    }

    fn marketplace_row(&self, marketplace: &Marketplace, last: bool, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let id = marketplace.id.clone();
        let error = self.not_refreshed(marketplace, cx);
        let opens = opener(SharedString::from(format!("marketplace-{id}")), app)
            .child(title(&marketplace.id, app).truncate())
            .child(widgets::muted(&marketplace.source, app).truncate())
            .child(widgets::quiet(widgets::facts_in_lines(counts(marketplace, cx).into_iter().map(fact)), app))
            .children(error.map(|error| widgets::muted(error, app).text_color(app.warning)))
            .on_click(cx.listener(move |this, _, window, cx| this.open_marketplace(&id, false, window, cx)));
        line(opens, Some(self.auto_switch(marketplace, true, app, cx).into_any_element()), last, app).into_any_element()
    }

    /// A refresh that failed, with why. The list of before is still there.
    pub(super) fn not_refreshed(&self, marketplace: &Marketplace, cx: &App) -> Option<SharedString> {
        let why = told_of(marketplace.error.as_ref()?, &marketplace.source, cx);
        Some(t_with(cx, "The list could not be refreshed. {{reason}}", &[("reason", Arg::Str(&why))]))
    }

    /// The switch of a marketplace's updates. Beside the switches of the plugins, which look the same, it needs its name.
    pub(super) fn auto_switch(&self, marketplace: &Marketplace, named: bool, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let lists = self.lists.read(cx);
        let (key, id, label) = (auto_key(&marketplace.id), marketplace.id.clone(), t(cx, "Update automatically"));
        let switch = Switch::new(SharedString::from(key.clone()))
            .checked(lists.on(&key, marketplace.auto_update))
            .accessibility_label(format!("{label}: {id}"))
            .disabled(lists.core().is_none() || lists.changing(&key))
            .on_change(cx.listener(move |this, on: &bool, _, cx| this.set_auto_update(&id, *on, cx)));
        h_flex().gap(px(8.)).when(named, |row| row.child(widgets::muted(label, app))).child(switch)
    }
}

/// When the last check was, today without the date.
fn checked_at(at: i64, now: i64, cx: &App) -> Option<String> {
    let [at, now] = [at, now].map(|at| local_time(&cx.global::<I18n>().0, at));
    let (at, now) = (at?, now?);
    Some(if at.full.split(' ').next() == now.full.split(' ').next() { at.time } else { at.full })
}

/// How many plugins a marketplace has, and how many of them are installed.
pub fn counts(marketplace: &Marketplace, cx: &App) -> Vec<SharedString> {
    let count = |key: &str, count: usize| t_with(cx, key, &[("count", Arg::Int(count as i64))]);
    let mut counts = vec![count("{{count}} plugins", marketplace.entries.len())];
    if marketplace.installed() > 0 {
        counts.push(count("{{count}} installed", marketplace.installed()));
    }
    counts
}

#[cfg(test)]
pub(super) mod tests {
    use serde_json::{Value, json};

    use super::{Entry, Marketplaces, same_source};

    pub fn answer() -> Value {
        let row = |name: &str, more: Value| {
            let mut row = json!({ "name": name, "description": null, "category": null, "version": null, "commit": null, "installed": false, "pluginId": null,
                "installable": true, "reason": null, "updateAvailable": false });
            row.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            row
        };
        json!({ "lastCheck": 1_798_000_320_000_i64, "marketplaces": [
            { "id": "team-tools", "name": "team-tools", "description": "우리 팀", "source": "acme/team-tools", "commit": "c", "autoUpdate": true,
                "updateError": null, "plugins": [
                row("npm-only", json!({ "installable": false, "reason": "unsupported plugin source: npm" })),
                row("writing", json!({ "description": "릴리스 노트를\n  씁니다.", "category": "Writing", "version": "1.5.0", "installed": true,
                    "pluginId": "writing-1a", "updateAvailable": true })),
                row("review", json!({ "description": "Finds mistakes" })) ] },
            { "id": "own", "name": "own", "description": null, "source": "/srv/Own", "commit": null, "autoUpdate": false,
                "updateError": "Git timed out", "plugins": [] }] })
    }

    #[test]
    fn a_marketplace_lists_what_cannot_be_installed_last() {
        let read = Marketplaces::read(&answer());
        let team = read.get("team-tools").unwrap();
        assert_eq!(team.entries.iter().map(|entry| entry.name.as_str()).collect::<Vec<_>>(), ["writing", "review", "npm-only"]);
        assert!(team.auto_update && team.error.is_none() && team.entries[2].obstacle.is_some());
        let writing = &team.entries[0];
        assert_eq!((writing.installed.as_deref(), writing.outdated, team.installed()), (Some("writing-1a"), true, 1));
        assert_eq!(writing.description, "릴리스 노트를 씁니다.");
        assert_eq!((read.get("own").unwrap().error.as_deref(), read.last_check), (Some("Git timed out"), Some(1_798_000_320_000)));
        assert_eq!(Marketplaces::read(&json!({ "marketplaces": [], "lastCheck": null })), Marketplaces::default());
    }

    #[test]
    fn a_plugin_is_found_by_its_name_its_description_and_its_category() {
        let read = Marketplaces::read(&answer());
        let writing = &read.get("team-tools").unwrap().entries[0];
        for typed in ["", "WRIT", "릴리스", "노트를 writing"] {
            assert!(writing.matches(typed), "{typed}");
        }
        assert!(Entry { words: "a\n\nsecurity".into(), ..writing.clone() }.matches("Security"));
        assert!(!writing.matches("writing review"), "one word that is nowhere is enough");
    }

    #[test]
    fn a_repository_is_the_same_however_its_address_is_written() {
        for (one, other) in [
            ("acme/tools", "https://github.com/acme/tools.git"),
            ("Acme/Tools", "https://github.com/acme/tools/"),
            ("git@github.com:acme/tools.git", "acme/tools"),
            ("acme/tools#dev", "https://github.com/acme/tools.git#dev"),
            ("https://git.example.com/a/b.git", "https://git.example.com/a/b"),
            ("/srv/plugins/", "/srv/plugins"),
        ] {
            assert!(same_source(one, other), "{one} {other}");
        }
        for (one, other) in [("acme/tools", "acme/tools#dev"), ("/srv/Own", "/srv/own"), ("acme/tools", "https://git.example.com/acme/tools.git")] {
            assert!(!same_source(one, other), "{one} {other}");
        }
        assert_eq!(Marketplaces::read(&answer()).from("https://github.com/acme/team-tools.git").unwrap().id, "team-tools");
    }
}
