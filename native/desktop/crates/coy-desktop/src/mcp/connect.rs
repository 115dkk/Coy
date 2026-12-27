//! The services that Coy connects by itself: each with what the agent can do there and a button, and once it is connected in the same place
//! as a server like the others. Most ask the person to sign in, a few want a key.

use std::sync::Arc;

use coy_i18n::Arg;
use coy_presentation::settings::connectors::{Needs, Service, sorted};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use mixdog_app_server_client::ClientError;
use mixdog_app_server_client::engine::Client;
use serde_json::{Value, json};

use super::{KEY_MISSING, KEY_REFUSED, McpPanel, Reason, Server, State, Words, call, secret_field, settings_words};
use crate::account::SignInTarget;
use crate::connection::Core;
use crate::fonts;
use crate::providers::SignInView;
use crate::strings::{t, t_with};
use crate::theme::AppTheme;
use crate::widgets::{self, Look};

/// The service that the person connects now.
pub(super) struct Joining {
    service: &'static Service,
    /// What they type for it. A service with a sign-in has none.
    fields: Vec<Asked>,
    /// The core has been asked, and has not answered yet.
    sent: bool,
    problem: Option<Words>,
    _subscriptions: Vec<Subscription>,
}

struct Asked {
    /// The core's name for it.
    key: &'static str,
    title: &'static str,
    secret: bool,
    state: Entity<InputState>,
}

/// What a service wants typed: the core's name for it, its title, how one looks and whether it is hidden.
fn wanted(needs: Needs) -> Vec<(&'static str, &'static str, &'static str, bool)> {
    match needs {
        Needs::SignIn => Vec::new(),
        Needs::Key { called, like, .. } => vec![("key", called, like, true)],
        Needs::AppPassword { .. } => vec![("email", "Gmail address", "name@gmail.com", false), ("appPassword", "App password", "", true)],
    }
}

/// Where a key comes from: what the link to that page says, and the page.
fn source(needs: Needs) -> Option<(&'static str, &'static str)> {
    match needs {
        Needs::SignIn => None,
        Needs::Key { page, .. } => page.map(|page| ("Get API key ↗", page)),
        Needs::AppPassword { page } => Some(("Open the app password page", page)),
    }
}

/// The account to sign in under, when the core's `answer` says that the service waits for it. A sign-in that was kept may do already.
fn waits(service: &Service, answer: &Value, servers: &[Server]) -> Option<String> {
    let server = servers.iter().find(|server| server.service.is_some_and(|its| its.id == service.id))?;
    let account = answer["account"].as_str().map(str::to_owned).or_else(|| server.account.clone());
    account.filter(|_| server.account.is_some() && server.state != State::Connected)
}

/// The service of a server whose key is gone or is refused, when a new one would help: nothing is left to lose with the old one.
pub(super) fn wants_a_key(server: &Server) -> Option<&'static Service> {
    let service = server.service.filter(|service| matches!(service.needs, Needs::Key { .. }) && server.state == State::Failed && server.removable)?;
    let words = Reason::read(server.error.as_deref()?).words?.0;
    [KEY_MISSING, KEY_REFUSED].contains(&words).then_some(service)
}

/// Has the core add a service, in place of the server `old` that has it and whose key does not do. One that does not work with what the
/// person `typed` is taken out again, and the core's reason comes back in its place: they correct what they typed, and no server is left
/// behind.
async fn add(client: Arc<Client>, service: &'static Service, input: Value, typed: bool, old: Option<String>) -> Result<(Value, Option<String>), ClientError> {
    if let Some(old) = old {
        call(client.clone(), "mcp/removeMcpServer", json!({ "name": old })).await?;
    }
    let answer = call(client.clone(), "connector/addConnectorAccount", json!({ "input": input })).await?;
    let Some((name, error)) = typed.then_some(&answer).and_then(|answer| failed(service, answer)) else { return Ok((answer, None)) };
    let after = call(client, "mcp/removeMcpServer", json!({ "name": name })).await?;
    Ok((after, Some(error)))
}

