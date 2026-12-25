//! Settings, Plugins (PluginsPanel of extension-panels.tsx, plugin-info.tsx): folders that bring skills, MCP servers and hooks. The core
//! keeps the list of them, and copies one from a Git address to its own folder; one in a folder of the person's own stays there.
//! What a plugin brings may run programs, which the page says where one is added.
//!
//! Here are the installed plugins, one of them opened, and the form to add one. The marketplaces that plugins come from
//! (docs/adr/0025) have files of their own, and so has the question to Coy which agents should have which plugin (docs/adr/0035).

pub mod allot;
pub mod catalogue;
pub mod claude;
mod long_list;
pub mod marketplaces;
pub mod words;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::rc::Rc;

use coy_i18n::Arg;
use gpui_kit::component::button::ButtonVariant;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use mixdog_protocol::SectionName;
use serde_json::{Value, json};

use crate::account::error_text;
use crate::allotment::{ASKING, Allotment, By, Fold, HEAD, Line, Members, NOBODY_FITS, Who, change_button, failed_words, reason, short_words, sign};
use crate::confirm::{Question, ask};
use crate::extensions::{self, Answer, Extensions, Phase, Words, at_hand, button, fact, folder_name, head, is_escape, line, opener, section, text, title};
use crate::fonts::CodeText;
use crate::mcp::{State, reason_lines};
use crate::provider_model::Tone;
use crate::settings::Place;
use crate::skills::{Skill, Source, back_button, folder_link};
use crate::strings::{I18n, local_time, t, t_with};
use crate::theme::AppTheme;
use crate::widgets::{self, Look};

use self::allot::Allotting;
use self::catalogue::Catalogue;
use self::claude::{Bring, Found};
use self::marketplaces::added;
use self::words::{NO_MARKETPLACE, told, told_of};

/// An MCP server that a plugin brings.
#[derive(Clone, Debug, PartialEq)]
struct Server {
    name: String,
    state: State,
    error: Option<String>,
}

/// A plugin as the core lists it.
#[derive(Clone, Debug, PartialEq)]
pub struct Plugin {
    pub id: String,
    pub title: String,
    version: String,
    description: String,
    enabled: bool,
    /// Its folder is not there any more, and nothing else is known of it.
    gone: bool,
    /// It stands in a folder of the person's own, which the core reads there.
    local: bool,
    /// The marketplace that it was installed from.
    marketplace: Option<String>,
    /// A newer version was seen where it comes from.
    outdated: bool,
    /// Why the last update failed, in the core's words.
    update_error: Option<String>,
    /// Hooks and servers that an update brought, until the person has said that they know: `hook:Stop`, `mcp:search`.
    added: Vec<String>,
    /// Coy updates it by itself. Only for one from a Git address of its own: the others go with their marketplace.
    auto_update: bool,
    author: String,
    homepage: String,
    license: String,
    /// The Git address it came from.
    address: String,
    root: PathBuf,
    updated: String,
    /// The SKILL.md files in it, whether they hold a skill or not.
    skill_files: i64,
    commands: i64,
    agents: i64,
    hooks: bool,
    servers: Vec<Server>,
    /// Its plugin.json cannot be read.
    damaged: bool,
    /// What is wrong with the servers that it declares, in the core's words.
    mcp_problems: Vec<String>,
    /// Where the core looked, when it found nothing in the plugin.
    searched: Vec<String>,
    /// The projects that it is only for.
    projects: Vec<String>,
    /// The agents that have it.
    pub allotment: Allotment,
}

impl Plugin {
    fn read(row: &Value) -> Option<Plugin> {
        let id = Some(text(row, "id")).filter(|id| !id.is_empty())?;
        let texts = |key: &str| row[key].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect();
        let server = |server: &Value| Server {
            // The name in the plugin, without the plugin's own before it.
            name: Some(text(server, "key")).filter(|key| !key.is_empty()).unwrap_or_else(|| text(server, "name")),
            state: State::read(server["status"].as_str().unwrap_or_default()),
            error: Some(text(server, "error")).filter(|error| !error.is_empty()),
        };
        let problem = |problem: &Value| {
            let parts = [folder_name(&text(problem, "source")).to_owned(), text(problem, "key"), text(problem, "message")];
            parts.into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(": ")
        };
        let local = row["sourceType"] == "local";
        Some(Plugin {
            title: [text(row, "title"), text(row, "name")].into_iter().find(|name| !name.is_empty()).unwrap_or_else(|| id.clone()),
            version: text(row, "version"),
            description: text(row, "description"),
            enabled: row["enabled"] != false,
            gone: false,
            local,
            marketplace: Some(text(row, "marketplace")).filter(|id| !id.is_empty()),
            outdated: row["updateAvailable"] == true,
            update_error: Some(text(row, "updateError")).filter(|error| !error.is_empty()),
            added: texts("added"),
            auto_update: row["autoUpdate"] == true,
            author: text(row, "author"),
            homepage: text(row, "homepage"),
            license: text(row, "license"),
            address: if local { String::new() } else { text(row, "sourceUrl") },
            root: text(row, "root").into(),
            updated: text(row, "updatedAt"),
            skill_files: row["skillCount"].as_i64().unwrap_or_default(),
            commands: row["commandCount"].as_i64().unwrap_or_default(),
            agents: row["agentCount"].as_i64().unwrap_or_default(),
            hooks: row["hooks"] == true,
            servers: row["mcpServers"].as_array().into_iter().flatten().map(server).collect(),
            damaged: row["invalid"] == true,
            mcp_problems: row["mcpErrors"].as_array().into_iter().flatten().map(problem).collect(),
            searched: texts("searchedSkillRoots"),
            projects: extensions::projects(row),
            allotment: Allotment::read(row),
            id,
        })
    }

    /// The plugins of an answer, those whose folder is gone last.
    pub fn list(answer: &Value) -> Vec<Plugin> {
        let rows = |key: &str| answer[key].as_array().into_iter().flatten().filter_map(Plugin::read).collect::<Vec<_>>();
        rows("plugins").into_iter().chain(rows("missing").into_iter().map(|plugin| Plugin { gone: true, ..plugin })).collect()
    }

    pub fn connecting(&self) -> bool {
        self.servers.iter().any(|server| server.state == State::Connecting)
    }

    /// Whether it has anything that one agent can have and another not. Its hooks run for everybody.
    fn is_shared_out(&self) -> bool {
        !self.gone && (self.skill_files + self.commands > 0 || !self.servers.is_empty())
    }

    /// The same for one that is on: while it is off, nobody has it.
    pub fn is_offered(&self) -> bool {
        self.enabled && self.is_shared_out()
    }

    pub fn brings_agents(&self) -> bool {
        self.agents > 0
    }

    /// Why it, or something in it, did not load. `skills` of its files are in the list.
    fn problems(&self, skills: usize, cx: &App) -> Vec<SharedString> {
        let mut problems = Vec::new();
        if self.gone {
            problems.push(t(cx, "Its folder is not there any more. Put it back, or remove the plugin."));
        }
        if self.damaged {
            problems.push(t(cx, "Its plugin.json cannot be read, so its name and version are not known."));
        }
        problems.extend(self.mcp_problems.iter().map(|problem| t_with(cx, "MCP problem: {{message}}", &[("message", Arg::Str(problem))])));
        // The skills of a plugin that is off are not in the list.
        let (read, all) = (skills.to_string(), self.skill_files.to_string());
        if self.enabled && (skills as i64) < self.skill_files {
            let counts = [("read", Arg::Str(read.as_str())), ("all", Arg::Str(all.as_str()))];
            problems.push(t_with(cx, "Skills read: {{read}} of {{all}}. Each SKILL.md needs a name of its own and a description at the top.", &counts));
        }
        if !self.searched.is_empty() && self.mcp_problems.is_empty() && (self.commands, self.agents) == (0, 0) {
            problems.push(t_with(cx, "No skills or MCP server found. Searched: {{paths}}", &[("paths", Arg::Str(&self.searched.join(", ")))]));
        }
        problems
    }
}

