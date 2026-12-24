//! ADR 0001 spike S2: can frames from another process reach a GPUI window fast enough?
//!
//! This program starts `coy-frame-producer` (a stand-in for the engine of ADR 0002) beside itself, reads its frames over the
//! frame channel (ADR 0009), paints each as a GPUI image, forwards pointer, keys and input method text back, and measures
//! frames per second, frame age, copy time, skipped frames and the input round trip. The report goes to a file and the
//! clipboard.

#![allow(clippy::print_stdout, reason = "the smoke run says so on its standard output")]

mod metrics;
mod producer;
mod smoke;

use std::cell::Cell;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use coy_frame_channel::{FrameReader, InputEvent};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Theme, ThemeMode, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use smallvec::smallvec;

use metrics::{Metrics, fmt_ms};

const PING_EVERY: Duration = Duration::from_millis(500);

struct FrameSpike {
    name: String,
    scale: u32,
    fps_target: u32,
    /// The scale and rate of the run whose frames are shown: the buttons change `scale` and `fps_target` before the run
    /// they start, and the line of the run they end must keep its own.
    run_scale: u32,
    run_fps: u32,
    producer: Option<producer::Producer>,
    reader: Option<FrameReader>,
    image: Option<Arc<RenderImage>>,
    image_size: (u32, u32),
    retired: Vec<Arc<RenderImage>>,
    painted: Rc<Cell<Option<Bounds<Pixels>>>>,
    metrics: Metrics,
    /// Ping echoes by the frame that carries them: a frame the screen skipped resolves at the next frame shown.
    pings: BTreeMap<u64, u64>,
    last_ping: Instant,
    producer_line: String,
    status: SharedString,
    focus: FocusHandle,
    marked: Option<String>,
    caret: Point<Pixels>,
    history: Vec<String>,
    smoke_done: bool,
}

