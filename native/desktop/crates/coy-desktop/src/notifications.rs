//! The system's notifications: what the core has the desktop show, and the Settings page that chooses what is told
//! (notification-panel.tsx). The core decides when: at the end of a reply, a question or an approval in a session that the
//! person is not looking at, and not in the quiet hours. The settings are this PC's entry in its `notifications` section; a
//! value that was never set has its default.

use std::ops::RangeInclusive;
use std::rc::Rc;

use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::select::{Select, SelectEvent, SelectItem, SelectState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use mixdog_protocol::SectionName;
use mixdog_protocol::config::{NotificationDevicePreferences, NotificationEvents, NotificationQuietDays, NotificationScope};
use serde_json::{Value, json};

use crate::connection::Core;
use crate::strings::{WIRE, t};
use crate::theme::AppTheme;
use crate::widgets::{self, Look};

pub const SECTION: &str = "notifications";

/// One notification: about which session, and its two texts.
#[derive(Debug, PartialEq, Eq)]
pub struct Shown {
    /// Empty for a test.
    pub thread: String,
    pub title: String,
    pub body: String,
}

impl Shown {
    /// From the params of `host/notification/show`.
    pub fn read(params: &Value) -> Option<Self> {
        let text = |key: &str| params[key].as_str().unwrap_or_default().to_owned();
        let mut shown = Shown { thread: text("threadId"), title: text("title"), body: text("body") };
        // Of a session that waits the core says both in the title: which one, and for what. That is a sentence, and a name may have the dot, too.
        if shown.body.is_empty()
            && let Some((name, waits)) = shown.title.rsplit_once(WIRE).filter(|(_, waits)| waits.ends_with(['.', '。']))
        {
            (shown.title, shown.body) = (name.to_owned(), waits.to_owned());
        }
        (!shown.title.is_empty() || !shown.body.is_empty()).then_some(shown)
    }
}

/// This PC's settings in the core's section.
pub fn preferences(core: &Core) -> NotificationDevicePreferences {
    read(core.section(SectionName::Config, Some(SECTION)).as_ref())
}

fn read(section: Option<&Value>) -> NotificationDevicePreferences {
    section.and_then(|section| serde_json::from_value(section["devices"]["pc"].clone()).ok()).unwrap_or_default()
}

fn scope_name(scope: NotificationScope) -> (&'static str, &'static str) {
    match scope {
        NotificationScope::All => ("all", "All conversations"),
        NotificationScope::Bots => ("bots", "Bot chats only"),
        NotificationScope::Off => ("off", "Off"),
    }
}

/// The scopes to choose from. Coy has no bot chats yet: that scope is there for who has it from Mixdog.
fn scopes(chosen: NotificationScope) -> Vec<NotificationScope> {
    [NotificationScope::All, NotificationScope::Bots, NotificationScope::Off]
        .into_iter()
        .filter(|scope| *scope != NotificationScope::Bots || chosen == NotificationScope::Bots)
        .collect()
}

/// The events: the setting's name, the title, what it means, and whether it is on.
type Event = (&'static str, &'static str, Option<&'static str>, fn(&NotificationEvents) -> bool);

const EVENTS: [Event; 4] = [
    ("finished", "When a reply finishes", None, |events| events.finished),
    ("question", "When a question arrives", Some("The agent stopped to wait for your answer."), |events| events.question),
    ("approval", "When an approval is requested", None, |events| events.approval),
    ("error", "When a turn stops on an error", None, |events| events.error),
];

/// The two times of the quiet hours: the setting's name and what the field is called.
const TIMES: [(&str, &str); 2] = [("start", "Quiet hours start"), ("end", "Quiet hours end")];

/// A time of day as the core stores it. A person may leave a zero out or type the colon of an East Asian keyboard; `None` for
/// what is no time.
fn clock(typed: &str) -> Option<String> {
    let typed = typed.trim().replace('：', ":");
    let (hours, minutes) = typed.split_once(':')?;
    let number = |text: &str, digits: RangeInclusive<usize>, below: u8| {
        let whole = digits.contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_digit());
        text.parse::<u8>().ok().filter(|number| whole && *number < below)
    };
    Some(format!("{:02}:{:02}", number(hours, 1..=2, 24)?, number(minutes, 2..=2, 60)?))
}

/// The days that quiet hours can be on: the setting's value and its name.
#[derive(Clone)]
struct Days(NotificationQuietDays, SharedString);

const DAYS: [(NotificationQuietDays, &str); 3] =
    [(NotificationQuietDays::Every, "Every day"), (NotificationQuietDays::Weekdays, "Weekdays"), (NotificationQuietDays::Weekends, "Weekends")];

impl SelectItem for Days {
    type Value = NotificationQuietDays;

    fn title(&self) -> SharedString {
        self.1.clone()
    }

    fn value(&self) -> &Self::Value {
        &self.0
    }
}

/// What a time field holds.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Typed {
    /// The time that holds.
    Saved,
    /// Something that is not saved yet.
    Open,
    /// Something that is no time.
    NoTime,
}