/// Whether a source was meant as a folder: written from the root, the home folder or here, on Windows from a drive.
fn is_path(source: &str) -> bool {
    source.starts_with(['/', '~', '.', '\\']) || source.as_bytes().get(1) == Some(&b':')
}

const WARNING: &str = "The hooks and MCP servers of a plugin are programs. They run on this computer with your permissions, from the moment it is added. Add \
    only plugins you trust.";

/// What may stand in the field, and what it means.
const EXAMPLES: [(&str, &str); 4] = [
    ("owner/repo", "A repository on GitHub"),
    ("owner/repo#branch", "One of its branches or tags"),
    ("https://example.com/x.git", "Any other Git address"),
    (if cfg!(windows) { r"C:\Users\me\plugins" } else { "/home/me/plugins" }, "A folder on this computer"),
];

/// The sources that are being added, each with the number it was sent under. Copying a repository may take minutes, in which the
/// person can leave the form and add another.
#[derive(Default)]
struct Adding {
    sent: usize,
    running: Vec<(usize, String)>,
}

impl Adding {
    fn begin(&mut self, source: &str) -> usize {
        self.sent += 1;
        self.running.push((self.sent, source.to_owned()));
        self.sent
    }

    fn answered(&mut self, number: usize) {
        self.running.retain(|(running, _)| *running != number);
    }
}

struct Form {
    source: Entity<InputState>,
    /// What it was sent under and waits for.
    sent: Option<usize>,
    problem: Option<Words>,
    _subscription: Subscription,
}

enum View {
    List,
    Adding(Form),
    /// The plugin with that id.
    Opened(String),
    Marketplace(Box<Catalogue>),
    /// What Claude Code has on this computer.
    Claude,
    /// Which agents Coy would give the plugins to.
    Allotting,
}

pub struct PluginsPanel {
    lists: Entity<Extensions>,
    scroll: ScrollHandle,
    place: Place,
    /// The same for a marketplace that a plugin is opened from, and the marketplace meanwhile.
    within: Place,
    behind: Option<Box<Catalogue>>,
    /// Has the keys while a plugin is open.
    focus: FocusHandle,
    /// It takes the keys once the view that has come is drawn.
    refocus: bool,
    /// The search of the marketplace takes them.
    search_first: bool,
    /// Nothing had the keys when the page was drawn the last time.
    lost: bool,
    view: View,
    adding: Adding,
    /// Why a plugin could not be installed or updated, by the key that it waited under, until it is tried again.
    failed: BTreeMap<String, SharedString>,
    /// When the person had the marketplaces looked through, in this run of the app.
    checked: Option<i64>,
    /// Claude Code's lists were asked for since the page was opened, and what they said.
    looked: bool,
    found: Found,
    bring: Option<Bring>,
    /// The question about all plugins, which goes on while the person is elsewhere.
    allotting: Option<Allotting>,
    /// The agents of the plugin that is open can be chosen.
    choosing: bool,
    /// What was done, until something else is.
    done: Option<SharedString>,
    _subscription: Subscription,
}

impl PluginsPanel {
    /// `scroll` moves the page.
    pub fn new(lists: Entity<Extensions>, scroll: ScrollHandle, cx: &mut Context<Self>) -> Self {
        PluginsPanel {
            _subscription: cx.observe(&lists, |_, _, cx| cx.notify()),
            lists,
            place: Place::new(scroll.clone()),
            within: Place::new(scroll.clone()),
            scroll,
            behind: None,
            focus: cx.focus_handle(),
            refocus: false,
            search_first: false,
            lost: false,
            view: View::List,
            adding: Adding::default(),
            failed: BTreeMap::new(),
            checked: None,
            looked: false,
            found: Found::default(),
            bring: None,
            allotting: None,
            choosing: false,
            done: None,
        }
    }

    fn plugin(&self, id: &str, cx: &App) -> Option<Plugin> {
        self.lists.read(cx).plugins.as_ref()?.iter().find(|plugin| plugin.id == id).cloned()
    }

    /// The skills and the commands of `plugin` that the core has read.
    fn skills(&self, plugin: &Plugin, cx: &App) -> (Vec<Skill>, Vec<Skill>) {
        let from = Source::Plugin(plugin.id.clone());
        let (commands, skills) = self.lists.read(cx).skills.iter().flatten().filter(|skill| skill.source == from).cloned().partition(Skill::is_command);
        (skills, commands)
    }

    /// The agents of `plugin`, each with what it is for.
    fn agents(&self, plugin: &Plugin, cx: &App) -> Vec<(SharedString, SharedString)> {
        let section = self.lists.read(cx).core().and_then(|core| core.section(SectionName::Agents, None));
        let rows = section.as_ref().and_then(Value::as_array).into_iter().flatten().filter(|row| row["plugin"] == plugin.id.as_str());
        rows.map(|row| (text(row, "id").into(), text(row, "description").into())).collect()
    }

    // ── from one view to another ──

    /// The panel comes on the screen: what is open has the keys. The list leaves them to the page, whose first control is above it.
    pub fn shown(&mut self, cx: &mut Context<Self>) {
        self.refocus = !matches!(self.view, View::List);
        self.looked = false;
        self.failed.clear();
        cx.notify();
    }

    /// The view changes to `view`, and takes the keys.
    fn turn(&mut self, view: View, cx: &mut Context<Self>) {
        if matches!(self.view, View::Allotting) {
            self.leave_allotting();
        }
        match (&self.view, &view) {
            (View::List, View::List) => {}
            (_, View::List) => self.place.close(),
            (View::List, _) => self.place.open(),
            _ => self.place.go_on(),
        }
        (self.view, self.behind) = (view, None);
        self.arrived(cx);
    }

    fn arrived(&mut self, cx: &mut Context<Self>) {
        (self.done, self.refocus, self.search_first, self.choosing) = (None, true, false, false);
        self.lists.update(cx, |lists, cx| lists.clear_error(cx));
        cx.notify();
    }

    /// The button that had the keys waits for the core or is gone, so that nobody hears Escape. A row of a marketplace that was scrolled
    /// off the screen still has them.
    fn keys_are_lost(&self, window: &Window, cx: &App) -> bool {
        let in_a_row = matches!(&self.view, View::Marketplace(open) if open.has_keys(window));
        let heard = window.focused(cx).is_some_and(|focused| focused.is_rendered(window));
        !matches!(self.view, View::List) && self.focus.is_rendered(window) && !heard && !in_a_row
    }

    /// Opens a plugin. One that is opened from a marketplace leads back to it.
    fn open_plugin(&mut self, id: &str, cx: &mut Context<Self>) {
        let view = View::Opened(id.to_owned());
        if !matches!(self.view, View::Marketplace(_)) {
            return self.turn(view, cx);
        }
        self.within.open();
        if let View::Marketplace(left) = std::mem::replace(&mut self.view, view) {
            self.behind = Some(left);
        }
        self.arrived(cx);
    }

    fn back(&mut self, cx: &mut Context<Self>) {
        match self.behind.take() {
            Some(marketplace) => {
                self.within.close();
                self.view = View::Marketplace(marketplace);
                self.arrived(cx);
            }
            None => self.turn(View::List, cx),
        }
    }

