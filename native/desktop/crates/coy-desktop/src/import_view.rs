//! The Mixdog import offer (ADR 0016, decision 1): before the desktop starts or finds a core, when Coy's data folder has
//! no data yet and Mixdog's exists, it offers to bring Mixdog's sessions and settings over. Import runs `coyd
//! import-mixdog --check --json`, shows what comes over, then runs the import with its progress and says how it ended;
//! Not now is remembered in the desktop's preferences. An import left unfinished is offered again until it is finished
//! or abandoned, since `coyd serve` refuses to start meanwhile.

use std::path::PathBuf;

use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Sizable, h_flex, v_flex};
use gpui_kit::*;
use tokio::sync::mpsc;

use crate::import_gate::{self, Gate, ImportMode, ImportOutcome, ImportReport};
use crate::prefs::Prefs;
use crate::strings::{t, t_with};
use crate::theme::AppTheme;
use crate::widgets::{Look, action, error_notice, muted, success_notice};

/// What the screen shows.
#[derive(Debug, Clone, PartialEq)]
pub enum Phase {
    /// The offer: Import, Not now.
    Offer,
    /// An import that did not finish: Finish import, Abandon.
    Resume,
    /// `--check` or `--abandon` runs.
    Checking,
    /// The check passed: what comes over, and Import now.
    Ready { memory: String },
    /// The import runs: its progress messages so far.
    Importing { progress: Vec<String> },
    /// The import finished: its report.
    Done { report: ImportReport },
    /// The command refused: its code and the core's message.
    Refused { code: String, message: String },
    /// The command could not run or ended without its answer.
    Failed { message: String },
}

/// Refusals a retry cannot fix: Coy starts as it is.
const FINAL: [&str; 6] = ["coy_not_empty", "coy_migration_unfinished", "already_imported", "source_missing", "overlap", "no_import"];

pub enum ImportEvent {
    /// Start or find the core as before (after an import, a skip, or a refusal Coy starts past).
    Start,
}

impl EventEmitter<ImportEvent> for ImportView {}

enum Message {
    Progress(String),
    Ended(ImportMode, ImportOutcome),
}

pub struct ImportView {
    phase: Phase,
    program: PathBuf,
    _run: Option<Task<()>>,
}

impl ImportView {
    pub fn new(gate: Gate) -> Self {
        let phase = if gate == Gate::Resume { Phase::Resume } else { Phase::Offer };
        ImportView { phase, program: mixdog_launch::ensure_core::core_binary(), _run: None }
    }

    pub fn phase(&self) -> &Phase {
        &self.phase
    }

    /// Runs the command on a thread of its own; its progress and its end come back to the screen.
    fn run(&mut self, mode: ImportMode, cx: &mut Context<Self>) {
        let (send, mut receive) = mpsc::unbounded_channel();
        let program = self.program.clone();
        std::thread::Builder::new()
            .name("coy-import".into())
            .spawn(move || {
                let progress = send.clone();
                let outcome = import_gate::run_import(&program, mode, None, &mut |message| {
                    let _ = progress.send(Message::Progress(message.to_owned()));
                });
                let _ = send.send(Message::Ended(mode, outcome));
            })
            .ok();
        self.phase = if mode == ImportMode::Import { Phase::Importing { progress: Vec::new() } } else { Phase::Checking };
        self._run = Some(cx.spawn(async move |this, cx| {
            while let Some(message) = receive.recv().await {
                if this.update(cx, |view, cx| view.on_message(message, cx)).is_err() {
                    break;
                }
            }
        }));
        cx.notify();
    }

    fn on_message(&mut self, message: Message, cx: &mut Context<Self>) {
        match message {
            Message::Progress(line) => {
                if let Phase::Importing { progress } = &mut self.phase {
                    progress.push(line);
                }
            }
            Message::Ended(mode, outcome) => self.phase = ended(mode, outcome),
        }
        if matches!(self.phase, Phase::Done { .. }) && Prefs::get(cx).mixdog_import_declined {
            Prefs::update(cx, |prefs| prefs.mixdog_import_declined = false);
        }
        cx.notify();
    }

    fn not_now(&mut self, cx: &mut Context<Self>) {
        Prefs::update(cx, |prefs| prefs.mixdog_import_declined = true);
        cx.emit(ImportEvent::Start);
    }

