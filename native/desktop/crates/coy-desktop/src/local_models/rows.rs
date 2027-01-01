//! How a model looks in a list: one that is installed, one that can be, and how far its download is.

use coy_i18n::Arg;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::{Icon, IconName, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::status::{Fit, Job, Model, Phase, Stands, State, Status, Tuning};
use super::{LocalModelsPanel, Place, RUNTIME, memory};
use crate::extensions::title;
use crate::provider_model::Tone;
use crate::strings::{facts_of, size, t, t_with};
use crate::theme::AppTheme;
use crate::widgets::{self, Fact, Look, fact};
use crate::workbench::long::grouped;
use crate::workbench::side::{reachable, small_button};

/// Where there is less room than this for the words of a row, its buttons go below them.
const WORDS: Pixels = px(240.);

/// How a model runs, for whoever knows what a graphics card is.
pub const fn fit_words(fit: Fit) -> &'static str {
    match fit {
        Fit::Gpu => "Runs on the graphics card",
        Fit::Split => "Runs partly on the processor, slower",
        Fit::Cpu => "Runs on the processor, slow",
        Fit::TooLarge => "Too large for this computer, needs {{size}} of memory",
    }
}

pub const NO_TOOLS: &str = "Cannot use tools, so agents cannot work with it";

const OPTIMIZE: &str = "Optimize speed";
const READS: &str = "Reads {{number}} tokens/s";
const WRITES: &str = "Writes {{number}} tokens/s";
const CHANGED: &str = "Something has changed, the speed has to be measured again";
/// The core has one queue for all of its models, and a measurement stands in it like a message.
const AFTERWARDS: &str = "Local models answer afterwards";

/// A speed as a person says it: three digits are enough, and one after the point where there is none else.
fn speed(per_second: f64) -> String {
    if per_second < 9.95 {
        return format!("{per_second:.1}").trim_end_matches(".0").to_owned();
    }
    let unit = 10_f64.powi((per_second.log10().floor() as i32 - 2).max(0));
    grouped(((per_second / unit).round() * unit) as usize)
}

/// What a row says of the measurement, each with its number. Speeds that do not hold any more are not among it.
fn measured(tuning: Option<Tuning>) -> Vec<(&'static str, String)> {
    match tuning {
        None => Vec::new(),
        Some(tuning) if tuning.applies => vec![(READS, speed(tuning.read_per_second)), (WRITES, speed(tuning.write_per_second))],
        Some(_) => vec![(CHANGED, String::new())],
    }
}

/// What a job is at, by the core's name for it.
pub fn stage_words(job: &Job) -> &'static str {
    match (job.state, job.stage.as_str()) {
        (State::Paused, _) => "Paused",
        (State::Cancelling, _) => "Stopping…",
        (_, "tuning") => "Optimizing speed…",
        // The messages that were sent before it are answered first.
        _ if job.phase == Phase::Tune => "Waiting…",
        (_, "downloading" | "reusing") => "Downloading…",
        (_, "verifying") => "Verifying…",
        (_, "extracting" | "switching") => "Installing…",
        _ => "Preparing download…",
    }
}

/// The name of a model, and the repository of one that was found. The core joins the two.
pub fn model_name(name: &str) -> (SharedString, Option<SharedString>) {
    match facts_of(name).as_slice() {
        [repository, file] => (file_name(file), Some((*repository).to_owned().into())),
        _ => (name.to_owned().into(), None),
    }
}

/// The name of a file without the ending that all of them have.
pub fn file_name(file: &str) -> SharedString {
    let stem = file.len().checked_sub(5).filter(|at| file.get(*at..).is_some_and(|end| end.eq_ignore_ascii_case(".gguf")));
    stem.map_or(file, |at| &file[..at]).to_owned().into()
}

/// How far a job is: what it is at, the percentage, and what of what, and a bar below that. `first`: it is that of the runtime, before the model.
pub fn progress(job: &Job, first: bool, app: &AppTheme, cx: &App) -> Div {
    let label = t(cx, stage_words(job));
    let ink = if job.is_at_work() { app.status_running } else { app.icon_muted };
    let percent = job.percent();
    // There may be a download and a measurement at a time.
    let id = SharedString::from(format!("progress-{}", job.model().unwrap_or(RUNTIME)));
    let bar = widgets::bar(percent.unwrap_or_default(), px(4.), ink, app.border_muted).id(id).role(Role::ProgressIndicator);
    let bar = bar.aria_label(label.clone()).aria_min_numeric_value(0.).aria_max_numeric_value(100.);
    let bar = bar.when_some(percent, |bar, percent| bar.aria_numeric_value(percent.round()));
    let runtime = first.then(|| fact(RUNTIME).ink(app.text_soft));
    let bytes = job.bytes().map(|(received, total)| {
        let (received, total) = (size(received), size(total));
        fact(t_with(cx, "{{received}} of {{total}}", &[("received", Arg::Str(&received)), ("total", Arg::Str(&total))]))
    });
    let percent = percent.map(|percent| fact(format!("{percent:.0}%")).ink(app.text_soft));
    let afterwards = (job.phase == Phase::Tune).then(|| fact(t(cx, AFTERWARDS)));
    let facts = widgets::facts_in_lines(runtime.into_iter().chain([fact(label)]).chain(percent).chain(bytes).chain(afterwards));
    // The words stand where the facts of the model stood, and the bar in the room between two rows: what is below does not move when a job begins
    // or ends.
    let bar = bar.absolute().left_0().bottom(px(-7.)).max_w(px(420.));
    div().relative().w_full().child(widgets::quiet(facts, app)).child(bar)
}

