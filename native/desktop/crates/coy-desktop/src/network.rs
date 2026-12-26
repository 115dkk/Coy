//! Settings, General, Network: the proxy that Coy reaches the AI services by, and a check of the way to them. The core keeps the choice, and
//! every request goes by it from then on. It takes an address without a user name and a password, so a person is told where those go.
//!
//! Who cannot sign in, or gets no answer because nothing can be reached, finds the same card in a dialog ([`open`]): the first setup covers
//! the settings.

use std::collections::VecDeque;
use std::sync::Arc;

use coy_i18n::Arg;
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{Icon, IconName, Sizable, Size, WindowExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use mixdog_app_server_client::ClientError;
use mixdog_app_server_client::engine::Client;
use mixdog_view_model::errors::transport_error_text::classify_transport_error;
use serde::Serialize;
use serde_json::{Value, json};
use url::Url;

use crate::account::{self, error_text};
use crate::connection::Core;
use crate::extensions::{call, title};
use crate::prompt_cache::is_missing;
use crate::strings::{t, t_with};
use crate::theme::AppTheme;
use crate::widgets::{self, Look};
use crate::working_mark::WorkingMark;

mod outcome;

use outcome::{LOGIN, host_of};
pub use outcome::{NO_WAY_OUT, Outcome, outcome};

const GROUP: &str = "Network";
const CHOICES: [(Mode, &str); 3] = [(Mode::System, SYSTEM), (Mode::Manual, "Enter your own"), (Mode::Off, "No proxy")];
pub const SYSTEM: &str = "Use the system setting";

/// What holds, below the name of the row.
const FROM_SYSTEM: &str = "Connects through {{proxy}}, the proxy that is set on this computer.";
const FROM_VARIABLE: &str = "Connects through {{proxy}}, which the environment variable {{variable}} names.";
const WITHOUT: &str = "{{host}} is reached without a proxy.";
const OFF: &str = "Connecting directly, without a proxy.";
/// What an agent runs has the variables of the system, and so has the part of Coy that fetches its newer versions.
const OWN: &str = "Providers and page tabs use this proxy. Commands and updates of Coy do not.";
const ENTER_FIRST: &str = "This holds once you have entered an address.";

const NO_ADDRESS: &str = "Enter the proxy address.";
const NOT_AN_ADDRESS: &str = "The address is not valid. Example: http://proxy.company.com:8080";
const NO_EXCEPTION: &str = "An entry is not a valid address. Use host names, *.domain or IP addresses separated by commas.";
const HAS_LOGIN: &str = "A user name and password cannot be saved here.";
const UNREAD: &str = "Couldn't load settings.";
const NOT_CHECKED: &str = "Could not run the connection check. Try again.";

/// What the core's refusals begin with, and what to tell of each.
const REASONS: [(&str, Field, &str); 2] = [("networkProxy.url", Field::Address, NOT_AN_ADDRESS), ("networkProxy.exceptions", Field::Exceptions, NO_EXCEPTION)];

/// What stands below a sign-in that failed because nothing could be reached.
pub const NO_SIGN_IN: &str = "The sign-in server cannot be reached.";

/// The sentences by which the core tells that nothing could be reached: two of a turn that has failed, and that of a sign-in.
const UNREACHED: [&str; 3] = ["Could not reach the provider", "The provider did not respond in time", "Check your proxy/VPN"];

/// Whether what the core says of a failure is that nothing could be reached. A proxy may be missing then, or be the wrong one.
pub fn unreached(said: &str) -> bool {
    let bare = || classify_transport_error(Some(&json!(said))).is_some_and(|failure| ["unreachable", "timeout"].contains(&failure.kind));
    UNREACHED.iter().any(|part| said.contains(part)) || said.trim_end_matches('.') == "Connection error" || bare()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Mode {
    System,
    Manual,
    Off,
}

/// What holds, as the core said it last, and the way that it leads.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Held {
    mode: Mode,
    url: String,
    exceptions: String,
    /// The computer that a check asks for.
    host: String,
    via: String,
    proxy: String,
    variable: String,
}

impl Held {
    fn read(answer: &Value) -> Option<Held> {
        let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
        let mode = match answer["mode"].as_str()? {
            "manual" => Mode::Manual,
            "off" => Mode::Off,
            _ => Mode::System,
        };
        let route = &answer["route"];
        Some(Held {
            mode,
            url: text(&answer["url"]),
            exceptions: text(&answer["exceptions"]),
            host: host_of(&text(&answer["origin"])),
            via: text(&route["via"]),
            proxy: text(&route["proxy"]),
            variable: text(&route["envVar"]),
        })
    }

    /// The way, below the choices.
    fn way(&self) -> Option<&'static str> {
        match (self.mode, self.via.as_str()) {
            (Mode::Off, _) => Some(OFF),
            (_, "env") => Some(FROM_VARIABLE),
            (_, "system") => Some(FROM_SYSTEM),
            (_, "direct") => Some(WITHOUT),
            (Mode::Manual, _) => Some(OWN),
            _ => None,
        }
    }
}

