//! Settings, General, About you: what Coy calls the person, how much development experience they have, the language of the answers and
//! the output style. The first setup asks for the first three (`wizard.rs`), and here they can be changed. The core puts them into the
//! prompt and tells an open conversation of a change with the next message. An empty value puts nothing there, so that an answer to
//! the question about the experience can also be that it is nobody's business.

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::select::{Select, SelectEvent, SelectItem, SelectState};
use gpui_kit::component::{IndexPath, v_flex};
use gpui_kit::*;
use mixdog_app_server_client::{ClientError, engine::Client};
use serde_json::{Value, json};

use crate::account::{self, error_text};
use crate::connection::Core;
use crate::extensions::call;
use crate::onboarding::Profile;
use crate::strings::t;
use crate::theme::AppTheme;
use crate::widgets;

const UNREAD: &str = "Couldn't load settings.";

/// The name is saved once the person has not changed it for this long, or has left the field.
const RESTS: Duration = Duration::from_millis(900);

pub const EXPERIENCE: &str = "Development experience";
pub const EXPERIENCE_HELP: &str = "How much development experience do you have? This only adjusts terminology and assumed background, not response length.";

/// What each of the core's levels changes in an answer (`EXPERIENCE_PROMPTS` in `rules_lead.rs`), by its id.
const LEVELS: [(&str, &str); 4] = [
    ("beginner", "Explains the terms and basics that an answer needs."),
    ("vibe-coder", "Says first what the result does and how to use it."),
    ("junior", "Takes the basics as known and points out hidden connections."),
    ("expert", "Uses technical terms and does not explain the basics."),
];
/// The answer of who does not want to say it, and what comes of it.
const NOBODYS_BUSINESS: (&str, &str) = ("None of your business", "Nothing about it goes into the prompt.");

/// One of the choices of a list: the id that the core stores, its name, and a line about it.
#[derive(Clone, PartialEq)]
pub struct Choice {
    id: String,
    name: SharedString,
    about: Option<SharedString>,
}

impl Choice {
    /// From the core's ids and names, which are catalog keys.
    pub fn plain(list: &[(String, String)], cx: &App) -> Vec<Choice> {
        list.iter().map(|(id, name)| Choice { id: id.clone(), name: t(cx, name), about: None }).collect()
    }
}

impl SelectItem for Choice {
    type Value = String;

    fn title(&self) -> SharedString {
        self.name.clone()
    }

    fn render(&self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let app = AppTheme::global(cx);
        let about = self.about.clone().map(|about| widgets::muted(about, app).truncate());
        v_flex().w_full().min_w_0().py(px(2.)).child(self.name.clone()).children(about)
    }

    fn value(&self) -> &Self::Value {
        &self.id
    }
}

/// How wide a list with such lines opens. Every row has the height of the first, so a line does not go on in a second one.
pub const WIDE: f32 = 440.;

pub type List = Entity<SelectState<Vec<Choice>>>;

/// A list of `choices` in which `held` is chosen, or nothing.
pub fn list<V: 'static>(choices: Vec<Choice>, held: Option<&str>, window: &mut Window, cx: &mut Context<V>) -> List {
    let at = held.and_then(|held| choices.iter().position(|choice| choice.id == held)).map(IndexPath::new);
    cx.new(|cx| SelectState::new(choices, at, window, cx))
}

/// The core's levels of experience, and after them the answer that says none.
pub fn levels(profile: &Profile, cx: &App) -> Vec<Choice> {
    let about = |id: &str| LEVELS.iter().find(|(level, _)| *level == id).map(|(_, about)| t(cx, about));
    let mut levels: Vec<Choice> = profile.levels.iter().map(|(id, name)| Choice { id: id.clone(), name: t(cx, name), about: about(id) }).collect();
    let (name, about) = NOBODYS_BUSINESS;
    levels.push(Choice { id: String::new(), name: t(cx, name), about: Some(t(cx, about)) });
    levels
}

