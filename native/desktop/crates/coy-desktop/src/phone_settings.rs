//! Settings, Phone: from here a person connects a phone, and here they see which phones may come in. Whoever has just heard of the app
//! gets one button. Whoever has lost a phone gets it out with three presses and is told that it is out. All else is rare, and small.
//!
//! [`state`] has what the page knows and what follows from it. This is how it looks, and the way to the core.

mod outside;
mod state;

use std::collections::BTreeSet;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use coy_i18n::{Arg, Strings};
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants};
use gpui_kit::component::input::{InputEvent, InputState, NumberInput};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable, Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use mixdog_app_protocol::v2::reach::{ReachListening, ReachPhoneState};
use mixdog_app_server_client::{CallOptions, ClientError, ProtocolClient, RpcNotification};
use serde_json::{Value, json};

use crate::account::error_text;
use crate::confirm::{Question, ask, ask_name};
use crate::connection::Core;
use crate::fonts::{self, CodeText};
use crate::provider_model::Tone;
use crate::strings::{I18n, elapsed, t, t_with};
use crate::theme::AppTheme;
use crate::widgets::{self, Fact, Look, fact};

use outside::{EXAMPLE, Typed};
use state::{Ask, Notice, PORTS, Page, Refusal, Remedy, Step, Told, beside, port_of};

/// The pages of Windows' settings that Microsoft names for this (https://learn.microsoft.com/windows/apps/develop/launch/launch-settings):
/// the firewall is behind the first, and whether a network is private behind the second.
const WINDOWS_PAGES: [(&str, &str, &str); 2] = [
    ("open-windows-security", "Open Windows Security", "ms-settings:windowsdefender"),
    ("open-network-settings", "Open network settings", "ms-settings:network-status"),
];

const UNREAD: &str = "Couldn't load settings.";

/// What happens after the button, in the order in which it does. The second says that the screen is covered before it is.
const STEPS: [&str; 3] = [
    "Connect the phone to the same network (Wi-Fi) as this computer, then open Coy on it.",
    "A QR code appears over the whole screen. Scan it with Coy on the phone.",
    "Check that the phone and this computer show the same number, then press [They match] here.",
];

/// A port is saved once the person has not changed it for this long, or has left the field.
const RESTS: Duration = Duration::from_millis(700);

/// How long a phone that was just paired is marked.
const FRESH: Duration = Duration::from_secs(10);

/// How often the page counts anew how long ago a phone was there.
const TICK: Duration = Duration::from_secs(30);

pub struct PhonePanel {
    core: Option<Core>,
    /// Counts the connections: an answer of an earlier one says nothing about this one.
    link: usize,
    page: Page,
    port: Entity<InputState>,
    /// The port in the place of one that another program has, and for which one it was offered.
    other: Entity<InputState>,
    offered: Option<u16>,
    /// The port that the person has forwarded on the router, and the address by which they know that it is reached.
    outside_port: Entity<InputState>,
    address: Entity<InputState>,
    resting: Option<Task<()>>,
    details: bool,
    /// The notices whose system message is open.
    messages: BTreeSet<&'static str>,
    /// The page was opened again since the state was read.
    shown: bool,
    /// Where Tab starts. Without it, nothing has the focus once the button that was pressed is gone, and the keys go nowhere.
    focus: FocusHandle,
    refocus: bool,
    window: AnyWindowHandle,
    _ticking: Task<()>,
    _subscriptions: [Subscription; 4],
}

/// What a step may change that the page has to follow.
struct Before {
    /// The field of the port holds something that is not saved.
    typed: bool,
    way_typed: Typed,
    /// The way in from other networks was shut already, and another way could help.
    another_way: bool,
    step: Step,
    alarm: Option<Instant>,
    answer: Option<Instant>,
}

/// The code by which the core refuses, and its words.
fn refusal(error: &ClientError) -> Refusal {
    let code = match error {
        ClientError::Rpc(body) => body.data.as_ref().and_then(|data| data["code"].as_str()).unwrap_or_default().to_owned(),
        _ => String::new(),
    };
    Refusal { code, text: error_text(error) }
}

/// How the pairing screen is to look: as this window does.
fn look(cx: &App) -> Value {
    let theme = match AppTheme::global(cx).mode {
        coy_theme::Mode::Dark => "dark",
        coy_theme::Mode::Light => "light",
    };
    json!({ "theme": theme, "locale": cx.global::<I18n>().0.locale().tag(), "reducedMotion": cx.reduce_motion() })
}

/// Whether the system asks the person about the network when Coy first opens a port. The step for it can be looked at elsewhere too.
fn system_asks() -> bool {
    cfg!(windows) || cfg!(debug_assertions) && std::env::var_os("COY_DESKTOP_AS_ON_WINDOWS").is_some()
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| u64::try_from(since.as_millis()).unwrap_or(u64::MAX))
}

