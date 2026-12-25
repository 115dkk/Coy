//! The form of an automation: what it does, in the field that a new task has, with its folder, its files and its model; when; and what a run may
//! do without being asked. Nobody sits at the computer when it runs, so the last is said in full.

use chrono::{DateTime, Local, NaiveDate, Utc};
use coy_i18n::Arg;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable, Icon, IconName, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::calls::{Agent, Draft, May, files_of, kept_file};
use super::row::Row;
use super::when::{ALL_DAYS, EVERY, WEEKDAYS, Week, When, day_and_time, moment, read_date, read_time, short_day, zone_of};
use super::zone::ScheduleZone;
use super::{AutomationsEvent, AutomationsView, Offers};
use crate::attachments::Prompt;
use crate::composer::{Composer, ComposerEvent, RouteLabel};
use crate::connection::Core;
use crate::fonts::{self, CodeText};
use crate::model_picker::{PickerEvent, RoutePick};
use crate::project::Place;
use crate::strings::{I18n, t, t_with};
use crate::theme::AppTheme;
use crate::widgets::{self, Look, Weight, fact};

/// The ways to say when.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    Once,
    Daily,
    Weekdays,
    Days,
    Hours,
    Line,
}

const WAYS: [(Way, &str); 6] = [
    (Way::Once, "Once"),
    (Way::Daily, "Every day"),
    (Way::Weekdays, "Weekdays"),
    (Way::Days, "Chosen days"),
    (Way::Hours, "Every few hours"),
    (Way::Line, "Cron expression"),
];

const NO_TIME: &str = "This is no time of day. Write it like 8:30 or 14:00.";
const NO_DATE: &str = "This is no date. Write it like 2027-01-31.";
const LEFT_OUT: &str = "The clocks are set forward then, so this time does not exist.";
const PAST: &str = "This time has passed. Choose a later one.";
const NO_DAY: &str = "Choose at least one day.";
const NO_MINUTE: &str = "The minute is a number from 0 to 59.";
const NO_WORDS: &str = "Write what the automation should do.";
const NO_MODEL: &str = "Choose a model for it.";
const TAKEN: &str = "Another automation has this name.";
const LONG: &str = "The name is longer than 64 characters.";
const SIGNS: &str = "A name can have letters, digits, spaces and . · _ - and begins with a letter or a digit.";

/// The longest name that the core takes, and that of one that is made from what the automation does.
const LONGEST: usize = 64;
const MADE: usize = 40;

fn is_in_a_name(letter: char) -> bool {
    letter.is_alphanumeric() || matches!(letter, ' ' | '.' | '\u{b7}' | '_' | '-')
}

/// Why the core would not take the name (`assert_schedule_name`), or why it would confuse somebody.
fn name_fault(name: &str, taken: &[String]) -> Option<&'static str> {
    let signs = !name.chars().next().is_some_and(char::is_alphanumeric) || !name.chars().all(is_in_a_name);
    if name.chars().count() > LONGEST {
        Some(LONG)
    } else if signs {
        Some(SIGNS)
    } else {
        taken.iter().any(|other| other == name).then_some(TAKEN)
    }
}

/// A name for somebody who does not give one: how the first line begins that says what it does. It is another one than those that are `taken`.
fn name_from(words: &str, taken: &[String]) -> Option<String> {
    let line = words.lines().find(|line| line.chars().any(char::is_alphanumeric))?;
    let plain: String = line.chars().map(|letter| if is_in_a_name(letter) { letter } else { ' ' }).collect();
    let mut name = String::new();
    for word in plain.split_whitespace() {
        let longer = if name.is_empty() { word.to_owned() } else { format!("{name} {word}") };
        if longer.chars().count() > MADE {
            break;
        }
        name = longer;
    }
    if name.is_empty() {
        name = plain.split_whitespace().next()?.chars().take(MADE).collect();
    }
    let name = name.trim_start_matches(|letter: char| !letter.is_alphanumeric()).trim_end_matches([' ', '-', '.', '\u{b7}', '_']).to_owned();
    let mut free = std::iter::once(name.clone()).chain((2..).map(|number| format!("{name} {number}")));
    free.find(|name| !taken.contains(name)).filter(|_| !name.is_empty())
}