/// The output styles of `config/getOutputStyle`, and the one that holds. Those of Coy have a line about them in the catalogs.
fn styles(answer: &Value, cx: &App) -> (Vec<Choice>, String) {
    let styles = answer["styles"].as_array().into_iter().flatten().filter_map(|style| {
        let id = style["id"].as_str()?;
        let about = style["description"].as_str().filter(|about| !about.trim().is_empty());
        Some(Choice { id: id.to_owned(), name: t(cx, style["label"].as_str().unwrap_or(id)), about: about.map(|about| t(cx, about)) })
    });
    (styles.collect(), answer["current"]["id"].as_str().unwrap_or_default().to_owned())
}

/// What the person changes.
#[derive(Clone, Debug, PartialEq)]
enum Change {
    /// A field of the profile.
    Profile(&'static str, String),
    Style(String),
}

impl Change {
    fn call(&self) -> (&'static str, Value) {
        match self {
            Change::Profile(field, value) => ("config/setProfile", json!({ "input": { *field: value } })),
            Change::Style(id) => ("thread/setOutputStyle", json!({ "value": id })),
        }
    }
}

impl Core {
    /// The profile and the output styles.
    async fn about_the_person(client: Arc<Client>) -> Result<(Value, Value), ClientError> {
        let profile = account::get_profile(client.clone()).await?;
        Ok((profile, call(client, "config/getOutputStyle", json!({})).await?))
    }
}

/// The lists, made when the core has said what is in them.
struct Lists {
    level: List,
    language: List,
    style: List,
    /// What the last one lists: the person may add a style of their own.
    styles: Vec<Choice>,
    _subscriptions: [Subscription; 3],
}

pub struct AboutYou {
    core: Option<Core>,
    /// What holds; `None` until it was read.
    profile: Option<Profile>,
    name: Entity<InputState>,
    lists: Option<Lists>,
    /// What was changed and is not saved yet. One is saved after the other, so that the last one made is the one that holds.
    waiting: VecDeque<Change>,
    /// Saves the name when the hand rests.
    resting: Option<Task<()>>,
    /// The call that is on its way. A read gives way to a change.
    asking: Option<Task<()>>,
    /// The group came on the screen again since it was read.
    shown: bool,
    /// What went wrong, and the core's words for it.
    error: Option<(&'static str, SharedString)>,
    _subscription: Subscription,
}

impl AboutYou {
    pub fn new(core: Option<Core>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hint = t(cx, "Your name or role");
        let name = cx.new(|cx| InputState::new(window, cx).placeholder(hint));
        let subscription = cx.subscribe_in(&name, window, |this, _, event: &InputEvent, window, cx| match event {
            InputEvent::Change => {
                this.resting = Some(cx.spawn_in(window, async move |this, cx| {
                    cx.background_executor().timer(RESTS).await;
                    let _ = this.update_in(cx, |group, window, cx| group.save_name(window, cx));
                }));
            }
            InputEvent::Blur | InputEvent::PressEnter { .. } => this.save_name(window, cx),
            InputEvent::Focus => {}
        });
        let mut group = AboutYou {
            core: None,
            profile: None,
            name,
            lists: None,
            waiting: VecDeque::new(),
            resting: None,
            asking: None,
            shown: false,
            error: None,
            _subscription: subscription,
        };
        group.set_core(core, cx);
        group
    }

    pub fn set_core(&mut self, core: Option<Core>, cx: &mut Context<Self>) {
        self.core = core;
        (self.asking, self.error) = (None, None);
        self.waiting.clear();
        self.read_again(cx);
    }

    /// Has it read anew when it is drawn: an agent may have changed it by a tool, and another window too.
    pub fn read_again(&mut self, cx: &mut Context<Self>) {
        self.shown = true;
        cx.notify();
    }

    fn read(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(core) = self.core.as_ref().filter(|_| self.waiting.is_empty()) else { return };
        let reading = core.spawn(Core::about_the_person(core.client.clone()));
        self.asking = Some(cx.spawn_in(window, async move |this, cx| {
            let answer = reading.await;
            let _ = this.update_in(cx, |group, window, cx| {
                match answer {
                    Some(Ok((profile, style))) => {
                        group.error.take_if(|(what, _)| *what == UNREAD);
                        group.show(Profile::from_value(&profile), &style, window, cx);
                    }
                    Some(Err(error)) => {
                        log::warn!("reading the profile: {error}");
                        group.error = Some((UNREAD, error_text(&error).into()));
                    }
                    None => {}
                }
                cx.notify();
            });
        }));
    }

