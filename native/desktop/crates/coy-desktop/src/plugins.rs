//! Settings, Plugins (PluginsPanel of extension-panels.tsx, plugin-info.tsx): folders that bring skills, MCP servers and hooks. The core
//! keeps the list of them, and copies one from a Git address to its own folder; one in a folder of the person's own stays there.
//! What a plugin brings may run programs, which the page says where one is added.

use std::path::PathBuf;

use coy_i18n::Arg;
use gpui_kit::component::button::ButtonVariant;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::{Value, json};

use crate::account::error_text;
use crate::confirm::{Question, ask};
use crate::extensions::{self, Answer, Extensions, Words, at_hand, button, fact, folder_name, head, is_escape, line, opener, section, text, title};
use crate::mcp::{State, reason_lines};
use crate::provider_model::Tone;
use crate::settings::Place;
use crate::skills::{Skill, Source, back_button, folder_link};
use crate::strings::{I18n, local_time, t, t_with};
use crate::theme::AppTheme;
use crate::widgets::{self, Look};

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
    author: String,
    homepage: String,
    license: String,
    /// The Git address it came from.
    address: String,
    root: PathBuf,
    updated: String,
    /// The SKILL.md files in it, whether they hold a skill or not.
    skill_files: i64,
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
            author: text(row, "author"),
            homepage: text(row, "homepage"),
            license: text(row, "license"),
            address: if local { String::new() } else { text(row, "sourceUrl") },
            root: text(row, "root").into(),
            updated: text(row, "updatedAt"),
            skill_files: row["skillCount"].as_i64().unwrap_or_default(),
            hooks: row["hooks"] == true,
            servers: row["mcpServers"].as_array().into_iter().flatten().map(server).collect(),
            damaged: row["invalid"] == true,
            mcp_problems: row["mcpErrors"].as_array().into_iter().flatten().map(problem).collect(),
            searched: texts("searchedSkillRoots"),
            projects: extensions::projects(row),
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
        if !self.searched.is_empty() && self.mcp_problems.is_empty() {
            problems.push(t_with(cx, "No skills or MCP server found. Searched: {{paths}}", &[("paths", Arg::Str(&self.searched.join(", ")))]));
        }
        problems
    }
}

/// What is told when the core does not take a source: a catalog key where Coy has words, else the core's text.
#[derive(Debug, PartialEq)]
enum Refusal {
    Words(&'static str),
    NoGit,
    Text(String),
}

impl Refusal {
    fn words(self, cx: &App) -> SharedString {
        match self {
            Refusal::Words(key) => t(cx, key),
            Refusal::NoGit => t_with(cx, "{{name}} was not found. Install it, then check again.", &[("name", Arg::Str("Git"))]),
            Refusal::Text(text) => text.into(),
        }
    }
}

fn refusal(message: &str) -> Refusal {
    match message {
        _ if message.starts_with("plugin source must be") || message == "plugin Git URL is invalid" => Refusal::Words(SOURCES),
        _ if message.starts_with("plugin Git URLs must use") => Refusal::Words("The address must begin with https:// or ssh://."),
        _ if message.starts_with("plugin Git URLs must not contain") => Refusal::Words("The address must not hold a user name or password."),
        _ if message.contains("program not found") => Refusal::NoGit,
        _ if message.contains("timed out after") => Refusal::Words("The server did not respond in time."),
        // Git says first where it copies to, in the system's language: a folder with that in its name, which is gone by now.
        _ => {
            let said: Vec<&str> = message.lines().map(str::trim).filter(|line| !line.is_empty() && !line.contains(".tmp-")).collect();
            Refusal::Text(said.iter().map(|line| line.strip_prefix("fatal: ").unwrap_or(line)).collect::<Vec<_>>().join("\n"))
        }
    }
}

/// Whether a source was meant as a folder: written from the root, the home folder or here, on Windows from a drive.
fn is_path(source: &str) -> bool {
    source.starts_with(['/', '~', '.', '\\']) || source.as_bytes().get(1) == Some(&b':')
}

const SOURCES: &str = "Enter a Git address that ends in .git, owner/name for GitHub, or a folder on this computer.";
const WARNING: &str = "The hooks and MCP servers of a plugin are programs. They run on this computer with your permissions, from the moment it is added. Add only plugins you trust.";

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
}