/// What the person changes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
struct Change {
    #[serde(skip_serializing_if = "Option::is_none")]
    mode: Option<Mode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    exceptions: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Field {
    Address,
    Exceptions,
}

/// The address as the core takes it: nobody writes the scheme before that of a proxy, and the core asks for one.
fn whole(typed: &str) -> String {
    let typed = typed.trim();
    if typed.contains("://") { typed.to_owned() } else { format!("http://{typed}") }
}

/// The address without its user name and password, where it has them. What cannot be told apart is given up, so that no password stays.
fn without_login(address: &str) -> Option<String> {
    if !address.contains('@') {
        return None;
    }
    let Ok(mut url) = Url::parse(address) else { return Some(String::new()) };
    let taken = url.set_username("").and_then(|()| url.set_password(None)).is_ok();
    Some(if taken { url.as_str().trim_end_matches('/').to_owned() } else { String::new() })
}

impl Core {
    /// What `config/getNetworkProxy` and the two others are asked about: the way to this provider, or to that of new conversations.
    async fn proxy_call(client: Arc<Client>, method: &'static str, provider: Option<String>, change: Option<Change>) -> Result<Value, ClientError> {
        let provider = match provider {
            Some(provider) => Some(provider),
            None => Core::default_route_value(client.clone()).await.and_then(|route| route["provider"].as_str().map(str::to_owned)),
        };
        let mut params = json!({});
        if let Some(provider) = provider.filter(|provider| !provider.is_empty()) {
            params["options"] = json!({ "provider": provider });
        }
        if let Some(change) = change {
            params["patch"] = json!(change);
        }
        call(client, method, params).await
    }

