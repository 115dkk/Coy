use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;
use std::sync::mpsc::{self, SyncSender};
use std::time::{Duration, Instant};

use coy_frame_channel::{Damage, FrameWriter, InputEvent as Wire};
use serde_json::json;
use servo::{
    CompositionEvent, CompositionState, DeviceIntRect, DeviceIntSize, DevicePoint, EventLoopWaker, ImeEvent, InputEvent, Key, KeyState, KeyboardEvent,
    Modifiers, MouseButton, MouseButtonAction, MouseButtonEvent, MouseMoveEvent, NamedKey, Opts, Preferences, RenderingContext, ServoBuilder,
    SoftwareRenderingContext, WebView, WebViewBuilder, WebViewDelegate, WebViewPoint, WheelDelta, WheelEvent, WheelMode,
};

use crate::metrics::{CLOSE, Timings, emit, peak_bytes};
use crate::pixels::{LARGE, SMALL, swizzle};

#[derive(Clone)]
struct Wake(SyncSender<()>);

impl EventLoopWaker for Wake {
    fn clone_box(&self) -> Box<dyn EventLoopWaker> {
        Box::new(self.clone())
    }
    fn wake(&self) {
        let _ = self.0.try_send(());
    }
}

#[derive(Default)]
struct Notifications {
    ready: Cell<bool>,
    animating: Cell<bool>,
}

impl WebViewDelegate for Notifications {
    fn notify_new_frame_ready(&self, _: WebView) {
        self.ready.set(true);
    }
    fn notify_animating_changed(&self, _: WebView, active: bool) {
        self.animating.set(active);
    }
}

fn composition(view: &WebView, state: CompositionState, data: String) {
    view.notify_input_event(InputEvent::Ime(ImeEvent::Composition(CompositionEvent { state, data })));
}

fn key_event(state: KeyState, text: String) -> InputEvent {
    let key = if text == "Backspace" { Key::Named(NamedKey::Backspace) } else { Key::Character(text) };
    InputEvent::Keyboard(KeyboardEvent::from_state_and_key(state, key))
}

fn input(view: &WebView, marked: &mut Option<String>, event: Wire) {
    let mut scale = view.hidpi_scale_factor();
    let point = |x: f32, y: f32| WebViewPoint::Device(DevicePoint::new(x * scale.get(), y * scale.get()));
    let event = match event {
        Wire::PointerMove { x, y } => InputEvent::MouseMove(MouseMoveEvent::new(point(x, y))),
        Wire::PointerDown { x, y, button, .. } => {
            InputEvent::MouseButton(MouseButtonEvent::new(MouseButtonAction::Down, MouseButton::from(button), point(x, y)))
        }
        Wire::PointerUp { x, y, button } => InputEvent::MouseButton(MouseButtonEvent::new(MouseButtonAction::Up, MouseButton::from(button), point(x, y))),
        Wire::Scroll { x, y, dx, dy } => {
            let delta = WheelDelta { x: (dx * scale.get()).into(), y: (dy * scale.get()).into(), z: 0., mode: WheelMode::DeltaPixel };
            InputEvent::Wheel(WheelEvent::new(delta, point(x, y), Modifiers::empty()))
        }
        Wire::KeyDown { key, text, .. } => key_event(KeyState::Down, text.unwrap_or(key)),
        Wire::KeyUp { key, .. } => key_event(KeyState::Up, key),
        Wire::ImeUpdate { text, .. } => {
            if marked.replace(text.clone()).is_none() {
                composition(view, CompositionState::Start, String::new());
            }
            composition(view, CompositionState::Update, text);
            return;
        }
        Wire::ImeCommit { text } => {
            if let Some(last) = marked.take() {
                if last != text {
                    composition(view, CompositionState::Update, text.clone());
                }
                composition(view, CompositionState::End, text);
                return;
            }
            InputEvent::Ime(ImeEvent::Commit(text))
        }
        Wire::ImeDismissed => {
            *marked = None;
            InputEvent::Ime(ImeEvent::Dismissed)
        }
        Wire::Resize { width, height, scale_milli } => {
            scale.0 = scale_milli as f32 / 1000.;
            view.set_hidpi_scale_factor(scale);
            view.resize((width, height).into());
            return;
        }
        Wire::Ping { .. } => return,
    };
    view.notify_input_event(event);
}