impl FrameSpike {
    fn new(cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            name: String::new(),
            scale: 1,
            fps_target: 60,
            run_scale: 1,
            run_fps: 60,
            producer: None,
            reader: None,
            image: None,
            image_size: (0, 0),
            retired: Vec::new(),
            painted: Rc::new(Cell::new(None)),
            metrics: Metrics::new(),
            pings: BTreeMap::new(),
            last_ping: Instant::now(),
            producer_line: String::new(),
            status: "".into(),
            focus: cx.focus_handle(),
            marked: None,
            caret: point(px(0.), px(0.)),
            history: Vec::new(),
            smoke_done: false,
        };
        this.restart();
        this
    }

    /// Starts a producer at the current scale and rate on a fresh channel, keeping the measurements of the last run.
    fn restart(&mut self) {
        if self.metrics.shown > 0 {
            self.history.push(self.summary_line());
        }
        self.reader = None;
        if let Some(mut producer) = self.producer.take() {
            producer.stop();
        }
        if let Some(image) = self.image.take() {
            self.retired.push(image);
        }
        self.metrics.reset();
        self.pings.clear();
        (self.run_scale, self.run_fps) = (self.scale, self.fps_target);
        // No pointer goes to the new run until its first frame gives the size to map it on.
        self.image_size = (0, 0);
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or(0);
        self.name = format!("spike-{}-{nanos}", std::process::id());
        match producer::Producer::start(&self.name, self.scale, self.fps_target) {
            Ok(producer) => {
                self.producer = Some(producer);
                self.status = format!("프레임 생성 시작됨: {}배, {} fps", self.scale, self.fps_target).into();
            }
            Err(error) => {
                log::error!("producer start failed: {error} ({})", producer::program_path().display());
                if smoke::active() {
                    eprintln!("smoke: coy-spike-frames could not start {}: {error}", producer::program_path().display());
                    std::process::exit(1);
                }
                self.status = "프레임 생성 프로그램을 시작하지 못했습니다. 이 프로그램과 같은 폴더에 프레임 생성 프로그램 파일이 있는지 확인하십시오.".into();
            }
        }
    }

    fn poll(&mut self) {
        if let Some(producer) = self.producer.as_ref() {
            while let Ok(line) = producer.lines.try_recv() {
                if let Some((sent, seq)) = producer::parse_ping_echo(&line) {
                    self.pings.insert(seq, sent);
                } else if line.starts_with("fps=") {
                    self.producer_line = line;
                }
            }
        }
        if self.reader.is_none() && self.producer.is_some() {
            self.reader = FrameReader::open(&std::env::temp_dir(), &self.name).ok();
        }
        let Some(reader) = self.reader.as_mut() else {
            return;
        };
        if self.last_ping.elapsed() >= PING_EVERY {
            let _ = reader.send_input(&InputEvent::Ping { sent_at_micros: reader.now_micros() });
            self.last_ping = Instant::now();
        }
        let now = reader.now_micros();
        let Some(frame) = reader.latest() else {
            return;
        };
        let started = Instant::now();
        let (width, height, seq, produced_at) = (frame.width, frame.height, frame.seq, frame.produced_at_micros);
        let row = (width * 4) as usize;
        let mut bytes = Vec::with_capacity(row * height as usize);
        if frame.stride as usize == row {
            bytes.extend_from_slice(&frame.bgra[..row * height as usize]);
        } else {
            for y in 0..height as usize {
                let start = y * frame.stride as usize;
                bytes.extend_from_slice(&frame.bgra[start..start + row]);
            }
        }
        // GPUI's RenderImage holds BGRA bytes in an image::RgbaImage container.
        let Some(buffer) = image::RgbaImage::from_raw(width, height, bytes) else {
            return;
        };
        let image = Arc::new(RenderImage::new(smallvec![image::Frame::new(buffer)]));
        let copy_ms = started.elapsed().as_secs_f64() * 1000.0;
        let age_ms = now.saturating_sub(produced_at) as f64 / 1000.0;
        self.metrics.shown(seq, age_ms, copy_ms);
        let later = self.pings.split_off(&(seq + 1));
        for sent in std::mem::replace(&mut self.pings, later).into_values() {
            self.metrics.round_trip_ms.push(now.saturating_sub(sent) as f64 / 1000.0);
        }
        if let Some(previous) = self.image.replace(image) {
            self.retired.push(previous);
        }
        self.image_size = (width, height);
    }

    /// Window coordinates -> the frame's logical pixels, when the point is on the painted frame.
    fn to_frame(&self, position: Point<Pixels>) -> Option<(f32, f32)> {
        let bounds = self.painted.get()?;
        if self.image_size.0 == 0 || !bounds.contains(&position) {
            return None;
        }
        Some(frame_point(position - bounds.origin, bounds.size, self.image_size, self.run_scale))
    }

    fn send(&mut self, event: InputEvent) {
        if let Some(reader) = self.reader.as_mut() {
            let _ = reader.send_input(&event);
        }
    }

    fn summary_line(&self) -> String {
        let m = &self.metrics;
        format!(
            "{}x{} (scale {}, target {} fps): shown fps p50 {} p5 {}, frame age p50 {} ms p95 {} ms, copy p50 {} ms p95 {} ms, frame interval p95 {} ms, \
            skipped {} of {}, input round trip p50 {} ms p95 {} ms",
            self.image_size.0,
            self.image_size.1,
            self.run_scale,
            self.run_fps,
            fmt_ms(m.fps.percentile(50.0)),
            fmt_ms(m.fps.percentile(5.0)),
            fmt_ms(m.age_ms.percentile(50.0)),
            fmt_ms(m.age_ms.percentile(95.0)),
            fmt_ms(m.copy_ms.percentile(50.0)),
            fmt_ms(m.copy_ms.percentile(95.0)),
            fmt_ms(m.frame_interval_ms.percentile(95.0)),
            m.skipped,
            m.shown + m.skipped,
            fmt_ms(m.round_trip_ms.percentile(50.0)),
            fmt_ms(m.round_trip_ms.percentile(95.0)),
        )
    }

    fn report(&self, window: &Window) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "Coy S2 engine frame report");
        let _ = writeln!(out, "written: {} (unix seconds)", SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0));
        let _ = writeln!(out, "os: {} {}", std::env::consts::OS, std::env::consts::ARCH);
        let _ = writeln!(out, "window scale factor: {}", window.scale_factor());
        for name in ["XDG_SESSION_TYPE", "XDG_CURRENT_DESKTOP", "WAYLAND_DISPLAY", "DISPLAY"] {
            if let Ok(value) = std::env::var(name) {
                let _ = writeln!(out, "{name}: {value}");
            }
        }
        let _ = writeln!(out, "\nruns:");
        for line in &self.history {
            let _ = writeln!(out, "  {line}");
        }
        if self.metrics.shown > 0 {
            let _ = writeln!(out, "  {} (current)", self.summary_line());
        }
        let _ = writeln!(out, "\nproducer: {}", self.producer_line);
        out
    }

    fn save(&mut self, window: &Window, cx: &mut Context<Self>) {
        let text = self.report(window);
        cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
        let name = format!("coy-spike-frames-report-{}.txt", SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0));
        let mut folders = Vec::new();
        if let Ok(dir) = std::env::current_dir() {
            folders.push(dir);
        }
        if let Some(home) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) {
            folders.push(home.into());
        }
        let saved = folders.into_iter().map(|dir| dir.join(&name)).find(|path| std::fs::write(path, &text).is_ok());
        self.status = match saved {
            Some(path) => format!("보고서 저장됨: {} (클립보드에도 복사됨)", path.display()).into(),
            None => "보고서를 파일로 저장하지 못했습니다. 보고서는 클립보드에 복사됨.".into(),
        };
        cx.notify();
    }
}