    fn open_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let source = cx.new(|cx| InputState::new(window, cx).placeholder("owner/repo"));
        let _subscription = cx.subscribe_in(&source, window, |this, _, event: &InputEvent, window, cx| match event {
            InputEvent::Change => cx.notify(),
            InputEvent::PressEnter { .. } => this.add(window, cx),
            _ => {}
        });
        self.turn(View::Adding(Form { source, sent: None, problem: None, _subscription }), cx);
    }

    fn pick_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: false, prompt: None });
        cx.spawn_in(window, async move |this, cx| {
            let picked = picked.await;
            let _ = this.update_in(cx, |panel, window, cx| {
                let View::Adding(form) = &mut panel.view else { return };
                match picked {
                    Ok(Ok(Some(paths))) => {
                        if let Some(folder) = paths.first() {
                            form.source.update(cx, |field, cx| field.set_value(folder.display().to_string(), window, cx));
                        }
                    }
                    // A Linux session without a file dialog (xdg-desktop-portal).
                    Ok(Err(error)) => {
                        log::warn!("picking a folder failed: {error}");
                        form.problem = Some((t(cx, "Folder browsing is unavailable."), Some(error.to_string().into())));
                    }
                    _ => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    // ── changes ──

    fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let lists = self.lists.read(cx);
        let (connected, known) = (lists.core().is_some(), lists.marketplaces.clone().unwrap_or_default());
        let View::Adding(form) = &mut self.view else { return };
        let source = form.source.read(cx).value().trim().to_owned();
        if source.is_empty() || form.sent.is_some() || !connected {
            return;
        }
        let number = self.adding.begin(&source);
        (form.sent, form.problem) = (Some(number), None);
        cx.notify();
        // A path on a network drive that is off is answered after many seconds, in which the window must not stand still.
        let path = PathBuf::from(&source);
        #[allow(clippy::disallowed_methods, reason = "asked beside the window")]
        let looking = cx.background_spawn(async move { path.is_file() });
        cx.spawn_in(window, async move |this, cx| {
            // The core would take the file for a plugin with nothing in it.
            if looking.await {
                let _ = this.update(cx, |panel, cx| {
                    let detail = t(cx, "That is a file. Choose the plugin's folder.");
                    panel.not_added(number, &source, detail, cx);
                });
                return;
            }
            // One that is here already is known to the core only by the address that it was added with.
            let here = known.from(&source);
            let address = here.map_or(&source, |marketplace| &marketplace.source);
            let (key, params) = (format!("add {number}"), json!({ "source": address }));
            let asked = this.update(cx, |panel, cx| panel.lists.update(cx, |lists, cx| lists.queue(&key, None, "plugins/addPlugin", params, cx)));
            let Ok(asked) = asked else { return };
            let answer = asked.await;
            let _ = this.update_in(cx, |panel, window, cx| panel.added(number, &source, here.is_some(), answer, window, cx));
        })
        .detach();
    }

    /// The form that `number` was sent from, while it is still there.
    fn sent_from(&mut self, number: usize) -> Option<&mut Form> {
        match &mut self.view {
            View::Adding(form) if form.sent == Some(number) => Some(form),
            _ => None,
        }
    }

    /// `known`: its marketplace was here before.
    fn added(&mut self, number: usize, source: &str, known: bool, answer: Answer, window: &mut Window, cx: &mut Context<Self>) {
        match answer {
            Some(Ok(answer)) => {
                self.adding.answered(number);
                // Who left the form meanwhile finds the plugin or the marketplace in the list.
                if self.sent_from(number).is_some() {
                    let here = at_hand(&self.focus, window, cx);
                    self.show_added(&answer, known, window, cx);
                    self.refocus = here;
                }
                cx.notify();
            }
            Some(Err(error)) => {
                self.not_added(number, source, told_of(&error_text(&error), source, cx), cx);
            }
            None => {
                self.adding.answered(number);
                if let Some(form) = self.sent_from(number) {
                    form.sent = None;
                }
                cx.notify();
            }
        }
    }

    /// What was added comes on the screen: a plugin, or a marketplace to choose from.
    fn show_added(&mut self, answer: &Value, known: bool, window: &mut Window, cx: &mut Context<Self>) {
        let marketplace = answer["marketplace"]["id"].as_str().unwrap_or_default();
        match answer["action"].as_str() {
            Some("selectPlugin") => {
                self.open_marketplace(marketplace, true, window, cx);
                self.done = (!known).then(|| t(cx, "The marketplace was added. Now install the plugins that you want."));
            }
            Some("noInstallablePlugins") => {
                self.open_marketplace(marketplace, false, window, cx);
                self.lists.update(cx, |lists, cx| lists.fail(t(cx, "The marketplace was added, but Coy cannot install any of its plugins."), None, cx));
            }
            action => {
                self.turn(View::Opened(answer["plugin"]["id"].as_str().unwrap_or_default().to_owned()), cx);
                if action == Some("installed") && !known {
                    let named = [("name", Arg::Str(marketplace))];
                    self.done = Some(t_with(cx, "The plugin was installed. Its marketplace {{name}} was added too.", &named));
                }
            }
        }
    }

    fn not_added(&mut self, number: usize, source: &str, detail: SharedString, cx: &mut Context<Self>) {
        self.adding.answered(number);
        let summary = t(cx, "Couldn't add the plugin.");
        match self.sent_from(number) {
            Some(form) => (form.sent, form.problem) = (None, Some((summary, Some(detail)))),
            None => self.lists.update(cx, |lists, cx| lists.fail(summary, Some(format!("{source}\n{detail}").into()), cx)),
        }
        cx.notify();
    }

    fn switch(&mut self, id: &str, on: bool, cx: &mut Context<Self>) {
        self.done = None;
        self.lists.update(cx, |lists, cx| lists.switch(id, on, "plugins/setPluginEnabled", json!({ "plugin": id, "enabled": on }), cx));
    }

    /// Fetches the newest version of the plugin `id`, or reads one in the person's own folder anew.
    fn update(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some((title, address)) = self.plugin(id, cx).map(|plugin| (plugin.title, plugin.address)) else { return };
        // Above a list of rows it stays: they would move away under the pointer.
        if matches!(self.view, View::Opened(_)) {
            self.done = None;
        }
        let key = update_key(id);
        self.failed.remove(&key);
        let asked = self.lists.update(cx, |lists, cx| lists.queue(&key, None, "plugins/updatePlugin", json!({ "plugin": id }), cx));
        let id = id.to_owned();
        cx.spawn(async move |this, cx| {
            let answer = asked.await;
            let _ = this.update(cx, |panel, cx| {
                match answer {
                    Some(Ok(_)) if matches!(&panel.view, View::Opened(open) if *open == id) => {
                        panel.done = Some(t_with(cx, "{{name}} plugin updated.", &[("name", Arg::Str(&title))]));
                    }
                    Some(Err(error)) => {
                        let summary = t_with(cx, "Couldn't update {{name}}.", &[("name", Arg::Str(&title))]);
                        panel.failed.insert(key, format!("{summary} {}", told_of(&error_text(&error), &address, cx)).into());
                    }
                    _ => {}
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Whether the core has something to do for the plugin `id`: one thing after the other.
    fn busy(&self, id: &str, cx: &App) -> bool {
        let lists = self.lists.read(cx);
        lists.changing(id) || lists.changing(&update_key(id))
    }

    fn update_all(&mut self, ids: &[String], cx: &mut Context<Self>) {
        for id in ids {
            if !self.busy(id, cx) {
                self.update(id, cx);
            }
        }
    }

    /// The person knows what the last update brought.
    fn acknowledge(&mut self, id: &str, cx: &mut Context<Self>) {
        self.done = None;
        let asked = self.lists.update(cx, |lists, cx| lists.queue(&added_key(id), None, "plugins/acknowledgePluginUpdate", json!({ "plugin": id }), cx));
        self.tell_failure(asked, "The setting could not be saved.", cx);
    }

    /// Tells above the list when `asked` fails.
    fn tell_failure(&self, asked: Task<Answer>, summary: &'static str, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            if let Some(Err(error)) = asked.await {
                let _ = this.update(cx, |panel, cx| {
                    let why = told(&error_text(&error), cx);
                    panel.lists.update(cx, |lists, cx| lists.fail(t(cx, summary), Some(why), cx));
                });
            }
        })
        .detach();
    }

    fn remove(&mut self, plugin: &Plugin, window: &mut Window, cx: &mut Context<Self>) {
        let named = [("name", Arg::Str(plugin.title.as_str()))];
        let question = Question {
            title: t(cx, "Remove plugin?"),
            about: match plugin.local {
                true => t_with(cx, "Coy will no longer use {{name}}. Its folder stays on this computer.", &named),
                false => t_with(cx, "{{name}} will be removed.", &named),
            },
            confirm: t(cx, "Remove"),
            look: ButtonVariant::Danger,
        };
        let (panel, plugin) = (cx.entity().downgrade(), plugin.clone());
        ask(question, window, cx, move |_, cx| {
            let _ = panel.update(cx, |panel, cx| panel.removed(&plugin, cx));
        });
    }

    fn removed(&mut self, plugin: &Plugin, cx: &mut Context<Self>) {
        let asked = self.lists.update(cx, |lists, cx| lists.change(&plugin.id, None, "plugins/removePlugin", json!({ "plugin": plugin.id }), cx));
        let title = plugin.title.clone();
        cx.spawn(async move |this, cx| {
            let answer = asked.await;
            let _ = this.update(cx, |panel, cx| {
                if let Some(Err(error)) = answer {
                    let summary = t_with(cx, "Couldn't remove {{name}}.", &[("name", Arg::Str(&title))]);
                    let why = told(&error_text(&error), cx);
                    panel.lists.update(cx, |lists, cx| lists.fail(summary, Some(why), cx));
                }
            });
        })
        .detach();
    }

    // ── what is drawn ──

    fn add_button(&self, app: &AppTheme, cx: &mut Context<Self>) -> Stateful<Div> {
        let connected = self.lists.read(cx).core().is_some();
        button("add-plugin", t(cx, "Add plugin"), Look::Primary, connected, app)
            .when(connected, |button| button.on_click(cx.listener(|this, _, window, cx| this.open_form(window, cx))))
    }

    fn list(&self, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let lists = self.lists.read(cx);
        let Some(plugins) = lists.plugins.clone() else {
            let waiting = if lists.core().is_some() { "Loading plugins…" } else { "Not connected" };
            return widgets::card(vec![div().py(px(20.)).child(widgets::muted(t(cx, waiting), app)).into_any_element()], app).into_any_element();
        };
        let none = plugins.is_empty() && lists.marketplaces.as_ref().is_some_and(|known| known.all.is_empty());
        let running = self.adding.running.iter().map(|(_, source)| {
            let words = h_flex().w_full().min_w_0().gap(px(8.)).child(div().flex_none().child(t(cx, "Installing…")));
            words.text_size(app.font_meta).text_color(app.text_muted).child(div().min_w_0().truncate().child(source.clone()))
        });
        let running: Vec<_> = running.collect();
        let claude = self.claude_line(app, cx);
        if none {
            return v_flex().w_full().gap(px(16.)).children(running).child(self.first(claude, app, cx)).into_any_element();
        }
        let about = t(cx, "A plugin is a folder that brings skills, MCP servers and hooks together.");
        let members = self.members(cx);
        let mut rows: Vec<_> = plugins.iter().enumerate().map(|(at, plugin)| self.row(plugin, members.as_ref(), at + 1 == plugins.len(), app, cx)).collect();
        if rows.is_empty() {
            rows.push(div().py(px(20.)).child(widgets::muted(t(cx, "No plugins."), app)).into_any_element());
        }
        let allot = plugins.iter().any(Plugin::is_offered).then(|| self.allot_button(app, cx));
        let buttons = h_flex().flex_none().gap(px(8.)).children(allot).child(self.add_button(app, cx));
        // In a narrow window the buttons go below the words.
        let about = widgets::muted(about, app).flex_1().min_w(px(200.));
        let top = h_flex().w_full().flex_wrap().gap_x(px(24.)).gap_y(px(8.)).child(about).child(buttons);
        let updates = self.updates(&plugins, app, cx);
        let installed = v_flex().w_full().gap(px(16.)).child(top).children(running).children(claude).children(updates).child(widgets::card(rows, app));
        v_flex().w_full().gap(px(32.)).child(installed).children(self.marketplaces(app, cx)).into_any_element()
    }

    /// What a person sees who has no plugin yet.
    fn first(&self, claude: Option<Div>, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let about = "A plugin gives Coy more to work with: skills, tools, and steps that run by themselves. Add one by its address, or add a marketplace, \
            which is a list of plugins to choose from.";
        let words = v_flex().gap(px(4.)).child(title(t(cx, "No plugins yet"), app)).child(widgets::muted(t(cx, about), app));
        let start = v_flex().w_full().py(px(20.)).gap(px(14.)).child(words).child(h_flex().child(self.add_button(app, cx)));
        let rows = [Some(start), claude.map(|claude| v_flex().w_full().py(px(12.)).border_t_1().border_color(app.border_muted).child(claude))];
        widgets::card(rows.into_iter().flatten().map(IntoElement::into_any_element).collect(), app)
    }

    /// How many plugins have a newer version, and the button for all of them.
    fn updates(&self, plugins: &[Plugin], app: &AppTheme, cx: &mut Context<Self>) -> Option<Div> {
        let ids: Vec<String> = plugins.iter().filter(|plugin| self.outdated(plugin, cx)).map(|plugin| plugin.id.clone()).collect();
        if ids.is_empty() {
            return None;
        }
        let lists = self.lists.read(cx);
        let ready = lists.core().is_some() && ids.iter().any(|id| !self.busy(id, cx));
        let runs = ids.iter().any(|id| lists.changing(&update_key(id)));
        let words = t_with(cx, "{{count}} updates available", &[("count", Arg::Int(ids.len() as i64))]);
        let all = button("update-all", t(cx, if runs && !ready { "Updating…" } else { "Update all" }), Look::Plain, ready, app)
            .when(ready, |button| button.on_click(cx.listener(move |this, _, _, cx| this.update_all(&ids, cx))));
        Some(h_flex().w_full().gap(px(12.)).child(title(words, app).flex_1().min_w_0()).child(all))
    }

    /// What an update brought that runs by itself. It stays until the person has answered.
    fn added_notice(&self, plugin: &Plugin, app: &AppTheme, cx: &mut Context<Self>) -> Option<Div> {
        if plugin.added.is_empty() {
            return None;
        }
        let lists = self.lists.read(cx);
        let ready = lists.core().is_some() && !lists.changing(&added_key(&plugin.id));
        let on = lists.on(&plugin.id, plugin.enabled);
        let (known, off) = (plugin.id.clone(), plugin.id.clone());
        let know = button(SharedString::from(format!("know-{known}")), t(cx, "OK"), Look::Plain, ready, app)
            .when(ready, |button| button.on_click(cx.listener(move |this, _, _, cx| this.acknowledge(&known, cx))));
        let turn_off = on.then(|| {
            let ready = lists.core().is_some() && !self.busy(&plugin.id, cx);
            button(SharedString::from(format!("turn-off-{off}")), t(cx, "Turn off"), Look::Plain, ready, app)
                .when(ready, |button| button.on_click(cx.listener(move |this, _, _, cx| this.switch(&off, false, cx))))
        });
        let words = widgets::muted(added(&plugin.added, cx), app).text_color(app.warning);
        let buttons = h_flex().gap(px(8.)).child(know).children(turn_off);
        Some(widgets::warning_plate(app).flex().flex_col().gap(px(8.)).child(words).child(buttons))
    }

    /// Why the plugin gets no updates, or why the last one failed.
    fn update_trouble(&self, plugin: &Plugin, cx: &App) -> Option<SharedString> {
        if let Some(failed) = self.failed.get(&update_key(&plugin.id)) {
            return Some(failed.clone());
        }
        if self.orphan(plugin, cx) {
            return Some(t(cx, NO_MARKETPLACE));
        }
        let why = told_of(plugin.update_error.as_ref()?, &plugin.address, cx);
        Some(t_with(cx, "The last update did not work. {{reason}}", &[("reason", Arg::Str(&why))]))
    }

    fn on_switch(&self, plugin: &Plugin, cx: &mut Context<Self>) -> Switch {
        let lists = self.lists.read(cx);
        let idle = lists.core().is_some() && !self.busy(&plugin.id, cx);
        let id = plugin.id.clone();
        Switch::new(SharedString::from(format!("plugin-on-{id}")))
            .checked(lists.on(&plugin.id, plugin.enabled))
            .accessibility_label(&plugin.title)
            .disabled(!idle || plugin.gone)
            .on_change(cx.listener(move |this, on: &bool, _, cx| this.switch(&id, *on, cx)))
    }

    /// Where the plugin is from and what it brings, in one line.
    fn brings(&self, plugin: &Plugin, skills: usize, cx: &App) -> String {
        let mut brings: Vec<SharedString> = plugin.marketplace.iter().map(|id| t_with(cx, "From {{name}}", &[("name", Arg::Str(id))])).collect();
        let skills = if plugin.enabled { skills as i64 } else { plugin.skill_files };
        for (count, key) in [(skills, "{{count}} skills"), (plugin.commands, "{{count}} commands"), (plugin.agents, "{{count}} agents")] {
            if count > 0 {
                brings.push(t_with(cx, key, &[("count", Arg::Int(count))]));
            }
        }
        if !plugin.servers.is_empty() {
            let names = plugin.servers.iter().map(|server| server.name.as_str()).collect::<Vec<_>>().join(", ");
            brings.push(t_with(cx, "MCP servers: {{names}}", &[("names", Arg::Str(&names))]));
        }
        if plugin.hooks {
            brings.push(t(cx, "Hooks"));
        }
        brings.join(" · ")
    }

    fn members(&self, cx: &App) -> Option<Members> {
        let section = self.lists.read(cx).core()?.section(SectionName::Agents, None);
        Members::read(section.as_ref(), &cx.global::<I18n>().0)
    }

    /// Whether Coy is choosing the agents of `plugin`, by itself or because the person has asked for it.
    fn is_asked(&self, plugin: &Plugin, cx: &App) -> bool {
        let lists = self.lists.read(cx);
        lists.changing(&ask_key(&plugin.id)) || plugin.allotment.asking && !lists.is_wished(&plugin.id)
    }

    /// Why Coy did not choose the agents of `plugin`, until it is tried again or the person chooses.
    fn not_allotted(&self, plugin: &Plugin, cx: &App) -> Option<SharedString> {
        let lists = self.lists.read(cx);
        if lists.is_wished(&plugin.id) || self.is_asked(plugin, cx) {
            return None;
        }
        let told = plugin.allotment.failed.as_ref().map(|why| failed_words(&plugin.allotment.who, reason(why), cx));
        self.failed.get(&ask_key(&plugin.id)).cloned().or(told)
    }

    /// Who has `plugin`, for its row in the list: behind the sign of an agent, or behind the mark of work while Coy chooses.
    fn who_mark(&self, plugin: &Plugin, members: &Members, app: &AppTheme, cx: &App) -> Div {
        let asked = self.is_asked(plugin, cx);
        let words = if asked { t(cx, ASKING) } else { short_words(plugin, self.lists.read(cx).who(plugin), members, cx) };
        h_flex().min_w_0().gap(px(6.)).child(sign(asked, app)).child(widgets::muted(words, app).min_w_0().truncate())
    }

    /// Who has `plugin`, and folded out the ticks to change that.
    fn who_row(&self, plugin: &Plugin, last: bool, app: &AppTheme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let members = self.members(cx).filter(|_| plugin.is_shared_out())?;
        let strings = cx.global::<I18n>().0;
        let lists = self.lists.read(cx);
        let (who, wished) = (lists.who(plugin).clone(), lists.is_wished(&plugin.id));
        let by = if wished { Some(By::Person) } else { plugin.allotment.by };
        // What the person hands to Coy is Coy's to decide until it has.
        let handed = lists.changing(&ask_key(&plugin.id));
        let (asked, failed) = (self.is_asked(plugin, cx), self.not_allotted(plugin, cx));
        let open = self.choosing && !handed;
        let words = if open { members.in_short(&who, plugin.brings_agents(), &strings) } else { members.in_words(&who, plugin.brings_agents(), &strings) };
        // Why it was not allotted says as well that everybody has it.
        let words = (open || failed.is_none() || who != Who::Everybody)
            .then(|| widgets::muted(words, app).text_color(app.text_soft).when(open, |words| words.truncate()));
        let asks = asked.then(|| h_flex().gap(px(6.)).child(sign(true, app)).child(widgets::muted(t(cx, ASKING), app)));
        let told = failed.clone().map(|failed| widgets::muted(failed, app).text_color(app.warning));
        // Above the ticks it is always one line: another one that comes or goes would move them from under the pointer.
        let now = [words, asks, told].into_iter().flatten().take(if open { 1 } else { 3 }).map(IntoElement::into_any_element).collect();
        let mut buttons = Vec::new();
        if plugin.enabled && !asked && (by != Some(By::Coy) || failed.is_some()) {
            let id = plugin.id.clone();
            let hand = button("let-coy-allot", t(cx, if failed.is_some() { "Try again" } else { "Allot automatically" }), Look::Plain, true, app);
            buttons.push(hand.on_click(cx.listener(move |this, _, _, cx| this.let_coy_choose(&id, cx))).into_any_element());
        }
        let change = change_button("change-agents", open, !handed, app, cx).when(!handed, |button| {
            button.on_click(cx.listener(move |this, _, _, cx| {
                this.choosing = !open;
                cx.notify();
            }))
        });
        buttons.push(change.into_any_element());
        let lines = open.then(|| self.who_lines(plugin, &who, &members, app, cx));
        let mut notes = Vec::new();
        // The person talks with the head, and what they type loads whoever has the plugin.
        if !who.has(HEAD) && plugin.skill_files + plugin.commands > 0 {
            notes.push(t(cx, "You can load its skills yourself with / in the message field."));
        }
        if plugin.brings_agents() {
            notes.push(t(cx, "The agents that come with the plugin always have it."));
        }
        let fold = Fold { title: t(cx, "Agents that have it"), beside: by.map(|by| t(cx, by.words())), now, buttons, lines, notes };
        Some(fold.draw(last, app, cx))
    }

    /// Everybody, then one by one. The first tick takes all of them, and takes them all away again.
    fn who_lines(&self, plugin: &Plugin, who: &Who, members: &Members, app: &AppTheme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let some = *who != Who::Everybody && members.of(&plugin.id).any(|member| who.has(&member.id));
        let all = Line {
            id: "has-all".into(),
            name: t(cx, "All agents"),
            beside: None,
            about: t(cx, "Also agents that you add later"),
            sign: None,
            on: *who == Who::Everybody,
            partly: some,
            enabled: true,
            within: false,
        };
        let id = plugin.id.clone();
        let all = all.draw(app, cx.listener(move |this, on: &bool, _, cx| this.give(&id, if *on { Who::Everybody } else { Who::These(Vec::new()) }, cx)));
        let ids: Rc<Vec<String>> = Rc::new(members.ids(&plugin.id).into_iter().map(str::to_owned).collect());
        let lines = members.of(&plugin.id).map(|member| {
            let line = Line {
                id: format!("has-{}", member.id).into(),
                name: SharedString::from(&member.name),
                beside: (!member.on).then(|| t(cx, "Off")),
                about: SharedString::from(&member.about),
                sign: None,
                on: who.has(&member.id),
                partly: false,
                enabled: true,
                within: true,
            };
            let (plugin, agent, ids) = (plugin.id.clone(), member.id.clone(), ids.clone());
            let change = cx.listener(move |this, on: &bool, _, cx| {
                let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
                let who = this.plugin(&plugin, cx).map(|it| this.lists.read(cx).who(&it).with(&agent, *on, &ids));
                if let Some(who) = who {
                    this.give(&plugin, who, cx);
                }
            });
            line.draw(app, change).into_any_element()
        });
        [all.into_any_element()].into_iter().chain(lines).collect()
    }

    /// The person leaves the choice for the plugin `id` to Coy, also where they had chosen themselves.
    fn let_coy_choose(&mut self, id: &str, cx: &mut Context<Self>) {
        let key = ask_key(id);
        self.failed.remove(&key);
        (self.done, self.choosing) = (None, false);
        let params = json!({ "plugins": [id], "apply": true, "anew": true });
        let asked = self.lists.update(cx, |lists, cx| lists.change(&key, None, "plugins/allotAgents", params, cx));
        let id = id.to_owned();
        cx.spawn(async move |this, cx| {
            let answer = asked.await;
            let _ = this.update(cx, |panel, cx| {
                let why = match answer {
                    // The answer of the model named nobody that there is.
                    Some(Ok(answer)) if answer["plugins"].as_array().into_iter().flatten().any(|row| row["undecided"] == true) => Some(NOBODY_FITS),
                    Some(Ok(_)) => return cx.notify(),
                    Some(Err(error)) => reason(&error_text(&error)),
                    None => return,
                };
                let Some(plugin) = panel.plugin(&id, cx) else { return };
                panel.failed.insert(key, failed_words(&plugin.allotment.who, why, cx));
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn give(&mut self, id: &str, who: Who, cx: &mut Context<Self>) {
        self.done = None;
        self.failed.remove(&ask_key(id));
        self.lists.update(cx, |lists, cx| {
            lists.clear_error(cx);
            lists.give(id, who, cx);
        });
    }

    fn row(&self, plugin: &Plugin, members: Option<&Members>, last: bool, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let on = self.lists.read(cx).on(&plugin.id, plugin.enabled) && !plugin.gone;
        let skills = self.skills(plugin, cx).0.len();
        let name = title(&plugin.title, app).min_w_0().truncate().when(!on, |name| name.text_color(app.text_muted));
        let version = Some(&plugin.version).filter(|version| !version.is_empty()).map(|version| widgets::muted(version, app).flex_none());
        let line_of = |words: String| widgets::muted(words, app).min_w_0().truncate();
        let about = (!plugin.description.is_empty()).then(|| line_of(plugin.description.clone()));
        let (brings, members) = (self.brings(plugin, skills, cx), members.filter(|_| on && plugin.is_offered()));
        let not_allotted = members.and_then(|_| self.not_allotted(plugin, cx)).map(|failed| widgets::muted(failed, app).text_color(app.warning));
        // Why it was not allotted says as well that everybody has it.
        let named = members.filter(|_| not_allotted.is_none() || plugin.allotment.who != Who::Everybody);
        let who = named.map(|members| self.who_mark(plugin, members, app, cx).flex_none().max_w(relative(0.7)));
        let brings = (!brings.is_empty()).then(|| line_of(brings));
        let facts = (brings.is_some() || who.is_some()).then(|| h_flex().w_full().min_w_0().gap(px(16.)).children(brings).children(who));
        let trouble = plugin.servers.iter().filter(|server| matches!(server.state, State::Failed | State::SignIn)).map(|server| {
            let (words, tone) = server.state.words();
            let ink = if tone == Tone::Danger { app.danger } else { app.warning };
            widgets::muted(format!("{}: {}", server.name, t(cx, words)), app).text_color(ink)
        });
        let trouble: Vec<_> = trouble.collect();
        let (outdated, phase) = (self.outdated(plugin, cx), self.lists.read(cx).phase(&update_key(&plugin.id)));
        let news = outdated.then(|| widgets::pill(t(cx, "Update available"), Tone::Neutral, app));
        let failed = self.failed.get(&update_key(&plugin.id)).map(|failed| widgets::muted(failed.clone(), app).text_color(app.danger));
        let id = plugin.id.clone();
        let opens = opener(SharedString::from(format!("plugin-{id}")), app)
            .child(h_flex().w_full().min_w_0().gap(px(8.)).child(name).children(version).children(news))
            .children(about)
            .children(facts)
            .children(not_allotted)
            .children(plugin.problems(skills, cx).into_iter().map(|problem| widgets::muted(problem, app).text_color(app.warning)))
            .children(trouble)
            .children(failed)
            .on_click(cx.listener(move |this, _, _, cx| this.open_plugin(&id, cx)));
        let update = outdated.then(|| {
            let (id, ready) = (plugin.id.clone(), !self.busy(&plugin.id, cx) && self.lists.read(cx).core().is_some());
            button(SharedString::from(format!("update-{id}")), t(cx, updating(phase, "Update")), Look::Plain, ready, app)
                .when(ready, |button| button.on_click(cx.listener(move |this, _, _, cx| this.update(&id, cx))))
        });
        let controls = h_flex().gap(px(12.)).children(update).child(self.on_switch(plugin, cx));
        v_flex()
            .w_full()
            .when(!last, |row| row.border_b_1().border_color(app.border_muted))
            .child(line(opens, Some(controls.into_any_element()), true, app))
            .children(self.added_notice(plugin, app, cx).map(|notice| div().w_full().pb(px(12.)).child(notice)))
            .into_any_element()
    }

    fn opened(&self, plugin: &Plugin, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let lists = self.lists.read(cx);
        let idle = lists.core().is_some() && !self.busy(&plugin.id, cx);
        let (skills, commands) = self.skills(plugin, cx);
        let (renew, remove) = (plugin.id.clone(), plugin.clone());
        // One in the person's own folder has no newer version to fetch: the core reads the folder anew.
        let label = updating(lists.phase(&update_key(&plugin.id)), if plugin.local { "Reload" } else { "Update" });
        let update = (!plugin.gone && !self.orphan(plugin, cx)).then(|| {
            button("update-plugin", t(cx, label), Look::Plain, idle, app)
                .when(idle, |button| button.on_click(cx.listener(move |this, _, _, cx| this.update(&renew, cx))))
        });
        let news = self.outdated(plugin, cx).then(|| widgets::pill(t(cx, "Update available"), Tone::Neutral, app));
        let remove = button("remove-plugin", t(cx, "Remove"), Look::Danger, idle, app)
            .when(idle, |button| button.on_click(cx.listener(move |this, _, window, cx| this.remove(&remove, window, cx))));
        let top = h_flex()
            .w_full()
            .gap(px(8.))
            .child(back_button(cx.listener(|this, _, _, cx| this.back(cx)), app, cx))
            .child(h_flex().flex_1().min_w_0().gap(px(8.)).child(head(&plugin.title, app)).children(news))
            .children(update)
            .child(remove)
            .child(self.on_switch(plugin, cx));
        let problems = plugin.problems(skills.len(), cx).into_iter().chain(self.update_trouble(plugin, cx));
        let problems: Vec<_> = problems.map(|problem| widgets::warning_notice(problem, app)).collect();
        let mut page = v_flex().w_full().gap(px(16.)).child(top).children(self.added_notice(plugin, app, cx)).children(problems);
        if plugin.gone {
            return page.into_any_element();
        }
        // One from a Git address has a switch of its own. The others go with their marketplace.
        let alone = !plugin.local && plugin.marketplace.is_none();
        let who = self.who_row(plugin, !alone, app, cx);
        let facts = self.facts(plugin, app, cx).when(alone || who.is_some(), |facts| facts.border_b_1().border_color(app.border_muted));
        let by_itself = alone.then(|| {
            let key = format!("updates of plugin {}", plugin.id);
            let lists = self.lists.read(cx);
            let (id, label) = (plugin.id.clone(), t(cx, "Update automatically"));
            let switch = Switch::new("plugin-updates")
                .checked(lists.on(&key, plugin.auto_update))
                .accessibility_label(&label)
                .disabled(lists.core().is_none() || lists.changing(&key))
                .on_change(cx.listener(move |this, on: &bool, _, cx| this.auto_update(&key, json!({ "plugin": id, "enabled": on }), *on, cx)));
            widgets::setting(label, Some(t(cx, "Once a day, while no task runs.")), switch, true, app)
        });
        page = page.child(widgets::card([facts.into_any_element()].into_iter().chain(who).chain(by_itself).collect(), app));
        let named = |skills: Vec<Skill>| skills.into_iter().map(|skill| (SharedString::from(&skill.name), skill.about(cx))).collect::<Vec<_>>();
        for (heading, brought) in [("Skills", named(skills)), ("Commands", named(commands)), ("Agents", self.agents(plugin, cx))] {
            if brought.is_empty() {
                continue;
            }
            let last = brought.len() - 1;
            let rows = brought.into_iter().enumerate().map(|(at, (name, about))| {
                let words = v_flex().min_w_0().flex_1().gap(px(4.)).child(title(name, app).truncate());
                let about = (!about.is_empty()).then(|| widgets::muted(about, app).line_clamp(3).text_ellipsis());
                line(words.py(px(6.)).children(about), None, at == last, app).into_any_element()
            });
            page = page.child(widgets::group(t(cx, heading), None, rows.collect(), app).gap(px(10.)));
        }
        if !plugin.servers.is_empty() {
            page = page.child(widgets::group(t(cx, "MCP servers"), None, self.servers(plugin, app, cx), app).gap(px(10.)));
        }
        if plugin.hooks {
            let words = t(cx, "Its hooks run programs on this computer when something happens in a session, such as before a tool runs.");
            let row = div().w_full().py(px(12.)).child(widgets::muted(words, app)).into_any_element();
            page = page.child(widgets::group(t(cx, "Hooks"), None, vec![row], app).gap(px(10.)));
        }
        page.into_any_element()
    }

    fn servers(&self, plugin: &Plugin, app: &AppTheme, cx: &App) -> Vec<AnyElement> {
        let mut rows: Vec<AnyElement> = Vec::new();
        for (at, server) in plugin.servers.iter().enumerate() {
            let (words, tone) = server.state.words();
            let error = server.error.as_ref().filter(|_| server.state == State::Failed);
            let hint = (server.state == State::SignIn).then(|| widgets::muted(t(cx, "Sign in on the MCP page."), app));
            let words = v_flex()
                .min_w_0()
                .flex_1()
                .py(px(6.))
                .gap(px(4.))
                .child(h_flex().w_full().min_w_0().gap(px(8.)).child(title(&server.name, app).min_w_0().truncate()).child(widgets::pill(
                    t(cx, words),
                    tone,
                    app,
                )))
                .children(hint)
                .children(error.map(|error| reason_lines(error, app, cx).w_full().text_size(app.font_meta).line_height(app.line_meta)));
            rows.push(line(words, None, at + 1 == plugin.servers.len() && plugin.enabled, app).into_any_element());
        }
        if !plugin.enabled {
            let hint = widgets::muted(t(cx, "Turn the plugin on to connect its MCP servers."), app);
            rows.push(div().w_full().py(px(12.)).child(hint).into_any_element());
        }
        rows
    }

    fn facts(&self, plugin: &Plugin, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let mut facts = Vec::new();
        let mut add = |name: &str, value: &str| {
            if !value.is_empty() {
                facts.push(fact(t(cx, name), SharedString::from(value.to_owned()), app));
            }
        };
        add("Description", &plugin.description);
        add("Version", &plugin.version);
        add("Author", &plugin.author);
        add("License", &plugin.license);
        let updated = chrono::DateTime::parse_from_rfc3339(&plugin.updated).ok();
        add("Updated", &updated.and_then(|at| local_time(&cx.global::<I18n>().0, at.timestamp_millis())).map(|at| at.full).unwrap_or_default());
        add("Source", &plugin.address);
        if !plugin.projects.is_empty() {
            add("Applies to", &plugin.projects.join(", "));
        }
        if let Some(marketplace) = &plugin.marketplace {
            let id = marketplace.clone();
            let link = div().id("marketplace").max_w_full().truncate().child(id.clone()).when(!self.orphan(plugin, cx), |link| {
                let link = link.cursor_pointer().text_color(app.accent_ink).tab_index(0).focus_visible(|link| link.underline());
                link.hover(|link| link.underline()).on_click(cx.listener(move |this, _, window, cx| this.open_marketplace(&id, false, window, cx)))
            });
            facts.push(fact(t(cx, "Marketplace"), h_flex().child(link), app));
        }
        // The plugin writes it: only a page of the web is opened.
        if ["https://", "http://"].iter().any(|scheme| plugin.homepage.starts_with(scheme)) {
            let page = plugin.homepage.clone();
            let link = div().id("homepage").max_w_full().truncate().cursor_pointer().text_color(app.accent_ink).child(page.clone());
            let link = link.tab_index(0).focus_visible(|link| link.underline()).hover(|link| link.underline());
            facts.push(fact(t(cx, "Homepage"), h_flex().child(link.on_click(move |_, _, cx| cx.open_url(&page))), app));
        }
        facts.push(fact(t(cx, "Folder"), folder_link("plugin-folder", &plugin.root, plugin.root.clone(), app, cx), app));
        v_flex().w_full().py(px(16.)).gap(px(10.)).children(facts)
    }

    fn form(&self, form: &Form, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let waits = form.sent.is_some();
        let ready = self.lists.read(cx).core().is_some() && !waits && !form.source.read(cx).value().trim().is_empty();
        let top = h_flex()
            .w_full()
            .gap(px(8.))
            .child(head(t(cx, "Add plugin"), app).flex_1())
            .child(
                button("cancel-plugin", t(cx, if waits { "Close" } else { "Cancel" }), Look::Plain, true, app)
                    .on_click(cx.listener(|this, _, _, cx| this.turn(View::List, cx))),
            )
            .child(
                button("install-plugin", t(cx, if waits { "Installing…" } else { "Install" }), Look::Primary, ready, app)
                    .when(ready, |button| button.on_click(cx.listener(|this, _, window, cx| this.add(window, cx)))),
            );
        let browse = button("browse-plugin", t(cx, "Browse…"), Look::Plain, !waits, app)
            .when(!waits, |button| button.on_click(cx.listener(|this, _, window, cx| this.pick_folder(window, cx))));
        let field = h_flex().w_full().gap(px(8.)).child(widgets::field(&form.source, app).flex_1().min_w_0()).child(browse);
        let examples = EXAMPLES.map(|(example, meaning)| {
            let example = div().w(px(220.)).flex_none().text_size(app.font_code).text_color(app.text_soft).code_font(cx).child(example);
            // In a narrow window the meaning goes below its example.
            h_flex().w_full().flex_wrap().gap_x(px(12.)).child(example).child(widgets::muted(t(cx, meaning), app).flex_1().min_w(px(180.)))
        });
        let examples = v_flex().w_full().gap(px(4.)).pb(px(4.)).children(examples);
        let about = t(cx, "The address of a plugin, or of a marketplace, which is a list of plugins. Coy finds out which of the two it is.");
        let source = section(t(cx, "Source"), vec![(about, app.text_muted)], true, app);
        let source = source.child(field).child(examples).child(widgets::warning_notice(t(cx, WARNING), app));
        let problem = form.problem.clone().map(|(summary, detail)| widgets::error_notice(summary, detail, app));
        v_flex().w_full().gap(px(16.)).child(top).children(problem).child(widgets::card(vec![source.into_any_element()], app)).into_any_element()
    }
}

/// The key under which a plugin waits for the core to forget what its update brought, apart from that of its switch.
fn added_key(id: &str) -> String {
    format!("added {id}")
}

/// The key under which a plugin is updated. While it is switched or removed, nothing is updated.
fn update_key(id: &str) -> String {
    format!("update {id}")
}

/// The key under which Coy is asked for the agents of a plugin, because the person wants it to choose them.
pub fn ask_key(id: &str) -> String {
    format!("ask for {id}")
}

/// The words on the button that updates a plugin.
fn updating(phase: Phase, idle: &'static str) -> &'static str {
    match phase {
        Phase::Idle => idle,
        Phase::Waiting => "Waiting…",
        Phase::Running => "Updating…",
    }
}

impl Render for PluginsPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        self.look_at_claude(cx);
        // The plugin or the marketplace that is open was removed.
        let lists = self.lists.read(cx);
        let gone = match &self.view {
            View::Opened(id) => lists.plugins.is_some() && self.plugin(id, cx).is_none(),
            View::Marketplace(open) => lists.marketplaces.is_some() && self.market(&open.id, cx).is_none(),
            // The core that was asked is not there any more.
            View::Allotting => self.allotting(cx).is_none(),
            _ => false,
        };
        if gone {
            // A word about it stays: it may be why the removal went wrong halfway.
            let (here, error) = (at_hand(&self.focus, window, cx), lists.error.clone());
            self.back(cx);
            self.refocus = here;
            self.lists.update(cx, |lists, _| lists.error = error);
        }
        self.place.drawn();
        self.within.drawn();
        if std::mem::take(&mut self.refocus) {
            let focus = match &self.view {
                View::Adding(form) => form.source.focus_handle(cx),
                View::Marketplace(open) if self.search_first => open.search.focus_handle(cx),
                View::Marketplace(open) => open.left_at().unwrap_or_else(|| self.focus.clone()),
                _ => self.focus.clone(),
            };
            window.defer(cx, move |window, cx| window.focus(&focus, cx));
        } else {
            // A question or a menu that has just come takes the keys before it is drawn: only what is lost for two frames is lost.
            let lost = self.keys_are_lost(window, cx);
            if lost && self.lost {
                let focus = self.focus.clone();
                window.defer(cx, move |window, cx| window.focus(&focus, cx));
            } else if lost {
                cx.on_next_frame(window, |_, _, cx| cx.notify());
            }
            self.lost = lost && !self.lost;
        }
        if let View::Marketplace(open) = &self.view
            && let Some(marketplace) = self.market(&open.id, cx)
        {
            let shown = self.catalogue(&marketplace, &app, window, cx);
            return self.page(shown, &app, cx);
        }
        let shown = match &self.view {
            View::Adding(form) => self.form(form, &app, cx),
            View::Claude => self.claude(&app, cx),
            View::Allotting => self.allot_view(&app, cx),
            View::Opened(id) => match self.plugin(id, cx) {
                Some(plugin) => self.opened(&plugin, &app, cx),
                None => self.list(&app, cx),
            },
            View::List | View::Marketplace(_) => self.list(&app, cx),
        };
        self.page(shown, &app, cx)
    }
}

impl PluginsPanel {
    /// `shown` below what went wrong and what was done.
    fn page(&self, shown: AnyElement, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let error = self.lists.read(cx).error.clone().map(|(summary, detail)| widgets::error_notice(summary, detail, app));
        let done = self.done.clone().map(|done| widgets::success_notice(done, app));
        let page = v_flex().w_full().gap(px(16.)).track_focus(&self.focus).on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
            if is_escape(event) && !matches!(this.view, View::List) {
                cx.stop_propagation();
                this.back(cx);
            }
        }));
        page.children(error).children(done).child(shown)
    }
}

#[cfg(test)]
mod tests {
    use coy_i18n::{Locale, Strings};
    use serde_json::{Value, json};

    use super::{Adding, EXAMPLES, Phase, Plugin, State, WARNING, is_path, updating};

    fn row() -> Value {
        json!({ "id": "team-tools-a6e8", "name": "team-tools", "title": "팀 도구 모음", "version": "1.4.2", "description": "이슈를 찾습니다.", "author": "Coy Team",
            "homepage": "https://example.com", "license": "MIT", "sourceUrl": "/p/team-tools", "sourceType": "local", "enabled": true, "root": "/p/team-tools",
            "updatedAt": "2026-12-23T01:34:40.860Z", "skillCount": 4, "hooks": true, "scope": null, "inheritedScope": null, "mcpErrors": [], "mcpServers": [
                { "name": "plugin-team-tools-issues", "key": "issues", "status": "connected", "error": null },
                { "name": "plugin-team-tools-db", "key": "db", "status": "failed", "error": "MCP error -32000: Connection closed" }] })
    }

    #[test]
    fn a_plugin_says_what_it_brings_and_what_is_wrong_with_it() {
        let plugin = Plugin::read(&row()).unwrap();
        assert_eq!((plugin.title.as_str(), plugin.version.as_str(), plugin.local, plugin.enabled), ("팀 도구 모음", "1.4.2", true, true));
        assert_eq!(plugin.address, "", "a folder is shown as one, and not as an address too");
        assert_eq!(
            plugin.servers.iter().map(|server| (server.name.as_str(), server.state)).collect::<Vec<_>>(),
            [("issues", State::Connected), ("db", State::Failed)]
        );
        assert!(!plugin.connecting() && !plugin.damaged);

        let mut broken = row();
        broken["version"] = Value::Null;
        broken["invalid"] = json!(true);
        broken["mcpErrors"] =
            json!([{ "source": "/p/x/.mcp.json", "key": "a", "message": "no command" }, { "source": "C:\\p\\plugin.json", "message": "invalid JSON" }]);
        let broken = Plugin::read(&broken).unwrap();
        assert_eq!((broken.version.as_str(), broken.damaged), ("", true));
        assert_eq!(broken.mcp_problems, [".mcp.json: a: no command", "plugin.json: invalid JSON"]);
    }

    #[test]
    fn a_plugin_whose_folder_is_gone_stays_in_the_list_to_be_removed() {
        let list = Plugin::list(&json!({ "plugins": [row()], "missing": [{ "id": "old-1a", "name": "old", "enabled": true }] }));
        assert_eq!(list.iter().map(|plugin| (plugin.title.as_str(), plugin.gone)).collect::<Vec<_>>(), [("팀 도구 모음", false), ("old", true)]);
        assert!(Plugin::list(&json!({})).is_empty());
    }

    #[test]
    fn a_plugin_from_a_marketplace_says_what_its_last_update_was_like() {
        assert_eq!(
            Plugin::read(&row()).map(|plugin| (plugin.marketplace, plugin.outdated, plugin.update_error, plugin.added, plugin.commands)),
            Some((None, false, None, vec![], 0)),
            "a core that does not count the commands"
        );
        let mut updated = row();
        updated.as_object_mut().unwrap().extend(
            json!({ "sourceType": "marketplace", "sourceUrl": "acme/tools", "marketplace": "tools", "updateAvailable": true, "updateError": "Git timed out",
                "added": ["hook:Stop", "mcp:search"], "autoUpdate": false, "commandCount": 3, "agentCount": 2 })
            .as_object()
            .unwrap()
            .clone(),
        );
        let updated = Plugin::read(&updated).unwrap();
        assert_eq!((updated.marketplace.as_deref(), updated.outdated, updated.local), (Some("tools"), true, false));
        assert_eq!(
            (updated.update_error.as_deref(), updated.added.as_slice()),
            (Some("Git timed out"), ["hook:Stop".to_owned(), "mcp:search".into()].as_slice())
        );
        assert_eq!((updated.commands, updated.agents), (3, 2));
    }

    #[test]
    fn only_a_plugin_with_skills_or_servers_is_given_to_some_agents() {
        let with = |more: Value| {
            let mut row = json!({ "id": "x", "title": "X", "enabled": true, "hooks": true, "skillCount": 0, "mcpServers": [] });
            row.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            Plugin::read(&row).unwrap()
        };
        assert!(!with(json!({})).is_offered(), "its hooks run for everybody");
        assert!(!with(json!({ "agentCount": 2 })).is_offered(), "its agents are there for whoever has work for them");
        assert!(with(json!({ "skillCount": 1 })).is_offered() && with(json!({ "commandCount": 1 })).is_offered());
        assert!(with(json!({ "mcpServers": [{ "name": "a", "status": "connected" }] })).is_offered());
        let off = with(json!({ "skillCount": 1, "enabled": false }));
        assert!(off.is_shared_out() && !off.is_offered(), "it can be given already, and nobody has it yet");
        assert!(!Plugin { gone: true, ..off }.is_shared_out());
    }

    #[test]
    fn a_folder_is_told_from_an_address() {
        for path in ["/no/such/folder", "~/plugins", "./here", r"C:\plugins\x", r"\\server\x"] {
            assert!(is_path(path), "{path}");
        }
        for address in ["https://x.example/a.git", "git@github.com:a/b.git", "ssh://git@x/a.git", "owner/name", ""] {
            assert!(!is_path(address), "{address}");
        }
    }

    #[test]
    fn two_plugins_that_are_added_at_once_end_each_by_its_own_answer() {
        let mut adding = Adding::default();
        let (a, b) = (adding.begin("a"), adding.begin("b"));
        assert_ne!(a, b);
        adding.answered(a);
        assert_eq!(adding.running, [(b, "b".to_owned())]);
        adding.answered(b);
        assert!(adding.running.is_empty());
        assert_ne!(adding.begin("a"), a, "the same source again is another request");
    }

    #[test]
    fn the_words_kept_in_tables_are_in_the_catalogs() {
        let ko = Strings::new(Locale::Ko);
        let examples = EXAMPLES.into_iter().map(|(_, meaning)| meaning);
        let phases = [Phase::Waiting, Phase::Running].map(|phase| updating(phase, "Update"));
        let facts = ["Description", "Version", "Author", "License", "Updated", "Source", "Applies to"];
        let others =
            [WARNING, "Loading plugins…", "Not connected", "Reload", "Update", "Updating…", "Close", "Cancel", "Installing…", "Install", "Allot automatically"];
        for text in examples.chain(phases).chain(facts).chain(others) {
            assert_ne!(ko.t(text), text);
        }
    }
}