/// How long ago something was, in the largest unit alone: whoever looks for the phone they lost needs no seconds. `None` for just now.
fn ago(at: u64, now: u64, strings: &Strings) -> Option<String> {
    let ago = now.saturating_sub(at);
    let unit = [86_400_000, 3_600_000, 60_000].into_iter().find(|unit| ago >= *unit)?;
    Some(elapsed(strings, ago / unit * unit))
}

/// When the phone was there last.
fn last_there(phone: &ReachPhoneState, now: u64, strings: &Strings) -> String {
    let Some(at) = phone.last_seen_at else { return strings.t("Has not connected yet").into_owned() };
    match ago(at, now, strings) {
        Some(time) => strings.t_with("Last connected {{time}} ago", &[("time", Arg::Str(&time))]),
        None => strings.t("Last connected just now").into_owned(),
    }
}

/// Five digits between the two buttons of the field, in a large text too: 22690 without its end is another port.
fn port_width(app: &AppTheme) -> Pixels {
    px(48.) + app.font_ui * (80. / 14.)
}

/// The model, unless the name says it already.
fn model_beside(phone: &ReachPhoneState) -> Option<&str> {
    let plain = |text: &str| text.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
    let model = plain(&phone.model);
    (!model.is_empty() && !plain(&phone.name).contains(&model)).then_some(phone.model.trim())
}