/// UTF-16 offset inside `text` -> UTF-8 byte offset (the channel carries byte offsets, as Servo's ImeEvent does).
/// An offset from the painted frame's top-left corner, in window pixels, as the frame's logical pixels: the unit of the
/// pointer fields of the input record (ADR 0009). The producer draws `scale` device pixels per logical pixel, and
/// `frame` is the frame's size in device pixels.
fn frame_point(offset: Point<Pixels>, painted: Size<Pixels>, frame: (u32, u32), scale: u32) -> (f32, f32) {
    let scale = scale.max(1) as f32;
    let x = f32::from(offset.x) / f32::from(painted.width) * frame.0 as f32 / scale;
    let y = f32::from(offset.y) / f32::from(painted.height) * frame.1 as f32 / scale;
    (x, y)
}

fn utf16_to_byte(text: &str, utf16: usize) -> usize {
    let mut units = 0;
    for (byte, c) in text.char_indices() {
        if units >= utf16 {
            return byte;
        }
        units += c.len_utf16();
    }
    text.len()
}

impl EntityInputHandler for FrameSpike {
    fn text_for_range(&mut self, _range: Range<usize>, actual: &mut Option<Range<usize>>, _window: &mut Window, _cx: &mut Context<Self>) -> Option<String> {
        let text = self.marked.clone().unwrap_or_default();
        actual.replace(0..text.encode_utf16().count());
        Some(text)
    }

    fn selected_text_range(&mut self, _ignore_disabled_input: bool, _window: &mut Window, _cx: &mut Context<Self>) -> Option<UTF16Selection> {
        let len = self.marked.as_ref().map(|text| text.encode_utf16().count()).unwrap_or(0);
        Some(UTF16Selection { range: len..len, reversed: false })
    }

    fn marked_text_range(&self, _window: &mut Window, _cx: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.as_ref().map(|text| 0..text.encode_utf16().count())
    }

    fn unmark_text(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {
        if self.marked.take().is_some() {
            self.send(InputEvent::ImeDismissed);
        }
    }

    fn replace_text_in_range(&mut self, _range: Option<Range<usize>>, text: &str, _window: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        self.send(InputEvent::ImeCommit { text: text.to_owned() });
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _range: Option<Range<usize>>,
        text: &str,
        selection: Option<Range<usize>>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let selection = selection.map(|range| (utf16_to_byte(text, range.start) as u32, utf16_to_byte(text, range.end) as u32));
        self.marked = if text.is_empty() { None } else { Some(text.to_owned()) };
        self.send(InputEvent::ImeUpdate { text: text.to_owned(), selection });
        cx.notify();
    }

    fn bounds_for_range(&mut self, _range: Range<usize>, _bounds: Bounds<Pixels>, _window: &mut Window, _cx: &mut Context<Self>) -> Option<Bounds<Pixels>> {
        // The engine owns the caret; the spike places the candidate window where the pointer last went down.
        Some(Bounds::new(self.caret, size(px(2.), px(22.))))
    }

    fn character_index_for_point(&mut self, _point: Point<Pixels>, _window: &mut Window, _cx: &mut Context<Self>) -> Option<usize> {
        None
    }
}

impl Focusable for FrameSpike {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for FrameSpike {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.poll();
        window.request_animation_frame();
        if smoke::active() && !self.smoke_done && self.metrics.shown >= smoke::FRAMES && self.metrics.round_trip_ms.percentile(50.0).is_some() {
            self.smoke_done = true;
            println!("smoke: coy-spike-frames {}", self.summary_line());
            if let Some(mut producer) = self.producer.take() {
                producer.stop();
            }
            window.on_next_frame(|_, cx| cx.quit());
        }