/// The controls of the quiet hours that hold what is typed or chosen in them.
#[derive(Clone)]
struct QuietControls {
    times: [Entity<InputState>; 2],
    days: Entity<SelectState<Vec<Days>>>,
    _subscriptions: Rc<[Subscription; 3]>,
}

pub struct NotificationsPanel {
    core: Option<Core>,
    saved: NotificationDevicePreferences,
    /// Made when the page is first drawn.
    quiet: Option<QuietControls>,
    typed: [Typed; 2],
    error: Option<SharedString>,
    /// How the last test went.
    tested: Option<bool>,
}

impl NotificationsPanel {
    pub fn new(core: Option<Core>, cx: &mut Context<Self>) -> Self {
        let saved = NotificationDevicePreferences::default();
        let mut panel = NotificationsPanel { core: None, saved, quiet: None, typed: [Typed::Saved; 2], error: None, tested: None };
        panel.set_core(core, cx);
        panel
    }

    pub fn set_core(&mut self, core: Option<Core>, cx: &mut Context<Self>) {
        self.core = core;
        self.section_changed(cx);
    }

    pub fn section_changed(&mut self, cx: &mut Context<Self>) {
        self.saved = self.core.as_ref().map(preferences).unwrap_or_default();
        cx.notify();
    }

    /// Writes what `changed` names of this PC's settings. The section comes back with it, or as it was when the write failed.
    fn write(&mut self, changed: Value, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else { return };
        let writing = core.spawn(Core::write_notifications(core.client.clone(), changed));
        self.error = None;
        cx.spawn(async move |this, cx| {
            let answer = writing.await;
            let _ = this.update(cx, |panel, cx| {
                if let Some(Err(error)) = answer {
                    log::warn!("writing {SECTION} failed: {error}");
                    panel.error = Some(SharedString::from(crate::account::error_text(&error)));
                }
                panel.section_changed(cx);
            });
        })
        .detach();
        cx.notify();
    }

