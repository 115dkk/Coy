//! Who has a plugin (docs/adr/0035): its skills and MCP servers go to every agent, or only to those that are named. The page of a plugin
//! and that of an agent show the same table, each from its own side. Here is what both stand on: how a change is made, the words for who
//! has it, and the lines with their ticks.

use coy_i18n::{Arg, Strings};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::{Disableable, Icon, Sizable, Size, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::{Value, json};

use crate::agents::Agent;
use crate::extensions::{text, title};
use crate::plugins::Plugin;
use crate::strings::{I18n, t};
use crate::theme::AppTheme;
use crate::widgets;
use crate::working_mark::WorkingMark;

/// The head, as the core's lists of agents call it. It is in none of them.
pub const HEAD: &str = "lead";
/// The words for it, and for what it does.
pub const HEAD_NAME: &str = "Head";
pub const HEAD_ABOUT: &str = "Talks with you directly, plans the work, and hands parts of it to the agents below.";
/// Said once wherever somebody changes who has a plugin: a conversation that runs keeps what it began with.
const FROM_WHEN: &str = "Changes apply to new conversations.";
/// Said of a plugin while a model is asked who should have it.
pub const ASKING: &str = "Choosing agents that fit…";
/// How many names a line of a list has room for.
const NAMED: usize = 3;

/// Who has a plugin.
#[derive(Clone, Debug, PartialEq)]
pub enum Who {
    /// Also an agent that is added later.
    Everybody,
    /// These, as the core keeps them: the id of an agent that is gone may be among them.
    These(Vec<String>),
}

impl Who {
    pub fn read(agents: &Value) -> Who {
        match agents.as_array() {
            Some(ids) => Who::These(ids.iter().filter_map(Value::as_str).map(str::to_owned).collect()),
            None => Who::Everybody,
        }
    }

    /// What `config/setExtensionAgents` takes.
    pub fn value(&self) -> Value {
        match self {
            Who::Everybody => Value::Null,
            Who::These(ids) => json!(ids),
        }
    }

    pub fn has(&self, id: &str) -> bool {
        match self {
            Who::Everybody => true,
            Who::These(ids) => ids.iter().any(|it| it == id),
        }
    }

    /// How it stands once `id` has the plugin or, without `on`, no longer has it. `all` are the ids of those who can have it. Everybody but
    /// one is a list of the others. With the last of `all` a list is everybody again, so that who puts back what they took away has what
    /// was there before. A list with somebody else on it stays a list: that id would be lost.
    pub fn with(&self, id: &str, on: bool, all: &[&str]) -> Who {
        let mut ids: Vec<String> = match self {
            Who::Everybody => all.iter().map(|id| (*id).to_owned()).collect(),
            Who::These(ids) => ids.clone(),
        };
        ids.retain(|it| it != id);
        if on {
            ids.push(id.to_owned());
        }
        let (every, no_other) = (all.iter().all(|id| ids.iter().any(|it| it == id)), ids.iter().all(|it| all.contains(&it.as_str())));
        if every && no_other { Who::Everybody } else { Who::These(ids) }
    }
}

/// Who decided it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    Coy,
    Person,
}

impl By {
    fn read(by: &Value) -> Option<By> {
        match by.as_str()? {
            "coy" => Some(By::Coy),
            _ => Some(By::Person),
        }
    }

    pub fn words(self) -> &'static str {
        match self {
            By::Coy => "Allotted automatically",
            By::Person => "Chosen by you",
        }
    }
}

/// What the core says of a plugin about it.
#[derive(Clone, Debug, PartialEq)]
pub struct Allotment {
    pub who: Who,
    /// `None` where nobody has decided anything yet.
    pub by: Option<By>,
    /// Coy is asking a model about it.
    pub asking: bool,
    /// Its last question failed, and why, in the core's words. Those who had the plugin have it still.
    pub failed: Option<String>,
}

impl Allotment {
    pub fn read(row: &Value) -> Allotment {
        Allotment {
            who: Who::read(&row["agents"]),
            by: By::read(&row["agentsBy"]),
            asking: row["agentsAsking"] == true,
            failed: Some(text(row, "agentsError")).filter(|error| !error.is_empty()),
        }
    }
}