/// What a row has beside and below its words.
#[derive(Default)]
pub struct Parts {
    /// At the right, before the buttons.
    pub says: Option<Div>,
    pub buttons: Vec<AnyElement>,
    /// Below the words.
    pub below: Option<Div>,
    /// Below all of it, as wide as the row.
    pub notice: Option<Div>,
}

impl Parts {
    pub fn row(self, head: Div, last: bool, app: &AppTheme) -> AnyElement {
        let has_end = self.says.is_some() || !self.buttons.is_empty();
        let buttons = (!self.buttons.is_empty()).then(|| h_flex().gap(px(8.)).children(self.buttons));
        let end = has_end.then(|| h_flex().flex_none().gap(px(12.)).children(self.says).children(buttons));
        let words = v_flex().flex_1().min_w(WORDS).gap(px(4.)).child(head).children(self.below);
        let line = h_flex().w_full().flex_wrap().justify_between().gap_x(px(24.)).gap_y(px(10.)).child(words).children(end);
        let row = v_flex().w_full().py(px(14.)).gap(px(10.)).when(!last, |row| row.border_b_1().border_color(app.border_muted));
        row.child(line).children(self.notice).into_any_element()
    }
}

impl LocalModelsPanel {
    fn head(name: SharedString, pill: Option<Div>, facts: Vec<Fact>, app: &AppTheme) -> Div {
        let line = h_flex().w_full().min_w_0().gap(px(8.)).child(title(name, app).min_w_0().truncate()).children(pill);
        let facts = (!facts.is_empty()).then(|| widgets::quiet(widgets::facts_in_lines(facts), app));
        v_flex().w_full().min_w_0().gap(px(4.)).child(line).children(facts)
    }

    /// How a model runs here, and what it cannot do.
    pub(super) fn about(status: &Status, model: &Model, app: &AppTheme, cx: &App) -> impl Iterator<Item = Fact> + use<> {
        let runs = status.runs(model).map(|fit| {
            let needs = memory(model.estimated_vram_bytes.unwrap_or(model.size_bytes));
            fact(t_with(cx, fit_words(fit), &[("size", Arg::Str(&needs))]))
        });
        let no_tools = (model.supports_function_calling == Some(false)).then(|| fact(t(cx, NO_TOOLS)).ink(app.warning));
        runs.into_iter().chain(no_tools)
    }

    /// The same with where it is from, if it was found, and its size.
    fn all_about(status: &Status, model: &Model, from: Option<SharedString>, app: &AppTheme, cx: &App) -> Vec<Fact> {
        from.map(fact).into_iter().chain([fact(size(model.size_bytes))]).chain(Self::about(status, model, app, cx)).collect()
    }