    fn test(&mut self, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else { return };
        let testing = core.spawn(Core::test_notification(core.client.clone()));
        self.tested = None;
        cx.spawn(async move |this, cx| {
            let sent = matches!(testing.await, Some(Ok(true)));
            let _ = this.update(cx, |panel, cx| {
                panel.tested = Some(sent);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn quiet_controls(window: &mut Window, cx: &mut Context<Self>) -> QuietControls {
        let times = TIMES.map(|_| cx.new(|cx| InputState::new(window, cx)));
        let items = DAYS.map(|(days, name)| Days(days, t(cx, name))).to_vec();
        let days = cx.new(|cx| SelectState::new(items, None, window, cx));
        let typed = |at: usize, cx: &mut Context<Self>| {
            cx.subscribe_in(&times[at], window, move |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    this.typed[at] = Typed::Open;
                    cx.notify();
                }
                InputEvent::PressEnter { .. } | InputEvent::Blur => this.save_time(at, window, cx),
                InputEvent::Focus => {}
            })
        };
        let subscriptions = [
            typed(0, cx),
            typed(1, cx),
            cx.subscribe(&days, |this, _, event: &SelectEvent<Vec<Days>>, cx| {
                if let SelectEvent::Confirm(Some(days)) = event {
                    this.saved.quiet_hours.days = *days;
                    this.write(json!({ "quietHours": { "days": days } }), cx);
                }
            }),
        ];
        QuietControls { times, days, _subscriptions: Rc::new(subscriptions) }
    }

    fn quiet_time(&mut self, at: usize) -> &mut String {
        if at == 0 { &mut self.saved.quiet_hours.start } else { &mut self.saved.quiet_hours.end }
    }

    /// Saves what was typed in a field. What is no time stays in it, with a line that says so.
    fn save_time(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(field) = self.quiet.as_ref().map(|quiet| quiet.times[at].clone()).filter(|_| self.typed[at] == Typed::Open) else { return };
        let time = clock(&field.read(cx).value());
        self.typed[at] = if time.is_some() { Typed::Saved } else { Typed::NoTime };
        cx.notify();
        let Some(time) = time else { return };
        // As the core writes it: 8:00 becomes 08:00.
        field.update(cx, |field, cx| field.set_value(time.clone(), window, cx));
        if *self.quiet_time(at) != time {
            self.quiet_time(at).clone_from(&time);
            self.write(json!({ "quietHours": { TIMES[at].0: time } }), cx);
        }
    }

    /// The controls, showing what holds, but for a field with something typed that is not saved.
    fn quiet_now(&mut self, window: &mut Window, cx: &mut Context<Self>) -> QuietControls {
        let quiet = self.quiet.get_or_insert_with(|| Self::quiet_controls(window, cx)).clone();
        let saved = &self.saved.quiet_hours;
        for ((field, time), typed) in quiet.times.iter().zip([&saved.start, &saved.end]).zip(self.typed) {
            if typed == Typed::Saved && field.read(cx).value() != time.as_str() {
                field.update(cx, |field, cx| field.set_value(time.clone(), window, cx));
            }
        }
        if quiet.days.read(cx).selected_value() != Some(&saved.days) {
            quiet.days.update(cx, |list, cx| list.set_selected_value(&saved.days, window, cx));
        }
        quiet
    }

    /// Escape gives a field back the time that holds.
    fn time_field(&self, at: usize, field: &Entity<InputState>, enabled: bool, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let input = Input::new(field).aria_label(t(cx, TIMES[at].1)).disabled(!enabled).appearance(false).bordered(false);
        div()
            .w(px(72.))
            .h(px(32.))
            .rounded(app.radius_md)
            .bg(app.bg_base)
            .border_1()
            .border_color(if self.typed[at] == Typed::NoTime { app.danger } else { app.border })
            .child(input.h(px(30.)).text_size(app.font_ui))
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key != "escape" || event.keystroke.modifiers.modified() {
                    return;
                }
                cx.stop_propagation();
                this.typed[at] = Typed::Saved;
                cx.notify();
            }))
    }

