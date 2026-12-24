//! ADR 0001 spike S1: does Hangul compose correctly in GPUI?
//!
//! Three fields side by side: the GPUI Kit textarea the composer will use, a Kit single-line input, and a plain field on
//! GPUI's own input handler. Every input method call and every keystroke goes to one log. The person types the listed words,
//! ticks what looked right and saves a report (also copied to the clipboard, without the platform log) to send back. The report names the fields by
//! their implementation (kit-textarea, kit-input, raw-field); the screen does not.

#![allow(clippy::print_stdout, reason = "the smoke run says so on its standard output")]

mod event_log;
mod platform_log;
mod raw_input;
mod report;
mod smoke;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::{ActiveTheme, Theme, ThemeMode, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use event_log::{EventLog, Source, quoted_with_code_points};
use raw_input::RawInput;

const CHECKS: [&str; 6] = [
    "조합 중인 글자가 입력란 안에 밑줄과 함께 보입니다",
    "확정된 글자가 입력한 그대로입니다 (안녕하세요, 닭볶음탕, 값없이)",
    "조합 중에 Backspace를 누르면 자모가 하나씩 지워집니다",
    "조합 중에 다른 입력란을 눌러도 글자가 사라지거나 두 번 들어가지 않습니다",
    "한자 후보 창이 커서 바로 옆에 뜹니다",
    "한/영을 여러 번 바꿔 섞어 입력해도 글자가 섞이지 않습니다",
];

struct Spike {
    log: Entity<EventLog>,
    textarea: Entity<TextareaState>,
    input: Entity<InputState>,
    raw: Entity<RawInput>,
    note: Entity<InputState>,
    checks: [bool; 6],
    status: SharedString,
    /// The marked range each Kit field last showed (textarea, input). The Kit emits no `InputEvent` for marked text, so
    /// the spike watches the fields and logs a `preedit` line whenever the range changes (issue #7).
    kit_marked: [Option<std::ops::Range<usize>>; 2],
}

impl Spike {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let log = cx.new(|_| EventLog::new());
        cx.observe(&log, |_, _, cx| cx.notify()).detach();

        let textarea = cx.new(|cx| TextareaState::new(window, cx).auto_grow(3, 8).placeholder("여러 줄로 입력해 보십시오"));
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("한 줄로 입력해 보십시오"));
        let note = cx.new(|cx| InputState::new(window, cx).placeholder("남길 말이 있으면 적어 주십시오 (선택)"));
        let raw = cx.new(|cx| RawInput::new(log.clone(), "여기에도 입력해 보십시오", cx));
        cx.observe(&raw, |_, _, cx| cx.notify()).detach();

        cx.subscribe_in(&textarea, window, move |this, state, event: &InputEvent, window, cx| {
            let value = state.read(cx).value().to_string();
            let marked = state.update(cx, |state, cx| state.marked_text_range(window, cx));
            this.record_kit(Source::KitTextarea, event, &value, marked, cx);
        })
        .detach();
        cx.subscribe_in(&input, window, move |this, state, event: &InputEvent, window, cx| {
            let value = state.read(cx).value().to_string();
            let marked = state.update(cx, |state, cx| state.marked_text_range(window, cx));
            this.record_kit(Source::KitInput, event, &value, marked, cx);
        })
        .detach();

        cx.observe_in(&textarea, window, |this, state, window, cx| {
            let marked = state.update(cx, |state, cx| state.marked_text_range(window, cx));
            let value = state.read(cx).value().to_string();
            this.record_kit_preedit(0, Source::KitTextarea, &value, marked, cx);
        })
        .detach();
        cx.observe_in(&input, window, |this, state, window, cx| {
            let marked = state.update(cx, |state, cx| state.marked_text_range(window, cx));
            let value = state.read(cx).value().to_string();
            this.record_kit_preedit(1, Source::KitInput, &value, marked, cx);
        })
        .detach();

        let keys_log = log.clone();
        cx.observe_keystrokes(move |_, event, _, cx| {
            let detail = keystroke_line(&event.keystroke);
            keys_log.update(cx, |log, cx| {
                log.push(Source::Keys, "keystroke", detail);
                cx.notify();
            });
        })
        .detach();

        let layout = cx.keyboard_layout().name().to_string();
        log.update(cx, |log, _| log.push(Source::App, "start", format!("keyboard layout {layout}")));
        textarea.update(cx, |state, cx| state.focus(window, cx));