    /// Asks for the first page of the provider that new conversations use, by the way that holds.
    pub async fn check_connection(client: Arc<Client>, provider: Option<String>) -> Result<Value, ClientError> {
        Self::proxy_call(client, "config/testNetworkProxy", provider, None).await
    }
}

enum Check {
    Not,
    /// It is on its way, or waits until what was typed is saved.
    Runs,
    Said(Outcome),
    Failed,
}

pub struct NetworkGroup {
    core: Option<Core>,
    /// The provider whose way is meant; `None` for that of new conversations.
    provider: Option<String>,
    /// It stands in a dialog, whose title says what it is.
    in_dialog: bool,
    /// `None` until it was read, and for a core that has none of this; then there is no group.
    held: Option<Held>,
    /// The changes that are not saved yet. One is saved after the other, so that the last one made is the one that holds.
    waiting: VecDeque<Change>,
    /// The person wants a proxy of their own and has no address yet: what held before holds until there is one.
    entering: bool,
    address: Entity<InputState>,
    exceptions: Entity<InputState>,
    /// The exceptions are folded out.
    more: bool,
    refused: Option<(Field, &'static str)>,
    trouble: Option<(&'static str, SharedString)>,
    check: Check,
    /// It came on the screen again since it was read.
    shown: bool,
    /// The call that is on its way.
    asking: Option<Task<()>>,
    _subscriptions: [Subscription; 2],
}

impl NetworkGroup {
    pub fn new(core: Option<Core>, provider: Option<String>, in_dialog: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let address = cx.new(|cx| InputState::new(window, cx).placeholder("http://proxy.company.com:8080"));
        let exceptions = cx.new(|cx| InputState::new(window, cx).placeholder("localhost, *.company.local"));
        let saves = |input: &Entity<InputState>, field: Field, window: &mut Window, cx: &mut Context<Self>| {
            cx.subscribe_in(input, window, move |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } => {
                    this.commit(field, window, cx);
                }
                InputEvent::Change => cx.notify(),
                InputEvent::Blur | InputEvent::Focus => {}
            })
        };
        let _subscriptions = [saves(&address, Field::Address, window, cx), saves(&exceptions, Field::Exceptions, window, cx)];
        NetworkGroup {
            core,
            provider,
            in_dialog,
            held: None,
            waiting: VecDeque::new(),
            entering: false,
            address,
            exceptions,
            more: false,
            refused: None,
            trouble: None,
            check: Check::Not,
            shown: true,
            asking: None,
            _subscriptions,
        }
    }

    pub fn set_core(&mut self, core: Option<Core>, cx: &mut Context<Self>) {
        self.core = core;
        self.waiting.clear();
        (self.asking, self.trouble, self.refused, self.check) = (None, None, None, Check::Not);
        self.read_again(cx);
    }

    /// Has it read anew when it is drawn: an agent may have changed it by a tool, and another window too.
    pub fn read_again(&mut self, cx: &mut Context<Self>) {
        self.shown = true;
        cx.notify();
    }

    /// The page comes on the screen again. What went wrong was seen, and how the network was then says nothing now.
    pub fn shown(&mut self, cx: &mut Context<Self>) {
        (self.trouble, self.refused, self.entering) = (None, None, false);
        if !matches!(self.check, Check::Runs) {
            self.check = Check::Not;
        }
        self.read_again(cx);
    }

    fn read(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A save and a check end with what holds, too.
        let Some(core) = self.core.as_ref().filter(|_| self.waiting.is_empty() && !matches!(self.check, Check::Runs)) else { return };
        let asked = core.spawn(Core::proxy_call(core.client.clone(), "config/getNetworkProxy", self.provider.clone(), None));
        self.asking = Some(cx.spawn_in(window, async move |this, cx| {
            let answer = asked.await;
            let _ = this.update_in(cx, |group, window, cx| {
                match answer {
                    Some(Ok(answer)) => {
                        group.trouble.take_if(|(what, _)| *what == UNREAD);
                        group.hold(&answer, window, cx);
                    }
                    Some(Err(error)) if is_missing(&error) => group.held = None,
                    Some(Err(error)) => {
                        log::warn!("config/getNetworkProxy: {error}");
                        group.trouble = Some((UNREAD, error_text(&error).into()));
                    }
                    None => {}
                }
                cx.notify();
            });
        }));
    }

    /// Takes what holds over. What is being typed stays.
    fn hold(&mut self, answer: &Value, window: &mut Window, cx: &mut Context<Self>) {
        let Some(held) = Held::read(answer) else { return };
        let before = self.held.replace(held.clone());
        for (input, now, before) in [
            (&self.address, held.url, before.as_ref().map(|held| held.url.clone())),
            (&self.exceptions, held.exceptions, before.as_ref().map(|held| held.exceptions.clone())),
        ] {
            let typed = input.read(cx).value().trim().to_owned();
            if typed != now && before.is_none_or(|before| typed == before) {
                input.update(cx, |input, cx| input.set_value(now, window, cx));
            }
        }
    }

