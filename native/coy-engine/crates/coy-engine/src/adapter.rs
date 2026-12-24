//! Servo 0.9 behind the host's seam. Only CI compiles this, so it holds nothing that could be tested without Servo.
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::path::Path;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::{Duration, Instant};

use coy_engine_host::keys::{ALT, CONTROL, META, SHIFT};
use coy_engine_host::self_test::metrics::Timings;
use coy_engine_host::{DialogKind, Engine, EngineError, Page, Painted, Size, Tell, pixels};
use coy_frame_channel::{Damage, FrameWriter, InputEvent as Wire};
use servo::{
    ClipboardAction, ClipboardDelegate, CompositionEvent, CompositionState, CreateNewWebViewRequest, Cursor, DeviceIntRect, DeviceIntSize, DevicePoint,
    EmbedderControl, EmbedderControlId, EventLoopWaker, Image, ImeEvent, InputEvent, Key, KeyState, KeyboardEvent, LoadStatus, Modifiers, MouseButton,
    MouseButtonAction, MouseButtonEvent, MouseMoveEvent, NavigationRequest, Opts, PixelFormat, Preferences, RenderingContext, Servo, ServoBuilder,
    SimpleDialog, SoftwareRenderingContext, StringRequest, WebResourceLoad, WebResourceResponse, WebView, WebViewBuilder, WebViewDelegate, WebViewPoint,
    WheelDelta, WheelEvent, WheelMode,
};
use url::Url;

/// What a page is laid out for until the desktop says its size.
const FIRST: (u32, u32) = (1280, 900);
/// While a page moves, Servo has to be given a turn for every picture.
const FRAME: Duration = Duration::from_millis(16);
/// A proxy of the system is for the web. This computer's own servers are not behind it.
const NO_PROXY: &str = "localhost,127.0.0.0/8,::1";
/// Windows that were opened and have not said where they go. A script may open as many as it likes.
const WINDOWS: usize = 8;
/// How long a paste waits for the one before it. Servo asks for each in its turn, but for none that came as the page went.
const PASTES: Duration = Duration::from_secs(2);

fn failed(what: &'static str) -> impl Fn(&dyn std::fmt::Debug) -> EngineError {
    move |error| {
        eprintln!("{what}: {error:?}");
        EngineError(what.into())
    }
}

#[derive(Clone)]
struct Wake(Arc<dyn Fn() + Send + Sync>);

impl EventLoopWaker for Wake {
    fn clone_box(&self) -> Box<dyn EventLoopWaker> {
        Box::new(self.clone())
    }
    fn wake(&self) {
        (self.0)();
    }
}

pub struct ServoEngine {
    servo: Servo,
    pages: Vec<Weak<Seen>>,
}

impl ServoEngine {
    pub fn new(profile: &Path, wake: impl Fn() + Send + Sync + 'static) -> Self {
        let opts = Opts { config_dir: Some(profile.to_owned()), ..Opts::default() };
        let mut prefs = Preferences::default();
        let others = std::mem::take(&mut prefs.network_http_no_proxy);
        prefs.network_http_no_proxy = if others.is_empty() { NO_PROXY.into() } else { format!("{others},{NO_PROXY}") };
        let servo = ServoBuilder::default().opts(opts).preferences(prefs).event_loop_waker(Box::new(Wake(Arc::new(wake)))).build();
        Self { servo, pages: Vec::new() }
    }
}

impl Engine for ServoEngine {
    type Page = ServoPage;

    fn open(&mut self, url: &Url, tell: Tell) -> Result<ServoPage, EngineError> {
        // One for each page: Servo gives all pages of a context the same size.
        let context = Rc::new(SoftwareRenderingContext::new(FIRST.into()).map_err(|error| failed("software context")(&error))?);
        context.make_current().map_err(|error| failed("make current")(&error))?;
        let seen = Rc::new(Seen { tell, ..Seen::default() });
        let view = WebViewBuilder::new(&self.servo, context.clone()).delegate(seen.clone()).clipboard_delegate(seen.clone()).url(url.clone()).build();
        view.hide();
        view.set_focused(false);
        self.pages.retain(|page| page.strong_count() > 0);
        self.pages.push(Rc::downgrade(&seen));
        Ok(ServoPage { view, context, seen, marked: None, times: Timings::default() })
    }