/// Somebody who can have a plugin.
#[derive(Clone, Debug, PartialEq)]
pub struct Member {
    pub id: String,
    pub name: String,
    pub about: String,
    pub on: bool,
    /// The plugin that brings the agent, and that it always has.
    plugin: Option<String>,
}

/// The head, then the agents that work can be given to, in the order of the page Agents.
#[derive(Clone, Debug, PartialEq)]
pub struct Members {
    all: Vec<Member>,
    /// The bots, by id and name. They have what the head has, so nobody gives them anything here; one that was given a plugin by its own
    /// name elsewhere is named all the same.
    bots: Vec<(String, String)>,
}

impl Members {
    /// From the core's section of the agents; `None` until it is there.
    pub fn read(section: Option<&Value>, strings: &Strings) -> Option<Members> {
        let section = section?;
        let head = Member { id: HEAD.to_owned(), name: strings.t(HEAD_NAME).into_owned(), about: strings.t(HEAD_ABOUT).into_owned(), on: true, plugin: None };
        let agents = Agent::list(section)?.into_iter().filter(|agent| !agent.built_in());
        let agents = agents.map(|agent| Member { about: agent.about(strings), id: agent.id, name: agent.name, on: agent.on, plugin: agent.plugin });
        let bots = section.as_array().into_iter().flatten().filter(|row| row["kind"] == "bot");
        let bots = bots.map(|row| (text(row, "id"), [text(row, "label"), text(row, "id")].into_iter().find(|name| !name.is_empty()).unwrap_or_default()));
        Some(Members { all: [head].into_iter().chain(agents).collect(), bots: bots.collect() })
    }

    /// Those for whom `plugin` can be switched: its own agents always have it.
    pub fn of<'a>(&'a self, plugin: &'a str) -> impl Iterator<Item = &'a Member> {
        self.all.iter().filter(move |member| member.plugin.as_deref() != Some(plugin))
    }

    pub fn ids<'a>(&'a self, plugin: &'a str) -> Vec<&'a str> {
        self.of(plugin).map(|member| member.id.as_str()).collect()
    }

    /// The names of `ids` in the order of the page. One that nobody goes by any more is left out.
    fn names(&self, ids: &[String]) -> Vec<&str> {
        let all = self.all.iter().map(|member| (&member.id, &member.name)).chain(self.bots.iter().map(|(id, name)| (id, name)));
        all.filter(|(id, _)| ids.contains(id)).map(|(_, name)| name.as_str()).collect()
    }

    /// Who has a plugin, in one line. `brings`: agents come with it, and those have it in any case.
    pub fn in_words(&self, who: &Who, brings: bool, strings: &Strings) -> String {
        let names = match who {
            Who::Everybody => return strings.t("All agents").into_owned(),
            Who::These(ids) => self.names(ids),
        };
        match (names.is_empty(), brings) {
            (true, true) => strings.t("Only the agents that come with it").into_owned(),
            (true, false) => strings.t("No agent").into_owned(),
            (false, _) => names.join(", "),
        }
    }

    /// The same for a list, where a line must not grow: the first names, and how many there are more.
    pub fn in_short(&self, who: &Who, brings: bool, strings: &Strings) -> String {
        match who {
            Who::These(ids) => first_of(&self.names(ids), strings).unwrap_or_else(|| self.in_words(who, brings, strings)),
            Who::Everybody => self.in_words(who, brings, strings),
        }
    }
}

/// The first of `names`, and how many there are more; `None` for none.
pub fn first_of(names: &[&str], strings: &Strings) -> Option<String> {
    // To write that there is one more takes as much room as its name.
    let shown = if names.len() <= NAMED + 1 { names.len() } else { NAMED };
    let first = names[..shown].join(", ");
    match names.len() - shown {
        0 => (!names.is_empty()).then_some(first),
        more => Some(strings.t_with("{{names}} and {{count}} more", &[("names", Arg::Str(&first)), ("count", Arg::Int(more as i64))])),
    }
}

/// Why nothing was decided, for what the core says; `None` for what it has from a provider and for all else that is no help to a person.
pub fn reason(message: &str) -> Option<&'static str> {
    REASONS.iter().find(|(part, _)| message.contains(part)).map(|(_, key)| *key)
}

/// The answer of the model named nobody that there is.
pub const NOBODY_FITS: &str = "No agent was found that fits.";