    /// The choice as it will be once every change is saved.
    fn mode(&self) -> Option<Mode> {
        let held = self.held.as_ref()?.mode;
        Some(if self.entering { Mode::Manual } else { self.waiting.iter().rev().find_map(|change| change.mode).unwrap_or(held) })
    }

    fn choose(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        (self.refused, self.trouble) = (None, None);
        self.entering = mode == Mode::Manual && self.held.as_ref().is_some_and(|held| held.url.is_empty());
        if self.entering {
            self.check = Check::Not;
            self.address.update(cx, |address, cx| address.focus(window, cx));
            return cx.notify();
        }
        self.change(Change { mode: Some(mode), ..Default::default() }, window, cx);
    }

    /// Whether something else stands in a field than what holds.
    fn typed(&self, field: Field, cx: &App) -> bool {
        let Some(held) = &self.held else { return false };
        let (input, held) = match field {
            Field::Address => (&self.address, &held.url),
            Field::Exceptions => (&self.exceptions, &held.exceptions),
        };
        input.read(cx).value().trim() != held
    }

    /// Saves what stands in a field, if it is another than before. Answers whether nothing is wrong with it. It is asked for: whoever goes to
    /// another window to look an address up has left half of one here, and every request would go by that.
    fn commit(&mut self, field: Field, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.mode() != Some(Mode::Manual) {
            return true;
        }
        if !self.typed(field, cx) && !self.entering {
            self.refused = self.refused.filter(|(of, _)| *of != field);
            cx.notify();
            return true;
        }
        let change = match field {
            Field::Address => {
                let address = whole(&self.address.read(cx).value());
                let wrong = if address == whole("") {
                    Some(NO_ADDRESS)
                } else if let Some(bare) = without_login(&address) {
                    // It goes neither to the core nor back on the screen.
                    self.address.update(cx, |input, cx| input.set_value(bare, window, cx));
                    Some(HAS_LOGIN)
                } else {
                    None
                };
                if let Some(wrong) = wrong {
                    self.refused = Some((field, wrong));
                    cx.notify();
                    return false;
                }
                Change { mode: Some(Mode::Manual), url: Some(address), exceptions: None }
            }
            Field::Exceptions if !self.typed(field, cx) => return true,
            Field::Exceptions => Change { exceptions: Some(self.exceptions.read(cx).value().trim().to_owned()), ..Default::default() },
        };
        self.refused = None;
        self.change(change, window, cx);
        true
    }

    /// Shows the change at once and saves it.
    fn change(&mut self, change: Change, window: &mut Window, cx: &mut Context<Self>) {
        (self.trouble, self.check) = (None, Check::Not);
        self.waiting.push_back(change);
        if self.waiting.len() == 1 {
            self.save_next(window, cx);
        }
        cx.notify();
    }