pub struct Editor {
    /// The automation that is changed; `None` for a new one.
    before: Option<Row>,
    /// What it does.
    field: Entity<Composer>,
    name: Entity<InputState>,
    way: Way,
    date: Entity<InputState>,
    time: Entity<InputState>,
    days: Week,
    every: u32,
    minute: Entity<InputState>,
    line: Entity<InputState>,
    may: May,
    route: Option<RouteLabel>,
    /// The model and the rights of its agent are still being read.
    reads: Option<Task<()>>,
    /// The person has pressed Save, so what is missing is said.
    tried: bool,
    pub(super) saving: bool,
    _subscriptions: Vec<Subscription>,
}

impl Editor {
    pub(super) fn new(before: Option<Row>, offers: &Offers, core: Option<&Core>, window: &mut Window, cx: &mut Context<AutomationsView>) -> Self {
        let placeholder = t(cx, "e.g. Sum up new issues and PRs every morning");
        let field = cx.new(|cx| Composer::in_form(placeholder, window, cx));
        let mut text = |value: String| cx.new(|cx| InputState::new(window, cx).default_value(value));
        let zone = before.as_ref().map_or_else(|| zone_of(None), |row| row.zone);
        let (mut way, mut days, mut every) = (Way::Daily, [true, false, true, false, true, false, false], 3);
        let tomorrow = Local::now().date_naive().succ_opt().unwrap_or_default();
        let (mut date, mut time, mut minute, mut line) = (tomorrow, "09:00".to_owned(), "0".to_owned(), String::new());
        match before.as_ref().map(|row| &row.when) {
            Some(When::Once(at)) => {
                let at = at.with_timezone(&zone);
                (way, date, time) = (Way::Once, at.date_naive(), at.format("%H:%M").to_string());
            }
            Some(When::Days { days: chosen, hour, minute }) => {
                (days, time) = (*chosen, format!("{hour:02}:{minute:02}"));
                way = match *chosen {
                    ALL_DAYS => Way::Daily,
                    WEEKDAYS => Way::Weekdays,
                    _ => Way::Days,
                };
            }
            Some(When::Hours { every: hours, minute: past }) => (way, every, minute) = (Way::Hours, *hours, past.to_string()),
            Some(When::Line(written)) => (way, line) = (Way::Line, written.clone()),
            None => {}
        }
        let (date, time, minute, line) = (text(date.to_string()), text(time), text(minute), text(line));
        let name = text(before.as_ref().map(|row| row.name.clone()).unwrap_or_default());
        let mut subscriptions: Vec<Subscription> = [&name, &date, &time, &minute, &line]
            .into_iter()
            .map(|state| {
                cx.subscribe(state, |_, _, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        cx.notify();
                    }
                })
            })
            .collect();
        subscriptions.push(cx.subscribe_in(&field, window, |view, field, event: &ComposerEvent, window, cx| match event {
            ComposerEvent::PickFolder => view.pick_folder(window, cx),
            ComposerEvent::Place(place) => view.set_place(field, place.clone(), cx),
            _ => cx.notify(),
        }));
        let picker = field.read(cx).picker().clone();
        subscriptions.push(cx.subscribe(&picker, |view, _, event: &PickerEvent, cx| match event {
            PickerEvent::Opened => cx.emit(AutomationsEvent::ReadModels),
            PickerEvent::Providers => cx.emit(AutomationsEvent::Providers),
            PickerEvent::Picked(route) => {
                if let Some(editor) = &mut view.editor {
                    editor.route = Some(route.label());
                    editor.offer(&view.offers, view.core.as_ref(), cx);
                }
                cx.notify();
            }
            PickerEvent::Default(_) | PickerEvent::Unset => {}
        }));
        let place = match &before {
            Some(row) => Some(row.folder.clone().map_or(Place::NoProject, Place::Folder)),
            None => offers.place.clone(),
        };
        field.update(cx, |field, cx| {
            field.set_place(place, offers.recent.clone(), cx);
            if let Some(row) = &before {
                field.take_back(Prompt { text: row.words.clone(), attachments: files_of(&row.files), lost: false }, window, cx);
            }
            field.focus(window, cx);
        });
        let route = if before.as_ref().is_some_and(Row::is_own) { None } else { offers.route.clone() };
        let mut editor = Editor {
            before,
            field,
            name,
            way,
            date,
            time,
            days,
            every,
            minute,
            line,
            may: May::default(),
            route,
            reads: None,
            tried: false,
            saving: false,
            _subscriptions: subscriptions,
        };
        editor.connected(core, cx);
        editor.offer(offers, core, cx);
        editor
    }

    /// Reads what the agent of an automation has, which the list does not say.
    pub(super) fn connected(&mut self, core: Option<&Core>, cx: &mut Context<AutomationsView>) {
        self.saving = false;
        let own = self.before.as_ref().filter(|row| row.is_own() && self.route.is_none());
        let Some((row, core)) = own.zip(core) else { return };
        let asked = core.spawn(Core::automations_agent(core.client.clone(), row.agent.clone()));
        self.reads = Some(cx.spawn(async move |this, cx| {
            let answer = asked.await;
            let _ = this.update(cx, |view, cx| {
                let Some(editor) = &mut view.editor else { return };
                editor.reads = None;
                match answer {
                    Some(Ok(Agent { route, may })) => (editor.route, editor.may) = (route.or_else(|| view.offers.route.clone()), may),
                    // It is saved with what the form says, whatever that was before.
                    Some(Err(error)) => {
                        editor.route = view.offers.route.clone();
                        view.fail("What this automation may do could not be read. Check it before you save.", &error, cx);
                    }
                    None => {}
                }
                if let Some(editor) = &view.editor {
                    editor.offer(&view.offers, view.core.as_ref(), cx);
                }
                cx.notify();
            });
        }));
    }

    /// Hands the field what it offers.
    pub(super) fn offer(&self, offers: &Offers, core: Option<&Core>, cx: &mut Context<AutomationsView>) {
        let blocked = core.is_none().then(|| t(cx, "Not connected"));
        self.field.update(cx, |field, cx| {
            let place = field.place().cloned().or_else(|| offers.place.clone());
            field.set_work(core, None, place.as_ref().and_then(Place::folder), cx);
            field.set_blocked(blocked, cx);
            field.set_place(place, offers.recent.clone(), cx);
            field.picker().update(cx, |picker, cx| {
                picker.set_routes(self.route.clone(), offers.route.clone(), cx);
                picker.set_models(offers.models.clone(), offers.names.clone(), cx);
            });
        });
    }

    fn zone(&self) -> ScheduleZone {
        self.before.as_ref().map_or_else(|| zone_of(None), |row| row.zone)
    }

    /// When it is to run, or what is wrong with what was written for that.
    fn when(&self, cx: &App) -> Result<When, &'static str> {
        let text = |state: &Entity<InputState>| state.read(cx).value().trim().to_owned();
        let time = || read_time(&text(&self.time)).ok_or(NO_TIME);
        let on = |days: Week| time().map(|(hour, minute)| When::Days { days, hour, minute });
        match self.way {
            Way::Once => {
                let now = Utc::now();
                let date = read_date(&text(&self.date), now.with_timezone(&self.zone()).date_naive()).ok_or(NO_DATE)?;
                let at = moment(date, time()?, self.zone()).ok_or(LEFT_OUT)?;
                if at > now { Ok(When::Once(at)) } else { Err(PAST) }
            }
            Way::Daily => on(ALL_DAYS),
            Way::Weekdays => on(WEEKDAYS),
            Way::Days if self.days == [false; 7] => Err(NO_DAY),
            Way::Days => on(self.days),
            Way::Hours => {
                let minute = text(&self.minute).parse().ok().filter(|minute| *minute < 60).ok_or(NO_MINUTE)?;
                Ok(When::Hours { every: self.every, minute })
            }
            Way::Line => {
                let line = text(&self.line);
                let fields = line.split_whitespace().count();
                // What the form has a way for is kept in its words.
                let when = When::of_line(&line);
                if when.is_valid() {
                    Ok(when)
                } else if (5..=6).contains(&fields) {
                    Err("Invalid cron expression.")
                } else {
                    Err("Invalid cron expression. Use 5 or 6 fields.")
                }
            }
        }
    }

    /// The names that it cannot have.
    fn taken(&self, names: &[String]) -> Vec<String> {
        names.iter().filter(|name| self.before.as_ref().is_none_or(|row| row.name != **name)).cloned().collect()
    }

    /// Its name as it was typed, or one that is made from what it does.
    fn named(&self, names: &[String], cx: &App) -> Option<String> {
        let typed = self.name.read(cx).value().trim().to_owned();
        if typed.is_empty() { name_from(&self.field.read(cx).text(cx), &self.taken(names)) } else { Some(typed) }
    }

    /// What is missing or wrong but for the time.
    fn fault(&self, names: &[String], cx: &App) -> Option<&'static str> {
        let field = self.field.read(cx);
        if field.text(cx).trim().is_empty() {
            return Some(NO_WORDS);
        }
        if self.route.is_none() && self.reads.is_none() && !field.picker().read(cx).has_route() {
            return Some(NO_MODEL);
        }
        name_fault(&self.named(names, cx).unwrap_or_default(), &self.taken(names))
    }

    /// What is to be saved, and the automation in whose place. `None` when something is missing, which the form says from then on.
    pub(super) fn draft(&mut self, names: &[String], cx: &App) -> Option<(Draft, Option<Row>)> {
        self.tried = true;
        if self.saving || self.reads.is_some() || self.fault(names, cx).is_some() {
            return None;
        }
        let when = self.when(cx).ok()?;
        let prompt = self.field.read(cx).unsent(cx);
        let route = self.field.read(cx).picker().read(cx).route_in_use().as_ref().map(RoutePick::value);
        let draft = Draft {
            name: self.named(names, cx)?,
            words: prompt.text.trim().to_owned(),
            files: prompt.attachments.iter().map(kept_file).collect(),
            when,
            folder: self.field.read(cx).place().and_then(Place::folder).map(str::to_owned),
            route,
            may: self.may,
            // One whose single run has been is on still, and runs again at its new time.
            on: self.before.as_ref().is_none_or(|row| row.on || row.alone),
        };
        self.saving = true;
        Some((draft, self.before.clone()))
    }
}