impl PhonePanel {
    pub fn new(core: Option<Core>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        // Without bounds: the field would make the nearest port of whatever stands in it when it is left, and `port_of` takes it for none.
        let field = |window: &mut Window, cx: &mut Context<Self>| cx.new(|cx| InputState::new(window, cx).step(1.));
        let (port, other, outside_port) = (field(window, cx), field(window, cx), field(window, cx));
        let address = cx.new(|cx| InputState::new(window, cx).placeholder(EXAMPLE));
        let subscriptions = [
            cx.subscribe_in(&port, window, |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => this.port_typed(window, cx),
                InputEvent::Blur | InputEvent::PressEnter { .. } => this.save_port(true, window, cx),
                InputEvent::Focus => {}
            }),
            cx.subscribe_in(&other, window, |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => cx.notify(),
                InputEvent::PressEnter { .. } => this.use_other_port(window, cx),
                InputEvent::Blur | InputEvent::Focus => {}
            }),
            cx.subscribe_in(&outside_port, window, |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => cx.notify(),
                InputEvent::PressEnter { .. } => this.apply_way(window, cx),
                InputEvent::Blur | InputEvent::Focus => {}
            }),
            cx.subscribe_in(&address, window, |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    this.page.types_address();
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => this.apply_way(window, cx),
                InputEvent::Blur | InputEvent::Focus => {}
            }),
        ];
        let ticking = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        });
        let mut panel = PhonePanel {
            core: None,
            link: 0,
            page: Page::default(),
            port,
            other,
            offered: None,
            outside_port,
            address,
            resting: None,
            details: false,
            messages: BTreeSet::new(),
            shown: false,
            focus: cx.focus_handle(),
            refocus: true,
            window: window.window_handle(),
            _ticking: ticking,
            _subscriptions: subscriptions,
        };
        panel.set_core(core, window, cx);
        panel
    }

    pub fn set_core(&mut self, core: Option<Core>, window: &mut Window, cx: &mut Context<Self>) {
        self.link += 1;
        self.core = core;
        self.resting = None;
        self.page.relink();
        self.reread(window, cx);
    }

    /// The page is shown again.
    pub fn shown(&mut self, cx: &mut Context<Self>) {
        (self.shown, self.refocus) = (true, true);
        cx.notify();
    }

    /// Another page is shown.
    pub fn left(&mut self, cx: &mut Context<Self>) {
        let (panel, window) = (cx.entity(), self.window);
        // Whoever leaves a page does not always have the window at hand.
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, cx| {
                panel.update(cx, |panel, cx| {
                    panel.change(window, cx, Page::left);
                    // What was typed and not applied is forgotten.
                    panel.show_way(Typed::default(), window, cx);
                });
            });
        });
    }

    /// Asks how it stands, at first and where news may have been missed.
    pub fn reread(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.change(window, cx, |page| vec![page.reread()]);
    }

    /// What the core tells of the phones without being asked.
    pub fn told(&mut self, notification: &RpcNotification, window: &mut Window, cx: &mut Context<Self>) {
        let params = notification.params.clone().unwrap_or_default();
        match notification.method.as_str() {
            "reach/updated" => match Told::read(params) {
                Ok(told) => self.change(window, cx, |page| page.updated(told, Instant::now())),
                Err(error) => log::warn!("the state of the phones does not read: {error}"),
            },
            "reach/pairing/updated" => match serde_json::from_value(params) {
                Ok(update) => {
                    self.change(window, cx, |page| page.pairing(&update));
                    if let Some(phone) = update.phone {
                        self.mark(phone.id, cx);
                    }
                }
                Err(error) => log::warn!("the news of a pairing does not read: {error}"),
            },
            _ => {}
        }
    }

    /// Takes the mark off the phone that was just paired, after a while.
    fn mark(&self, id: String, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(FRESH).await;
            let _ = this.update(cx, |panel, cx| {
                panel.page.seen(&id);
                cx.notify();
            });
        })
        .detach();
    }

    /// Everything that happens to the page goes through here: the step itself, the calls that it asks for, and the fields after it.
    fn change(&mut self, window: &mut Window, cx: &mut Context<Self>, step: impl FnOnce(&mut Page) -> Vec<Ask>) {
        let before = Before {
            typed: self.port_unsaved(cx),
            way_typed: self.typed(cx),
            another_way: self.page.needs_another_way(),
            step: self.page.step().clone(),
            alarm: self.page.alarm_at(),
            answer: self.page.answer_due(),
        };
        let asks = step(&mut self.page);
        self.changed(&before, asks, window, cx);
    }

    fn changed(&mut self, before: &Before, asks: Vec<Ask>, window: &mut Window, cx: &mut Context<Self>) {
        for ask in asks {
            self.send(ask, window, cx);
        }
        if !before.typed {
            self.show_port(window, cx);
        }
        self.offer_port(window, cx);
        self.show_way(before.way_typed, window, cx);
        // The notice says to choose another way below. It stays open then: the choice is not to go away under the hand that makes it.
        self.details |= self.page.needs_another_way() && !before.another_way;
        // The button that had the focus has gone with its step.
        self.refocus |= *self.page.step() != before.step;
        if let Some(due) = self.page.alarm_at().filter(|due| Some(*due) != before.alarm) {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(due.saturating_duration_since(Instant::now()) + Duration::from_millis(50)).await;
                let _ = this.update(cx, |_, cx| cx.notify());
            })
            .detach();
        }
        if let Some(due) = self.page.answer_due().filter(|due| Some(*due) != before.answer) {
            cx.spawn_in(window, async move |this, cx| {
                cx.background_executor().timer(due.saturating_duration_since(Instant::now())).await;
                let _ = this.update_in(cx, |panel, window, cx| panel.change(window, cx, |page| page.waited(due.max(Instant::now()))));
            })
            .detach();
        }
        cx.notify();
    }

    fn send(&mut self, asked: Ask, window: &mut Window, cx: &mut Context<Self>) {
        let Some(core) = &self.core else { return };
        let (link, news, client) = (self.link, self.page.news(), core.client.clone());
        let (method, params) = asked.call(|| look(cx));
        let calling = core.spawn(async move { client.call_raw(method, params, CallOptions::default()).await });
        cx.spawn_in(window, async move |this, cx| {
            let Some(answer) = calling.await else { return };
            if let Err(error) = &answer {
                log::warn!("{method}: {error}");
            }
            let _ = this.update_in(cx, |panel, window, cx| {
                if panel.link == link {
                    panel.change(window, cx, |page| page.answered(&asked, news, answer.map_err(|error| refusal(&error)), Instant::now()));
                }
            });
        })
        .detach();
    }

    // ── the port ──

    /// The field holds another port than the core.
    fn port_unsaved(&self, cx: &App) -> bool {
        self.page.port().is_some() && port_of(&self.port.read(cx).value()) != self.page.port()
    }

    fn show_port(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(port) = self.page.port().map(|port| port.to_string()) else { return };
        self.port.update(cx, |field, cx| {
            if field.value() != port.as_str() {
                field.set_value(port, window, cx);
            }
        });
    }

    fn port_typed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.resting = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(RESTS).await;
            let _ = this.update_in(cx, |panel, window, cx| panel.save_port(false, window, cx));
        }));
        cx.notify();
    }

    /// Saves what the field holds, when it is a port. When the person is `done` with it, the field shows the port that holds.
    fn save_port(&mut self, done: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.resting = None;
        let typed = port_of(&self.port.read(cx).value()).filter(|_| self.port_unsaved(cx));
        if let Some(port) = typed.filter(|_| self.core.is_some() && self.page.port_is_free()) {
            self.change(window, cx, |page| page.set_port(port));
        }
        if done {
            self.show_port(window, cx);
            cx.notify();
        }
    }

    /// Puts another port into the field of the notice, once for each port that could not be had.
    fn offer_port(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let lacking = self.page.notices(Instant::now()).iter().any(|notice| notice.remedy == Some(Remedy::OtherPort));
        let port = self.page.port().filter(|_| lacking);
        if port != self.offered
            && let Some(port) = port
        {
            self.other.update(cx, |field, cx| field.set_value(beside(port).to_string(), window, cx));
        }
        self.offered = port;
    }

    fn other_port(&self, cx: &App) -> Option<u16> {
        port_of(&self.other.read(cx).value()).filter(|port| Some(*port) != self.page.port() && self.page.port_is_free())
    }

    fn use_other_port(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(port) = self.other_port(cx) {
            self.change(window, cx, |page| page.set_port(port));
        }
    }

    // ── what is asked first ──

    fn ask_remove(&mut self, id: String, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let about = t_with(cx, "“{{name}}” is disconnected at once. To come back, it has to be connected again with a QR code.", &[("name", Arg::Str(name))]);
        let question = Question { title: t(cx, "Remove phone"), about, confirm: t(cx, "Remove"), look: ButtonVariant::Danger };
        let panel = cx.entity().downgrade();
        ask(question, window, cx, move |window, cx| {
            let _ = panel.update(cx, |panel, cx| panel.change(window, cx, |page| page.remove(&id)));
        });
    }

    fn ask_remove_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let names = self.page.phones().iter().map(|phone| phone.name.as_str()).collect::<Vec<_>>().join(", ");
        let about = t_with(cx, "These phones are removed: {{names}}. After that they can be connected again.", &[("names", Arg::Str(&names))]);
        let question = Question { title: t(cx, "Remove all phones"), about, confirm: t(cx, "Remove"), look: ButtonVariant::Danger };
        let panel = cx.entity().downgrade();
        ask(question, window, cx, move |window, cx| {
            let _ = panel.update(cx, |panel, cx| panel.change(window, cx, Page::remove_all));
        });
    }

    fn ask_rename(&mut self, id: String, name: SharedString, window: &mut Window, cx: &mut Context<Self>) {
        let panel = cx.entity().downgrade();
        ask_name(t(cx, "Rename phone"), name, window, cx, move |name, window, cx| {
            let _ = panel.update(cx, |panel, cx| panel.change(window, cx, |page| page.rename(&id, &name)));
        });
    }

    fn remedy(&mut self, remedy: Remedy, window: &mut Window, cx: &mut Context<Self>) {
        match remedy {
            Remedy::OtherPort => self.use_other_port(window, cx),
            Remedy::SaveSettings | Remedy::KeepSettings => self.change(window, cx, Page::save_settings),
            Remedy::StoreAgain => self.change(window, cx, Page::store_again),
            Remedy::RemoveAll => self.ask_remove_all(window, cx),
            // It has two buttons, each with a page of its own.
            Remedy::Firewall => {}
        }
    }

    // ── what is on the page ──

    fn notice(&self, notice: &Notice, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let args: Vec<(&str, Arg<'_>)> = notice.args.iter().map(|(name, value)| (*name, Arg::Str(value.as_str()))).collect();
        let text = t_with(cx, notice.text, &args);
        let connected = self.core.is_some();
        let button = |label: &str, look: Look, enabled: bool, cx: &mut Context<Self>| {
            let remedy = notice.remedy;
            widgets::button(SharedString::from(format!("remedy-{}", notice.id)), t(cx, label), look, enabled, app)
                .when(enabled, |button| button.on_click(cx.listener(move |this, _, window, cx| remedy.into_iter().for_each(|it| this.remedy(it, window, cx)))))
        };
        let remedy = notice.remedy.map(|remedy| match remedy {
            Remedy::OtherPort => {
                let ready = connected && self.other_port(cx).is_some();
                let label = t(cx, "Port");
                let field = NumberInput::new(&self.other).small().h(px(28.)).disabled(!connected).accessibility_label(label);
                let use_it = button("Use this port", Look::Plain, ready, cx);
                let after = (!self.page.phones().is_empty()).then(|| self.after_port(app, cx));
                let row = h_flex().flex_wrap().gap(px(8.)).child(h_flex().w(port_width(app)).child(field)).child(use_it);
                v_flex().gap(px(6.)).child(row).children(after)
            }
            Remedy::SaveSettings | Remedy::StoreAgain => h_flex().child(button("Save again", Look::Plain, connected, cx)),
            Remedy::KeepSettings => h_flex().child(button("Save these settings", Look::Plain, connected, cx)),
            Remedy::Firewall => h_flex().flex_wrap().gap(px(8.)).children(
                WINDOWS_PAGES.map(|(id, label, page)| widgets::button(id, t(cx, label), Look::Plain, true, app).on_click(move |_, _, cx| cx.open_url(page))),
            ),
            Remedy::RemoveAll => h_flex().child(button("Remove all phones…", Look::Danger, connected && !self.page.phones().is_empty(), cx)),
        });
        let message = notice.detail.clone().map(|detail| {
            let (id, open) = (notice.id, self.messages.contains(notice.id));
            let title = widgets::fold(SharedString::from(format!("message-{id}")), t(cx, "System message"), open, app)
                .text_size(app.font_meta)
                .line_height(app.line_meta)
                .font_weight(fonts::BODY)
                .text_color(app.text_soft)
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !this.messages.remove(id) {
                        this.messages.insert(id);
                    }
                    cx.notify();
                }));
            // The words of a system are of any length.
            let words = open.then(|| widgets::muted(detail, app).code_font(cx).pl(px(15.)).line_clamp(8));
            v_flex().w_full().min_w_0().child(h_flex().child(title)).children(words)
        });
        let below = remedy.map(IntoElement::into_any_element).into_iter().chain(message.map(IntoElement::into_any_element));
        widgets::notice(SharedString::from(format!("notice-{}", notice.id)), notice.weight, text, below, app).into_any_element()
    }

    /// What another port means for the phones that know this one.
    fn after_port(&self, app: &AppTheme, cx: &App) -> Div {
        widgets::muted(t(cx, "After the port is changed, phones that are already paired may have to be connected again with a QR code."), app)
    }

    /// Nothing is paired yet: what the app is for, what happens next, and the button.
    fn first(&self, app: &AppTheme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let lead = t(cx, "With Coy on your phone you can go on with the conversations of this computer, start tasks and answer approvals.");
        let lead = div().text_size(app.font_body).line_height(app.line_body).text_color(app.text).child(lead);
        let steps = STEPS.iter().enumerate().map(|(at, step)| {
            let number = div()
                .size(px(22.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .bg(app.hover)
                .text_size(app.font_meta)
                .font_weight(fonts::LABEL)
                .text_color(app.text_soft)
                .child(SharedString::from((at + 1).to_string()));
            let copy = div().flex_1().min_w_0().text_size(app.font_ui).line_height(app.line_ui).text_color(app.text).child(t(cx, step));
            h_flex()
                .w_full()
                .items_start()
                .py(px(14.))
                .gap(px(12.))
                .when(at + 1 < STEPS.len(), |row| row.border_b_1().border_color(app.border_muted))
                .child(div().h(app.line_ui).flex().items_center().flex_none().child(number))
                .child(copy)
                .into_any_element()
        });
        let card = widgets::card(steps.collect(), app);
        let calm = (*self.page.step() == Step::Rest)
            .then(|| widgets::muted(t(cx, "Your windows stay open behind the QR code. Press Esc to return to them at any time."), app).into_any_element());
        let connect = v_flex().w_full().gap(px(10.)).child(self.connect("Connect a phone", Look::Primary, app, cx)).children(calm);
        vec![lead.into_any_element(), card.into_any_element(), connect.into_any_element()]
    }

    /// The button for another phone, and in its place what has become of the press.
    fn connect(&self, label: &'static str, look: Look, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let connected = self.core.is_some();
        let cancel = |cx: &mut Context<Self>| {
            widgets::button("cancel-phone", t(cx, "Cancel"), Look::Plain, connected, app)
                .when(connected, |button| button.on_click(cx.listener(|this, _, window, cx| this.change(window, cx, Page::cancel))))
                .into_any_element()
        };
        let (title, about, buttons) = match self.page.step() {
            Step::Rest => {
                let ready = connected && self.page.takes_phones();
                let button = widgets::button("connect-phone", t(cx, label), look, ready, app)
                    .when(ready, |button| button.on_click(cx.listener(|this, _, window, cx| this.change(window, cx, |page| page.connect(system_asks())))));
                return h_flex().child(button).into_any_element();
            }
            Step::Opening => (t(cx, "Opening the port for the phone…"), None, vec![cancel(cx)]),
            Step::Firewall => {
                let about = t(
                    cx,
                    "Windows may ask whether Coy may use the network. The QR code would cover that window, so answer it first. If no window appears, go on.",
                );
                let go_on = widgets::button("go-on", t(cx, "Continue"), Look::Primary, connected, app)
                    .when(connected, |button| button.on_click(cx.listener(|this, _, window, cx| this.change(window, cx, Page::go_on))));
                (t(cx, "If a Windows security window appears, press [Allow]"), Some(about), vec![cancel(cx), go_on.into_any_element()])
            }
            Step::Starting => (t(cx, "Opening the pairing screen…"), None, Vec::new()),
            Step::Open(_) => {
                (t(cx, "The pairing screen is open"), Some(t(cx, "Go on there. When the phone is connected, it appears on this page.")), vec![cancel(cx)])
            }
        };
        let title = div().text_size(app.font_ui).line_height(app.line_ui).font_weight(fonts::LABEL).text_color(app.text).child(title);
        let buttons = (!buttons.is_empty()).then(|| h_flex().flex_none().gap(px(8.)).children(buttons));
        let copy = v_flex().flex_1().min_w(px(220.)).gap(px(4.)).child(title).children(about.map(|about| widgets::muted(about, app)));
        // In a narrow window the buttons go under the words.
        let row = h_flex().w_full().flex_wrap().py(px(14.)).gap_x(px(24.)).gap_y(px(10.)).child(copy).children(buttons);
        widgets::card(vec![row.into_any_element()], app).into_any_element()
    }

    /// Phones are paired: whether they may come in, which they are, and the rare rest.
    fn phones(&self, app: &AppTheme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let on = self.page.enabled();
        let switch = Switch::new("let-phones-connect")
            .checked(on)
            .disabled(self.core.is_none())
            .on_click(cx.listener(|this, on: &bool, window, cx| this.change(window, cx, |page| page.allow(*on))));
        let price = t(cx, "Your phone can connect to this computer only while Coy is open or waits in the tray.");
        let outside = self.outside(app, cx);
        let access = widgets::setting(t(cx, "Let phones connect"), Some(price), switch, outside.is_none(), app);
        let access = widgets::card([access].into_iter().chain(outside).collect(), app);

        let count = self.page.phones().len();
        let rows = self.page.phones().iter().enumerate().map(|(at, phone)| self.row(phone, (at == 0, at + 1 == count), app, cx)).collect();
        let out = self.page.just_removed(Instant::now()).map(|name| self.removed(name, app, cx));
        let shut = (!on).then(|| widgets::muted(t(cx, "No phone can connect now. The phones stay in the list."), app));
        let list = v_flex()
            .w_full()
            .gap(px(12.))
            .child(widgets::group(t(cx, "Paired phones"), None, rows, app))
            .children(shut)
            .children(out)
            .child(self.connect("Connect another phone", Look::Plain, app, cx));
        vec![access.into_any_element(), list.into_any_element(), self.details(app, cx)]
    }

    /// The phone is out, told where it was.
    fn removed(&self, name: &str, app: &AppTheme, cx: &App) -> AnyElement {
        let text = t_with(cx, "“{{name}}” was removed and can no longer connect to this computer.", &[("name", Arg::Str(name))]);
        let icon = div().h(app.line_ui).flex().items_center().flex_none().child(Icon::new(IconName::Check).size(px(14.)).text_color(app.success));
        let words = div().flex_1().min_w_0().text_size(app.font_ui).line_height(app.line_ui).text_color(app.text_soft).child(text);
        h_flex().w_full().items_start().gap(px(8.)).child(icon).child(words).into_any_element()
    }

    fn row(&self, phone: &ReachPhoneState, (first, last): (bool, bool), app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let strings = cx.global::<I18n>().0;
        let (going, fresh) = (self.page.is_going(&phone.id), self.page.is_fresh(&phone.id));
        let connected = phone.connected && !going;
        let pills =
            [fresh.then(|| widgets::pill(t(cx, "Just added"), Tone::Positive, app)), connected.then(|| widgets::pill(t(cx, "Connected"), Tone::Positive, app))];
        let there = match (going, connected) {
            (true, _) => Some(strings.t("Removing…").into_owned()),
            (false, true) => None,
            // It was paired a moment ago: that it has not been there since says nothing.
            (false, false) if fresh && phone.last_seen_at.is_none() => None,
            (false, false) => Some(last_there(phone, now_ms(), &strings)),
        };
        let about: Vec<Fact> = model_beside(phone).map(str::to_owned).into_iter().chain(there).map(fact).collect();
        let name = SharedString::from(phone.name.clone());
        let title =
            div().min_w_0().truncate().text_size(app.font_ui).line_height(app.line_ui).font_weight(fonts::LABEL).text_color(app.text).child(name.clone());
        let copy = v_flex()
            .flex_1()
            .min_w_0()
            .gap(px(2.))
            .child(h_flex().min_w_0().gap(px(8.)).child(title).children(pills.into_iter().flatten()))
            .children((!about.is_empty()).then(|| widgets::quiet(widgets::facts_in_lines(about), app)));
        let (panel, id) = (cx.entity().downgrade(), phone.id.clone());
        let (rename, remove) = (t(cx, "Rename…"), t(cx, "Remove…"));
        let menu = Button::new(SharedString::from(format!("phone-more-{id}")))
            .ghost()
            .size(px(28.))
            .icon(Icon::new(IconName::Ellipsis).size(px(16.)).text_color(app.icon_muted))
            .tooltip(t(cx, "More actions"))
            .accessibility_label(t(cx, "More actions"))
            .disabled(self.core.is_none() || going)
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                type Act = fn(&mut PhonePanel, String, SharedString, &mut Window, &mut Context<PhonePanel>);
                let item = |label: &SharedString, act: Act| {
                    let (panel, id, name) = (panel.clone(), id.clone(), name.clone());
                    PopupMenuItem::new(label.clone()).on_click(move |_, window, cx| {
                        let _ = panel.update(cx, |panel, cx| act(panel, id.clone(), name.clone(), window, cx));
                    })
                };
                menu.item(item(&rename, Self::ask_rename))
                    .separator()
                    .item(item(&remove, |panel, id, name, window, cx| panel.ask_remove(id, &name, window, cx)).danger())
            });
        let line = h_flex()
            .w_full()
            .min_h(px(56.))
            .py(px(10.))
            .gap(px(16.))
            .when(!last, |row| row.border_b_1().border_color(app.border_muted))
            .child(copy)
            .child(menu);
        // The mark of a new one reaches from edge to edge of the card, inside its border and its round corners.
        let round = app.radius_lg - px(1.);
        div()
            .mx(px(-20.))
            .px(px(20.))
            .when(fresh, |row| row.bg(app.hover))
            .when(first, |row| row.rounded_t(round))
            .when(last, |row| row.rounded_b(round))
            .child(line)
            .into_any_element()
    }

    /// The way in from other networks, the port and the addresses, folded away: few will ever need them.
    fn details(&self, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let unsaved = self.port_unsaved(cx);
        // A port that was typed and not saved is not folded away.
        let open = self.details || unsaved;
        let title = widgets::fold("connection-details", t(cx, "Connection details"), open, app).on_click(cx.listener(move |this, _, _, cx| {
            this.details = !open;
            cx.notify();
        }));
        let Some(held) = self.page.state().filter(|_| open) else { return h_flex().child(title).into_any_element() };
        let none = port_of(&self.port.read(cx).value()).is_none();
        let range = t_with(
            cx,
            "A number from {{least}} to {{most}}.",
            &[("least", Arg::Str(&PORTS.start().to_string())), ("most", Arg::Str(&PORTS.end().to_string()))],
        );
        let help = v_flex().gap(px(2.)).child(widgets::muted(range, app).when(none, |range| range.text_color(app.danger))).child(self.after_port(app, cx));
        let ready = self.core.is_some() && self.page.port_is_free();
        let field = NumberInput::new(&self.port).small().h(px(28.)).disabled(!ready).accessibility_label(t(cx, "Port"));
        let label = |text: SharedString| div().text_size(app.font_ui).line_height(app.line_ui).font_weight(fonts::LABEL).text_color(app.text).child(text);
        // While the port is asked for above, one field is enough.
        let port = self.offered.is_none().then(|| {
            h_flex()
                .w_full()
                .flex_wrap()
                .py(px(14.))
                .gap_x(px(24.))
                .gap_y(px(10.))
                .border_b_1()
                .border_color(app.border_muted)
                .child(v_flex().flex_1().min_w(px(220.)).gap(px(4.)).child(label(t(cx, "Port"))).child(help))
                .child(h_flex().flex_none().w(port_width(app)).child(field))
                .into_any_element()
        });
        let addresses = &held.listener.addresses;
        let found = if !addresses.is_empty() {
            let lines = addresses.iter().map(|address| {
                div()
                    .min_w_0()
                    .code_font(cx)
                    .text_size(app.font_code)
                    .line_height(app.line_ui)
                    .text_color(app.text_soft)
                    .child(SharedString::from(address.clone()))
            });
            v_flex().w_full().min_w_0().children(lines)
        } else if held.listener.state == ReachListening::Listening {
            widgets::muted(t(cx, "This computer is not connected to a network."), app)
        } else {
            widgets::muted(t(cx, "The addresses appear here while phones can connect."), app)
        };
        let help = widgets::muted(t(cx, "Where a phone finds this computer while both are in the same network."), app);
        let copy = v_flex().gap(px(4.)).child(label(t(cx, "Addresses of this computer"))).child(help);
        let addresses = v_flex().w_full().py(px(14.)).gap(px(8.)).child(copy).child(found).into_any_element();
        let card = widgets::card(self.way_row(app, cx).into_iter().chain(port).chain([addresses]).collect(), app);
        v_flex().w_full().gap(px(12.)).child(h_flex().child(title)).child(card).into_any_element()
    }
}