    fn save_next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(core), Some(change)) = (&self.core, self.waiting.front().cloned()) else { return };
        let of_field = if change.exceptions.is_some() { Field::Exceptions } else { Field::Address };
        let entered = change.url.is_some();
        let saving = core.spawn(Core::proxy_call(core.client.clone(), "config/setNetworkProxy", self.provider.clone(), Some(change)));
        self.asking = Some(cx.spawn_in(window, async move |this, cx| {
            let answer = saving.await;
            let _ = this.update_in(cx, |group, window, cx| {
                group.waiting.pop_front();
                match answer {
                    Some(Ok(answer)) => {
                        // The core writes both its own way.
                        let input = if of_field == Field::Address { &group.address } else { &group.exceptions };
                        let own = Held::read(&answer).map(|held| if of_field == Field::Address { held.url } else { held.exceptions });
                        if let Some(own) = own.filter(|_| entered || of_field == Field::Exceptions) {
                            input.update(cx, |input, cx| input.set_value(own, window, cx));
                        }
                        group.entering &= !entered;
                        group.hold(&answer, window, cx);
                    }
                    Some(Err(error)) => {
                        // A later choice makes up for it.
                        if group.waiting.is_empty() {
                            group.refuse(&error);
                            group.entering |= entered && group.held.as_ref().is_some_and(|held| held.mode != Mode::Manual);
                        }
                    }
                    None => {}
                }
                if !group.waiting.is_empty() {
                    group.save_next(window, cx);
                } else if matches!(group.check, Check::Runs) {
                    if group.refused.is_none() && group.trouble.is_none() { group.run_check(cx) } else { group.check = Check::Not }
                }
                cx.notify();
            });
        }));
    }

    fn refuse(&mut self, error: &ClientError) {
        let said = account::reason(error).unwrap_or_default();
        match REASONS.iter().find(|(start, ..)| said.starts_with(start)) {
            Some((_, field, words)) => self.refused = Some((*field, words)),
            None => {
                log::warn!("config/setNetworkProxy: {error}");
                self.trouble = Some(("The setting could not be saved.", error_text(error).into()));
            }
        }
    }

    /// Checks what is on the screen: an address that was typed is saved first.
    fn check(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let fine = self.commit(Field::Address, window, cx) && self.commit(Field::Exceptions, window, cx);
        if !fine {
            return;
        }
        self.check = Check::Runs;
        if self.waiting.is_empty() {
            self.run_check(cx);
        }
        cx.notify();
    }

    fn run_check(&mut self, cx: &mut Context<Self>) {
        let Some(core) = &self.core else { return self.check = Check::Not };
        let asked = core.spawn_while_wanted(Core::check_connection(core.client.clone(), self.provider.clone()));
        self.asking = Some(cx.spawn(async move |this, cx| {
            let answer = asked.await;
            let _ = this.update(cx, |group, cx| {
                group.check = match answer {
                    Some(Ok(answer)) => Check::Said(outcome(&answer)),
                    Some(Err(error)) => {
                        log::warn!("config/testNetworkProxy: {error}");
                        Check::Failed
                    }
                    None => Check::Not,
                };
                cx.notify();
            });
        }));
    }

    fn choices(&self, held: &Held, mode: Mode, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let ready = self.core.is_some();
        let mut buttons = h_flex().flex_wrap().gap(px(6.));
        for (at, (each, words)) in CHOICES.into_iter().enumerate() {
            let on = each == mode;
            let button = widgets::button(("proxy", at), t(cx, words), if on { Look::Primary } else { Look::Plain }, ready, app);
            let button = button.when(ready && !on, |button| button.on_click(cx.listener(move |this, _, window, cx| this.choose(each, window, cx))));
            buttons = buttons.child(button);
        }
        let args = [("host", Arg::Str(&held.host)), ("proxy", Arg::Str(&held.proxy)), ("variable", Arg::Str(&held.variable))];
        let way = if self.entering { Some(ENTER_FIRST) } else { held.way() };
        let way = way.map(|way| widgets::muted(t_with(cx, way, &args), app));
        // The buttons are on the line of the name: below it, they would move from under the pointer with each choice.
        let name = h_flex().w_full().flex_wrap().justify_between().gap_x(px(24.)).gap_y(px(8.)).child(title(t(cx, "Proxy"), app)).child(buttons.max_w_full());
        v_flex().w_full().py(px(14.)).gap(px(4.)).border_b_1().border_color(app.border_muted).child(name).children(way).into_any_element()
    }

    /// What stands below a field: how to fill it, or why it was not taken.
    fn below(&self, field: Field, help: &'static str, app: &AppTheme, cx: &App) -> Div {
        let Some((_, why)) = self.refused.filter(|(of, _)| *of == field) else { return widgets::muted(t(cx, help), app) };
        let login = (why == HAS_LOGIN).then(|| widgets::muted(t_with(cx, LOGIN, &[("choice", Arg::Str(&t(cx, SYSTEM)))]), app));
        v_flex().gap(px(4.)).child(widgets::muted(t(cx, why), app).text_color(app.danger)).children(login)
    }

    /// The address, and the exceptions folded below it: they hold what they should for nearly everybody.
    fn own(&self, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let field = |id: &'static str, input: &Entity<InputState>, field: Field, cx: &mut Context<Self>| {
            let ready = self.core.is_some() && self.waiting.is_empty() && (self.entering || self.typed(field, cx));
            let apply = widgets::button(id, t(cx, "Apply"), if ready { Look::Primary } else { Look::Plain }, ready, app);
            let apply = apply.when(ready, |button| {
                button.on_click(cx.listener(move |this, _, window, cx| {
                    this.commit(field, window, cx);
                }))
            });
            h_flex().w_full().gap(px(8.)).child(div().flex_1().min_w_0().child(widgets::field(input, app))).child(apply)
        };
        let typed = field("apply-proxy", &self.address, Field::Address, cx);
        let help = self.below(Field::Address, "You can use an http, https or socks5 address.", app, cx);
        let address = v_flex().w_full().gap(px(8.)).child(title(t(cx, "Proxy address"), app)).child(typed).child(help);
        let fold = widgets::fold("proxy-exceptions", t(cx, "Exceptions"), self.more, app).text_size(app.font_ui).on_click(cx.listener(|this, _, _, cx| {
            this.more = !this.more;
            cx.notify();
        }));
        let more = self.more.then(|| {
            let help = self.below(Field::Exceptions, "Comma-separated addresses bypassing the proxy.", app, cx);
            v_flex().w_full().gap(px(8.)).child(field("apply-exceptions", &self.exceptions, Field::Exceptions, cx)).child(help)
        });
        let exceptions = v_flex().w_full().gap(px(8.)).child(h_flex().child(fold)).children(more);
        v_flex().w_full().py(px(14.)).gap(px(12.)).border_b_1().border_color(app.border_muted).child(address).child(exceptions).into_any_element()
    }

    fn check_row(&self, held: &Held, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let runs = matches!(self.check, Check::Runs);
        let below = match &self.check {
            Check::Said(said) => said_line(said, app, cx).into_any_element(),
            Check::Failed => widgets::muted(t(cx, NOT_CHECKED), app).text_color(app.danger).into_any_element(),
            Check::Not | Check::Runs => {
                widgets::muted(t_with(cx, "Tries to connect to {{host}} with the current settings.", &[("host", Arg::Str(&held.host))]), app).into_any_element()
            }
        };
        let label = match &self.check {
            Check::Runs => "Checking…",
            Check::Not => "Check",
            Check::Said(_) | Check::Failed => "Check again",
        };
        let ready = self.core.is_some() && !runs;
        let button = widgets::button("check-connection", t(cx, label), Look::Plain, ready, app)
            .when(ready, |button| button.on_click(cx.listener(|this, _, window, cx| this.check(window, cx))));
        let mark = runs.then(|| WorkingMark::new(app.status_running).with_size(Size::Size(px(14.))));
        let words = v_flex().flex_1().min_w(px(220.)).gap(px(4.)).child(title(t(cx, "Check connection"), app)).child(below);
        h_flex()
            .w_full()
            .flex_wrap()
            .py(px(14.))
            .gap_x(px(24.))
            .gap_y(px(8.))
            .child(words)
            .child(h_flex().flex_none().gap(px(8.)).children(mark).child(button))
            .into_any_element()
    }
}