        Self { log, textarea, input, raw, note, checks: [false; 6], status: "".into(), kit_marked: [None, None] }
    }

    fn record_kit(&mut self, source: Source, event: &InputEvent, value: &str, marked: Option<std::ops::Range<usize>>, cx: &mut Context<Self>) {
        let (kind, detail) = match event {
            InputEvent::Change => ("change", format!("text={} marked={marked:?}", quoted_with_code_points(value))),
            InputEvent::Focus => ("focus", format!("marked={marked:?}")),
            InputEvent::Blur => ("blur", format!("text={} marked={marked:?}", quoted_with_code_points(value))),
            InputEvent::PressEnter { secondary, shift } => ("enter", format!("secondary={secondary} shift={shift}")),
        };
        self.log.update(cx, |log, cx| {
            log.push(source, kind, detail);
            cx.notify();
        });
    }

    fn record_kit_preedit(&mut self, slot: usize, source: Source, value: &str, marked: Option<std::ops::Range<usize>>, cx: &mut Context<Self>) {
        if self.kit_marked[slot] == marked {
            return;
        }
        self.kit_marked[slot] = marked.clone();
        self.log.update(cx, |log, cx| {
            log.push(source, "preedit", format!("text={} marked={marked:?}", quoted_with_code_points(value)));
            cx.notify();
        });
    }

    fn report_text(&self, platform_log: bool, cx: &App) -> String {
        let textarea = self.textarea.read(cx).value().to_string();
        let input = self.input.read(cx).value().to_string();
        let note = self.note.read(cx).value().to_string();
        let raw = self.raw.read(cx).text().to_owned();
        let checks: Vec<report::Check<'_>> = CHECKS.iter().zip(self.checks).map(|(label, ok)| report::Check { label, ok }).collect();
        let fields = [
            report::Field { name: "kit-textarea", text: &textarea },
            report::Field { name: "kit-input", text: &input },
            report::Field { name: "raw-field", text: &raw },
        ];
        report::render(cx.keyboard_layout().name(), &checks, &note, &fields, self.log.read(cx).entries(), platform_log)
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let text = self.report_text(true, cx);
        cx.write_to_clipboard(ClipboardItem::new_string(self.report_text(false, cx)));
        let (status, detail) = match report::save(&text) {
            Ok(path) => (format!("보고서 저장됨: {} (플랫폼 기록을 뺀 내용은 클립보드에도 복사됨)", path.display()), format!("saved {}", path.display())),
            Err(error) => (
                "보고서를 파일로 저장하지 못했습니다. 저장 위치의 쓰기 권한을 확인한 뒤 다시 저장하십시오. 플랫폼 기록을 뺀 보고서는 클립보드에 복사됨."
                    .to_owned(),
                format!("save failed: {error}"),
            ),
        };
        self.status = status.into();
        self.log.update(cx, |log, cx| {
            log.push(Source::App, "report", detail);
            cx.notify();
        });
        cx.notify();
    }

    fn clear_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.textarea.update(cx, |state, cx| state.set_value("", window, cx));
        self.input.update(cx, |state, cx| state.set_value("", window, cx));
        self.raw.update(cx, |raw, cx| raw.reset(window, cx));
        self.log.update(cx, |log, cx| {
            log.push(Source::App, "clear-fields", "");
            cx.notify();
        });
    }

    fn field_block(&self, title: &'static str, hint: &'static str, field: AnyElement, text: &str, cx: &App) -> Div {
        let theme = cx.theme();
        let points = if text.is_empty() { "비어 있음".to_owned() } else { quoted_with_code_points(text) };
        v_flex()
            .gap_1p5()
            .child(
                h_flex()
                    .gap_2()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                    .child(div().text_sm().text_color(theme.muted_foreground).child(hint)),
            )
            .child(field)
            .child(div().text_xs().text_color(theme.muted_foreground).font_family(theme.mono_font_family.clone()).child(points))
    }
}

impl Render for Spike {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if smoke::first_render() {
            // Next-frame callbacks run when the following frame starts, so this frame has been drawn by then.
            window.on_next_frame(|_, cx| {
                println!("smoke: coy-spike-ime drew its first frame");
                cx.quit();
            });
        }
        let theme = cx.theme().clone();
        let textarea_text = self.textarea.read(cx).value().to_string();
        let input_text = self.input.read(cx).value().to_string();
        let raw_text = self.raw.read(cx).text().to_owned();
        let env_line = report::environment_lines()
            .into_iter()
            .filter(|(name, _)| name != "program")
            .map(|(name, value)| format!("{name}={value}"))
            .collect::<Vec<_>>()
            .join("  ·  ");

        let checks = v_flex().gap_2().children(CHECKS.iter().enumerate().map(|(index, label)| {
            Checkbox::new(("check", index)).label(*label).checked(self.checks[index]).on_click(cx.listener(move |this, checked: &bool, _, cx| {
                this.checks[index] = *checked;
                cx.notify();
            }))
        }));