    pub(super) fn installed_row(&self, status: &Status, model: &Model, last: bool, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let place = Place::Model(model.id.clone());
        let tune = status.tune_stands(model);
        let is_tuned = matches!(tune, Some(Stands::Comes(_)));
        let idle = !self.asked.contains(&place);
        let (name, from) = model_name(&model.name);
        // While it is measured it is loaded again and again.
        let pill = status.loaded(model).filter(|_| !is_tuned).map(|is_there| {
            let (label, tone) = if is_there { ("Loaded", Tone::Positive) } else { ("Loading…", Tone::Neutral) };
            widgets::pill(t(cx, label), tone, app)
        });
        let (id, called) = (model.id.clone(), name.clone());
        let can = idle && !is_tuned;
        let delete = small_button(SharedString::from(format!("delete-{id}")), Lucide::Trash, t(cx, "Delete"), can, app);
        let delete = if can {
            reachable(delete, app).on_click(cx.listener(move |this, _, window, cx| this.delete(id.clone(), called.clone(), window, cx)))
        } else {
            delete
        };
        // One that cannot be used by agents is not offered to a task.
        let is_new = self.new.contains(&model.id) && status.enabled && model.supports_function_calling != Some(false);
        let below = is_new.then(|| self.new_line(&model.id, app, cx));
        let mut parts = tune.as_ref().map(|stands| self.job_parts(stands, None, app, cx)).unwrap_or_default();
        if tune.is_none() && status.can_tune(model) {
            parts.buttons.push(Self::tune_button(model, idle, app, cx));
        }
        parts.buttons.push(delete.into_any_element());
        parts.notice = match (below, self.trouble_at(&place, app).or(parts.notice)) {
            (Some(below), trouble) => Some(v_flex().w_full().gap(px(10.)).children(trouble).child(below)),
            (None, trouble) => trouble,
        };
        // Its progress has the line of the facts.
        let facts = if is_tuned {
            Vec::new()
        } else {
            let measured = measured(model.tuning).into_iter().map(|(words, number)| fact(t_with(cx, words, &[("number", Arg::Str(&number))])));
            Self::all_about(status, model, from, app, cx).into_iter().chain(measured).collect()
        };
        parts.row(Self::head(name, pill, facts, app), last, app)
    }

    /// Once it has been done, and as long as that holds, it is a small one.
    fn tune_button(model: &Model, idle: bool, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let (id, name) = (model.id.clone(), SharedString::from(format!("tune-{}", model.id)));
        let press = cx.listener(move |this: &mut Self, _: &ClickEvent, _, cx| this.tune(id.clone(), cx));
        let button = if model.tuning.is_some_and(|tuning| tuning.applies) {
            let button = small_button(name, Lucide::Gauge, t(cx, OPTIMIZE), idle, app);
            if idle { reachable(button, app) } else { button }
        } else {
            widgets::button(name, t(cx, OPTIMIZE), Look::Plain, idle, app)
        };
        button.when(idle, |button| button.on_click(press)).into_any_element()
    }

    /// Said once, where a model has just been installed.
    fn new_line(&self, id: &str, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let model = id.to_owned();
        let begin = widgets::button("task-with-model", t(cx, "New task with this model"), Look::Plain, true, app)
            .on_click(cx.listener(move |this, _, _, cx| this.begin_with(&model, cx)));
        let sign = Icon::new(IconName::Check).size(px(16.)).flex_none().text_color(app.success);
        let words = widgets::muted(t(cx, "Installed. Choose it in the model list of the message field."), app).text_color(app.text_soft);
        let words = h_flex().flex_1().min_w(WORDS).gap(px(8.)).child(sign).child(div().flex_1().min_w_0().child(words));
        h_flex().w_full().flex_wrap().gap_x(px(24.)).gap_y(px(8.)).child(words).child(begin)
    }

    pub(super) fn offered_row(&self, status: &Status, model: &Model, leads: bool, last: bool, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let stands = self.stands(status, model);
        let (name, from) = model_name(&model.name);
        let mut parts = self.model_parts(&stands, model, leads, app, cx);
        // Nothing of it is on the disk, and it is in the list only because somebody has looked at it once.
        if model.was_found() && matches!(stands, Stands::Offered | Stands::TooLarge) {
            let id = model.id.clone();
            let forget = small_button(SharedString::from(format!("forget-{id}")), IconName::Close, t(cx, "Remove from the list"), true, app);
            parts.buttons.push(reachable(forget, app).on_click(cx.listener(move |this, _, _, cx| this.forget(id.clone(), cx))).into_any_element());
        }
        let pill = model.recommended.then(|| div().flex_none().px(px(6.)).rounded_full().bg(app.hover).child(widgets::muted(t(cx, "Recommended"), app)));
        // Its download says how large it is, and the other facts were read before it began.
        let facts = if parts.below.is_some() { from.map(fact).into_iter().collect() } else { Self::all_about(status, model, from, app, cx) };
        parts.row(Self::head(name, pill, facts, app), last, app)
    }