/// The account that was added, and why the core cannot use the service with it.
fn failed(service: &Service, answer: &Value) -> Option<(String, String)> {
    let servers = Server::list(answer, &Value::Null)?;
    let server = servers.into_iter().find(|server| server.service.is_some_and(|its| its.id == service.id) && server.state == State::Failed)?;
    Some((answer["account"].as_str().unwrap_or(&server.name).to_owned(), server.error.unwrap_or_default()))
}

/// The core's reason in one line.
fn why(error: &str, cx: &App) -> SharedString {
    let Reason { words, detail } = Reason::read(error);
    match words {
        Some((key, Some(program))) => t_with(cx, key, &[("name", Arg::Str(&program))]),
        Some((key, None)) => t(cx, key),
        None => detail.into(),
    }
}

impl McpPanel {
    /// Connects a service at once, or asks for its key first.
    pub(super) fn join(&mut self, service: &'static Service, window: &mut Window, cx: &mut Context<Self>) {
        let mut subscriptions = Vec::new();
        let mut fields = Vec::new();
        for (key, title, like, secret) in wanted(service.needs) {
            let state = cx.new(|cx| InputState::new(window, cx).masked(secret).placeholder(like));
            subscriptions.push(cx.subscribe_in(&state, window, |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => cx.notify(),
                InputEvent::PressEnter { .. } => this.send(window, cx),
                _ => {}
            }));
            fields.push(Asked { key, title, secret, state });
        }
        if let Some(first) = fields.first() {
            first.state.update(cx, |state, cx| state.focus(window, cx));
        }
        self.error = None;
        let asks = !fields.is_empty();
        self.joining = Some(Joining { service, fields, sent: false, problem: None, _subscriptions: subscriptions });
        if !asks {
            self.send(window, cx);
        }
        cx.notify();
    }

    fn leave(&mut self, cx: &mut Context<Self>) {
        self.joining = None;
        self.read_now(cx);
    }

    /// Has the core add the service. A sign-in goes on in its dialog.
    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(core), Some(joining)) = (self.core.clone(), self.joining.as_mut()) else { return };
        let mut input = json!({ "connector": joining.service.id });
        for field in &joining.fields {
            let typed = field.state.read(cx).value().trim().to_owned();
            if typed.is_empty() {
                return field.state.update(cx, |state, cx| state.focus(window, cx));
            }
            input[field.key] = json!(typed);
        }
        if std::mem::replace(&mut joining.sent, true) {
            return;
        }
        joining.problem = None;
        let service = joining.service;
        let servers = self.servers.as_deref().unwrap_or_default();
        let old = servers.iter().find(|server| wants_a_key(server).is_some_and(|its| its.id == service.id)).map(|server| server.name.clone());
        let asked = core.spawn(add(core.client.clone(), service, input, !joining.fields.is_empty(), old));
        cx.spawn_in(window, async move |this, cx| {
            let answer = asked.await;
            let _ = this.update_in(cx, |panel, window, cx| panel.joined(core, service, answer, window, cx));
        })
        .detach();
        cx.notify();
    }

    fn joined(
        &mut self,
        core: Core,
        service: &'static Service,
        answer: Option<Result<(Value, Option<String>), ClientError>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let problem = match answer {
            Some(Ok((answer, error))) => {
                self.adopt(&answer);
                let Some(error) = error else {
                    self.joining = None;
                    if let Some(account) = waits(service, &answer, self.servers.as_deref().unwrap_or_default()) {
                        let dialog = SignInView::open(core, account, service.name.to_owned(), SignInTarget::McpServer, window, cx);
                        cx.observe_release(&dialog, |panel, _, cx| panel.read_now(cx)).detach();
                    }
                    return cx.notify();
                };
                log::warn!("{} was not connected: {error}", service.name);
                Some(why(&error, cx))
            }
            Some(Err(error)) => {
                log::warn!("connecting {}: {error}", service.name);
                self.words(&error, "Couldn't connect {{name}}.", cx).1
            }
            // The connection to the core has ended. What was typed stays, to be sent again.
            None => None,
        };
        if let Some(joining) = &mut self.joining {
            joining.sent = false;
            joining.problem = problem.map(|detail| (t_with(cx, "Couldn't connect {{name}}.", &[("name", Arg::Str(service.name))]), Some(detail)));
        }
        cx.notify();
    }

    /// The form of the service is open. It stays until the core can use what was typed.
    fn asks(&self, service: &Service) -> bool {
        self.joining.as_ref().is_some_and(|joining| joining.service.id == service.id && !joining.fields.is_empty())
    }

    /// The services in their order, each where it always is.
    pub(super) fn services(&self, app: &AppTheme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (services, _) = sorted(self.servers.as_deref()?);
        let count = services.len();
        let rows = services
            .into_iter()
            .enumerate()
            .map(|(at, (service, server))| match server.filter(|_| !self.asks(service)) {
                Some(server) => self.row(server, at + 1 == count, app, cx),
                None => self.service(service, at + 1 == count, app, cx),
            })
            .collect();
        Some(widgets::group(t(cx, "Connectors"), None, rows, app).into_any_element())
    }

    fn service(&self, service: &'static Service, last: bool, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let joining = self.joining.as_ref().filter(|joining| joining.service.id == service.id);
        // While the core adds one, it is asked for no other.
        let idle = self.core.is_some() && !self.joining.as_ref().is_some_and(|joining| joining.sent);
        let words = if joining.is_some_and(|joining| joining.sent) { settings_words::CONNECTING } else { "Connect" };
        let button = self
            .button(SharedString::from(format!("connect-{}", service.id)), t(cx, words), Look::Plain, idle, app)
            .when(idle, |button| button.on_click(cx.listener(move |this, _, window, cx| this.join(service, window, cx))));
        let name = div().text_size(app.font_ui).line_height(app.line_ui).font_weight(fonts::LABEL).text_color(app.text).child(service.name);
        let can = SharedString::from(service.can.map(|can| t(cx, can).to_string()).join(" "));
        // The button of the open form stands below its fields.
        let button = joining.is_none_or(|joining| joining.fields.is_empty()).then_some(button);
        let copy = v_flex().flex_1().min_w_0().gap(px(4.)).child(name).child(widgets::muted(can, app));
        let head = h_flex().w_full().gap(px(16.)).child(copy).children(button);
        v_flex()
            .w_full()
            .py(px(12.))
            .gap(px(12.))
            .when(!last, |row| row.border_b_1().border_color(app.border_muted))
            .child(head)
            .children(joining.map(|joining| self.asked(joining, app, cx)))
            .into_any_element()
    }

    /// The fields of a service that wants a key, and why it could not be connected.
    fn asked(&self, joining: &Joining, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let problem = joining.problem.clone().map(|(summary, detail)| widgets::error_notice(summary, detail, app));
        let form = v_flex().w_full().gap(px(12.));
        if joining.fields.is_empty() {
            return form.children(problem);
        }
        let fields = joining.fields.iter().map(|field| {
            let title = div().text_size(app.font_ui).line_height(app.line_ui).text_color(app.text).child(t(cx, field.title));
            let line = if field.secret { secret_field(&field.state, app) } else { widgets::field(&field.state, app) };
            v_flex().w_full().gap(px(6.)).child(title).child(line)
        });
        let source = source(joining.service.needs).map(|(words, page)| widgets::link("key-page", t(cx, words), page.to_owned(), app));
        let typed = joining.fields.iter().all(|field| !field.state.read(cx).value().trim().is_empty());
        let (sent, ready) = (joining.sent, self.core.is_some() && typed && !joining.sent);
        let cancel = self
            .button("cancel-connect", t(cx, "Cancel"), Look::Plain, !sent, app)
            .when(!sent, |button| button.on_click(cx.listener(|this, _, _, cx| this.leave(cx))));
        let connect = self
            .button("send-connect", t(cx, if sent { settings_words::CONNECTING } else { "Connect" }), Look::Primary, ready, app)
            .when(ready, |button| button.on_click(cx.listener(|this, _, window, cx| this.send(window, cx))));
        let below = h_flex().w_full().gap(px(8.)).child(div().flex_1().min_w_0().children(source)).child(cancel).child(connect);
        form.children(fields).children(problem).child(below)
    }
}