impl Render for PhonePanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if std::mem::take(&mut self.shown) {
            self.reread(window, cx);
        }
        if std::mem::take(&mut self.refocus) {
            let focus = self.focus.clone();
            window.defer(cx, move |window, cx| window.focus(&focus, cx));
        }
        let app = AppTheme::global(cx).clone();
        let page = v_flex().track_focus(&self.focus).w_full().gap(px(24.));
        let unread = self.page.unread().map(|detail| widgets::error_notice(t(cx, UNREAD), Some(SharedString::from(detail.to_owned())), &app));
        if self.page.state().is_none() {
            let waiting = t(cx, if self.core.is_some() { "Loading…" } else { "Not connected" });
            let card = widgets::card(vec![div().py(px(20.)).child(widgets::muted(waiting, &app)).into_any_element()], &app);
            return if unread.is_some() { page.children(unread) } else { page.child(card) };
        }
        let notices: Vec<AnyElement> = self.page.notices(Instant::now()).iter().map(|notice| self.notice(notice, &app, cx)).collect();
        let none = self.page.phones().is_empty();
        // The list in which it stood is gone too.
        let out = self.page.just_removed(Instant::now()).filter(|_| none).map(|name| self.removed(name, &app, cx));
        let over =
            (unread.is_some() || out.is_some() || !notices.is_empty()).then(|| v_flex().w_full().gap(px(10.)).children(unread).children(notices).children(out));
        page.children(over).children(if none { self.first(&app, cx) } else { self.phones(&app, cx) })
    }
}

