//! What a new conversation would begin with, beside its composer until it has begun: how many tokens go with every request, what they are
//! made of, and the way to the page or the file that makes a part smaller. The core composes the first request for the folder and the
//! model that are chosen (`thread/startingContext`), and it is asked again when one of them changes, when the popover opens, and when
//! the person comes back from another page.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use coy_i18n::Arg;
use coy_presentation::reading::short_tokens;
use coy_presentation::start_context::{Item, Kind, Part, StartContext};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, IconName, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use mixdog_app_server_client::engine::Client;
use mixdog_app_server_client::{CallOptions, ClientError, ProtocolClient};
use serde_json::{Value, json};

use crate::connection::Core;
use crate::settings::Category;
use crate::strings::{self, t};
use crate::theme::AppTheme;
use crate::{fonts, project, widgets};

/// The choice of a folder and a model has settled after this.
const SETTLED: Duration = Duration::from_millis(250);
/// Servers that are still connecting are asked for again after this, so many times.
const CONNECTING: Duration = Duration::from_secs(3);
const TRIES: u8 = 10;
/// So many files or servers have a line.
const LINES: usize = 4;

const TITLE: &str = "Expected starting context";
const ABOUT: &str = "This goes with every request, together with the conversation.";
const WAITING: &str = "Still connecting, not counted yet: {{names}}";
const OPEN: &str = "Open {{name}}";
pub const STARTS_WITH: &str = "Starts with about {{tokens}} tokens";

/// Where a part is made smaller.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Leads {
    To(Category),
    /// The instructions that one model gets.
    ToModelInstructions,
}

/// The page of a part; `None` for what no page changes.
fn page(kind: Kind) -> Option<Leads> {
    Some(match kind {
        Kind::Base | Kind::Files => Leads::To(Category::Instructions),
        Kind::Model => Leads::ToModelInstructions,
        Kind::Agents => Leads::To(Category::Agents),
        Kind::Skills => Leads::To(Category::Extensions),
        Kind::Mcp => Leads::To(Category::Mcp),
        Kind::Project | Kind::Memory | Kind::Tools => return None,
    })
}

impl Core {
    async fn starting_context(client: Arc<Client>, begins: Begins) -> Result<Value, ClientError> {
        client.call_raw("thread/startingContext", begins.params(), CallOptions::default()).await
    }
}

/// What a figure is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Begins {
    /// `None` in no project.
    pub folder: Option<String>,
    /// `None` leaves the model to the core.
    pub model: Option<(String, String)>,
    /// With what ultracode brings along; `None` leaves that to the core, too.
    pub ultracode: Option<bool>,
}

impl Begins {
    fn params(&self) -> Value {
        let mut params = json!({});
        if let Some(folder) = &self.folder {
            params["cwd"] = json!(folder);
        }
        if let Some((provider, model)) = &self.model {
            (params["provider"], params["model"]) = (json!(provider), json!(model));
        }
        if let Some(on) = self.ultracode {
            params["ultracode"] = json!(on);
        }
        params
    }
}

#[derive(Default)]
pub struct StartLine {
    core: Option<Core>,
    begins: Option<Begins>,
    known: Option<StartContext>,
    asking: Option<Task<()>>,
}

impl EventEmitter<Leads> for StartLine {}

impl StartLine {
    pub fn set_core(&mut self, core: Option<&Core>) {
        if self.core.is_some() != core.is_some() {
            // Another connection may be one to another core.
            (self.begins, self.known, self.asking) = (None, None, None);
        }
        self.core = core.cloned();
    }

    /// `begins`: what a conversation would begin with here; `None` in one that has begun.
    pub fn set(&mut self, begins: Option<Begins>, cx: &mut Context<Self>) {
        if self.begins != begins {
            self.begins = begins;
            if self.begins.is_none() {
                self.known = None;
            }
            self.ask(SETTLED, cx);
            cx.notify();
        }
    }

    /// Something else may have changed what goes along.
    pub fn look(&mut self, cx: &mut Context<Self>) {
        self.ask(Duration::ZERO, cx);
    }