    fn quiet_hours(&mut self, told: bool, app: &AppTheme, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let quiet = self.quiet_now(window, cx);
        let saved = &self.saved.quiet_hours;
        let set = |name: &str, on: bool| json!({ "quietHours": { name: on } });
        let on = self.switch("enabled", saved.enabled, told, set, cx);
        let waiting = self.switch("allowWaiting", saved.allow_waiting, told, set, cx);
        let whole_day = (saved.start == saved.end).then(|| t(cx, "Start and end are the same, so this is the whole day."));
        let [start, end] = [0, 1].map(|at| self.time_field(at, &quiet.times[at], told, app, cx));
        let times = h_flex().gap(px(8.)).child(start).child(div().text_color(app.text_muted).child("–")).child(end);
        let no_time = self.typed.contains(&Typed::NoTime).then(|| {
            let text = t(cx, "Not saved. Write the time like 23:00 or 08:30.");
            div().max_w(px(200.)).text_right().text_size(app.font_meta).line_height(app.line_meta).text_color(app.danger).child(text)
        });
        let days = div().w(px(150.)).child(Select::new(&quiet.days).id("quiet-days").accessibility_label(t(cx, "Days")).disabled(!told));
        vec![
            widgets::setting(t(cx, "Use quiet hours"), Some(t(cx, "In these hours Coy shows no notification and does not flash the taskbar.")), on, false, app),
            widgets::setting(t(cx, "Time"), whole_day, v_flex().items_end().gap(px(6.)).child(times).children(no_time), false, app),
            widgets::setting(t(cx, "Days"), Some(t(cx, "What counts is the day on which the quiet hours start.")), days, false, app),
            widgets::setting(
                t(cx, "Still notify questions and approvals"),
                Some(t(cx, "Only when the agent stopped to wait for your answer.")),
                waiting,
                true,
                app,
            ),
        ]
    }

    fn switch(&self, name: &'static str, on: bool, enabled: bool, change: fn(&str, bool) -> Value, cx: &mut Context<Self>) -> Switch {
        Switch::new(name).checked(on).disabled(!enabled).on_click(cx.listener(move |this, on: &bool, _, cx| this.write(change(name, *on), cx)))
    }
}

impl Render for NotificationsPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let connected = self.core.is_some();
        let scope = self.saved.scope;
        let choices = scopes(scope).into_iter().map(|choice| {
            let (value, label) = scope_name(choice);
            let look = if choice == scope { Look::Primary } else { Look::Plain };
            widgets::action(value, t(cx, label), look, connected, &app)
                .when(connected, |button| button.on_click(cx.listener(move |this, _, _, cx| this.write(json!({ "scope": value }), cx))))
        });
        let choices = h_flex().gap(px(6.)).children(choices.collect::<Vec<_>>());
        let told = connected && scope != NotificationScope::Off;
        let mut events = vec![widgets::setting(t(cx, "Notification scope"), None, choices, false, &app)];
        for (at, (name, title, about, on)) in EVENTS.into_iter().enumerate() {
            let switch = self.switch(name, on(&self.saved.events), told, |name, on| json!({ "events": { name: on } }), cx);
            events.push(widgets::setting(t(cx, title), about.map(|about| t(cx, about)), switch, at + 1 == EVENTS.len(), &app));
        }
        let quiet = self.quiet_hours(told, &app, window, cx);
        let flash = self.switch("taskbarFlash", self.saved.taskbar_flash, told, |name, on| json!({ name: on }), cx);
        let test = widgets::action("test-notification", t(cx, "Send"), Look::Plain, connected, &app)
            .when(connected, |button| button.on_click(cx.listener(|this, _, _, cx| this.test(cx))));
        let help = t(cx, "Send a test notification with current settings.");
        let here = vec![
            widgets::setting(t(cx, "Taskbar flash"), None, flash, false, &app),
            widgets::setting(t(cx, "Send test notification"), Some(help), test, true, &app),
        ];
        v_flex()
            .w_full()
            .gap(px(24.))
            .children(self.error.clone().map(|detail| widgets::error_notice(t(cx, "Couldn't save notification settings."), Some(detail), &app)))
            .child(widgets::group(t(cx, "What to notify"), None, events, &app))
            .child(widgets::group(t(cx, "Quiet hours"), None, quiet, &app))
            .child(widgets::group(t(cx, "On this PC"), None, here, &app))
            .children(self.tested.map(|sent| {
                if sent {
                    widgets::success_notice(t(cx, "Test notification sent."), &app)
                } else {
                    widgets::error_notice(t(cx, "Could not send the test notification."), None, &app)
                }
            }))
    }
}

#[cfg(test)]
mod tests {
    use coy_i18n::{Locale, Strings};
    use mixdog_protocol::config::NotificationScope;
    use serde_json::json;

