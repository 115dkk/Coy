//! Each request of a period (`usage/getUsageRequests`), the newest first, for whoever looks for the one that was so large. It is folded away and is
//! read only when it is opened, 50 at a time.

use std::collections::{BTreeMap, BTreeSet};

use coy_i18n::{Arg, Strings};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::{Value, json};

use super::model_name;
use super::words::{self, UNKNOWN};
use crate::account::error_text;
use crate::connection::Core;
use crate::fonts;
use crate::provider_model::Tone;
use crate::shell;
use crate::strings::{I18n, elapsed, local_time, t};
use crate::theme::AppTheme;
use crate::widgets::{self, Look, fact};

const PAGE: usize = 50;

#[derive(Clone, Debug, PartialEq)]
struct Request {
    id: SharedString,
    at: i64,
    model: String,
    /// The conversation it was sent for; empty for one that has no title, or is there no more.
    title: String,
    /// The sub-agent that has sent it.
    agent: String,
    /// The conversation or the sub-agent's own, where that can be opened.
    session: Option<String>,
    /// What the core has sent it for by itself.
    by_itself: Option<&'static str>,
    /// `None` when the provider has not told them.
    tokens: Option<u64>,
    took: u64,
    failed: bool,
}

/// What the core sends for itself, as a person would call it.
fn work(kind: &str) -> Option<&'static str> {
    match kind {
        "" => None,
        "session-title" => Some("Session title"),
        "native-web-search" => Some("Web search"),
        "cache-warm" => Some("Cache warm-up"),
        "side-chat" => Some("Side chat"),
        _ => Some("Background task"),
    }
}

impl Request {
    fn read(row: &Value) -> Option<Request> {
        let text = |key: &str| row[key].as_str().unwrap_or_default().trim().to_owned();
        let count = |key: &str| row[key].as_f64().map(|count| count.max(0.0) as u64);
        let own = work(&text("internalKind"));
        Some(Request {
            id: text("id").into(),
            at: row["ts"].as_i64()?,
            model: text("model"),
            title: text("sessionTitle"),
            agent: text("agentRole"),
            session: Some(text("sessionId")).filter(|id| !id.is_empty() && own.is_none()),
            by_itself: own.or_else(|| work(&text("backgroundKind"))),
            // Of some only the answer was counted.
            tokens: count("tokens").or_else(|| count("output")),
            took: count("durationMs").unwrap_or_default(),
            failed: row["status"] == "failed",
        })
    }
}

/// How wide the two columns of numbers are.
const TOKENS: f32 = 64.;
const TOOK: f32 = 92.;

fn number(wide: f32, words: SharedString) -> Div {
    div().w(px(wide)).flex_none().text_right().truncate().child(words)
}

/// How long it took, a short one to a tenth of a second.
fn took(ms: u64, strings: &Strings) -> String {
    match ms {
        0 => UNKNOWN.to_owned(),
        1..10_000 => {
            let seconds = format!("{:.1}", (ms as f64 / 1e3).max(0.1));
            strings.t_with("{{seconds}}s", &[("seconds", Arg::Str(seconds.trim_end_matches(".0")))])
        }
        _ => elapsed(strings, ms),
    }
}

/// The name of an agent that comes with Coy in the interface language, any other as it is.
fn agent(id: &str, strings: &Strings) -> String {
    let mut letters = id.chars();
    let name = letters.next().map(|first| first.to_uppercase().chain(letters).collect::<String>()).unwrap_or_default();
    strings.t(&name).into_owned()
}

#[derive(Default)]
pub struct RequestLog {
    core: Option<Core>,
    /// The period, as the core is asked for it.
    period: Value,
    open: bool,
    rows: Option<Vec<Request>>,
    /// Where the next page begins, and the time of the first one: a period that ends now would else move on between two pages.
    next: Option<(String, Value)>,
    error: Option<SharedString>,
    reading: Option<Task<()>>,
}

impl RequestLog {
    /// The period of the page was read, or read anew. Somebody who has gone far down the list, and comes back to it from a conversation, finds it as it
    /// was.
    pub fn show(&mut self, core: Option<Core>, period: Value, cx: &mut Context<Self>) {
        let same = self.period == period;
        (self.core, self.period) = (core, period);
        if self.open {
            if !same || self.rows.as_ref().is_none_or(|rows| rows.len() <= PAGE) {
                self.read(false, cx);
            }
        } else if !same {
            self.rows = None;
        }
    }

