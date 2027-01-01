//! Settings, About, Check for problems: somebody for whom something does not work can look what it is, and send the result to whoever helps.
//! The core checks its parts (`diagnostics/runDoctor`), and the way to the provider is tried beside it, for most of what does not work does not
//! work because of that. [`findings`] has the words, [`hidden`] what is left out of a text that is copied.

use std::collections::HashMap;
use std::time::Duration;

use gpui_kit::component::{Icon, IconName, Sizable, Size, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use mixdog_app_server_client::ClientError;
use mixdog_protocol::SectionName;
use serde_json::{Value, json};

use crate::account::error_text;
use crate::connection::Core;
use crate::extensions::{call, title};
use crate::import_gate::Folders;
use crate::network::{self, Outcome};
use crate::prompt_cache::is_missing;
use crate::provider_model::ProviderPage;
use crate::settings::Category;
use crate::strings::{I18n, listed, local_time, now_ms, t};
use crate::theme::AppTheme;
use crate::updates::Updates;
use crate::widgets::{self, Fact, Look, fact, facts};
use crate::working_mark::WorkingMark;

mod findings;
mod hidden;

use findings::{COUNTS, Finding, Level, PROBLEMS, Said, Way, as_text, counted, number};
use hidden::Hidden;

const NAME: &str = "Check for problems";
const NO_PROBLEM: &str = "No problems found";
const SLOW: &str = "The check has not finished after a minute.";
const BUSY: &str = "Another check is running. Try again when it finishes.";
const FAILED: &str = "The check could not be run.";
const COPY: &str = "Copy the result";

/// The core gives each of its checks a few seconds. After this long something is wrong with the core itself.
const LONG: Duration = Duration::from_secs(60);
/// Between two questions about a repair that outlasts the core's answer, or that somebody else has begun.
const PAUSE: Duration = Duration::from_secs(3);

/// A repair by the core, from the press until somebody checks again.
enum Mending {
    /// Given up with the page. The core carries it through.
    Goes {
        _asks: Task<()>,
    },
    Refused(Said),
    Failed(SharedString),
}

struct Done {
    findings: Vec<Finding>,
    at: i64,
}

enum State {
    Idle,
    Runs { long: bool },
    Failed(&'static str, Option<SharedString>),
    Done(Done),
}

pub struct Checkup {
    core: Option<Core>,
    /// The version that runs, for the text that is copied.
    version: String,
    state: State,
    /// What is no problem is folded out.
    others: bool,
    /// Taken back with the check when somebody stops it.
    asking: Vec<Task<()>>,
    /// By the core's name of the issue.
    mending: HashMap<String, Mending>,
    /// Runs while the button says that it has copied.
    copied: Option<Task<()>>,
}

/// The page of the settings that a problem leads to.
impl EventEmitter<Category> for Checkup {}

impl Checkup {
    pub fn new(core: Option<Core>, cx: &mut Context<Self>) -> Self {
        let version = Updates::of(cx).read(cx).seen().running.to_string();
        Checkup { core, version, state: State::Idle, others: false, asking: Vec::new(), mending: HashMap::new(), copied: None }
    }

    pub fn set_core(&mut self, core: Option<Core>, cx: &mut Context<Self>) {
        self.core = core;
        self.mending.clear();
        // What another core has found stays. What it was still looking for never comes.
        if matches!(self.state, State::Runs { .. }) {
            self.stop(cx);
        }
        cx.notify();
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        self.asking.clear();
        self.state = State::Idle;
        cx.notify();
    }

    /// By a press. What a repair has said stays until then, also when another one ends and has it all checked.
    fn again(&mut self, cx: &mut Context<Self>) {
        self.mending.retain(|_, mending| matches!(mending, Mending::Goes { .. }));
        self.start(cx);
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else { return };
        (self.state, self.others) = (State::Runs { long: false }, false);
        let parts = core.spawn_while_wanted(call(core.client.clone(), "diagnostics/runDoctor", json!({})));
        let network = core.spawn_while_wanted(Core::check_connection(core.client.clone(), None));
        let looks = cx.spawn(async move |this, cx| {
            let (parts, network) = (parts.await, network.await);
            let _ = this.update(cx, |checkup, cx| checkup.hear(parts, network, cx));
        });
        let waits = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(LONG).await;
            let _ = this.update(cx, |checkup, cx| {
                if let State::Runs { long } = &mut checkup.state {
                    *long = true;
                    cx.notify();
                }
            });
        });
        self.asking = vec![looks, waits];
        cx.notify();
    }

    fn hear(&mut self, parts: Option<Result<Value, ClientError>>, network: Option<Result<Value, ClientError>>, cx: &mut Context<Self>) {
        self.state = match parts {
            Some(Ok(report)) if report["busy"] == true => State::Failed(BUSY, None),
            Some(Ok(report)) => {
                let outcome: Option<Outcome> = network.and_then(Result::ok).map(|answer| network::outcome(&answer));
                let setup = self.core.as_ref().and_then(|core| core.section(SectionName::ProviderSetup, None));
                let names = setup.as_ref().and_then(ProviderPage::from_setup).map(|page| page.names()).unwrap_or_default();
                let mut all = findings::read(&report, &|id| names.get(id).cloned());
                let way = findings::of_network(outcome.as_ref(), &t(cx, network::SYSTEM));
                // Before the others of its level: without it nothing else works.
                let at = all.iter().position(|finding| finding.level >= way.level).unwrap_or(all.len());
                all.insert(at, way);
                // Begun before this page was there, or by somebody else.
                for issue in all.iter().filter_map(|it| it.repair.as_ref()).filter(|it| it.going).map(|it| it.issue.clone()).collect::<Vec<_>>() {
                    self.mend(issue, cx);
                }
                State::Done(Done { findings: all, at: now_ms() })
            }
            Some(Err(error)) => {
                log::warn!("diagnostics/runDoctor: {error}");
                State::Failed(FAILED, (!is_missing(&error)).then(|| error_text(&error).into()))
            }
            None => State::Idle,
        };
        cx.notify();
    }

    /// Has the core repair an issue, and checks again when it has. A question about one that goes is told its outcome.
    fn mend(&mut self, issue: String, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else { return };
        if matches!(self.mending.get(&issue), Some(Mending::Goes { .. })) {
            return;
        }
        let asked = issue.clone();
        let goes = cx.spawn(async move |this, cx| {
            let answer = loop {
                let answer = core.spawn_while_wanted(call(core.client.clone(), "diagnostics/repairDoctor", json!({ "issue": asked }))).await;
                if !matches!(&answer, Some(Ok(answer)) if answer["pending"] == true) {
                    break answer;
                }
                cx.background_executor().timer(PAUSE).await;
            };
            let _ = this.update(cx, |checkup, cx| {
                let ended = match answer {
                    Some(Ok(answer)) => Said::refused(&answer).map(Mending::Refused),
                    Some(Err(error)) => Some(Mending::Failed(error_text(&error).into())),
                    None => return,
                };
                match ended {
                    Some(why) => drop(checkup.mending.insert(asked, why)),
                    None => {
                        checkup.mending.remove(&asked);
                        checkup.start(cx);
                    }
                }
                cx.notify();
            });
        });
        self.mending.insert(issue, Mending::Goes { _asks: goes });
        cx.notify();
    }

    /// The first row: how it stands with the check, and what can be done. The buttons stay where they are whatever it says.
    fn head(&self, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let strings = cx.global::<I18n>().0;
        let ready = self.core.is_some();
        let start = |words: &str, cx: &mut Context<Self>| {
            let button = widgets::button("checkup-start", t(cx, words), Look::Plain, ready, app);
            button.when(ready, |button| button.on_click(cx.listener(|this, _, _, cx| this.again(cx)))).into_any_element()
        };
        let line = |sign: Option<AnyElement>, says: Vec<Fact>| h_flex().gap(px(6.)).children(sign).child(widgets::quiet(facts(says), app).flex_1());
        let sign = |icon: IconName, ink: Hsla| Some(Icon::new(icon).size(px(14.)).flex_none().text_color(ink).into_any_element());
        let (below, buttons) = match &self.state {
            State::Idle => (None, vec![start("Start check", cx)]),
            State::Runs { long } => {
                let mark = WorkingMark::new(app.status_running).with_size(Size::Size(px(14.))).into_any_element();
                let stop = widgets::button("checkup-stop", t(cx, "Stop"), Look::Plain, true, app).on_click(cx.listener(|this, _, _, cx| this.stop(cx)));
                let buttons = if *long { vec![stop.into_any_element()] } else { Vec::new() };
                (Some(line(Some(mark), vec![fact(t(cx, if *long { SLOW } else { "Checking…" }))])), buttons)
            }
            State::Failed(what, why) => {
                let why = why.clone().map(|why| widgets::muted(why, app));
                let what = line(sign(IconName::TriangleAlert, app.warning), vec![fact(t(cx, what)).ink(app.text)]);
                (Some(v_flex().gap(px(4.)).child(what).children(why)), vec![start("Check again", cx)])
            }
            State::Done(done) => {
                let problems = number(&done.findings, Level::is_problem);
                let (sign, says) = if problems == 0 {
                    (sign(IconName::CircleCheck, app.success), t(cx, NO_PROBLEM))
                } else {
                    (sign(IconName::TriangleAlert, app.warning), counted(&strings, PROBLEMS, problems).into())
                };
                let when = local_time(&strings, done.at).map(|at| fact(at.time));
                let copy = widgets::button("checkup-copy", t(cx, if self.copied.is_some() { "Copied" } else { COPY }), Look::Plain, true, app);
                let copy = copy.on_click(cx.listener(|this, _, _, cx| this.copy(cx)));
                let says = [fact(says).counts(app.text)].into_iter().chain(when).collect();
                (Some(line(sign, says)), vec![copy.into_any_element(), start("Check again", cx)])
            }
        };
        let words = v_flex().flex_1().min_w(px(180.)).gap(px(4.)).child(title(t(cx, NAME), app)).children(below);
        let more = matches!(self.state, State::Done(_));
        h_flex()
            .w_full()
            .flex_wrap()
            .py(px(14.))
            .gap_x(px(24.))
            .gap_y(px(8.))
            .when(more, |row| row.border_b_1().border_color(app.border_muted))
            .child(words)
            .child(h_flex().flex_none().gap(px(8.)).children(buttons))
            .into_any_element()
    }

    fn problem(&self, at: usize, finding: &Finding, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let strings = cx.global::<I18n>().0;
        let (icon, ink) = if finding.level == Level::Fails { (IconName::CircleX, app.danger) } else { (IconName::TriangleAlert, app.warning) };
        let mending = finding.repair.as_ref().and_then(|repair| self.mending.get(&repair.issue));
        let goes = matches!(mending, Some(Mending::Goes { .. }));
        let icon = if goes {
            WorkingMark::new(app.status_running).with_size(Size::Size(px(16.))).into_any_element()
        } else {
            Icon::new(icon).size(px(16.)).text_color(ink).into_any_element()
        };
        let icon = div().h(app.line_ui).flex().items_center().flex_none().child(icon);
        let why = match mending {
            Some(Mending::Refused(said)) => Some(listed(&strings, said.facts(&strings)).into()),
            Some(Mending::Failed(why)) => Some(why.clone()),
            _ => None,
        };
        let says = widgets::quiet(widgets::facts_in_lines(finding.facts(&strings).into_iter().map(fact)), app).text_color(app.text);
        let words = v_flex()
            .flex_1()
            .min_w_0()
            .gap(px(2.))
            .child(title(t(cx, &finding.label), app))
            .child(says)
            .children(finding.to_do(&strings).map(|to_do| widgets::muted(to_do, app)))
            .children(why.map(|why: SharedString| widgets::muted(why, app).text_color(app.danger)));
        let repair = finding.repair.as_ref().map(|repair| {
            let button = widgets::button(("checkup-repair", at), t(cx, repair.words), Look::Plain, !goes, app);
            let issue = repair.issue.clone();
            button.when(!goes, |button| button.on_click(cx.listener(move |this, _, _, cx| this.mend(issue.clone(), cx))))
        });
        let open = finding.way.map(|way| {
            let words = if way == Way::Proxy { "Proxy settings" } else { "Open settings" };
            let button = widgets::button(("checkup-open", at), t(cx, words), Look::Plain, true, app);
            button.on_click(cx.listener(move |this, _, window, cx| match (way, this.core.clone()) {
                (Way::Page(page), _) => cx.emit(page),
                (Way::Proxy, Some(core)) => network::open(core, None, window, cx),
                (Way::Proxy, None) => {}
            }))
        });
        let row = h_flex().w_full().items_start().py(px(12.)).gap(px(10.)).border_b_1().border_color(app.border_muted);
        row.child(icon).child(words).child(h_flex().flex_none().gap(px(8.)).children(open).children(repair)).into_any_element()
    }

    /// What is no problem: how many there are in one line, and each of them once it is folded out.
    fn rest(&self, findings: &[Finding], app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let strings = cx.global::<I18n>().0;
        let counts = COUNTS.into_iter().filter_map(|(level, words)| {
            let number = number(findings, |it| it == level);
            (number > 0).then(|| fact(counted(&strings, words, number)))
        });
        let ring = app.border_strong;
        let icon = if self.others { IconName::ChevronDown } else { IconName::ChevronRight };
        let fold = h_flex()
            .id("checkup-others")
            .w_full()
            .py(px(12.))
            .gap(px(10.))
            .cursor_pointer()
            .rounded(app.radius_md)
            .border_1()
            .border_color(transparent_black())
            .tab_index(0)
            .focus_visible(move |style| style.border_color(ring))
            .child(Icon::new(icon).size(px(16.)).flex_none().text_color(app.icon_muted))
            .child(widgets::quiet(facts(counts), app).flex_1())
            .on_click(cx.listener(|this, _, _, cx| {
                this.others = !this.others;
                cx.notify();
            }));
        let rows = COUNTS.into_iter().flat_map(|(level, _)| findings.iter().filter(move |finding| finding.level == level)).map(|finding| {
            let (icon, ink) = match finding.level {
                Level::Fine => (IconName::Check, app.success),
                Level::Unused => (IconName::Minus, app.icon_muted),
                _ => (IconName::Info, app.icon_muted),
            };
            let name = div().w(px(150.)).flex_none().truncate().text_size(app.font_meta).text_color(app.text_soft).child(t(cx, &finding.label));
            h_flex()
                .w_full()
                .min_h(px(26.))
                .gap(px(10.))
                .child(Icon::new(icon).size(px(16.)).flex_none().text_color(ink))
                .child(name)
                .child(widgets::quiet(facts(finding.facts(&strings).into_iter().map(fact)), app).flex_1())
        });
        let rows: Vec<_> = if self.others { rows.collect() } else { Vec::new() };
        v_flex().w_full().child(fold).when(self.others, |rest| rest.child(v_flex().w_full().pb(px(12.)).children(rows))).into_any_element()
    }

    fn copy(&mut self, cx: &mut Context<Self>) {
        let Some(text) = self.text(cx) else { return };
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.copied = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(2)).await;
            let _ = this.update(cx, |checkup, cx| {
                checkup.copied = None;
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// What is copied for whoever helps.
    fn text(&self, cx: &App) -> Option<String> {
        let State::Done(done) = &self.state else { return None };
        let strings = cx.global::<I18n>().0;
        let home = std::env::home_dir().map(|home| home.display().to_string());
        let hidden = Hidden::of(home, Folders::from_process().map(|folders| folders.coy_home.display().to_string()));
        let about = [
            format!("Coy {}", self.version),
            format!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
            local_time(&strings, done.at).map(|at| at.full).unwrap_or_default(),
        ];
        Some(as_text(&strings, &done.findings, &about, &hidden))
    }
}

impl Render for Checkup {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let mut rows = vec![self.head(&app, cx)];
        if let State::Done(done) = &self.state {
            let findings = done.findings.clone();
            rows.extend(findings.iter().enumerate().filter(|(_, it)| it.level.is_problem()).map(|(at, finding)| self.problem(at, finding, &app, cx)));
            rows.push(self.rest(&findings, &app, cx));
        }
        widgets::card(rows, &app)
    }
}

#[cfg(test)]
mod tests {
    use super::{BUSY, COPY, FAILED, NAME, NO_PROBLEM, SLOW};
    use crate::strings::tests::untranslated;

    #[test]
    fn its_words_are_in_the_catalogs() {
        let words =
            [NAME, NO_PROBLEM, SLOW, BUSY, FAILED, COPY, "Start check", "Check again", "Checking…", "Stop", "Open settings", "Proxy settings", "Copied"];
        assert_eq!(untranslated(words), [] as [String; 0]);
    }
}