    /// Shows what holds. A name that was typed and is not saved stays, and is saved now if there was no core to take it.
    fn show(&mut self, profile: Profile, style: &Value, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.profile.as_ref().is_some_and(|held| held.title != self.typed_name(cx));
        self.show_lists(&profile, style, window, cx);
        if !typed {
            self.show_name(&profile.title, window, cx);
        }
        self.profile = Some(profile);
        if typed && self.resting.is_none() {
            self.save_name(window, cx);
        }
    }

    fn show_lists(&mut self, profile: &Profile, style: &Value, window: &mut Window, cx: &mut Context<Self>) {
        let (styles, style) = styles(style, cx);
        let (level, language) = (&profile.experience_level, &profile.language);
        let Some(lists) = &mut self.lists else {
            let level = list(levels(profile, cx), Some(level), window, cx);
            let language = list(Choice::plain(&profile.languages, cx), Some(language), window, cx);
            let style = list(styles.clone(), Some(&style), window, cx);
            fn chosen(of: &List, change: fn(String) -> Change, window: &mut Window, cx: &mut Context<AboutYou>) -> Subscription {
                cx.subscribe_in(of, window, move |this, _, event: &SelectEvent<Vec<Choice>>, window, cx| {
                    if let SelectEvent::Confirm(Some(id)) = event {
                        this.change(change(id.clone()), window, cx);
                    }
                })
            }
            let subscriptions = [
                chosen(&level, |id| Change::Profile("experienceLevel", id), window, cx),
                chosen(&language, |id| Change::Profile("language", id), window, cx),
                chosen(&style, Change::Style, window, cx),
            ];
            self.lists = Some(Lists { level, language, style, styles, _subscriptions: subscriptions });
            return;
        };
        if lists.styles != styles {
            lists.style.update(cx, |list, cx| list.set_items(styles.clone(), window, cx));
            lists.styles = styles;
        }
        for (list, held) in [(&lists.level, level), (&lists.language, language), (&lists.style, &style)] {
            if list.read(cx).selected_value() != Some(held) {
                list.update(cx, |list, cx| list.set_selected_value(held, window, cx));
            }
        }
    }

    fn typed_name(&self, cx: &App) -> String {
        self.name.read(cx).value().trim().to_owned()
    }

    fn show_name(&self, held: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.name.update(cx, |name, cx| {
            // A space at its end is not saved, and may be the first letter of what comes next.
            if name.value().trim() != held {
                name.set_value(held.to_owned(), window, cx);
            }
        });
    }

    fn save_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.resting = None;
        let name = self.typed_name(cx);
        if self.profile.as_ref().is_some_and(|profile| profile.title != name) {
            self.change(Change::Profile("title", name), window, cx);
        }
    }

    fn change(&mut self, change: Change, window: &mut Window, cx: &mut Context<Self>) {
        if self.core.is_none() {
            return;
        }
        if let (Change::Profile("title", name), Some(profile)) = (&change, &mut self.profile) {
            profile.title.clone_from(name);
        }
        self.error = None;
        self.waiting.push_back(change);
        if self.waiting.len() == 1 {
            self.save_next(window, cx);
        }
        cx.notify();
    }

    fn save_next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(core), Some(change)) = (&self.core, self.waiting.front()) else { return };
        let (method, params) = change.call();
        let saving = core.spawn(call(core.client.clone(), method, params));
        self.asking = Some(cx.spawn_in(window, async move |this, cx| {
            let answer = saving.await;
            let _ = this.update_in(cx, |group, window, cx| {
                if let Some(Err(error)) = answer {
                    log::warn!("{method}: {error}");
                    group.error = Some(("The setting could not be saved.", error_text(&error).into()));
                }
                group.waiting.pop_front();
                if group.waiting.is_empty() {
                    // As it holds now, which is as before where it could not be saved.
                    group.read(window, cx);
                } else {
                    group.save_next(window, cx);
                }
                cx.notify();
            });
        }));
    }
}