pub struct PluginsPanel {
    lists: Entity<Extensions>,
    place: Place,
    /// Has the keys while a plugin is open.
    focus: FocusHandle,
    /// It takes the keys once the view that has come is drawn.
    refocus: bool,
    view: View,
    adding: Adding,
    /// The plugins that are being updated, by their ids.
    updating: Vec<String>,
    /// What was done, until something else is.
    done: Option<SharedString>,
    _subscription: Subscription,
}

impl PluginsPanel {
    pub fn new(lists: Entity<Extensions>, place: Place, cx: &mut Context<Self>) -> Self {
        PluginsPanel {
            _subscription: cx.observe(&lists, |_, _, cx| cx.notify()),
            lists,
            place,
            focus: cx.focus_handle(),
            refocus: false,
            view: View::List,
            adding: Adding::default(),
            updating: Vec::new(),
            done: None,
        }
    }

    fn plugin(&self, id: &str, cx: &App) -> Option<Plugin> {
        self.lists.read(cx).plugins.as_ref()?.iter().find(|plugin| plugin.id == id).cloned()
    }

    /// The skills of `plugin` that the core has read.
    fn skills(&self, plugin: &Plugin, cx: &App) -> Vec<Skill> {
        let from = Source::Plugin(plugin.id.clone());
        self.lists.read(cx).skills.iter().flatten().filter(|skill| skill.source == from).cloned().collect()
    }

    // ── from one view to another ──

    /// The panel comes on the screen: what is open has the keys. The list leaves them to the page, whose first control is above it.
    pub fn shown(&mut self, cx: &mut Context<Self>) {
        self.refocus = !matches!(self.view, View::List);
        cx.notify();
    }

    /// The view changes to `view`, and takes the keys.
    fn turn(&mut self, view: View, cx: &mut Context<Self>) {
        match (&self.view, &view) {
            (View::List, View::List) => {}
            (_, View::List) => self.place.close(),
            (View::List, _) => self.place.open(),
            _ => self.place.go_on(),
        }
        (self.view, self.done, self.refocus) = (view, None, true);
        self.lists.update(cx, |lists, cx| lists.clear_error(cx));
        cx.notify();
    }

    fn open_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let source = cx.new(|cx| InputState::new(window, cx).placeholder("https://github.com/owner/plugin.git"));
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
        let connected = self.lists.read(cx).core().is_some();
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
            let (key, params) = (format!("add {number}"), json!({ "source": source }));
            let asked = this.update(cx, |panel, cx| panel.lists.update(cx, |lists, cx| lists.change(&key, None, "plugins/addPlugin", params, cx)));
            let Ok(asked) = asked else { return };
            let answer = asked.await;
            let _ = this.update_in(cx, |panel, window, cx| panel.added(number, &source, answer, window, cx));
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