    fn turn(&mut self) {
        self.servo.spin_event_loop();
        for page in self.pages.iter().filter_map(Weak::upgrade) {
            page.windows.borrow_mut().retain(|(_, window)| !window.asked.get());
        }
    }
}

pub struct ServoPage {
    view: WebView,
    context: Rc<SoftwareRenderingContext>,
    seen: Rc<Seen>,
    /// What the input method composes.
    marked: Option<String>,
    pub times: Timings,
}

impl ServoPage {
    /// Who draws: vendor, renderer and version.
    pub fn gl(&self) -> [String; 3] {
        let gl = self.context.gleam_gl_api();
        // GL_VENDOR, GL_RENDERER and GL_VERSION.
        [0x1f00, 0x1f01, 0x1f02].map(|name| gl.get_string(name))
    }

    fn compose(&self, state: CompositionState, data: String) {
        self.view.notify_input_event(InputEvent::Ime(ImeEvent::Composition(CompositionEvent { state, data })));
    }

    fn key(&self, state: KeyState, key: &str, text: Option<String>, held: u8) {
        // A name Servo does not know is a key no page listens to.
        let Ok(mut key) = key.parse::<Key>() else {
            return;
        };
        if let (Key::Character(letter), Some(text)) = (&mut key, text)
            && !text.is_empty()
            && held & (CONTROL | META) == 0
        {
            *letter = text;
        }
        let mut event = KeyboardEvent::from_state_and_key(state, key);
        for (bit, modifier) in [(CONTROL, Modifiers::CONTROL), (ALT, Modifiers::ALT), (SHIFT, Modifiers::SHIFT), (META, Modifiers::META)] {
            event.event.modifiers.set(modifier, held & bit != 0);
        }
        self.view.notify_input_event(InputEvent::Keyboard(event));
    }
}

impl Page for ServoPage {
    fn navigate(&mut self, url: &Url) {
        self.view.load(url.clone());
    }

    fn back(&mut self) {
        if self.view.can_go_back() {
            let _ = self.view.go_back(1);
        }
    }

    fn forward(&mut self) {
        if self.view.can_go_forward() {
            let _ = self.view.go_forward(1);
        }
    }

    fn reload(&mut self) {
        self.view.reload();
        // Servo tells of a load that has begun only when it learns of it from the page.
        self.seen.tell.facts(|facts| facts.loading = true);
    }

    fn stop(&mut self) {
        // Servo 0.9 has no call for it.
        self.view.evaluate_javascript("window.stop()", |_| {});
    }

    fn resize(&mut self, size: Size) {
        let mut scale = self.view.hidpi_scale_factor();
        scale.0 = size.scale;
        self.view.set_hidpi_scale_factor(scale);
        self.view.resize((size.width, size.height).into());
    }

    fn input(&mut self, event: Wire) {
        let scale = self.view.hidpi_scale_factor().get();
        let point = |x: f32, y: f32| WebViewPoint::Device(DevicePoint::new(x * scale, y * scale));
        let event = match event {
            Wire::PointerMove { x, y } => InputEvent::MouseMove(MouseMoveEvent::new(point(x, y))),
            Wire::PointerDown { x, y, button, .. } => {
                InputEvent::MouseButton(MouseButtonEvent::new(MouseButtonAction::Down, MouseButton::from(button), point(x, y)))
            }
            Wire::PointerUp { x, y, button } => InputEvent::MouseButton(MouseButtonEvent::new(MouseButtonAction::Up, MouseButton::from(button), point(x, y))),
            Wire::Scroll { x, y, dx, dy } => {
                let delta = WheelDelta { x: (dx * scale).into(), y: (dy * scale).into(), z: 0., mode: WheelMode::DeltaPixel };
                InputEvent::Wheel(WheelEvent::new(delta, point(x, y), Modifiers::empty()))
            }
            Wire::KeyDown { key, text, modifiers } => return self.key(KeyState::Down, &key, text, modifiers),
            Wire::KeyUp { key, modifiers } => return self.key(KeyState::Up, &key, None, modifiers),
            Wire::ImeUpdate { text, .. } => {
                if self.marked.replace(text.clone()).is_none() {
                    self.compose(CompositionState::Start, String::new());
                }
                return self.compose(CompositionState::Update, text);
            }
            Wire::ImeCommit { text } => {
                if let Some(last) = self.marked.take() {
                    if last != text {
                        self.compose(CompositionState::Update, text.clone());
                    }
                    return self.compose(CompositionState::End, text);
                }
                InputEvent::Ime(ImeEvent::Commit(text))
            }
            Wire::ImeDismissed => {
                self.marked = None;
                InputEvent::Ime(ImeEvent::Dismissed)
            }
            Wire::Resize { .. } | Wire::Ping { .. } => return,
        };
        self.view.notify_input_event(event);
    }