const REASONS: [(&str, &str); 5] = [
    ("there is no agent that a plugin could be given to", "No sub-agent is on. Turn one on or add one on the page Agents."),
    ("no model is set that could be asked", "No model is chosen. Choose one in a new conversation, then try again."),
    ("the model did not answer in time", "The model did not answer in time."),
    ("the answer was no JSON object", "The answer of the model could not be used."),
    ("the answer named no agent that exists", NOBODY_FITS),
];

// ── what is drawn ──

/// The sign before the names of agents, or the mark of work while they are being chosen.
pub fn sign(asking: bool, app: &AppTheme) -> AnyElement {
    let sign = match asking {
        true => WorkingMark::new(app.status_running).with_size(Size::Size(px(12.))).into_any_element(),
        false => Icon::new(gpui_kit::assets::IconName::Bot).size(px(13.)).text_color(app.icon_muted).into_any_element(),
    };
    // Both take the same room, so that the words after them do not move.
    div().size(px(13.)).flex().items_center().justify_center().flex_none().child(sign).into_any_element()
}

/// A line with its tick. All of it is pressed.
pub struct Line {
    pub id: SharedString,
    pub name: SharedString,
    /// A word after the name.
    pub beside: Option<SharedString>,
    pub about: SharedString,
    /// What stands before these words.
    pub sign: Option<AnyElement>,
    pub on: bool,
    /// Some of what the line stands for is on, and some is not.
    pub partly: bool,
    pub enabled: bool,
    /// It belongs to the line above it that stands for all.
    pub within: bool,
}

/// How far a line stands in that belongs to another.
const WITHIN: Pixels = px(23.);

impl Line {
    pub fn draw(self, app: &AppTheme, change: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Checkbox {
        let hover = app.hover;
        let name = title(self.name.clone(), app).min_w_0().truncate();
        // What stands after the names begins at the same place in every line.
        let (room, before) = if self.within { (px(176.) - WITHIN, WITHIN) } else { (px(176.), px(0.)) };
        let name = h_flex().w(room).flex_none().gap(px(8.)).child(name).children(self.beside.map(|word| widgets::muted(word, app).flex_none()));
        let about = h_flex().flex_1().min_w_0().gap(px(6.)).children(self.sign).child(widgets::muted(self.about, app).min_w_0().truncate());
        let words = h_flex().w_full().min_w_0().gap(px(16.)).child(name).child(about);
        Checkbox::new(self.id)
            .checked(self.on)
            .indeterminate(self.partly)
            .disabled(!self.enabled)
            .accessibility_label(self.name)
            // The plate under the pointer reaches past the words, which stay in line with the page.
            .mx(px(-8.))
            .pl(px(8.) + before)
            .pr(px(8.))
            .py(px(6.))
            .items_center()
            .rounded(app.radius_md)
            .when(self.enabled, |line| line.cursor_pointer().hover(move |style| style.bg(hover)))
            .on_change(change)
            .child(words)
    }
}

/// A setting that folds out: its title with a word on who decided it, what holds now, and its buttons; below them, once it is open, the
/// lines to choose from and what has to be known about them.
pub struct Fold {
    pub title: SharedString,
    pub beside: Option<SharedString>,
    /// What holds now, and below it what went wrong or has to be added.
    pub now: Vec<AnyElement>,
    pub buttons: Vec<AnyElement>,
    /// `None` while it is folded.
    pub lines: Option<Vec<AnyElement>>,
    /// Below the lines, after the word on when a change counts.
    pub notes: Vec<SharedString>,
}

impl Fold {
    pub fn draw(self, last: bool, app: &AppTheme, cx: &App) -> AnyElement {
        let head = h_flex().w_full().min_w_0().gap(px(8.)).child(title(self.title, app).flex_none());
        let head = head.children(self.beside.map(|word| widgets::muted(word, app).min_w_0().truncate()));
        // In a narrow window the buttons go below the words.
        let row = h_flex().w_full().flex_wrap().items_start().gap_x(px(24.)).gap_y(px(8.));
        let row = row.child(v_flex().flex_1().min_w(px(200.)).gap(px(4.)).child(head).children(self.now));
        let row = row.child(h_flex().flex_none().gap(px(8.)).children(self.buttons));
        let lines = self.lines.map(|lines| {
            let notes = [t(cx, FROM_WHEN)].into_iter().chain(self.notes).map(|note| widgets::muted(note, app));
            v_flex().w_full().gap(px(2.)).children(lines).child(v_flex().w_full().pt(px(8.)).gap(px(2.)).children(notes))
        });
        v_flex()
            .w_full()
            .py(px(14.))
            .gap(px(10.))
            .when(!last, |fold| fold.border_b_1().border_color(app.border_muted))
            .child(row)
            .children(lines)
            .into_any_element()
    }
}

/// The button that folds the choice out, and in again once the person is done.
pub fn change_button(id: impl Into<ElementId>, open: bool, enabled: bool, app: &AppTheme, cx: &App) -> Stateful<Div> {
    // The button beside it does not move when the word changes.
    widgets::button(id, t(cx, if open { "Done" } else { "Change" }), widgets::Look::Plain, enabled, app).min_w(px(64.))
}

/// Who has `plugin`, for a line of a list.
pub fn short_words(plugin: &Plugin, who: &Who, members: &Members, cx: &App) -> SharedString {
    members.in_short(who, plugin.brings_agents(), &cx.global::<I18n>().0).into()
}

/// What to say of a question that failed: why, where Coy has words for it, and that nobody lost the plugin.
pub fn failed_words(who: &Who, why: Option<&str>, cx: &App) -> SharedString {
    let kept = match who {
        Who::Everybody => "It could not be allotted, so all agents keep it.",
        Who::These(_) => "It could not be allotted anew, so it stays with those who have it.",
    };
    match why {
        Some(why) => format!("{} {}", t(cx, why), t(cx, kept)).into(),
        None => t(cx, kept),
    }
}

#[allow(clippy::disallowed_methods, reason = "a test may wait")]
#[cfg(test)]
mod tests {
    use coy_i18n::{Locale, Strings};
    use serde_json::{Value, json};