    fn ask(&mut self, after: Duration, cx: &mut Context<Self>) {
        let (Some(core), Some(begins)) = (self.core.clone(), self.begins.clone()) else {
            self.asking = None;
            return;
        };
        self.asking = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(after).await;
            for _ in 0..TRIES {
                let Some(answer) = core.spawn_while_wanted(Core::starting_context(core.client.clone(), begins.clone())).await else { return };
                let known = answer.inspect_err(|error| log::warn!("thread/startingContext: {error}")).ok().as_ref().and_then(StartContext::read);
                let waits = known.as_ref().is_some_and(|known| !known.waiting.is_empty());
                let told = this.update(cx, |line, cx| {
                    if line.known != known {
                        line.known = known;
                        cx.notify();
                    }
                });
                if told.is_err() || !waits {
                    return;
                }
                cx.background_executor().timer(CONNECTING).await;
            }
        }));
    }

    pub fn known(&self) -> Option<&StartContext> {
        self.known.as_ref()
    }

    /// The parts, each with its size; one that a page changes leads there.
    fn part(&self, part: &Part, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let size = div().flex_none().text_color(app.text_muted).child(short_tokens(part.tokens));
        let ring = app.border_strong;
        let line = h_flex()
            .id(part.kind.name())
            .w_full()
            .h(px(26.))
            .gap(px(8.))
            .px(px(8.))
            .rounded(app.radius_md)
            .text_size(app.font_ui)
            .text_color(app.text)
            .child(div().min_w_0().flex_1().truncate().child(t(cx, part.kind.name())))
            .child(size);
        let line = match page(part.kind) {
            Some(leads) => line
                .border_1()
                .border_color(transparent_black())
                .tab_index(0)
                .focus_visible(move |style| style.border_color(ring))
                .cursor_pointer()
                .hover(|style| style.bg(app.hover))
                .child(Icon::new(IconName::ChevronRight).size(px(12.)).flex_none().text_color(app.icon_muted))
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(leads))),
            // The sizes stand under each other, with the arrow and without.
            None => line.border_1().border_color(transparent_black()).child(div().size(px(12.)).flex_none()),
        };
        let more = part.items.len().saturating_sub(LINES);
        let items: Vec<_> = part.items.iter().take(LINES).enumerate().map(|(at, item)| self.item(part.kind, at, item, app, cx)).collect();
        let more = (more > 0).then(|| {
            let more = strings::t_with(cx, "{{count}} more", &[("count", Arg::Int(more as i64))]);
            div().pl(px(20.)).h(px(22.)).text_size(app.font_meta).text_color(app.text_muted).child(more)
        });
        v_flex().w_full().child(line).children(items).children(more)
    }

    /// A server, or an instruction file, which opens in the program that the system has for it.
    fn item(&self, kind: Kind, at: usize, item: &Item, app: &AppTheme, cx: &mut Context<Self>) -> Stateful<Div> {
        let is_file = kind == Kind::Files;
        let home = std::env::home_dir().filter(|_| cfg!(not(windows)));
        let (name, lies) = if is_file { (project::name(&item.name), project::parent(&item.name, home.as_deref())) } else { (item.name.clone(), None) };
        let ring = app.border_strong;
        h_flex()
            .id((kind.name(), at))
            .w_full()
            .h(px(22.))
            .gap(px(6.))
            .pl(px(20.))
            .pr(px(8.))
            .rounded(app.radius_md)
            .border_1()
            .border_color(transparent_black())
            .text_size(app.font_meta)
            .text_color(app.text_soft)
            .child(div().flex_none().max_w(px(150.)).truncate().child(name))
            .child(div().min_w_0().flex_1().truncate().text_color(app.text_muted).children(lies))
            .child(div().flex_none().text_color(app.text_muted).child(short_tokens(item.tokens)))
            .child(div().size(px(12.)).flex_none())
            .when(is_file, |line| {
                let (path, about) = (item.name.clone(), strings::t_with(cx, OPEN, &[("name", Arg::Str(&item.name))]));
                line.tab_index(0)
                    .focus_visible(move |style| style.border_color(ring))
                    .cursor_pointer()
                    .hover(|style| style.bg(app.hover))
                    .tooltip(move |window, cx| Tooltip::new(about.clone()).build(window, cx))
                    .on_click(move |_, _, cx| cx.open_with_system(Path::new(&path)))
            })
    }
}