/// What a check came to: its sign and the sentence, and below them what to do.
fn said_line(said: &Outcome, app: &AppTheme, cx: &App) -> Div {
    let (icon, ink) = if said.good { (IconName::CircleCheck, app.success) } else { (IconName::CircleX, app.danger) };
    let icon = div().h(app.line_meta).flex().items_center().flex_none().child(Icon::new(icon).size(px(14.)).text_color(ink));
    let (says, advice) = said_words(said, cx);
    let line = h_flex().items_start().gap(px(6.)).child(icon).child(widgets::muted(says, app).min_w_0().text_color(app.text));
    v_flex().gap(px(4.)).child(line).children(advice.map(|advice| widgets::muted(advice, app)))
}

/// The sentence of a check, and what to do.
pub fn said_words(said: &Outcome, cx: &App) -> (SharedString, Option<SharedString>) {
    let choice = t(cx, SYSTEM);
    let args = [
        ("host", Arg::Str(&said.host)),
        ("proxy", Arg::Str(&said.proxy)),
        ("variable", Arg::Str(&said.variable)),
        ("code", Arg::Str(&said.code)),
        ("choice", Arg::Str(&choice)),
    ];
    (t_with(cx, said.says, &args), said.advice.map(|advice| t_with(cx, advice, &args)))
}