        let entries = self.log.read(cx).entries();
        let total = entries.len();
        let rows: Vec<Div> = entries
            .iter()
            .rev()
            .take(400)
            .map(|entry| {
                let color = match entry.source {
                    Source::RawField => theme.blue,
                    Source::KitTextarea | Source::KitInput => theme.foreground,
                    Source::Keys => theme.muted_foreground,
                    Source::App => theme.green,
                };
                div().text_color(color).child(format!("{:>7} {:<12} {:<17} {}", entry.millis, entry.source.label(), entry.kind, entry.detail))
            })
            .collect();

        v_flex()
            .size_full()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .px_5()
                    .py_3()
                    .border_b_1()
                    .border_color(theme.border)
                    .child(
                        v_flex().gap_0p5().child(div().text_lg().font_weight(FontWeight::SEMIBOLD).child("Coy S1 · 한글 조합 시험")).child(
                            div().text_sm().text_color(theme.muted_foreground).child(
                                "입력란 3개에 같은 낱말을 입력하고, 맞게 보인 항목에 표시한 뒤 보고서를 저장하십시오. 보고서는 클립보드에도 복사됩니다.",
                            ),
                        ),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                Button::new("clear-fields").label("입력란 비우기").on_click(cx.listener(|this, _, window, cx| this.clear_fields(window, cx))),
                            )
                            .child(Button::new("clear-log").label("기록 지우기").on_click(cx.listener(|this, _, _, cx| {
                                this.log.update(cx, |log, cx| {
                                    log.clear();
                                    cx.notify();
                                })
                            })))
                            .child(Button::new("save").primary().label("보고서 저장").on_click(cx.listener(|this, _, _, cx| this.save(cx)))),
                    ),
            )
            .child(div().px_5().py_1p5().text_xs().text_color(theme.muted_foreground).font_family(theme.mono_font_family.clone()).child(env_line))
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .items_start()
                    .child(
                        v_flex()
                            .id("fields")
                            .w(relative(0.5))
                            .h_full()
                            .overflow_y_scroll()
                            .gap_5()
                            .p_5()
                            .child(self.field_block("① 작성기", "여러 줄 입력란", Textarea::new(&self.textarea).into_any_element(), &textarea_text, cx))
                            .child(self.field_block("② 한 줄 입력", "한 줄 입력란", Input::new(&self.input).into_any_element(), &input_text, cx))
                            .child(self.field_block("③ 직접 만든 입력란", "비교용", self.raw.clone().into_any_element(), &raw_text, cx))
                            .child(v_flex().gap_2().child(div().font_weight(FontWeight::SEMIBOLD).child("맞게 보인 항목")).child(checks))
                            .child(Input::new(&self.note))
                            .when(!self.status.is_empty(), |this| this.child(div().text_sm().text_color(theme.green).child(self.status.clone()))),
                    )
                    .child(
                        v_flex()
                            .w(relative(0.5))
                            .h_full()
                            .border_l_1()
                            .border_color(theme.border)
                            .child(
                                div()
                                    .px_4()
                                    .py_2()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(format!("입력기 기록 (최근 {} / 전체 {total})", total.min(400))),
                            )
                            .child(
                                div()
                                    .id("log")
                                    .flex_1()
                                    .min_h_0()
                                    .overflow_y_scroll()
                                    .px_4()
                                    .pb_4()
                                    .text_xs()
                                    .font_family(theme.mono_font_family.clone())
                                    .children(rows),
                            ),
                    ),
            )
    }
}

/// `ctrl-shift-a char="A"`: the modifiers that were down, the key, and the text it produced, if any.
fn keystroke_line(keystroke: &Keystroke) -> String {
    let m = &keystroke.modifiers;
    let mut parts: Vec<&str> = Vec::new();
    if m.control {
        parts.push("ctrl");
    }
    if m.alt {
        parts.push("alt");
    }
    if m.shift {
        parts.push("shift");
    }
    if m.platform {
        parts.push("super");
    }
    if m.function {
        parts.push("fn");
    }
    parts.push(&keystroke.key);
    match &keystroke.key_char {
        Some(text) => format!("{} char={}", parts.join("-"), quoted_with_code_points(text)),
        None => parts.join("-"),
    }
}

fn main() {
    platform_log::install();
    smoke::start("coy-spike-ime", std::time::Duration::from_secs(120));
    // The icons the Kit components draw (the checkbox tick among them) come from `Assets`; without it they render blank.
    gpui_kit::application().with_assets(gpui_kit::assets::Assets).run(|cx: &mut App| {
        gpui_kit::init(cx);
        Theme::change(ThemeMode::Dark, None, cx);
        raw_input::bind_keys(cx);
        let bounds = Bounds::centered(None, size(px(1200.), px(820.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions { title: Some("Coy S1 · 한글 조합 시험".into()), ..Default::default() }),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| Spike::new(window, cx))).detach();
        cx.activate(true);
    });
}