    fn visible(&mut self, on: bool) {
        if on {
            self.view.show();
            self.seen.ready.set(true);
        } else {
            self.view.hide();
        }
    }

    fn focus(&mut self, on: bool) {
        self.view.set_focused(on);
    }

    fn paste(&mut self, text: String) {
        let mut pasted = self.seen.pasted.borrow_mut();
        pasted.retain(|(at, _)| at.elapsed() < PASTES);
        pasted.push_back((Instant::now(), text));
        drop(pasted);
        self.view.notify_input_event(InputEvent::EditingAction(ClipboardAction::Paste));
    }

    fn answer(&mut self, id: u64, accept: bool, text: Option<String>) {
        let mut dialogs = self.seen.dialogs.borrow_mut();
        let Some(at) = dialogs.iter().position(|(number, ..)| *number == id) else {
            return;
        };
        match dialogs.remove(at).2 {
            SimpleDialog::Alert(dialog) => dialog.confirm(),
            SimpleDialog::Confirm(dialog) if accept => dialog.confirm(),
            SimpleDialog::Confirm(dialog) => dialog.dismiss(),
            SimpleDialog::Prompt(mut dialog) if accept => {
                if let Some(text) = text {
                    dialog.set_current_value(&text);
                }
                dialog.confirm();
            }
            SimpleDialog::Prompt(dialog) => dialog.dismiss(),
        }
    }

    fn paint(&mut self, frames: &mut FrameWriter) -> Result<Painted, EngineError> {
        if !self.seen.ready.replace(false) {
            return Ok(Painted::Nothing);
        }
        self.context.make_current().map_err(|error| failed("make current")(&error))?;
        let start = Instant::now();
        self.view.paint();
        self.times.paint.add(start.elapsed());
        let size = self.context.size();
        let start = Instant::now();
            // The last letter was taken back. Servo's own `Dismissed` is for the keyboard of a phone that is put away: it takes the caret out of
            // the field, and what was composed stays in it.
        let rgba = self.context.read_to_image(DeviceIntRect::from_size(DeviceIntSize::new(size.width as i32, size.height as i32)));
        self.times.read.add(start.elapsed());
        self.context.present();
        let Some(rgba) = rgba else {
            return Ok(Painted::Nothing);
        };
        let bgra = frames.frame_buffer(size.width, size.height).map_err(|error| failed("frame buffer")(&error))?;
        let start = Instant::now();
        pixels::swizzle(rgba.as_raw(), bgra);
        self.times.swizzle.add(start.elapsed());
        frames.publish(Damage::default()).map_err(|error| failed("publish")(&error))?;
        Ok(Painted::Frame)
    }

    fn pace(&self) -> Option<Duration> {
        self.seen.moves.get().then_some(FRAME)
    }
}

/// What Servo says of a page.
#[derive(Default)]
struct Seen {
    tell: Tell,
    /// There is something new to paint.
    ready: Cell<bool>,
    moves: Cell<bool>,
    /// The scripts that wait, by the number the desktop has for them.
    dialogs: RefCell<Vec<(u64, EmbedderControlId, SimpleDialog)>>,
    /// The field that takes text.
    field: Cell<Option<EmbedderControlId>>,
    /// What a person has pasted, each for the one time Servo asks for it.
    pasted: RefCell<VecDeque<(Instant, String)>>,
    windows: RefCell<Vec<(WebView, Rc<NewWindow>)>>,
}