    fn buttons(&self, app: &AppTheme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let not_now =
            || action("import-not-now", t(cx, "Not now"), Look::Plain, true, app).on_click(cx.listener(|this, _, _, cx| this.not_now(cx))).into_any_element();
        let start = |label: &str| {
            action("import-continue", t(cx, label), Look::Primary, true, app)
                .on_click(cx.listener(|_, _, _, cx| cx.emit(ImportEvent::Start)))
                .into_any_element()
        };
        match &self.phase {
            Phase::Offer => vec![
                not_now(),
                action("import-check", t(cx, "Import"), Look::Primary, true, app)
                    .on_click(cx.listener(|this, _, _, cx| this.run(ImportMode::Check, cx)))
                    .into_any_element(),
            ],
            Phase::Resume => vec![
                action("import-abandon", t(cx, "Abandon"), Look::Danger, true, app)
                    .on_click(cx.listener(|this, _, _, cx| this.run(ImportMode::Abandon, cx)))
                    .into_any_element(),
                action("import-resume", t(cx, "Finish import"), Look::Primary, true, app)
                    .on_click(cx.listener(|this, _, _, cx| this.run(ImportMode::Import, cx)))
                    .into_any_element(),
            ],
            Phase::Checking | Phase::Importing { .. } => vec![],
            Phase::Ready { .. } => vec![
                not_now(),
                action("import-run", t(cx, "Import now"), Look::Primary, true, app)
                    .on_click(cx.listener(|this, _, _, cx| this.run(ImportMode::Import, cx)))
                    .into_any_element(),
            ],
            Phase::Done { .. } => vec![start("Continue")],
            Phase::Refused { code, .. } if FINAL.contains(&code.as_str()) => vec![start("Continue")],
            Phase::Refused { code, .. } if code == "publish_started" => {
                vec![
                    action("import-resume", t(cx, "Finish import"), Look::Primary, true, app)
                        .on_click(cx.listener(|this, _, _, cx| this.run(ImportMode::Import, cx)))
                        .into_any_element(),
                ]
            }
            Phase::Refused { .. } | Phase::Failed { .. } => {
                vec![
                    not_now(),
                    action("import-retry", t(cx, "Try again"), Look::Primary, true, app)
                        .on_click(cx.listener(|this, _, _, cx| this.run(ImportMode::Check, cx)))
                        .into_any_element(),
                ]
            }
        }
    }
}

/// How a run of the command lands on the screen.
pub fn ended(mode: ImportMode, outcome: ImportOutcome) -> Phase {
    match (mode, outcome) {
        (ImportMode::Check, ImportOutcome::Done { report, .. }) => Phase::Ready { memory: report.memory },
        (ImportMode::Import, ImportOutcome::Done { report, .. }) => Phase::Done { report: *report },
        // An abandoned import leaves Coy's folder as it was: the offer stands again.
        (ImportMode::Abandon, ImportOutcome::Done { .. }) => Phase::Offer,
        (_, ImportOutcome::Refused { code, message }) => Phase::Refused { code, message },
        (_, ImportOutcome::Failed { message }) => Phase::Failed { message },
    }
}

/// What an import brings over (ADR 0016, decision 5), in words, and what it leaves.
pub const COMES_OVER: [&str; 5] = [
    "Sessions and the files they use",
    "Settings, rules, prompts and output styles",
    "Agents, workflows, skills and plugins",
    "Schedules, webhooks and bots, paused until you turn them on",
    "API keys",
];

/// The memory line of a check or an import (`compatible: PostgreSQL 16`, `omitted: …`).
pub fn memory_line(memory: &str) -> (&'static str, Option<String>) {
    match memory.split_once(':').map(|(kind, rest)| (kind.trim(), rest.trim())) {
        Some(("compatible", _)) => ("Memory comes over.", None),
        Some(("omitted", reason)) => ("Memory stays in Mixdog: {{reason}}", Some(reason.to_owned())),
        _ => ("Memory stays in Mixdog: {{reason}}", Some(memory.to_owned())),
    }
}