impl Render for AboutYou {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if std::mem::take(&mut self.shown) {
            self.read(window, cx);
        }
        let app = AppTheme::global(cx).clone();
        let error = self.error.clone().map(|(what, detail)| widgets::error_notice(t(cx, what), Some(detail), &app));
        let ready = self.core.is_some() && self.lists.is_some();
        let select = |of: fn(&Lists) -> &List, name: &'static str, width: f32, cx: &App| {
            let list = self
                .lists
                .as_ref()
                .map(|lists| Select::new(of(lists)).id(name).accessibility_label(t(cx, name)).menu_width(px(width)).disabled(!ready).into_any_element());
            div().w(px(240.)).max_w_full().children(list)
        };
        let rows = vec![
            widgets::wrapping_setting(
                t(cx, "Profile: Title"),
                t(cx, "How you are addressed."),
                div().w(px(240.)).max_w_full().child(widgets::field(&self.name, &app)),
                false,
                &app,
            ),
            widgets::wrapping_setting(t(cx, EXPERIENCE), t(cx, EXPERIENCE_HELP), select(|lists| &lists.level, EXPERIENCE, WIDE, cx), false, &app),
            widgets::wrapping_setting(
                t(cx, "Response language"),
                t(cx, "Every reply follows this language."),
                select(|lists| &lists.language, "Response language", 240., cx),
                false,
                &app,
            ),
            widgets::wrapping_setting(
                t(cx, "Output style"),
                t(cx, "How much an answer says, and how it is laid out."),
                select(|lists| &lists.style, "Output style", WIDE, cx),
                true,
                &app,
            ),
        ];
        let when =
            t(cx, "A change counts from your next message, in open conversations too. Only the output style waits there until the conversation is compacted.");
        let group = widgets::group(t(cx, "About you"), None, rows, &app);
        v_flex().w_full().gap(px(8.)).children(error).child(group).child(widgets::muted(when, &app).px(px(4.)))
    }
}

#[allow(clippy::disallowed_methods, reason = "a test may wait")]
#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{Change, EXPERIENCE, EXPERIENCE_HELP, LEVELS, NOBODYS_BUSINESS, UNREAD};
    use crate::strings::tests::untranslated;

    #[test]
    fn a_change_names_one_field() {
        assert_eq!(Change::Profile("title", "Kim".into()).call(), ("config/setProfile", json!({ "input": { "title": "Kim" } })));
        let none = Change::Profile("experienceLevel", String::new()).call();
        assert_eq!(none, ("config/setProfile", json!({ "input": { "experienceLevel": "" } })), "the core puts nothing into the prompt for an empty one");
        assert_eq!(Change::Style("minimal".into()).call(), ("thread/setOutputStyle", json!({ "value": "minimal" })));
    }

    /// A level that the core gets later would stand in the list without a line about it.
    #[test]
    fn every_level_of_the_core_has_a_line() {
        let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../core/crates/mixdog-core-config/src/config/settings.rs");
        let source = std::fs::read_to_string(file).unwrap();
        let of_the_core = source.split("PROFILE_EXPERIENCE_LEVELS: [(&str, &str); ").nth(1).unwrap().lines().next().unwrap();
        assert!(of_the_core.starts_with(&format!("{}]", LEVELS.len())), "{of_the_core}");
        for (id, _) in LEVELS {
            assert!(of_the_core.contains(&format!("(\"{id}\", ")), "{id}: {of_the_core}");
        }
    }

    #[test]
    fn the_words_kept_in_tables_are_in_the_catalogs() {
        let (name, about) = NOBODYS_BUSINESS;
        let missing = untranslated(LEVELS.iter().map(|(_, about)| *about).chain([name, about, EXPERIENCE, EXPERIENCE_HELP, UNREAD]));
        assert!(missing.is_empty(), "{missing:?}");
    }
}