fn paint(view: &WebView, context: &dyn RenderingContext, writer: &mut FrameWriter, times: &mut Timings) -> Result<(), &'static str> {
    context.make_current().map_err(|_| "make current")?;
    let start = Instant::now();
    view.paint();
    times.paint.add(start.elapsed());
    let size = context.size();
    let rect = DeviceIntRect::from_size(DeviceIntSize::new(size.width as i32, size.height as i32));
    let start = Instant::now();
    let rgba = context.read_to_image(rect);
    times.read.add(start.elapsed());
    context.present();
    let Some(rgba) = rgba else {
        return Ok(());
    };
    let dst = writer.frame_buffer(size.width, size.height).map_err(|_| "frame buffer")?;
    let start = Instant::now();
    swizzle(rgba.as_raw(), dst);
    times.swizzle.add(start.elapsed());
    writer.publish(Damage::default()).map_err(|_| "publish")?;
    Ok(())
}

pub fn run(name: &str, url: &str, profile: &Path) -> Result<(), &'static str> {
    let deadline = Instant::now() + Duration::from_secs(480);
    let mut writer = FrameWriter::create(name, LARGE.0, LARGE.1).map_err(|_| "channel creation")?;
    let context = Rc::new(SoftwareRenderingContext::new(SMALL.into()).map_err(|error| {
        eprintln!("no software context: {error:?}");
        "software context"
    })?);
    context.make_current().map_err(|_| "make current")?;
    {
        let gl = context.gleam_gl_api();
        // GL_VENDOR, GL_RENDERER and GL_VERSION, respectively.
        emit(json!({"gl":{"vendor":gl.get_string(0x1f00),"renderer":gl.get_string(0x1f01),"version":gl.get_string(0x1f02)}}));
    }
    let mut opts = Opts::default();
    opts.config_dir = Some(profile.to_owned());
    let mut prefs = Preferences::default();
    prefs.network_http_proxy_uri.clear();
    prefs.network_https_proxy_uri.clear();
    let (tx, rx) = mpsc::sync_channel(1);
    let servo = ServoBuilder::default().opts(opts).preferences(prefs).event_loop_waker(Box::new(Wake(tx))).build();
    let state = Rc::new(Notifications::default());
    let view = WebViewBuilder::new(&servo, context.clone()).delegate(state.clone()).url(url.parse().map_err(|_| "fixture URL")?).build();
    view.show();
    let mut times = Timings::default();
    let mut marked = None;
    let mut spin_by = Instant::now();
    let mut woken = true;
    'owner: loop {
        if Instant::now() >= deadline {
            return Err("guest deadline");
        }
        writer.heartbeat();
        for event in writer.drain_input() {
            match event {
                Wire::Ping { sent_at_micros: CLOSE } => break 'owner,
                Wire::Ping { sent_at_micros: id } => times.sample(id),
                other => {
                    input(&view, &mut marked, other);
                    woken = true;
                }
            }
        }
        if woken || Instant::now() >= spin_by {
            let start = Instant::now();
            servo.spin_event_loop();
            times.spin.add(start.elapsed());
            spin_by = start + Duration::from_millis(if state.animating.get() { 16 } else { 250 });
        }
        if state.ready.replace(false) {
            paint(&view, context.as_ref(), &mut writer, &mut times)?;
        }
        // The mapping has no wake primitive. Bound the time to the next input poll.
        let wait = spin_by.saturating_duration_since(Instant::now()).min(Duration::from_millis(8));
        woken = rx.recv_timeout(wait).is_ok();
    }
    drop(view);
    drop(servo);
    drop(context);
    emit(json!({"closed":true,"peak_bytes":peak_bytes(),"drops":writer.dropped_input()}));
    Ok(())
}