impl WebViewDelegate for Seen {
    fn notify_new_frame_ready(&self, _: WebView) {
        self.ready.set(true);
    }

    fn notify_animating_changed(&self, _: WebView, moves: bool) {
        self.moves.set(moves);
    }

    fn notify_url_changed(&self, _: WebView, url: Url) {
        self.tell.facts(|facts| facts.url = url.into());
    }

    fn notify_history_changed(&self, _: WebView, entries: Vec<Url>, current: usize) {
        self.tell.facts(|facts| (facts.back, facts.forward) = (current > 0, current + 1 < entries.len()));
    }

    fn notify_page_title_changed(&self, _: WebView, title: Option<String>) {
        self.tell.facts(|facts| facts.title = title.unwrap_or_default());
    }

    fn notify_load_status_changed(&self, _: WebView, status: LoadStatus) {
        self.tell.facts(|facts| facts.loading = matches!(status, LoadStatus::Started | LoadStatus::HeadParsed));
    }

    fn notify_favicon_changed(&self, view: WebView) {
        let icon = view.favicon().and_then(|image| icon(&image));
        self.tell.facts(|facts| facts.icon = icon);
    }

    fn notify_cursor_changed(&self, _: WebView, cursor: Cursor) {
        self.tell.cursor(shape(cursor));
    }

    fn notify_crashed(&self, _: WebView, reason: String, backtrace: Option<String>) {
        eprintln!("a page crashed: {reason}\n{}", backtrace.unwrap_or_default());
        self.tell.failed(&reason);
    }

    fn notify_closed(&self, _: WebView) {
        self.tell.failed("the page has closed itself");
    }

    /// Asked for a frame in the page as well as for the page, and nothing tells the two apart. So this refuses only what no page may open. The
    /// rest is loaded, and [`Self::load_web_resource`] knows which of the two it is for.
    fn request_navigation(&self, _: WebView, request: NavigationRequest) {
        let url = &request.url;
        if !matches!(url.scheme(), "http" | "https" | "data" | "blob") && !matches!(url.as_str(), "about:blank" | "about:srcdoc") {
            request.deny();
        }
    }

    /// Every address the page itself is to be loaded from passes here before anyone is asked for it, but for a redirect's: there Servo 0.9 names
    /// the address the redirect came from. The host judges where that one led once the page is there.
    fn load_web_resource(&self, _: WebView, load: WebResourceLoad) {
        let url = load.request().url.as_url().clone();
        if load.request().is_for_main_frame && !self.tell.may_load(&url) {
            // To an answer without content a page stays where it is. A load that is cancelled would show an error in its place.
            load.intercept(WebResourceResponse::new(url).status_code(http::StatusCode::NO_CONTENT)).finish();
        }
    }

    fn request_create_new(&self, _: WebView, request: CreateNewWebViewRequest) {
        let mut windows = self.windows.borrow_mut();
        // Where it goes is known only once it is there: a window nobody sees finds out. Without it the script gets no window.
        if windows.len() < WINDOWS
            && let Ok(context) = SoftwareRenderingContext::new((1, 1).into())
        {
            let window = Rc::new(NewWindow { tell: self.tell.clone(), asked: Cell::new(false) });
            let view = request.builder(Rc::new(context)).delegate(window.clone()).build();
            view.hide();
            windows.push((view, window));
        }
    }

    /// What is not taken here is answered as if the person had closed it: a list keeps its choice, and no file is picked.
    fn show_embedder_control(&self, view: WebView, control: EmbedderControl) {
        let id = control.id();
        match control {
            EmbedderControl::SimpleDialog(dialog) => {
                let (kind, value) = match &dialog {
                    SimpleDialog::Alert(_) => (DialogKind::Alert, None),
                    SimpleDialog::Confirm(_) => (DialogKind::Confirm, None),
                    SimpleDialog::Prompt(prompt) => (DialogKind::Prompt, Some(prompt.current_value().to_owned())),
                };
                let number = self.tell.dialog(kind, dialog.message().to_owned(), value);
                self.dialogs.borrow_mut().push((number, id, dialog));
            }
            EmbedderControl::InputMethod(field) => {
                let (place, scale) = (field.position(), view.hidpi_scale_factor().get());
                self.field.set(Some(id));
                self.tell.caret(Some([place.min.x, place.min.y, place.width(), place.height()].map(|pixels| pixels as f32 / scale)));
            }
            _ => {}
        }
    }