    use super::{ASKING, Allotment, By, FROM_WHEN, HEAD_ABOUT, HEAD_NAME, Members, REASONS, Who, reason};

    fn these(ids: &[&str]) -> Who {
        Who::These(ids.iter().map(|id| (*id).to_owned()).collect())
    }

    /// Two agents of the person and of Coy, the service that no work is given to, a bot, and an agent that the plugin `team-1a` brings.
    fn section() -> Value {
        let row = |id: &str, more: Value| {
            let mut row = json!({ "id": id, "label": id, "description": "For the model.", "kind": null, "disabled": false });
            row.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            row
        };
        json!([
            row("team:critic", json!({ "plugin": "team-1a" })),
            row("worker", json!({ "label": "Worker", "disabled": true })),
            row("maintainer", json!({})),
            row("ann", json!({ "label": "Ann", "kind": "bot" })),
            row("docs", json!({ "label": "Docs", "kind": "agent" })),
        ])
    }

    fn members() -> Members {
        Members::read(Some(&section()), &Strings::new(Locale::En)).unwrap()
    }

    #[test]
    fn everybody_but_one_is_a_list_of_the_others_and_the_last_one_makes_it_everybody_again() {
        let all = ["lead", "docs", "worker"];
        let others = Who::Everybody.with("docs", false, &all);
        assert_eq!(others, these(&["lead", "worker"]), "an agent that is added later is not on it");
        assert_eq!(others.with("docs", true, &all), Who::Everybody, "what was taken away by mistake is put back as it was");
        assert_eq!(Who::Everybody.with("docs", true, &all), Who::Everybody);
        assert_eq!(these(&[]).with("docs", true, &all), these(&["docs"]));
        assert_eq!(these(&["docs"]).with("docs", false, &all), these(&[]), "nobody");
    }

    #[test]
    fn an_agent_that_is_gone_stays_on_the_list_when_another_is_changed() {
        let all = ["lead", "docs", "worker"];
        let held = Who::read(&json!(["gone", "docs"]));
        assert_eq!(held.with("worker", true, &all), these(&["gone", "docs", "worker"]));
        assert_eq!(held.with("docs", false, &all), these(&["gone"]));
        assert_eq!(held.with("docs", false, &all).value(), json!(["gone"]));
        assert_eq!(held.with("worker", true, &all).with("lead", true, &all), these(&["gone", "docs", "worker", "lead"]), "not even by the last one");
        assert_eq!((Who::read(&Value::Null), Who::Everybody.value()), (Who::Everybody, Value::Null));
        assert_eq!(Who::read(&json!([])), these(&[]), "an empty list is nobody, and not everybody");
    }