impl Render for NetworkGroup {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if std::mem::take(&mut self.shown) {
            self.read(window, cx);
        }
        let app = AppTheme::global(cx).clone();
        let trouble = self.trouble.clone().map(|(what, why)| widgets::error_notice(t(cx, what), Some(why), &app));
        let rows = self.held.clone().zip(self.mode()).map(|(held, mode)| {
            let mut rows = vec![self.choices(&held, mode, &app, cx)];
            if mode == Mode::Manual {
                rows.push(self.own(&app, cx));
            }
            rows.push(self.check_row(&held, &app, cx));
            if self.in_dialog { widgets::card(rows, &app) } else { widgets::group(t(cx, GROUP), None, rows, &app) }
        });
        v_flex().w_full().gap(px(12.)).children(rows).children(trouble)
    }
}

/// The card in a dialog, for whoever could not reach `provider`.
pub fn open(core: Core, provider: Option<String>, window: &mut Window, cx: &mut App) {
    let group = cx.new(|cx| NetworkGroup::new(Some(core), provider, true, window, cx));
    let (title, close) = (t(cx, "Proxy settings"), t(cx, "Close"));
    window.open_dialog(cx, move |dialog, _, cx| {
        let app = AppTheme::global(cx).clone();
        let close = widgets::button("proxy-close", close.clone(), Look::Plain, true, &app).on_click(|_, window, cx| window.close_dialog(cx));
        let card = v_flex().w_full().gap(px(14.)).child(group.clone()).child(DialogFooter::new().child(close));
        // Enter saves the address or presses the button that has the focus. The dialog would close by it.
        dialog.title(title.clone()).w(px(600.)).child(card).on_ok(|_, _, cx| {
            cx.propagate();
            false
        })
    });
}

#[allow(clippy::disallowed_methods, reason = "a test may wait")]
#[cfg(test)]
mod tests {
    use mixdog_view_model::errors::transport_error_text::transport_error_text;
    use serde_json::json;

    use super::{
        CHOICES, Change, ENTER_FIRST, FROM_SYSTEM, FROM_VARIABLE, GROUP, HAS_LOGIN, Held, Mode, NO_ADDRESS, NO_EXCEPTION, NO_SIGN_IN, NOT_AN_ADDRESS,
        NOT_CHECKED, OFF, OWN, REASONS, UNREACHED, UNREAD, WITHOUT, outcome, unreached, whole, without_login,
    };
    use crate::strings::tests::untranslated;

    fn held(mode: &str, via: &str) -> Held {
        let route = json!({ "via": via, "proxy": "127.0.0.1:8080", "envVar": "HTTPS_PROXY" });
        Held::read(&json!({ "mode": mode, "url": "", "exceptions": "localhost", "origin": "https://api.openai.com", "route": route })).unwrap()
    }