    fn hide_embedder_control(&self, _: WebView, id: EmbedderControlId) {
        if self.field.get() == Some(id) {
            self.field.set(None);
            self.tell.caret(None);
        }
        self.dialogs.borrow_mut().retain(|(number, known, _)| {
            if *known == id {
                self.tell.dialog_gone(*number);
            }
            *known != id
        });
    }
}

impl ClipboardDelegate for Seen {
    fn get_text(&self, _: WebView, request: StringRequest) {
        match self.pasted.borrow_mut().pop_front() {
            Some((_, text)) => request.success(text),
            None => request.failure("only a person pastes".into()),
        }
    }

    fn set_text(&self, _: WebView, text: String) {
        self.tell.copied(text);
    }
}

/// A window a page has opened, until it says where it goes. The desktop then opens a tab for it, and this one closes.
struct NewWindow {
    tell: Tell,
    asked: Cell<bool>,
}

impl WebViewDelegate for NewWindow {
    fn request_navigation(&self, _: WebView, request: NavigationRequest) {
        if !self.asked.replace(true) {
            self.tell.open(&request.url);
        }
        request.deny();
    }
}

fn icon(image: &Image) -> Option<String> {
    let data = image.data();
    let rgba: Vec<u8> = match image.format {
        PixelFormat::K8 => data.iter().flat_map(|&k| [k, k, k, 255]).collect(),
        PixelFormat::KA8 => data.as_chunks::<2>().0.iter().flat_map(|&[k, a]| [k, k, k, a]).collect(),
        PixelFormat::RGB8 => data.as_chunks::<3>().0.iter().flat_map(|&[r, g, b]| [r, g, b, 255]).collect(),
        PixelFormat::RGBA8 => data.to_vec(),
        PixelFormat::BGRA8 => data.as_chunks::<4>().0.iter().flat_map(|&[b, g, r, a]| [r, g, b, a]).collect(),
    };
    pixels::icon(&rgba, image.width, image.height)
}

/// The name CSS has for it.
fn shape(cursor: Cursor) -> &'static str {
    match cursor {
        Cursor::None => "none",
        Cursor::Default => "default",
        Cursor::Pointer => "pointer",
        Cursor::ContextMenu => "context-menu",
        Cursor::Help => "help",
        Cursor::Progress => "progress",
        Cursor::Wait => "wait",
        Cursor::Cell => "cell",
        Cursor::Crosshair => "crosshair",
        Cursor::Text => "text",
        Cursor::VerticalText => "vertical-text",
        Cursor::Alias => "alias",
        Cursor::Copy => "copy",
        Cursor::Move => "move",
        Cursor::NoDrop => "no-drop",
        Cursor::NotAllowed => "not-allowed",
        Cursor::Grab => "grab",
        Cursor::Grabbing => "grabbing",
        Cursor::EResize => "e-resize",
        Cursor::NResize => "n-resize",
        Cursor::NeResize => "ne-resize",
        Cursor::NwResize => "nw-resize",
        Cursor::SResize => "s-resize",
        Cursor::SeResize => "se-resize",
        Cursor::SwResize => "sw-resize",
        Cursor::WResize => "w-resize",
        Cursor::EwResize => "ew-resize",
        Cursor::NsResize => "ns-resize",
        Cursor::NeswResize => "nesw-resize",
        Cursor::NwseResize => "nwse-resize",
        Cursor::ColResize => "col-resize",
        Cursor::RowResize => "row-resize",
        Cursor::AllScroll => "all-scroll",
        Cursor::ZoomIn => "zoom-in",
        Cursor::ZoomOut => "zoom-out",
    }
}