impl Render for ImportView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let bullet =
            |text: SharedString| h_flex().gap(px(8.)).child(div().size(px(4.)).rounded_full().bg(app.text_muted)).child(div().text_color(app.text).child(text));
        let (title, body): (SharedString, Vec<AnyElement>) = match &self.phase {
            Phase::Offer => (
                t(cx, "Bring over your Mixdog sessions and settings"),
                vec![
                    div()
                        .text_color(app.text_muted)
                        .child(t(cx, "Coy can copy your Mixdog data into Coy. Mixdog's own folder is not changed."))
                        .into_any_element(),
                    muted(t(cx, "Not now starts Coy without your Mixdog data. Once Coy has data of its own, it cannot be brought over."), &app)
                        .into_any_element(),
                ],
            ),
            Phase::Resume => (
                t(cx, "An import from Mixdog is not finished"),
                vec![
                    div()
                        .text_color(app.text_muted)
                        .child(t(cx, "Coy cannot start until it is finished. Finish it, or abandon it if no files have moved yet."))
                        .into_any_element(),
                ],
            ),
            Phase::Checking => (
                t(cx, "Bring over your Mixdog sessions and settings"),
                vec![
                    h_flex()
                        .gap(px(8.))
                        .text_color(app.text_muted)
                        .child(Spinner::new().color(app.status_running).with_size(gpui_kit::component::Size::Small))
                        .child(t(cx, "Checking…"))
                        .into_any_element(),
                ],
            ),
            Phase::Ready { memory } => {
                let (line, reason) = memory_line(memory);
                let memory = match reason {
                    Some(reason) => t_with(cx, line, &[("reason", coy_i18n::Arg::Str(&reason))]),
                    None => t(cx, line),
                };
                let mut body = vec![div().text_color(app.text_muted).child(t(cx, "These come over:")).into_any_element()];
                body.extend(COMES_OVER.map(|item| bullet(t(cx, item)).into_any_element()));
                body.push(bullet(memory).into_any_element());
                body.push(
                    muted(t(cx, "Provider sign-ins do not move: sign in again under Settings → Providers. Keep Mixdog closed until the import ends."), &app)
                        .into_any_element(),
                );
                (t(cx, "Ready to bring over"), body)
            }
            Phase::Importing { progress } => {
                let mut body: Vec<AnyElement> =
                    progress.iter().rev().skip(1).rev().map(|line| muted(SharedString::from(line.clone()), &app).into_any_element()).collect();
                let current = progress.last().cloned().map(SharedString::from).unwrap_or_else(|| t(cx, "Importing…"));
                body.push(
                    h_flex()
                        .gap(px(8.))
                        .text_color(app.text)
                        .child(Spinner::new().color(app.status_running).with_size(gpui_kit::component::Size::Small))
                        .child(current)
                        .into_any_element(),
                );
                (t(cx, "Importing…"), body)
            }
            Phase::Done { report } => (t(cx, "Import finished"), report_lines(report, &app, cx)),
            Phase::Refused { code, message } => {
                let copy = import_gate::refusal_copy(code);
                let detail = copy.show_message.then(|| SharedString::from(message.clone()));
                (t(cx, copy.title), vec![error_notice(t(cx, copy.advice), detail, &app).into_any_element()])
            }
            Phase::Failed { message } => (
                t(cx, "The import could not start"),
                // The command's diagnostics as they came; the lines the desktop writes itself are catalog keys.
                vec![error_notice(t(cx, "Try again. Mixdog's folder was not changed."), Some(t(cx, message)), &app).into_any_element()],
            ),
        };
        let buttons = self.buttons(&app, cx);
        v_flex().size_full().items_center().justify_center().bg(app.sheet).child(
            v_flex()
                .w(px(620.))
                .max_w(relative(0.92))
                .gap(px(16.))
                .p(px(32.))
                .rounded(app.radius_sheet)
                .border_1()
                .border_color(app.border)
                .bg(app.popup_bg)
                .text_size(app.font_ui)
                .line_height(app.line_ui)
                .child(
                    div().text_size(app.font_page_title).line_height(app.line_page_title).font_weight(FontWeight::SEMIBOLD).text_color(app.text).child(title),
                )
                .child(v_flex().w_full().gap(px(10.)).children(body))
                .child(h_flex().w_full().pt(px(8.)).gap(px(8.)).justify_end().children(buttons)),
        )
    }
}

/// What a finished import brought over and what it asks of the person, from its report.
fn report_lines(report: &ImportReport, app: &AppTheme, cx: &App) -> Vec<AnyElement> {
    let total: usize = report.copied.values().sum();
    let mut lines = vec![success_notice(t_with(cx, "{{total}} imported", &[("total", coy_i18n::Arg::Int(total as i64))]), app).into_any_element()];
    let copied: Vec<String> = report.copied.iter().map(|(category, count)| format!("{category} {count}")).collect();
    if !copied.is_empty() {
        lines.push(muted(SharedString::from(copied.join(" · ")), app).into_any_element());
    }
    let (memory, reason) = memory_line(&report.memory);
    lines.push(muted(reason.map_or_else(|| t(cx, memory), |reason| t_with(cx, memory, &[("reason", coy_i18n::Arg::Str(&reason))])), app).into_any_element());
    let mut asks = Vec::new();
    if !report.account_references.is_empty() {
        asks.push(t_with(cx, "Sign in again: {{items}}", &[("items", coy_i18n::Arg::Str(&report.account_references.join(", ")))]));
    }
    if !report.paused.is_empty() {
        asks.push(t_with(cx, "Paused until you turn them on: {{items}}", &[("items", coy_i18n::Arg::Str(&report.paused.join(", ")))]));
    }
    if !report.omitted_sessions.is_empty() {
        let names: Vec<String> = report.omitted_sessions.iter().map(|(id, reason)| format!("{id} ({reason})")).collect();
        asks.push(t_with(cx, "Sessions this Coy cannot read, left out: {{items}}", &[("items", coy_i18n::Arg::Str(&names.join(", ")))]));
    }
    if !report.unknown_config_keys.is_empty() {
        asks.push(t_with(cx, "Settings this Coy does not know: {{items}}", &[("items", coy_i18n::Arg::Str(&report.unknown_config_keys.join(", ")))]));
    }
    let reenter = report.keys_to_reenter();
    if !reenter.is_empty() {
        asks.push(t_with(cx, "Keychain keys not copied: {{items}}", &[("items", coy_i18n::Arg::Str(&reenter.join(", ")))]));
    }
    let kept = report.key_conflicts();
    if !kept.is_empty() {
        asks.push(t_with(cx, "API keys Coy already had, kept: {{items}}", &[("items", coy_i18n::Arg::Str(&kept.join(", ")))]));
    }
    if !report.unlisted_entries.is_empty() {
        asks.push(t_with(cx, "Not brought over, unknown to this Coy: {{items}}", &[("items", coy_i18n::Arg::Str(&report.unlisted_entries.join(", ")))]));
    }
    lines.extend(asks.into_iter().map(|line| div().text_color(app.text).child(line).into_any_element()));
    lines
}