    pub(super) fn stands<'a>(&self, status: &'a Status, model: &Model) -> Stands<'a> {
        status.stands(model, &self.wishes, self.asked.contains(&Place::Model(model.id.clone())))
    }

    /// What can be done with a model that is not installed.
    pub(super) fn model_parts(&self, stands: &Stands<'_>, model: &Model, leads: bool, app: &AppTheme, cx: &mut Context<Self>) -> Parts {
        let id = model.id.clone();
        let name = |what: &str| SharedString::from(format!("{what}-{}", model.id));
        let mut parts = match stands {
            Stands::TooLarge => Parts::default(),
            Stands::Offered => {
                let look = if leads { Look::Primary } else { Look::Plain };
                let install = widgets::button(name("install"), t(cx, "Install"), look, true, app);
                let install = install.on_click(cx.listener(move |this, _, _, cx| this.install(id.clone(), cx)));
                Parts { buttons: vec![install.into_any_element()], ..Parts::default() }
            }
            Stands::Waits => {
                // It can be taken back as long as it is only a wish.
                let can = self.wishes.contains(&id);
                let cancel = widgets::button(name("cancel"), t(cx, "Cancel"), Look::Plain, can, app);
                let cancel = cancel.when(can, |button| button.on_click(cx.listener(move |this, _, _, cx| this.unwish(&id, cx))));
                let words = if can { "Waiting for llama.cpp" } else { "Preparing download…" };
                Parts { below: Some(widgets::muted(t(cx, words), app)), buttons: vec![cancel.into_any_element()], ..Parts::default() }
            }
            Stands::Comes(job) | Stands::Paused(job) | Stands::Failed(job) => {
                let waits = (job.phase == Phase::Runtime).then_some(model.id.as_str());
                self.job_parts(stands, waits, app, cx)
            }
        };
        parts.notice = self.trouble_at(&Place::Model(model.id.clone()), app).or(parts.notice);
        parts
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{AFTERWARDS, CHANGED, NO_TOOLS, OPTIMIZE, READS, WRITES, file_name, fit_words, measured, model_name, speed, stage_words};
    use crate::local_models::status::{Fit, Job, Tuning};
    use crate::strings::tests::untranslated;

    #[test]
    fn a_found_model_is_named_by_its_file_and_beside_it_by_its_repository() {
        assert_eq!(model_name("Qwen3.5 4B Q4_K_M"), ("Qwen3.5 4B Q4_K_M".into(), None));
        assert_eq!(model_name("ggml-org/Qwen3 \u{b7} Q4/Qwen3-8B.gguf"), ("Q4/Qwen3-8B".into(), Some("ggml-org/Qwen3".into())));
        assert_eq!([file_name("a.GGUF"), file_name("모델"), file_name("gguf")], ["a", "모델", "gguf"]);
    }

    fn stage_of(phase: &str, state: &str, stage: &str) -> &'static str {
        stage_words(&serde_json::from_value::<Job>(json!({ "phase": phase, "state": state, "stage": stage })).unwrap())
    }

    fn stage(state: &str, stage: &str) -> &'static str {
        stage_of("model", state, stage)
    }

    #[test]
    fn what_a_job_is_at() {
        assert_eq!(stage("running", "downloading"), "Downloading…");
        assert_eq!(stage("paused", "downloading"), "Paused", "the core leaves the last stage of one that was stopped");
        assert_eq!(stage("cancelling", "downloading"), "Stopping…");
        assert_eq!(stage("running", "something new"), "Preparing download…");
        assert_eq!(stage_of("tune", "running", "tuning"), "Optimizing speed…");
        assert_eq!(stage_of("tune", "running", "preparing"), "Waiting…", "an answer may have to be finished first");
        assert_eq!(stage_of("tune", "cancelling", "tuning"), "Stopping…");
    }

    #[test]
    fn a_speed_has_the_digits_that_a_person_says() {
        let said = [(174.6, "175"), (26.8, "27"), (8.46, "8.5"), (8.0, "8"), (9.94, "9.9"), (9.96, "10"), (0.43, "0.4"), (999.7, "1 000"), (2843.7, "2 840")];
        for (measured, words) in said {
            assert_eq!(speed(measured), words.replace(' ', "\u{202f}"), "{measured}");
        }
    }

    #[test]
    fn a_row_has_the_speeds_only_as_long_as_they_hold() {
        let of = |applies| Some(Tuning { applies, read_per_second: 174.6, write_per_second: 8.46 });
        assert!(measured(None).is_empty());
        assert_eq!(measured(of(true)), [(READS, "175".to_owned()), (WRITES, "8.5".to_owned())]);
        assert_eq!(measured(of(false)), [(CHANGED, String::new())]);
    }

    #[test]
    fn the_words_kept_in_tables_are_in_the_catalogs() {
        let fits = [Fit::Gpu, Fit::Split, Fit::Cpu, Fit::TooLarge].map(fit_words);
        let stages = ["", "downloading", "verifying", "extracting"].map(|name| stage("running", name));
        let more = [stage("paused", ""), stage("cancelling", ""), NO_TOOLS, "Loaded", "Loading…", "Waiting for llama.cpp"];
        let tunes = [stage_of("tune", "running", ""), stage_of("tune", "running", "tuning"), OPTIMIZE, READS, WRITES, CHANGED, AFTERWARDS];
        assert_eq!(untranslated(fits.into_iter().chain(stages).chain(more).chain(tunes)), [""; 0]);
    }
}