        let theme = cx.theme().clone();
        let entity = cx.entity();
        let focus = self.focus.clone();
        let image = self.image.clone();
        let retired = std::mem::take(&mut self.retired);
        let painted = self.painted.clone();
        let m = &self.metrics;
        let rows = [
            ("화면 프레임/초", format!("{:.1} (목표 {})", m.fps_now, self.fps_target)),
            ("프레임 나이 p50 / p95", format!("{} / {} ms", fmt_ms(m.age_ms.percentile(50.0)), fmt_ms(m.age_ms.percentile(95.0)))),
            ("복사 시간 p50 / p95", format!("{} / {} ms", fmt_ms(m.copy_ms.percentile(50.0)), fmt_ms(m.copy_ms.percentile(95.0)))),
            ("화면 간격 p50 / p95", format!("{} / {} ms", fmt_ms(m.frame_interval_ms.percentile(50.0)), fmt_ms(m.frame_interval_ms.percentile(95.0)))),
            ("건너뛴 프레임", format!("{} / {}", m.skipped, m.shown + m.skipped)),
            ("입력 왕복 p50 / p95", format!("{} / {} ms", fmt_ms(m.round_trip_ms.percentile(50.0)), fmt_ms(m.round_trip_ms.percentile(95.0)))),
            ("프레임 크기", format!("{} × {} ({}배)", self.image_size.0, self.image_size.1, self.run_scale)),
        ];

        let pane = canvas(
            move |bounds, _, _| bounds,
            move |bounds, _, window, cx| {
                for old in retired {
                    let _ = window.drop_image(old);
                }
                window.handle_input(&focus, ElementInputHandler::new(bounds, entity), cx);
                let Some(image) = image else {
                    return;
                };
                let frame = image.size(0);
                let (fw, fh) = (frame.width.0 as f32, frame.height.0 as f32);
                if fw <= 0. || fh <= 0. {
                    return;
                }
                // Fit the frame inside the pane, never larger than one frame pixel per device pixel.
                let device = window.scale_factor();
                let fit = (f32::from(bounds.size.width) / (fw / device)).min(f32::from(bounds.size.height) / (fh / device)).min(1.0);
                let target = size(px(fw / device * fit), px(fh / device * fit));
                let origin = point(bounds.origin.x + (bounds.size.width - target.width) / 2., bounds.origin.y + (bounds.size.height - target.height) / 2.);
                let target = Bounds::new(origin, target);
                painted.set(Some(target));
                let _ = window.paint_image(target, target, Corners::default(), image, 0, false);
            },
        )
        .size_full();