#[cfg(test)]
mod tests {
    use coy_i18n::{Locale, Strings};
    use mixdog_app_protocol::v2::reach::ReachPhoneState;
    use mixdog_app_server_client::ClientError;
    use serde_json::json;

    use super::{Refusal, STEPS, UNREAD, WINDOWS_PAGES, last_there, model_beside, refusal};

    const NOW: u64 = 1_790_000_000_000;

    fn phone(name: &str, model: &str, last_seen_at: Option<u64>) -> ReachPhoneState {
        ReachPhoneState { id: "a".into(), name: name.into(), model: model.into(), paired_at: NOW, last_seen_at, connected: false }
    }

    #[test]
    fn a_phone_says_when_it_was_there_in_one_unit() {
        let (ko, en) = (Strings::new(Locale::Ko), Strings::new(Locale::En));
        let ago = |ms: u64, strings: &Strings| last_there(&phone("One", "", Some(NOW - ms)), NOW, strings);
        assert_eq!(ago(59_000, &en), "Last connected just now");
        assert_eq!(ago(61_000, &en), "Last connected 1m ago");
        assert_eq!(ago(3 * 3_600_000 + 59 * 60_000, &en), "Last connected 3h ago");
        assert_eq!(ago(3 * 86_400_000 + 5 * 3_600_000, &en), "Last connected 3d ago");
        assert!(ago(3 * 86_400_000, &ko).contains("3일"));
        assert_eq!(last_there(&phone("One", "", None), NOW, &en), "Has not connected yet");
        // The phone's connection may be younger than the page.
        assert_eq!(last_there(&phone("One", "", Some(NOW + 5_000)), NOW, &en), "Last connected just now");
    }