#[cfg(test)]
mod tests {
    use coy_i18n::{Locale, Strings};
    use coy_presentation::settings::connectors::{FAILURES, SERVICES};
    use serde_json::{Value, json};

    use super::{Server, failed, source, waits, wanted, wants_a_key};

    fn service(id: &str) -> &'static super::Service {
        SERVICES.iter().find(|service| service.id == id).unwrap()
    }

    #[test]
    fn the_words_of_the_services_are_in_the_catalogs() {
        let ko = Strings::new(Locale::Ko);
        let typed = SERVICES.iter().flat_map(|service| wanted(service.needs)).map(|(_, title, ..)| title);
        let sources = SERVICES.iter().filter_map(|service| source(service.needs)).map(|(words, _)| words);
        let can = SERVICES.iter().flat_map(|service| service.can);
        let rest = ["Connectors", "Connect", "Couldn't connect {{name}}.", "Disconnect", "Disconnect {{name}}", "The saved sign-in is deleted too."];
        for words in typed.chain(sources).chain(can).chain(FAILURES.map(|(_, words)| words)).chain(rest) {
            assert_ne!(ko.t(words), words);
        }
    }

    #[test]
    fn a_service_that_refuses_a_key_is_known_by_its_reason() {
        let answer = |status: &str, error: Value| {
            let row = json!({ "name": "stripe", "configured": true, "status": status, "connector": "stripe", "error": error });
            json!({ "name": "stripe", "account": "stripe", "status": { "servers": [row] } })
        };
        assert_eq!(failed(service("stripe"), &answer("failed", json!("HTTP 401: {}"))), Some(("stripe".into(), "HTTP 401: {}".into())));
        assert_eq!(failed(service("stripe"), &answer("connected", Value::Null)), None);
        assert_eq!(failed(service("notion"), &answer("failed", json!("HTTP 401: {}"))), None, "that is another one");
    }

    #[test]
    fn a_new_key_is_asked_for_only_when_the_old_one_is_what_fails() {
        let server = |id: &str, status: &str, error: &str| {
            let row = json!({ "name": id, "configured": true, "status": status, "connector": id, "error": error });
            Server::list(&json!({ "servers": [row] }), &Value::Null).unwrap().remove(0)
        };
        let asks = |id: &str, status: &str, error: &str| wants_a_key(&server(id, status, error)).map(|service| service.id);
        assert_eq!(asks("stripe", "failed", super::KEY_MISSING), Some("stripe"));
        assert_eq!(asks("stripe", "failed", "HTTP 401: {}"), Some("stripe"));
        assert_eq!(asks("stripe", "failed", "request failed: error sending request"), None, "the old key may do once the network is back");
        assert_eq!(asks("stripe", "connected", super::KEY_MISSING), None);
        assert_eq!(asks("notion", "failed", "HTTP 401: {}"), None, "there one signs in");
    }

    #[test]
    fn the_sign_in_begins_for_the_account_that_was_added() {
        let read = |status: &str, oauth: Value| {
            let account = json!({ "name": "notion", "oauth": oauth, "authRequired": status == "sign-in required" });
            Server::read(&json!({ "name": "notion", "configured": true, "status": status, "connector": "notion", "accounts": [account] }), &Value::Null)
                .unwrap()
        };
        let answer = json!({ "name": "notion", "account": "notion" });
        let waiting = read("sign-in required", json!({ "signedIn": false }));
        assert_eq!(waits(service("notion"), &answer, &[waiting]).as_deref(), Some("notion"));
        let kept = read("connected", json!({ "signedIn": true }));
        assert_eq!(waits(service("notion"), &answer, &[kept]), None, "the sign-in of before still holds");
        assert_eq!(waits(service("stripe"), &json!({ "name": "stripe", "account": "stripe" }), &[read("failed", Value::Null)]), None);
    }
}