    fn turn(&mut self, cx: &mut Context<Self>) {
        self.open = !self.open;
        if self.open {
            self.read(false, cx);
        }
        cx.notify();
    }

    fn read(&mut self, on: bool, cx: &mut Context<Self>) {
        let Some(core) = &self.core else { return };
        let mut options = self.period.clone();
        options["limit"] = json!(PAGE);
        if let Some((cursor, at)) = self.next.as_ref().filter(|_| on) {
            (options["cursor"], options["asOf"]) = (json!(cursor), at.clone());
        }
        let asked = core.spawn_while_wanted(Core::usage_requests(core.client.clone(), options.clone()));
        self.error = None;
        cx.notify();
        self.reading = Some(cx.spawn(async move |this, cx| {
            let answer = asked.await;
            let _ = this.update(cx, |log, cx| {
                log.reading = None;
                match answer {
                    Some(Ok(answer)) => {
                        let rows = answer["requests"].as_array().into_iter().flatten().filter_map(Request::read);
                        match &mut log.rows {
                            Some(shown) if on => shown.extend(rows),
                            shown => *shown = Some(rows.collect()),
                        }
                        let at = if on { options["asOf"].clone() } else { answer["generatedAt"].clone() };
                        log.next = answer["nextCursor"].as_str().map(|cursor| (cursor.to_owned(), at));
                    }
                    Some(Err(error)) => {
                        log::warn!("reading the requests: {error}");
                        log.error = Some(error_text(&error).into());
                        // Those that are still there may be of another period.
                        if !on {
                            (log.rows, log.next) = (None, None);
                        }
                    }
                    None => {}
                }
                cx.notify();
            });
        }));
    }

    fn row(&self, request: &Request, model: SharedString, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let strings = cx.global::<I18n>().0;
        let title = match request.by_itself {
            Some(own) if request.session.is_none() => t(cx, own),
            _ if request.title.is_empty() => t(cx, "Untitled session"),
            _ => request.title.clone().into(),
        };
        let own = request.by_itself.filter(|_| request.session.is_some()).map(|own| t(cx, own));
        let agent = Some(agent(&request.agent, &strings)).filter(|agent| !agent.is_empty()).map(SharedString::from);
        let when = local_time(&strings, request.at).map(|at| fact(format!("{} {}", words::day_of(request.at, &strings), at.time)));
        let facts = when.into_iter().chain([fact(model).gives_way()]).chain(agent.into_iter().chain(own).map(fact));
        let failed = request.failed.then(|| widgets::pill(t(cx, "Failed"), Tone::Danger, app));
        let name = div().min_w_0().truncate().text_color(app.text).font_weight(fonts::LABEL).child(title);
        let names = v_flex()
            .flex_1()
            .min_w_0()
            .gap(px(4.))
            .child(h_flex().w_full().gap(px(8.)).child(name).children(failed))
            .child(widgets::quiet(widgets::facts(facts), app));
        let ring = app.border_strong;
        let row = h_flex()
            .id(ElementId::Name(request.id.clone()))
            .mx(px(-8.))
            .px(px(8.))
            .py(px(8.))
            .gap(px(12.))
            .rounded(app.radius_md)
            .text_size(app.font_ui)
            .line_height(app.line_ui)
            .text_color(app.text_soft)
            .font_features(fonts::figures())
            .child(names)
            .child(number(TOKENS, request.tokens.map_or_else(|| UNKNOWN.to_owned(), words::tokens).into()))
            .child(number(TOOK, took(request.took, &strings).into()));
        let row = match request.session.clone() {
            Some(session) => row
                .tab_index(0)
                .border_1()
                .border_color(transparent_black())
                .focus_visible(move |style| style.border_color(ring))
                .cursor_pointer()
                .hover(|style| style.bg(app.hover))
                .on_click(move |_, window, cx| shell::open_worked_session(session.clone(), window, cx)),
            None => row.border_1().border_color(transparent_black()),
        };
        div().w_full().border_t_1().border_color(app.border_muted).child(row).into_any_element()
    }
}