    #[test]
    fn the_model_stands_beside_a_name_that_does_not_have_it() {
        assert_eq!(model_beside(&phone("민지의 휴대폰", "Galaxy S26", None)), Some("Galaxy S26"));
        assert_eq!(model_beside(&phone("민지의 Galaxy-S26", "galaxy s26", None)), None);
        assert_eq!(model_beside(&phone("One", " ", None)), None);
    }

    #[test]
    fn a_refusal_has_the_cores_code_and_words() {
        let data = json!({ "reason": "domainError", "domain": "reach", "code": "noAddress", "message": "this PC has no address in a network" });
        let error = ClientError::Rpc(serde_json::from_value(json!({ "code": -32600, "message": "domainError", "data": data })).unwrap());
        assert_eq!(refusal(&error), Refusal { code: "noAddress".into(), text: "this PC has no address in a network".into() });
        assert_eq!(refusal(&ClientError::ConnectionLost).code, "");
    }

    /// The keys that are not in place, for which the test over the sources does not look.
    #[test]
    fn the_page_is_in_the_catalogs() {
        let ko = Strings::new(Locale::Ko);
        for text in STEPS.into_iter().chain(WINDOWS_PAGES.map(|(_, label, _)| label)).chain([
            UNREAD,
            "Phone",
            "Connect a phone",
            "Connect another phone",
            "Save again",
            "Loading…",
            "Not connected",
        ]) {
            assert_ne!(ko.t(text), text);
        }
        assert!(ko.t(STEPS[2]).contains(&*ko.t("They match")), "the step names the button by what is written on it");
    }
}