/// One of several choices beside each other, of which one or more hold.
fn choice(id: impl Into<ElementId>, label: SharedString, chosen: bool, app: &AppTheme) -> Stateful<Div> {
    let ring = app.border_strong;
    let plate = div().id(id).h(px(28.)).px(px(10.)).flex().flex_none().items_center().rounded(app.radius_md).border_1().border_color(transparent_black());
    let plate = plate.tab_index(0).focus_visible(move |style| style.border_color(ring)).cursor_pointer().text_size(app.font_ui).whitespace_nowrap();
    let plate = plate.role(Role::Button).aria_label(label.clone()).child(label);
    match chosen {
        true => plate.bg(app.text).text_color(app.sheet).font_weight(fonts::LABEL),
        false => plate.bg(app.hover).text_color(app.text_soft).hover(|style| style.bg(app.pressed).text_color(app.text)),
    }
}

impl AutomationsView {
    fn pick_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(field) = self.editor.as_ref().map(|editor| editor.field.clone()) else { return };
        let paths = cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: false, prompt: None });
        cx.spawn_in(window, async move |this, cx| {
            let picked = paths.await;
            let _ = this.update(cx, |view, cx| match picked {
                Ok(Ok(Some(paths))) => {
                    if let Some(folder) = paths.first() {
                        view.set_place(&field, Place::Folder(folder.display().to_string()), cx);
                    }
                }
                Ok(Err(error)) => {
                    log::warn!("picking a folder failed: {error}");
                    view.error = Some((SharedString::from(error.to_string()), None));
                    cx.notify();
                }
                _ => {}
            });
        })
        .detach();
    }

    fn set_place(&mut self, field: &Entity<Composer>, place: Place, cx: &mut Context<Self>) {
        let (core, recent) = (self.core.clone(), self.offers.recent.clone());
        field.update(cx, |field, cx| {
            field.set_work(core.as_ref(), None, place.folder(), cx);
            field.set_place(Some(place), recent, cx);
        });
        cx.notify();
    }

    /// Changes what the form holds.
    fn write(&mut self, change: impl FnOnce(&mut Editor), cx: &mut Context<Self>) {
        if let Some(editor) = &mut self.editor {
            change(editor);
            cx.notify();
        }
    }

    fn times(&self, editor: &Editor, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let strings = cx.global::<I18n>().0;
        let ways = WAYS.map(|(way, label)| {
            choice(label, t(cx, label), editor.way == way, app).on_click(cx.listener(move |view, _, _, cx| {
                view.write(
                    |editor| {
                        // The line begins with what was chosen before, for whoever wants to change that.
                        editor.way = way;
                    },
                    cx,
                );
            }))
        });
        let field = |state: &Entity<InputState>, wide: f32| div().w(px(wide)).flex_none().child(widgets::field(state, app));
        let beside = |words: SharedString| widgets::muted(words, app).flex_none();
        let line = || h_flex().w_full().flex_wrap().gap(px(8.));
        let time = |cx: &App| h_flex().gap(px(8.)).child(beside(t(cx, "Time"))).child(field(&editor.time, 92.));
        let fields = match editor.way {
            Way::Once => {
                let today = Utc::now().with_timezone(&editor.zone()).date_naive();
                let day = |id: &'static str, label: &str, date: Option<NaiveDate>, cx: &mut Context<Self>| {
                    let written = date.unwrap_or_default().to_string();
                    let chosen = editor.date.read(cx).value().as_ref() == written;
                    choice(id, t(cx, label), chosen, app).on_click(cx.listener(move |view, _, window, cx| {
                        if let Some(editor) = &view.editor {
                            editor.date.update(cx, |date, cx| date.set_value(written.clone(), window, cx));
                        }
                        cx.notify();
                    }))
                };
                let (today, tomorrow) = (day("today", "Today", Some(today), cx), day("tomorrow", "Tomorrow", today.succ_opt(), cx));
                line().child(field(&editor.date, 118.)).child(today).child(tomorrow).child(time(cx))
            }
            Way::Daily | Way::Weekdays => line().child(time(cx)),
            Way::Days => {
                let days = (0..7).map(|day| {
                    choice(("day", day), short_day(&strings, day).into(), editor.days[day], app)
                        .on_click(cx.listener(move |view, _, _, cx| view.write(|editor| editor.days[day] = !editor.days[day], cx)))
                });
                line().child(h_flex().flex_wrap().gap(px(4.)).children(days.collect::<Vec<_>>())).child(time(cx))
            }
            Way::Hours => {
                let every = EVERY.iter().map(|every| {
                    let every = *every;
                    let label = if every == 1 { strings.t("Hourly").into_owned() } else { strings.t_with("{{hours}}h", &[("hours", Arg::Int(every.into()))]) };
                    choice(("every", every as usize), label.into(), editor.every == every, app)
                        .on_click(cx.listener(move |view, _, _, cx| view.write(|editor| editor.every = every, cx)))
                });
                let every = h_flex().flex_wrap().gap(px(4.)).children(every.collect::<Vec<_>>());
                line().child(every).child(h_flex().gap(px(8.)).child(beside(t(cx, "Minute"))).child(field(&editor.minute, 64.)))
            }
            Way::Line => line().child(div().w_full().max_w(px(320.)).code_font(cx).child(widgets::field(&editor.line, app))),
        };
        let when = editor.when(cx);
        let said = match &when {
            Ok(when) => self.said(when, editor.zone(), app, cx),
            Err(fault) => {
                // Nobody has written a line yet, so nothing is wrong with it.
                let begun = editor.way != Way::Line || !editor.line.read(cx).value().trim().is_empty() || editor.tried;
                let hint = t(cx, "Minute, hour, day of the month, month and day of the week, as in 30 8 * * 1-5");
                let words = if begun { t(cx, fault) } else { hint };
                widgets::muted(words, app).when(begun, |line| line.text_color(app.danger)).into_any_element()
            }
        };
        let away = editor.before.as_ref().and_then(|row| row.zone_name.as_ref()).filter(|_| editor.zone() != zone_of(None));
        let away = away.map(|zone| widgets::muted(t_with(cx, "The times are those of {{zone}}.", &[("zone", Arg::Str(zone))]), app));
        widgets::section(t(cx, "When"), None, false, app)
            .child(h_flex().w_full().flex_wrap().gap(px(4.)).children(ways))
            .child(fields)
            .child(said)
            .children(away)
            .into_any_element()
    }

    /// What was chosen in words, and the next three times.
    fn said(&self, when: &When, zone: ScheduleZone, app: &AppTheme, cx: &App) -> AnyElement {
        let (strings, now) = (cx.global::<I18n>().0, Utc::now());
        let next: Vec<DateTime<Utc>> = when.next(3, now, zone);
        let words = when.words(&strings, now, zone).map(|words| widgets::facts_in_lines(words.into_iter().map(fact)));
        if next.is_empty() {
            return widgets::muted(t(cx, "There is no such day, so it would never run."), app).text_color(app.danger).into_any_element();
        }
        let words = words.map(|words| words.text_size(app.font_ui).line_height(app.line_ui).text_color(app.text).font_weight(fonts::LABEL));
        if matches!(when, When::Once(_)) {
            return v_flex().children(words).into_any_element();
        }
        let times = next.iter().map(|at| day_and_time(&strings, *at, now, zone)).collect::<Vec<_>>().join(", ");
        let times = widgets::muted(t_with(cx, "Next: {{times}}", &[("times", Arg::Str(&times))]), app);
        v_flex().gap(px(2.)).children(words).child(times).into_any_element()
    }

    /// What happens without a question. Whoever is asked in another task is not asked here.
    fn rights(&self, editor: &Editor, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let ready = editor.reads.is_none();
        let toggle = |id: &'static str, title: &str, help: &str, on: bool, set: fn(&mut May, bool), last: bool, cx: &mut Context<Self>| {
            let switch = Switch::new(id).checked(on).disabled(!ready).accessibility_label(t(cx, title));
            let switch = switch.on_click(cx.listener(move |view, on: &bool, _, cx| view.write(|editor| set(&mut editor.may, *on), cx)));
            widgets::setting(t(cx, title), Some(t(cx, help)), switch, last, app)
        };
        let about = "A run asks nobody. What waits for your approval in another task is done here at once.";
        let edit = "Without it a run has no tools that change files. It can still run commands, and a command can change files.";
        let send = "Sends messages and mail, comments, publishes, submits forms on web pages, and moves mail to the trash.";
        let never = "Payments are always refused, and so is deleting for good what is not on this computer, such as a repository. The commands on your \
            forbidden list do not run either, and auto mode judges here too when it is on.";
        let waits = "If the agent asks a question anyway, the run waits for your answer, and the automation does not run again before that. Coy tells the \
            agent not to ask.";
        let edits = toggle("may-edit", "Change files", edit, editor.may.edit, |may, on| may.edit = on, false, cx);
        let sends = toggle("may-send", "Send and publish", send, editor.may.send, |may, on| may.send = on, false, cx);
        let head = widgets::section(t(cx, "What a run may do"), Some(t(cx, about)), true, app).pb(px(0.));
        let notes = v_flex().w_full().py(px(14.)).gap(px(8.)).child(widgets::muted(t(cx, never), app));
        let notes = notes.child(widgets::warning_notice(t(cx, waits), app));
        v_flex().w_full().child(head).child(edits).child(sends).child(notes).into_any_element()
    }

    pub(super) fn form(&self, editor: &Editor, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let names: Vec<String> = self.rows.iter().flatten().map(|row| row.name.clone()).collect();
        let made = editor.name.read(cx).value().trim().is_empty().then(|| editor.named(&names, cx)).flatten();
        let fault = editor.fault(&names, cx);
        // What was typed as a name is judged at once, and what is missing once somebody wants to save.
        let of_name = fault.filter(|fault| [TAKEN, LONG, SIGNS].contains(fault));
        let missing = fault.filter(|_| editor.tried && of_name.is_none());
        let made = made.map(|made| t_with(cx, "Without a name it is called “{{name}}”.", &[("name", Arg::Str(&made))]));
        let under = of_name.map(|fault| widgets::muted(t(cx, fault), app).text_color(app.danger)).or_else(|| made.map(|made| widgets::muted(made, app)));
        let name = widgets::section(t(cx, "Name"), None, false, app).child(div().w_full().max_w(px(420.)).child(widgets::field(&editor.name, app)));
        let rows = vec![name.children(under).into_any_element(), self.times(editor, app, cx), self.rights(editor, app, cx)];
        let ready = self.core.is_some() && !editor.saving && editor.reads.is_none();
        let cancel = widgets::button("give-up", t(cx, "Cancel"), Look::Plain, !editor.saving, app)
            .on_click(cx.listener(|view, _, window, cx| view.close_editor(window, cx)));
        let save = widgets::button("save-automation", t(cx, if editor.saving { "Saving…" } else { "Save" }), Look::Primary, ready, app)
            .when(ready, |button| button.on_click(cx.listener(|view, _, window, cx| view.save(window, cx))));
        let delete = editor.before.as_ref().map(|row| {
            let name = row.name.clone();
            widgets::button("delete-automation", t(cx, "Delete"), Look::Danger, ready, app)
                .when(ready, |button| button.on_click(cx.listener(move |view, _, window, cx| view.ask_delete(&name, window, cx))))
        });
        let missing = missing.map(|missing| widgets::muted(t(cx, missing), app).text_color(app.danger));
        let error = self.error.clone().map(|(what, detail)| widgets::error_notice(what, detail, app));
        let needs = widgets::notice("needs", Weight::Quiet, t(cx, NEEDS), [widgets::muted(t(cx, self.made_up_for(editor)), app).into_any_element()], app);
        let buttons = h_flex().w_full().flex_wrap().gap(px(8.)).children(delete).child(div().flex_1()).children(missing).child(cancel).child(save);
        v_flex().w_full().gap(px(12.)).child(editor.field.clone()).child(widgets::card(rows, app)).child(needs).children(error).child(buttons)
    }

    /// What becomes of a time at which Coy was closed.
    fn made_up_for(&self, editor: &Editor) -> &'static str {
        match editor.way {
            Way::Once => "If Coy is closed at that time, it runs as soon as Coy is opened again.",
            _ => "A time at which Coy is closed is not made up for. It runs again at the next one.",
        }
    }

    /// The band over the form: the way back, and what is written.
    pub(super) fn form_title(&self, editor: &Editor, cx: &App) -> SharedString {
        editor.before.as_ref().map_or_else(|| t(cx, "New automation"), |row| row.name.clone().into())
    }

    /// The session with the runs of the automation that is open in the form.
    pub(super) fn form_row<'a>(&'a self, editor: &'a Editor) -> Option<&'a Row> {
        let name = &editor.before.as_ref()?.name;
        self.rows.iter().flatten().find(|row| row.name == *name)
    }
}