#[cfg(test)]
mod tests {
    // Not `super::*`: the Kit's glob brings GPUI's own `test` attribute, which would shadow Rust's.
    use super::{FINAL, Phase, ended, memory_line};
    use crate::import_gate::{self, ImportMode, ImportOutcome, REFUSAL_CODES, parse_line, refusal_copy};

    fn outcome(lines: &[&str], code: i32) -> ImportOutcome {
        let parsed: Vec<_> = lines.iter().filter_map(|line| parse_line(line)).collect();
        import_gate::outcome_of(&parsed, Some(code), "")
    }

    /// The lines `coyd import-mixdog --json` printed in this package's runs (a stand-in Mixdog beside a fresh Coy).
    const RUNNING: &str = r#"{"type":"error","code":"daemon_running","message":"Quit Mixdog, including its daemon, before importing."}"#;
    const NOT_EMPTY: &str =
        r#"{"type":"error","code":"coy_not_empty","message":"/p/home/.coy/data/userdata already exists. Use a new Coy folder; histories cannot be merged."}"#;
    const READY: &str = r#"{"type":"result","status":"Ready to import","report":{"copied":{},"excluded":{},"omittedSessions":{},"paused":[],"unknownConfigKeys":[],"memory":"omitted: no PG_VERSION","accountReferences":[],"keychainAccounts":[]}}"#;

    #[test]
    fn a_check_lands_on_ready_and_an_import_on_its_report() {
        assert_eq!(ended(ImportMode::Check, outcome(&[READY], 0)), Phase::Ready { memory: "omitted: no PG_VERSION".into() });
        let done = r#"{"type":"result","status":"Import complete","report":{"copied":{"sessions":3},"memory":"compatible: PostgreSQL 16"}}"#;
        let Phase::Done { report } = ended(ImportMode::Import, outcome(&[done], 0)) else { panic!("an import lands on its report") };
        assert_eq!(report.copied["sessions"], 3);
        assert_eq!(ended(ImportMode::Abandon, outcome(&[READY], 0)), Phase::Offer, "an abandoned import offers again");
    }

    #[test]
    fn each_refusal_is_worded_and_says_whether_a_retry_helps() {
        let Phase::Refused { code, message } = ended(ImportMode::Check, outcome(&[RUNNING], 1)) else { panic!("a refusal") };
        assert_eq!(refusal_copy(&code).title, "Mixdog is still running");
        assert!(message.contains("Quit Mixdog"));
        let Phase::Refused { code, .. } = ended(ImportMode::Check, outcome(&[NOT_EMPTY], 1)) else { panic!("a refusal") };
        assert_eq!(refusal_copy(&code).title, "Coy already has data");
        assert!(FINAL.contains(&code.as_str()), "a used Coy folder is not retried: Coy starts with its data");
        // Every code the command has gets its own words; the generic copy is only for a code this build does not know.
        let generic = refusal_copy("import_failed");
        for code in REFUSAL_CODES.iter().filter(|code| !matches!(**code, "import_failed")) {
            assert_ne!(refusal_copy(code), generic, "{code}");
        }
        assert_eq!(refusal_copy("a_newer_code"), generic);
        assert!(matches!(ended(ImportMode::Import, import_gate::outcome_of(&[], Some(2), "error: unexpected argument")), Phase::Failed { .. }));
    }

    #[test]
    fn the_memory_line_reads_the_report() {
        assert_eq!(memory_line("compatible: PostgreSQL 16"), ("Memory comes over.", None));
        assert_eq!(memory_line("omitted: no PG_VERSION"), ("Memory stays in Mixdog: {{reason}}", Some("no PG_VERSION".to_owned())));
    }
}