    fn added(&mut self, number: usize, source: &str, answer: Answer, window: &mut Window, cx: &mut Context<Self>) {
        match answer {
            Some(Ok(answer)) => {
                self.adding.answered(number);
                // Who left the form meanwhile finds the plugin in the list.
                if self.sent_from(number).is_some() {
                    let here = at_hand(&self.focus, window, cx);
                    self.turn(View::Opened(answer["plugin"]["id"].as_str().unwrap_or_default().to_owned()), cx);
                    self.refocus = here;
                }
                cx.notify();
            }
            Some(Err(error)) => {
                let detail = match refusal(&error_text(&error)) {
                    // The help over the field says already what may stand in it.
                    Refusal::Words(SOURCES) if is_path(source) => format!("{}: {source}", t(cx, "Not found")).into(),
                    refusal => refusal.words(cx),
                };
                self.not_added(number, source, detail, cx);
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

    fn update(&mut self, plugin: &Plugin, cx: &mut Context<Self>) {
        self.done = None;
        let asked = self.lists.update(cx, |lists, cx| lists.change(&plugin.id, None, "plugins/updatePlugin", json!({ "plugin": plugin.id }), cx));
        let (id, title) = (plugin.id.clone(), plugin.title.clone());
        self.updating.push(id.clone());
        cx.spawn(async move |this, cx| {
            let answer = asked.await;
            let _ = this.update(cx, |panel, cx| {
                panel.updating.retain(|updating| *updating != id);
                match answer {
                    Some(Ok(_)) if matches!(&panel.view, View::Opened(open) if *open == id) => {
                        panel.done = Some(t_with(cx, "{{name}} plugin updated.", &[("name", Arg::Str(&title))]));
                    }
                    Some(Err(error)) => {
                        let summary = t_with(cx, "Couldn't update {{name}}.", &[("name", Arg::Str(&title))]);
                        let detail = refusal(&error_text(&error)).words(cx);
                        panel.lists.update(cx, |lists, cx| lists.fail(summary, Some(detail), cx));
                    }
                    _ => {}
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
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
                    panel.lists.update(cx, |lists, cx| lists.fail(summary, Some(error_text(&error).into()), cx));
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
        let about = t(cx, "A plugin is a folder that brings skills, MCP servers and hooks together.");
        let running = self.adding.running.iter().map(|(_, source)| {
            let words = h_flex().w_full().min_w_0().gap(px(8.)).child(div().flex_none().child(t(cx, "Installing…")));
            words.text_size(app.font_meta).text_color(app.text_muted).child(div().min_w_0().truncate().child(source.clone()))
        });
        let running: Vec<_> = running.collect();
        let mut rows: Vec<_> = plugins.iter().enumerate().map(|(at, plugin)| self.row(plugin, at + 1 == plugins.len(), app, cx)).collect();
        if rows.is_empty() {
            rows.push(div().py(px(20.)).child(widgets::muted(t(cx, "No plugins."), app)).into_any_element());
        }
        let top = h_flex().w_full().gap(px(24.)).child(widgets::muted(about, app).flex_1().min_w_0()).child(self.add_button(app, cx));
        v_flex().w_full().gap(px(16.)).child(top).children(running).child(widgets::card(rows, app)).into_any_element()
    }

    fn on_switch(&self, plugin: &Plugin, cx: &mut Context<Self>) -> Switch {
        let lists = self.lists.read(cx);
        let idle = lists.core().is_some() && !lists.changing(&plugin.id);
        let id = plugin.id.clone();
        Switch::new(SharedString::from(format!("plugin-on-{id}")))
            .checked(lists.on(&plugin.id, plugin.enabled))
            .accessibility_label(&plugin.title)
            .disabled(!idle || plugin.gone)
            .on_change(cx.listener(move |this, on: &bool, _, cx| this.switch(&id, *on, cx)))
    }

    /// What the plugin brings, in one line.
    fn brings(&self, plugin: &Plugin, skills: usize, cx: &App) -> String {
        let mut brings = Vec::new();
        let count = if plugin.enabled { skills as i64 } else { plugin.skill_files };
        if count > 0 {
            brings.push(t_with(cx, "{{count}} skills", &[("count", Arg::Int(count))]));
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

    fn row(&self, plugin: &Plugin, last: bool, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let on = self.lists.read(cx).on(&plugin.id, plugin.enabled) && !plugin.gone;
        let skills = self.skills(plugin, cx).len();
        let name = title(&plugin.title, app).min_w_0().truncate().when(!on, |name| name.text_color(app.text_muted));
        let version = Some(&plugin.version).filter(|version| !version.is_empty()).map(|version| widgets::muted(version, app).flex_none());
        let lines = [plugin.description.clone(), self.brings(plugin, skills, cx)];
        let trouble = plugin.servers.iter().filter(|server| matches!(server.state, State::Failed | State::SignIn)).map(|server| {
            let (words, tone) = server.state.words();
            let ink = if tone == Tone::Danger { app.danger } else { app.warning };
            widgets::muted(format!("{}: {}", server.name, t(cx, words)), app).text_color(ink)
        });
        let trouble: Vec<_> = trouble.collect();
        let id = plugin.id.clone();
        let opens = opener(SharedString::from(format!("plugin-{id}")), app)
            .child(h_flex().w_full().min_w_0().gap(px(8.)).child(name).children(version))
            .children(lines.into_iter().filter(|line| !line.is_empty()).map(|line| widgets::muted(line, app).truncate()))
            .children(plugin.problems(skills, cx).into_iter().map(|problem| widgets::muted(problem, app).text_color(app.warning)))
            .children(trouble)
            .on_click(cx.listener(move |this, _, _, cx| this.turn(View::Opened(id.clone()), cx)));
        line(opens, Some(self.on_switch(plugin, cx).into_any_element()), last, app).into_any_element()
    }

    fn opened(&self, plugin: &Plugin, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let lists = self.lists.read(cx);
        let idle = lists.core().is_some() && !lists.changing(&plugin.id);
        let skills = self.skills(plugin, cx);
        let (renew, remove) = (plugin.clone(), plugin.clone());
        // One in the person's own folder has no newer version to fetch: the core reads the folder anew.
        let label = match plugin.local {
            _ if self.updating.contains(&plugin.id) => "Updating…",
            true => "Reload",
            false => "Update",
        };
        let update = (!plugin.gone).then(|| {
            button("update-plugin", t(cx, label), Look::Plain, idle, app)
                .when(idle, |button| button.on_click(cx.listener(move |this, _, _, cx| this.update(&renew, cx))))
        });
        let remove = button("remove-plugin", t(cx, "Remove"), Look::Danger, idle, app)
            .when(idle, |button| button.on_click(cx.listener(move |this, _, window, cx| this.remove(&remove, window, cx))));
        let top = h_flex()
            .w_full()
            .gap(px(8.))
            .child(back_button(cx.listener(|this, _, _, cx| this.turn(View::List, cx)), app, cx))
            .child(head(&plugin.title, app).flex_1())
            .children(update)
            .child(remove)
            .child(self.on_switch(plugin, cx));
        let problems = plugin.problems(skills.len(), cx).into_iter().map(|problem| {
            div().w_full().px(px(10.)).py(px(8.)).rounded(app.radius_md).bg(app.warning_wash).child(widgets::muted(problem, app).text_color(app.warning))
        });
        let mut page = v_flex().w_full().gap(px(16.)).child(top).children(problems);
        if plugin.gone {
            return page.into_any_element();
        }
        page = page.child(widgets::card(vec![self.facts(plugin, app, cx).into_any_element()], app));
        if !skills.is_empty() {
            let rows = skills.iter().enumerate().map(|(at, skill)| {
                let words = v_flex().min_w_0().flex_1().gap(px(4.)).child(title(&skill.name, app).truncate());
                line(words.py(px(6.)).child(widgets::muted(skill.about(cx), app)), None, at + 1 == skills.len(), app).into_any_element()
            });
            page = page.child(widgets::group(t(cx, "Skills"), None, rows.collect(), app).gap(px(10.)));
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

    fn facts(&self, plugin: &Plugin, app: &AppTheme, cx: &App) -> Div {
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
        let warning = div().w_full().px(px(10.)).py(px(8.)).rounded(app.radius_md).bg(app.warning_wash);
        let warned = warning.child(widgets::muted(t(cx, WARNING), app).text_color(app.warning));
        let source = section(t(cx, "Source"), vec![(t(cx, SOURCES), app.text_muted)], true, app).child(field).child(warned);
        let problem = form.problem.clone().map(|(summary, detail)| widgets::error_notice(summary, detail, app));
        v_flex().w_full().gap(px(16.)).child(top).children(problem).child(widgets::card(vec![source.into_any_element()], app)).into_any_element()
    }
}

impl Render for PluginsPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        // The plugin that is open was removed.
        if let View::Opened(id) = &self.view
            && self.lists.read(cx).plugins.is_some()
            && self.plugin(id, cx).is_none()
        {
            self.place.close();
            (self.view, self.done, self.refocus) = (View::List, None, at_hand(&self.focus, window, cx));
        }
        self.place.drawn();
        if std::mem::take(&mut self.refocus) {
            let focus = if let View::Adding(form) = &self.view { form.source.focus_handle(cx) } else { self.focus.clone() };
            window.defer(cx, move |window, cx| window.focus(&focus, cx));
        }
        let shown = match &self.view {
            View::Adding(form) => self.form(form, &app, cx),
            View::Opened(id) => match self.plugin(id, cx) {
                Some(plugin) => self.opened(&plugin, &app, cx),
                None => self.list(&app, cx),
            },
            View::List => self.list(&app, cx),
        };
        let error = self.lists.read(cx).error.clone().map(|(summary, detail)| widgets::error_notice(summary, detail, &app));
        let done = self.done.clone().map(|done| widgets::success_notice(done, &app));
        let page = v_flex().w_full().gap(px(16.)).track_focus(&self.focus).on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
            if is_escape(event) && !matches!(this.view, View::List) {
                cx.stop_propagation();
                this.turn(View::List, cx);
            }
        }));
        page.children(error).children(done).child(shown)
    }
}

#[cfg(test)]
mod tests {
    use coy_i18n::{Locale, Strings};
    use serde_json::{Value, json};

    use super::{Adding, Plugin, Refusal, SOURCES, State, WARNING, is_path, refusal};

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
    fn a_source_that_is_not_taken_is_told_in_plain_words() {
        assert_eq!(refusal("plugin source must be a Git URL, owner/repo, or existing local path"), Refusal::Words(SOURCES));
        assert_eq!(refusal("plugin Git URLs must use HTTPS or SSH"), Refusal::Words("The address must begin with https:// or ssh://."));
        assert_eq!(refusal("git: program not found"), Refusal::NoGit);
        let git = "Cloning into '/data/plugins/installed/none.tmp-1'...\nfatal: repository 'https://x/none.git/' not found";
        assert_eq!(refusal(git), Refusal::Text("repository 'https://x/none.git/' not found".into()));
        let german = "Klone nach '/data/plugins/installed/none.tmp-1' ...\nSchwerwiegend: Repository nicht gefunden\n\nBitte prüfen";
        assert_eq!(refusal(german), Refusal::Text("Schwerwiegend: Repository nicht gefunden\nBitte prüfen".into()));
        assert_eq!(refusal("disk full"), Refusal::Text("disk full".into()));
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
        let refused = ["plugin Git URLs must use HTTPS or SSH", "plugin Git URLs must not contain credentials", "git timed out after 1ms"].map(refusal);
        let refused = refused.into_iter().map(|refusal| match refusal {
            Refusal::Words(key) => key,
            other => panic!("{other:?}"),
        });
        let facts = ["Description", "Version", "Author", "License", "Updated", "Source", "Applies to"];
        let others = [SOURCES, WARNING, "Loading plugins…", "Not connected", "Reload", "Update", "Updating…", "Close", "Cancel", "Installing…", "Install"];
        for text in refused.chain(facts).chain(others) {
            assert_ne!(ko.t(text), text);
        }
    }
}