impl Render for StartLine {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let Some(known) = self.known.clone() else { return div() };
        let used = short_tokens(known.tokens);
        let figure = known.window.map_or(used.clone(), |window| format!("{used} / {}", short_tokens(window)));
        let line = h_flex()
            .w_full()
            .justify_between()
            .gap(px(12.))
            .text_size(app.font_ui)
            .line_height(app.line_ui)
            .child(div().font_weight(fonts::LABEL).text_color(app.text).child(t(cx, TITLE)))
            .child(div().flex_none().text_color(app.text_muted).child(figure));
        let bar = known.percent().map(|percent| widgets::bar(percent as f64, px(6.), start_ink(&known, &app), app.border_muted));
        let parts: Vec<_> = known.parts.iter().map(|part| self.part(part, &app, cx)).collect();
        let waiting = (!known.waiting.is_empty()).then(|| {
            let names = strings::t_with(cx, WAITING, &[("names", Arg::Str(&known.waiting.join(", ")))]);
            widgets::muted(names, &app)
        });
        let about = widgets::muted(t(cx, ABOUT), &app);
        // The rows stand out to both sides by as much as their ground is wider than their text.
        let parts = v_flex().mx(px(-8.)).children(parts);
        v_flex().w_full().gap(px(10.)).child(line).children(bar).child(parts).children(waiting).child(about)
    }
}

pub fn start_ink(start: &StartContext, app: &AppTheme) -> Hsla {
    if start.is_a_lot() { app.warning } else { app.text_muted }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{ABOUT, Begins, Core, Leads, OPEN, STARTS_WITH, TITLE, WAITING, page};
    use crate::connection::tests::{answered, connected};
    use crate::settings::Category;
    use crate::strings::tests::untranslated;
    use coy_presentation::start_context::Kind;

    #[test]
    fn the_core_is_asked_for_the_chosen_folder_and_model() {
        let begins = Begins { folder: Some("/w/app".into()), model: Some(("p".into(), "m".into())), ultracode: Some(true) };
        assert_eq!(begins.params(), json!({ "cwd": "/w/app", "provider": "p", "model": "m", "ultracode": true }));
        assert_eq!(Begins { folder: None, model: None, ultracode: None }.params(), json!({}));
    }

    #[tokio::test]
    async fn it_is_asked_by_its_own_method() {
        let (client, conn, _) = connected().await;
        let asked = tokio::spawn(Core::starting_context(client, Begins { folder: Some("/w/app".into()), model: None, ultracode: None }));
        let (method, params) = answered(&conn, json!({ "tokens": 9, "parts": [] })).await;
        assert_eq!((method.as_str(), params), ("thread/startingContext", json!({ "cwd": "/w/app" })));
        assert_eq!(asked.await.unwrap().unwrap()["tokens"], 9);
    }

    #[test]
    fn it_is_said_in_every_language() {
        // Some languages have these two as English has them.
        let names = Kind::ALL.into_iter().filter(|kind| !matches!(kind, Kind::Agents | Kind::Skills)).map(Kind::name);
        let words = names.chain([TITLE, ABOUT, WAITING, OPEN, STARTS_WITH]);
        assert_eq!(untranslated(words), [] as [String; 0]);
    }

    #[test]
    fn a_part_leads_to_the_page_that_changes_it() {
        assert_eq!(page(Kind::Model), Some(Leads::ToModelInstructions));
        assert_eq!(page(Kind::Mcp), Some(Leads::To(Category::Mcp)));
        assert_eq!(page(Kind::Files), Some(Leads::To(Category::Instructions)));
        assert_eq!(page(Kind::Tools), None);
    }
}