    use super::{DAYS, EVENTS, Shown, TIMES, clock, read, scope_name, scopes};
    use crate::settings::Category;

    #[test]
    fn the_page_is_named_in_the_catalogs() {
        let ko = Strings::new(Locale::Ko);
        let scopes = [NotificationScope::All, NotificationScope::Bots, NotificationScope::Off].map(|scope| scope_name(scope).1);
        let events = EVENTS.iter().flat_map(|(_, title, about, _)| [Some(*title), *about]).flatten();
        let quiet = DAYS.map(|(_, name)| name).into_iter().chain(TIMES.map(|(_, name)| name));
        for text in events.chain(scopes).chain(quiet).chain([Category::Notifications.label()]) {
            assert_ne!(ko.t(text), text);
        }
    }

    #[test]
    fn a_setting_that_was_never_made_has_its_default() {
        let fresh = read(None);
        assert_eq!((fresh.scope, fresh.taskbar_flash), (NotificationScope::All, true));
        assert_eq!(EVENTS.map(|(.., on)| on(&fresh.events)), [true, true, true, false]);
        let some = read(Some(&json!({ "devices": { "pc": { "events": { "finished": false } }, "phone": { "scope": "off" } } })));
        assert_eq!(EVENTS.map(|(.., on)| on(&some.events)), [false, true, true, false]);
        assert_eq!(some.scope, NotificationScope::All);
        assert_eq!(read(Some(&json!({ "devices": { "pc": "broken" } }))), fresh);
    }

    #[test]
    fn a_scope_that_coy_does_not_offer_is_shown_to_who_has_it() {
        assert_eq!(scopes(NotificationScope::All), [NotificationScope::All, NotificationScope::Off]);
        assert_eq!(scopes(NotificationScope::Bots).len(), 3);
    }

    #[test]
    fn a_time_is_saved_as_the_core_writes_it_and_anything_else_is_not() {
        for (typed, time) in [("23:00", "23:00"), (" 8:05 ", "08:05"), ("0:00", "00:00"), ("23：30", "23:30")] {
            assert_eq!(clock(typed).as_deref(), Some(time), "{typed}");
        }
        for typed in ["", "23", "24:00", "12:60", "8:5", "008:00", "+8:00", "11:00 PM", "오후 11:00", "8:00:00", "12:3٣"] {
            assert_eq!(clock(typed), None, "{typed}");
        }
    }

    #[test]
    fn quiet_hours_have_the_cores_defaults() {
        let quiet = read(Some(&json!({ "devices": { "pc": { "quietHours": { "end": "07:00", "days": "weekdays" } } } }))).quiet_hours;
        assert_eq!((quiet.enabled, quiet.start.as_str(), quiet.end.as_str(), quiet.allow_waiting), (false, "23:00", "07:00", false));
        assert_eq!(quiet.days, DAYS[1].0);
    }

    #[test]
    fn a_notification_says_something() {
        let shown = Shown::read(&json!({ "threadId": "sess_a", "title": "Fix the build", "body": "Done.", "sound": "soft-rise", "volume": 100.0 }));
        assert_eq!(shown, Some(Shown { thread: "sess_a".into(), title: "Fix the build".into(), body: "Done.".into() }));
        let waits = Shown::read(&json!({ "threadId": "sess_a", "title": "a \u{b7} b \u{b7} Waiting for your approval.", "body": "" })).unwrap();
        assert_eq!((waits.title.as_str(), waits.body.as_str()), ("a \u{b7} b", "Waiting for your approval."));
        let named = Shown::read(&json!({ "threadId": "sess_a", "title": "a \u{b7} b", "body": "" })).unwrap();
        assert_eq!((named.title.as_str(), named.body.as_str()), ("a \u{b7} b", ""));
        assert_eq!(Shown::read(&json!({ "threadId": "sess_a" })), None);
        assert_eq!(Shown::read(&json!({ "threadId": "", "title": "Coy", "body": "" })).map(|shown| shown.thread), Some(String::new()));
    }
}