/// What has to be so for an automation to run.
pub(super) const NEEDS: &str = "It runs only while Coy is open and the computer is awake. The window can be minimized.";

pub(super) fn icon(name: IconName, ink: Hsla) -> Icon {
    Icon::new(name).size(px(13.)).flex_none().text_color(ink)
}

#[cfg(test)]
mod tests {
    use super::{LEFT_OUT, LONG, MADE, NEEDS, NO_DATE, NO_DAY, NO_MINUTE, NO_MODEL, NO_TIME, NO_WORDS, PAST, SIGNS, TAKEN, WAYS, name_fault, name_from};

    #[test]
    fn a_name_is_made_from_what_it_does() {
        let none: Vec<String> = Vec::new();
        assert_eq!(name_from("새 이슈를 살펴보고, 중요한 것을 알려 줘!", &none).as_deref(), Some("새 이슈를 살펴보고 중요한 것을 알려 줘"));
        assert_eq!(name_from("\n - Try the build again (all targets)\nand more", &none).as_deref(), Some("Try the build again all targets"));
        assert_eq!(name_from("Look", &["Look".into(), "Look 2".into()]).as_deref(), Some("Look 3"));
        assert_eq!((name_from("", &none), name_from("…!?", &none)), (None, None));
        for words in ["a".repeat(300), "낱말 ".repeat(60), "https://example.com/a?b=c#d".into(), "@src/main.rs 를 고쳐 줘".into()] {
            let name = name_from(&words, &none).unwrap();
            assert_eq!(name_fault(&name, &none), None, "{name}");
            assert!(name.chars().count() <= MADE);
        }
    }

    #[test]
    fn a_name_that_the_core_refuses_is_told_beforehand() {
        let taken = ["아침 점검".to_owned()];
        assert_eq!(name_fault("Morning check · 2", &taken), None);
        assert_eq!(name_fault("아침 점검", &taken), Some(TAKEN));
        assert_eq!([name_fault("", &taken), name_fault("-a", &taken), name_fault("a/b", &taken), name_fault("a!", &taken)], [Some(SIGNS); 4]);
        assert_eq!(name_fault(&"가".repeat(65), &taken), Some(LONG));
    }

    #[test]
    fn the_words_in_tables_are_in_the_catalogs() {
        let faults = [NO_TIME, NO_DATE, LEFT_OUT, PAST, NO_DAY, NO_MINUTE, NO_WORDS, NO_MODEL, TAKEN, LONG, SIGNS, NEEDS];
        let others = ["Invalid cron expression.", "Invalid cron expression. Use 5 or 6 fields.", "Today", "Tomorrow"];
        let keys = WAYS.iter().map(|(_, label)| *label).chain(faults).chain(others);
        assert_eq!(crate::strings::tests::untranslated(keys), Vec::<String>::new());
    }
}