    #[test]
    fn the_head_stands_first_and_only_those_that_work_can_be_given_to_follow() {
        let members = members();
        assert_eq!(members.ids("other-2b"), ["lead", "docs", "worker", "team:critic"], "the service and the bot are not among them");
        assert_eq!(members.ids("team-1a"), ["lead", "docs", "worker"], "its own agent has it in any case");
        let on: Vec<bool> = members.of("team-1a").map(|member| member.on).collect();
        assert_eq!(on, [true, true, false], "one that is off can have a plugin for when it is on");
        assert_eq!(Members::read(None, &Strings::new(Locale::En)), None, "not listed yet");
    }

    #[test]
    fn a_line_names_those_who_have_it() {
        let (members, en) = (members(), Strings::new(Locale::En));
        let says = |who: &Who| members.in_words(who, false, &en);
        assert_eq!(says(&Who::Everybody), "All agents");
        assert_eq!(says(&these(&["worker", "gone", "lead"])), "Head, Worker", "in the order of the page, without the one that is gone");
        assert_eq!((says(&these(&[])), says(&these(&["gone"]))), ("No agent".to_owned(), "No agent".to_owned()));
        assert_eq!(says(&these(&["ann"])), "Ann", "a bot that was given it elsewhere");
        assert_eq!(members.in_words(&these(&[]), true, &en), "Only the agents that come with it");
        assert_eq!(members.in_short(&these(&["lead", "docs", "worker", "team:critic", "ann"]), false, &en), "Head, Docs, Worker and 2 more");
        assert_eq!(members.in_short(&these(&["lead", "docs", "worker", "ann"]), false, &en), "Head, Docs, Worker, Ann", "one more takes no more room by name");
    }

    #[test]
    fn a_row_says_who_decided_and_how_the_question_stands() {
        let row = Allotment::read(&json!({ "agents": ["lead"], "agentsBy": "person" }));
        assert_eq!(row, Allotment { who: these(&["lead"]), by: Some(By::Person), asking: false, failed: None });
        let row = Allotment::read(&json!({ "agents": null, "agentsBy": null, "agentsAsking": true }));
        assert_eq!((row.who, row.by, row.asking), (Who::Everybody, None, true));
        let row = Allotment::read(&json!({ "agents": ["docs"], "agentsBy": "coy", "agentsError": "the model did not answer in time" }));
        assert_eq!((row.by, row.failed.as_deref().and_then(reason)), (Some(By::Coy), Some("The model did not answer in time.")));
        assert_eq!(reason("HTTP 529: overloaded"), None, "what a provider says is no help here");
        assert_eq!(Allotment::read(&json!({})), Allotment { who: Who::Everybody, by: None, asking: false, failed: None }, "an older core");
    }

    /// The sentences are the core's, and change there without a word to the desktop.
    #[test]
    fn the_core_still_says_what_is_looked_for() {
        let core = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../core/crates");
        let files = ["mixdog-mcp/src/allot_service.rs", "mixdog-mcp/src/allotting.rs", "mixdog-core/src/run_host/plugin_allotter.rs"];
        // An archive of the desktop alone is without the core's sources.
        let Ok(text) = files.into_iter().map(|file| std::fs::read_to_string(format!("{core}/{file}"))).collect::<Result<String, _>>() else { return };
        let gone: Vec<_> = REASONS.iter().filter(|(part, _)| !text.contains(part)).collect();
        assert!(gone.is_empty(), "{gone:?}");
    }

    #[test]
    fn the_words_kept_in_tables_are_in_the_catalogs() {
        let ko = Strings::new(Locale::Ko);
        let reasons = REASONS.iter().map(|(_, key)| *key);
        let kept = ["It could not be allotted, so all agents keep it.", "It could not be allotted anew, so it stays with those who have it."];
        for text in reasons.chain(kept).chain([By::Coy, By::Person].map(By::words)).chain([HEAD_NAME, HEAD_ABOUT, FROM_WHEN, ASKING, "Done", "Change"]) {
            assert_ne!(ko.t(text), text);
        }
    }
}