    #[test]
    fn the_way_that_holds_is_told_for_each_choice() {
        let ways = [("system", "env"), ("system", "system"), ("system", "direct"), ("manual", "manual"), ("manual", "direct"), ("off", "off")];
        let said = ways.map(|(mode, via)| held(mode, via).way());
        assert_eq!(said, [Some(FROM_VARIABLE), Some(FROM_SYSTEM), Some(WITHOUT), Some(OWN), Some(WITHOUT), Some(OFF)]);
        assert_eq!(held("system", "direct").host, "api.openai.com");
        assert_eq!(Held::read(&json!({})), None);
    }

    #[test]
    fn a_change_names_only_what_it_changes() {
        let entered = Change { mode: Some(Mode::Manual), url: Some(whole(" proxy.company.com:8080 ")), exceptions: None };
        assert_eq!(json!(entered), json!({ "mode": "manual", "url": "http://proxy.company.com:8080" }));
        assert_eq!(json!(Change { mode: Some(Mode::Off), ..Default::default() }), json!({ "mode": "off" }));
        assert_eq!(whole("socks5://10.0.0.1:1080"), "socks5://10.0.0.1:1080");
    }

    #[test]
    fn a_password_does_not_stay_in_the_field() {
        let bare = |typed: &str| without_login(&whole(typed));
        assert_eq!(bare("http://kim:secret@proxy.company.com:8080").as_deref(), Some("http://proxy.company.com:8080"));
        assert_eq!(bare("kim:secret@proxy.company.com:8080").as_deref(), Some("http://proxy.company.com:8080"));
        assert_eq!(bare("kim@10.0.0.1").as_deref(), Some("http://10.0.0.1"));
        assert_eq!(bare("kim:sec ret@ho st:x").as_deref(), Some(""), "of what is no address nothing is left");
        assert_eq!(bare("proxy.company.com:8080"), None);
    }

    /// The sentences are the core's, and change there without a word to the desktop.
    #[test]
    fn the_core_still_says_what_its_refusals_and_failures_are_known_by() {
        let reached = |code: &str| unreached(&transport_error_text(Some(&json!({ "code": code }))).unwrap());
        assert!(["ENOTFOUND", "ECONNREFUSED", "ETIMEDOUT", "UND_ERR_CONNECT_TIMEOUT"].into_iter().all(reached));
        assert!(!["ECONNRESET", "CERT_HAS_EXPIRED"].into_iter().any(reached), "somebody was reached");
        assert!(unreached("fetch failed") && unreached("Connection error."));
        assert!(!unreached("Provider is temporarily unavailable (503).") && !unreached("unknown OAuth provider \"x\""));
        let core = |file: &str| std::fs::read_to_string(format!("{}/../../../core/crates/mixdog-ai/src/{file}", env!("CARGO_MANIFEST_DIR")));
        // An archive of the desktop alone is without the core's sources.
        let (Ok(setting), Ok(sign_in)) = (core("netproxy/setting.rs"), core("oauth/http.rs")) else { return };
        assert!(REASONS.iter().all(|(start, ..)| setting.contains(&format!("\"{start} {{error}}.\""))));
        assert!(sign_in.contains(&format!("NETWORK_HINT: &str = \"{}", UNREACHED[2])));
    }

    #[test]
    fn its_words_are_in_the_catalogs() {
        let own = [
            GROUP,
            FROM_SYSTEM,
            FROM_VARIABLE,
            WITHOUT,
            OFF,
            OWN,
            ENTER_FIRST,
            NO_ADDRESS,
            NOT_AN_ADDRESS,
            NO_EXCEPTION,
            HAS_LOGIN,
            NOT_CHECKED,
            NO_SIGN_IN,
            "Apply",
            "Checking…",
            "Check",
            "Check again",
            UNREAD,
            "The setting could not be saved.",
        ];
        let choices = CHOICES.into_iter().map(|(_, words)| words);
        assert_eq!(untranslated(own.into_iter().chain(choices).chain(outcome::ALL)), [] as [String; 0]);
    }
}