impl Render for RequestLog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let fold = widgets::fold("request-log", t(cx, "Request log"), self.open, &app).on_click(cx.listener(|this, _, _, cx| this.turn(cx)));
        let page = v_flex().w_full().gap(px(12.)).child(h_flex().child(fold));
        if !self.open {
            return page;
        }
        let page = page.children(self.error.clone().map(|detail| widgets::error_notice(t(cx, "Couldn't load usage."), Some(detail), &app)));
        let Some(rows) = &self.rows else {
            return page.children(self.reading.is_some().then(|| super::working(t(cx, "Loading usage…"), &app)));
        };
        if rows.is_empty() {
            return page.child(widgets::muted(t(cx, "No requests recorded in this period."), &app));
        }
        let head = widgets::quiet(h_flex(), &app).w_full().gap(px(12.)).pt(px(4.)).pb(px(8.));
        let head = head.child(div().flex_1().min_w_0().truncate().child(t(cx, "Conversation")));
        let head = head.child(number(TOKENS, t(cx, "Tokens"))).child(number(TOOK, t(cx, "Time taken")));
        // The rows are many, and their models few.
        let models: BTreeMap<&str, SharedString> =
            rows.iter().map(|request| request.model.as_str()).collect::<BTreeSet<_>>().into_iter().map(|id| (id, model_name(id, cx))).collect();
        let rows = rows.iter().map(|request| self.row(request, models[request.model.as_str()].clone(), &app, cx)).collect::<Vec<_>>();
        let rows = [head.into_any_element()].into_iter().chain(rows).collect();
        let ready = self.reading.is_none();
        let more = self.next.is_some().then(|| {
            let more = widgets::button("more-requests", t(cx, "Show more"), Look::Plain, ready, &app);
            h_flex().child(more.when(ready, |more| more.on_click(cx.listener(|this, _, _, cx| this.read(true, cx)))))
        });
        page.child(widgets::card(rows, &app).py(px(6.))).children(more)
    }
}

#[cfg(test)]
mod tests {
    use coy_i18n::{Locale, Strings};
    use serde_json::json;

    use super::{Request, agent, took, work};
    use crate::strings::tests::untranslated;

    #[test]
    fn a_request_leads_to_its_conversation_unless_the_core_sent_it_for_itself() {
        let row = json!({
            "id": "00ab", "ts": 1_798_236_304_732_i64, "provider": "openai", "model": "gpt", "sessionId": "s1", "sessionTitle": " Mend the tests ",
            "agentRole": "worker", "internalKind": "", "backgroundKind": "", "tokens": 29_120, "output": 120, "durationMs": 31_000, "status": "failed",
        });
        let request = Request::read(&row).unwrap();
        assert_eq!((request.title.as_str(), request.session.as_deref(), request.by_itself), ("Mend the tests", Some("s1"), None));
        assert_eq!((request.tokens, request.took, request.failed), (Some(29_120), 31_000, true));
        let mut own = row.clone();
        (own["internalKind"], own["status"]) = (json!("session-title"), json!("completed"));
        let own = Request::read(&own).unwrap();
        assert_eq!((own.session, own.by_itself, own.failed), (None, Some("Session title"), false));
        let mut uncounted = row.clone();
        (uncounted["tokens"], uncounted["output"]) = (json!(null), json!(null));
        assert_eq!(Request::read(&uncounted).unwrap().tokens, None, "a request that has failed has no use, and not one of nothing");
        assert_eq!(Request::read(&json!({ "id": "x" })), None);
    }

    #[test]
    fn a_time_and_an_agent_are_said_in_the_language() {
        let ko = Strings::new(Locale::Ko);
        assert_eq!([0, 40, 800, 9_020, 9_970, 31_000, 612_000].map(|ms| took(ms, &ko)), ["–", "0.1초", "0.8초", "9초", "10초", "31초", "10분 12초"]);
        assert_eq!([agent("worker", &ko), agent("my-tester", &ko), agent("", &ko)], ["워커", "My-tester", ""]);
        let kinds = ["session-title", "native-web-search", "cache-warm", "memory-cycle"].map(|kind| work(kind).unwrap());
        assert_eq!(untranslated(kinds), [] as [String; 0]);
    }
}