        h_flex()
            .size_full()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(
                div()
                    .id("pane")
                    .flex_1()
                    .h_full()
                    .bg(rgb(0x0b0d10))
                    .track_focus(&self.focus)
                    .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, _| {
                        if let Some((x, y)) = this.to_frame(event.position) {
                            this.send(InputEvent::PointerMove { x, y });
                        }
                    }))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, event: &MouseDownEvent, window, cx| {
                            window.focus(&this.focus, cx);
                            this.caret = event.position;
                            if let Some((x, y)) = this.to_frame(event.position) {
                                this.send(InputEvent::PointerDown { x, y, button: 0, clicks: event.click_count as u8 });
                            }
                        }),
                    )
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, event: &MouseUpEvent, _, _| {
                            if let Some((x, y)) = this.to_frame(event.position) {
                                this.send(InputEvent::PointerUp { x, y, button: 0 });
                            }
                        }),
                    )
                    .on_scroll(cx.listener(|this, event: &ScrollEvent, window, _| {
                        let delta = event.delta.pixel_delta(window.line_height());
                        if let Some((x, y)) = this.to_frame(event.position) {
                            this.send(InputEvent::Scroll { x, y, dx: f32::from(delta.x), dy: f32::from(delta.y) });
                        }
                    }))
                    .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, _| {
                        let keystroke = &event.keystroke;
                        let m = &keystroke.modifiers;
                        let modifiers = u8::from(m.control) | (u8::from(m.alt) << 1) | (u8::from(m.shift) << 2) | (u8::from(m.platform) << 3);
                        this.send(InputEvent::KeyDown { key: keystroke.key.clone(), text: keystroke.key_char.clone(), modifiers });
                    }))
                    .child(pane),
            )
            .child(
                v_flex()
                    .w(px(360.))
                    .h_full()
                    .gap_3()
                    .p_4()
                    .border_l_1()
                    .border_color(theme.border)
                    .child(div().text_lg().font_weight(FontWeight::SEMIBOLD).child("Coy S2 · 엔진 프레임 시험"))
                    .child(div().text_sm().text_color(theme.muted_foreground).child(
                        "왼쪽 화면을 눌러 포커스를 준 뒤 마우스를 움직이고 한글을 입력해 보십시오. 1배와 2배를 각각 30초 이상 돌린 뒤 보고서를 저장하십시오.",
                    ))
                    .child(v_flex().gap_1p5().children(rows.into_iter().map(|(label, value)| {
                        h_flex()
                            .justify_between()
                            .text_sm()
                            .child(div().text_color(theme.muted_foreground).child(label))
                            .child(div().font_family(theme.mono_font_family.clone()).child(value))
                    })))
                    .child(div().text_xs().text_color(theme.muted_foreground).font_family(theme.mono_font_family.clone()).child(self.producer_line.clone()))
                    .child(
                        h_flex()
                            .gap_2()
                            .flex_wrap()
                            .child(Button::new("scale-1").label("1배").when(self.scale == 1, |b| b.primary()).on_click(cx.listener(|this, _, _, cx| {
                                this.scale = 1;
                                this.restart();
                                cx.notify();
                            })))
                            .child(Button::new("scale-2").label("2배").when(self.scale == 2, |b| b.primary()).on_click(cx.listener(|this, _, _, cx| {
                                this.scale = 2;
                                this.restart();
                                cx.notify();
                            })))
                            .child(Button::new("fps-30").label("30 fps").when(self.fps_target == 30, |b| b.primary()).on_click(cx.listener(
                                |this, _, _, cx| {
                                    this.fps_target = 30;
                                    this.restart();
                                    cx.notify();
                                },
                            )))
                            .child(Button::new("fps-60").label("60 fps").when(self.fps_target == 60, |b| b.primary()).on_click(cx.listener(
                                |this, _, _, cx| {
                                    this.fps_target = 60;
                                    this.restart();
                                    cx.notify();
                                },
                            ))),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .child(Button::new("reset").label("측정 초기화").on_click(cx.listener(|this, _, _, cx| {
                                this.metrics.reset();
                                cx.notify();
                            })))
                            .child(Button::new("save").primary().label("보고서 저장").on_click(cx.listener(|this, _, window, cx| this.save(window, cx)))),
                    )
                    .when(!self.status.is_empty(), |this| this.child(div().text_sm().text_color(theme.green).child(self.status.clone())))
                    .when(!self.history.is_empty(), |this| {
                        this.child(div().text_xs().font_weight(FontWeight::SEMIBOLD).child("지난 측정"))
                            .children(self.history.iter().map(|line| div().text_xs().text_color(theme.muted_foreground).child(line.clone())))
                    }),
            )
    }
}

fn main() {
    smoke::start("coy-spike-frames", Duration::from_secs(120));
    // The icons the Kit components draw (the checkbox tick among them) come from `Assets`; without it they render blank.
    gpui_kit::application().with_assets(gpui_kit::assets::Assets).run(|cx: &mut App| {
        gpui_kit::init(cx);
        Theme::change(ThemeMode::Dark, None, cx);
        let bounds = Bounds::centered(None, size(px(1680.), px(960.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions { title: Some("Coy S2 · 엔진 프레임 시험".into()), ..Default::default() }),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, |_, cx| cx.new(FrameSpike::new)).detach();
        cx.activate(true);
    });
}

#[cfg(test)]
mod tests {
    use super::frame_point;
    use gpui_kit::{point, px, size};

    #[test]
    fn the_pointer_reaches_the_producer_in_logical_pixels_at_any_scale() {
        // Issue #7: at 2x the dot was drawn at twice the cursor's offset, because the spike sent device pixels and the
        // producer scaled them again.
        let at = |x: f32, y: f32| point(px(x), px(y));
        let logical = size(px(1280.), px(900.));
        assert_eq!(frame_point(at(283., 146.), logical, (2560, 1800), 2), (283., 146.));
        assert_eq!(frame_point(at(310., 189.), logical, (1280, 900), 1), (310., 189.));
        // A frame painted at half its logical size: the point halfway across is still halfway across the frame.
        assert_eq!(frame_point(at(320., 225.), size(px(640.), px(450.)), (2560, 1800), 2), (640., 450.));
    }
}
