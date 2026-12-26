//! The windows of the pairing screen, one for each monitor, and what happens in time: the first frame, the fades, the sign of
//! life each second, monitors that come and go.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use gpui_kit::*;
use tokio::sync::mpsc;

use super::code::Code;
use super::conversation::{Conversation, Line, Press, Said, Step};
use super::desk::{self, Desk, Handle, Monitor, Seen, View, WayBack};
use super::draw::{Card, OnPress, measure};
use super::layout::{Area, Frame, Layout, Sizes};
use super::pages::Page;
use super::{GONE_WITHIN, Out};
use crate::assets::CoyAssets;
use crate::fonts::{self, Fonts};
use crate::import_gate::Appearance;
use crate::prefs::Prefs;
use crate::strings::{self, I18n};
use crate::theme::{self, AppTheme};

actions!(pairing_screen, [LeavePairing, NextButton, PreviousButton]);

/// The desktop dims and the card comes up within this, and goes as fast.
const FADE: Duration = Duration::from_millis(150);

/// How much of the theme's scrim lies over the desktop. The whole of it, which is made for a dialog in a window, leaves nearly
/// nothing of a dark desktop, and the person is to see that it is still there.
const DIM: f32 = 0.7;

/// How often the core hears that this program is alive, and the windows are held against the monitors.
const BEAT: Duration = Duration::from_secs(1);

/// The longest wait for the picture of the desktop, for the first frames, and for the core to bring them before the person. The core
/// gives up on a screen that has not said `ready` within 15 s.
const PATIENCE: Duration = Duration::from_secs(3);

struct Shown(Entity<Stage>);

impl Global for Shown {}

/// How far the card has come.
#[derive(Clone, Copy, PartialEq)]
enum Fade {
    /// The windows show the person's desktop as it was, or nothing yet.
    Waiting,
    In(Instant),
    Up,
    Out(Instant),
}

impl Fade {
    fn level(self) -> f32 {
        let past = |since: Instant| (since.elapsed().as_secs_f32() / FADE.as_secs_f32()).min(1.);
        match self {
            Fade::Waiting => 0.,
            Fade::In(since) => 1. - (1. - past(since)).powi(2),
            Fade::Up => 1.,
            Fade::Out(since) => (1. - past(since)).powi(2),
        }
    }

    fn moves(self) -> bool {
        matches!(self, Fade::In(_) | Fade::Out(_)) && !(self.level() == 1. || self.level() == 0.)
    }
}

/// How the windows come to stand over the monitors.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Way {
    /// Put there by the [`Desk`].
    Placed,
    /// Wayland's layer over all windows, one for each monitor. Only the one with the card asks for the keyboard: it goes to one of
    /// those that do, and Enter has to reach the buttons.
    Overlay,
    /// A compositor without that layer (GNOME): one fullscreen window on the monitor it chooses, since the protocol of an ordinary
    /// window has no say in that through GPUI.
    Alone,
}

/// A window over a monitor.
#[derive(Clone, Copy)]
struct Cover {
    monitor: Monitor,
    window: AnyWindowHandle,
}

struct Stage {
    talk: Conversation,
    /// When the step that is shown came up.
    since: Instant,
    out: Out,
    desk: Option<Rc<Desk>>,
    way_back: Option<Arc<WayBack>>,
    views: HashMap<u64, View>,
    covers: Vec<Cover>,
    /// Known once the first window is open.
    way: Option<Way>,
    /// The monitor the card is on.
    card: Option<u64>,
    fade: Fade,
    /// The first windows are open and the fade is over: from here on the monitors are followed.
    settled: bool,
}

impl Stage {
    fn press(&mut self, press: Press, cx: &mut Context<Self>) {
        // Before the card can be seen, a click is meant for the desktop that seems to be there.
        let seen = if self.fade == Fade::Waiting { Duration::ZERO } else { self.since.elapsed() };
        let said = self.talk.press(press, seen);
        // A digit is said to nobody and still seen.
        cx.notify();
        let Some(said) = said else { return };
        self.out.say(said);
        if self.talk.is_over() {
            self.end(cx);
        }
    }

    /// The person gets their desktop back. Nothing holds this up: another thread ends the program if the windows cannot.
    fn end(&mut self, cx: &mut Context<Self>) {
        if matches!(self.fade, Fade::Out(_)) {
            return;
        }
        desk::end_within(GONE_WITHIN, self.way_back.clone());
        let fades = self.fade != Fade::Waiting && !cx.reduce_motion();
        self.fade = Fade::Out(Instant::now());
        cx.notify();
        let way_back = self.way_back.clone();
        cx.spawn(async move |_, cx| {
            if fades {
                cx.background_executor().timer(FADE).await;
            }
            if let Some(way_back) = way_back {
                way_back.take();
            }
            cx.update(|cx| cx.quit());
        })
        .detach();
    }

    fn cover(&self, monitor: u64) -> Option<&Cover> {
        self.covers.iter().find(|cover| cover.monitor.id == monitor)
    }
}

/// Runs the screen until it is over.
pub fn run(out: Out, lines: mpsc::UnboundedReceiver<Line>, seen: JoinHandle<Seen>, way_back: Option<Arc<WayBack>>) {
    gpui_kit::application().with_assets(CoyAssets).with_quit_mode(QuitMode::Explicit).run(move |cx: &mut App| {
        gpui_kit::init(cx);
        strings::install(strings::system_locale(), cx);
        // The person's fonts and text size. What is changed here lasts for this run: the file is the app's to write.
        let prefs = Prefs::load();
        cx.set_global(prefs);
        let prefs = Prefs::get(cx).clone();
        cx.set_global(Prefs::for_this_run(prefs));
        fonts::install(cx);
        theme::apply(coy_theme::Mode::Dark, cx);
        let stage = cx.new(|_| Stage {
            talk: Conversation::default(),
            since: Instant::now(),
            out,
            desk: Desk::open().map(Rc::new),
            way_back,
            views: HashMap::new(),
            covers: Vec::new(),
            way: None,
            card: None,
            fade: Fade::Waiting,
            settled: false,
        });
        cx.set_global(Shown(stage.clone()));
        // Without a context: the keys work where nothing has the focus too, which is how the comparison begins.
        cx.bind_keys([
            KeyBinding::new("escape", LeavePairing, None),
            KeyBinding::new("tab", NextButton, None),
            KeyBinding::new("shift-tab", PreviousButton, None),
        ]);
        cx.on_action(|_: &LeavePairing, cx| leave(cx));
        cx.on_action(|_: &NextButton, cx| step_focus(cx, Window::focus_next));
        cx.on_action(|_: &PreviousButton, cx| step_focus(cx, Window::focus_prev));
        cx.spawn({
            let stage = stage.clone();
            async move |cx| beat(stage, cx).await
        })
        .detach();
        cx.spawn(async move |cx| follow_talk(stage, lines, seen, cx).await).detach();
    });
}

fn leave(cx: &mut App) {
    let stage = cx.global::<Shown>().0.clone();
    stage.update(cx, |stage, cx| stage.press(Press::Leave, cx));
}

/// Moves the focus on the card, whichever window has the keyboard.
fn step_focus(cx: &mut App, step: fn(&mut Window, &mut App)) {
    // The window is at work on the key until this returns.
    cx.defer(move |cx| {
        let stage = cx.global::<Shown>().0.read(cx);
        if let Some(window) = stage.card.and_then(|card| stage.cover(card)).map(|cover| cover.window) {
            let _ = window.update(cx, |_, window, cx| step(window, cx));
        }
    });
}

/// Takes the core's lines in, one after the other, until there are no more.
async fn follow_talk(stage: Entity<Stage>, mut lines: mpsc::UnboundedReceiver<Line>, seen: JoinHandle<Seen>, cx: &mut AsyncApp) {
    let mut seen = Some(seen);
    while let Some(line) = lines.recv().await {
        let heard = stage.update(cx, |stage, cx| {
            if stage.talk.is_over() {
                return Ok(());
            }
            let turn = stage.talk.turn();
            stage.talk.hear(line)?;
            if stage.talk.turn() != turn {
                stage.since = Instant::now();
            }
            cx.notify();
            Ok::<_, &'static str>(())
        });
        if let Err(error) = heard {
            log::error!("the core said {error}");
            break;
        }
        if stage.read_with(cx, |stage, _| stage.talk.is_over()) {
            break;
        }
        if stage.read_with(cx, |stage, _| stage.talk.step().is_none()) {
            cx.update(|cx| dress(&stage, cx));
        } else if let Some(seen) = seen.take() {
            come_up(&stage, seen, cx).await;
        }
    }
    stage.update(cx, |stage, cx| stage.end(cx));
}

/// The person's theme, language and wish for stillness, from the look the core hands on.
fn dress(stage: &Entity<Stage>, cx: &mut App) {
    let Some(look) = stage.read(cx).talk.look().cloned() else { return };
    let setting = match look.theme.as_str() {
        "dark" => Appearance::Dark,
        "light" => Appearance::Light,
        "system" => Appearance::System,
        _ => Prefs::get(cx).appearance,
    };
    strings::install(coy_i18n::Locale::negotiate([look.locale.as_str()]), cx);
    cx.set_reduce_motion(look.reduced_motion);
    theme::apply(theme::mode_for(setting, cx.window_appearance()), cx);
}

/// Opens the windows and says so once each of them has shown a frame. The first frame is the desktop as it was: whatever brings
/// the windows before the person, nothing seems to happen until the desktop dims.
#[allow(clippy::disallowed_methods, reason = "the thread is joined beside the windows")]
async fn come_up(stage: &Entity<Stage>, seen: JoinHandle<Seen>, cx: &mut AsyncApp) {
    let seen = within(PATIENCE, cx.background_executor().spawn(async move { seen.join().unwrap_or_default() }), "there is no picture of the desktop", cx);
    let seen = seen.await.unwrap_or_default();
    let monitors = stage.update(cx, |stage, cx| {
        let monitors = monitors(stage.desk.as_deref(), cx);
        stage.card = desk::chosen(&monitors, seen.pointer);
        stage.views = seen.views.into_iter().map(|view| (view.monitor.id, view)).collect();
        if cx.reduce_motion() {
            stage.fade = Fade::Up;
        }
        monitors
    });
    for monitor in monitors {
        open(stage, monitor, cx).await;
    }
    hold(stage, cx);
    let covers = stage.update(cx, |stage, cx| {
        if stage.way == Some(Way::Alone) {
            stage.card = stage.covers.first().map(|cover| cover.monitor.id);
            cx.notify();
        }
        stage.covers.clone()
    });
    if covers.is_empty() {
        // Without `ready` the core brings nothing before the person, and says that there is no screen.
        log::error!("no window could be opened over any monitor");
        return stage.update(cx, |stage, cx| stage.end(cx));
    }
    let (painted, mut frames) = mpsc::unbounded_channel();
    for cover in &covers {
        let painted = painted.clone();
        let _ = cx.update_window(cover.window, |_, window, _| {
            window.refresh();
            // The first callback comes before the frame, the second after it has gone out.
            window.on_next_frame(move |window, _| window.on_next_frame(move |_, _| _ = painted.send(())));
        });
    }
    let all = async {
        for _ in &covers {
            frames.recv().await;
        }
    };
    within(PATIENCE, all, "a window has shown no frame", cx).await;
    let desk = stage.update(cx, |stage, _| {
        stage.out.say(Said::Ready);
        stage.desk.clone()
    });
    // On Windows the core brings the desktop with these windows before the person only now. The fade waits for that.
    let start = Instant::now();
    while desk.as_ref().is_some_and(|desk| !desk.is_before_the_person()) && start.elapsed() < PATIENCE {
        cx.background_executor().timer(Duration::from_millis(8)).await;
    }
    hold(stage, cx);
    let fades = stage.update(cx, |stage, cx| {
        stage.since = Instant::now();
        if stage.fade != Fade::Waiting {
            return false;
        }
        stage.fade = Fade::In(Instant::now());
        cx.notify();
        true
    });
    if fades {
        cx.background_executor().timer(FADE).await;
    }
    stage.update(cx, |stage, cx| {
        if matches!(stage.fade, Fade::In(_)) {
            stage.fade = Fade::Up;
        }
        stage.settled = true;
        // What stood in the person's windows can be read in the sharp picture: it goes as soon as the soft one covers it.
        for view in stage.views.values_mut() {
            if let Some(sharp) = view.sharp.take() {
                cx.drop_image(sharp, None);
            }
        }
        cx.notify();
    });
}

/// Waits for `what` as long as `limit`, and says so when it was not enough.
async fn within<T>(limit: Duration, what: impl Future<Output = T>, late: &str, cx: &AsyncApp) -> Option<T> {
    tokio::select! {
        biased;
        what = what => Some(what),
        () = cx.background_executor().timer(limit) => {
            log::warn!("{late} within {limit:?}");
            None
        }
    }
}

/// The monitors as the system names them, or as GPUI does where it is not asked.
fn monitors(desk: Option<&Desk>, cx: &App) -> Vec<Monitor> {
    if let Some(desk) = desk {
        return desk.monitors();
    }
    let displays = cx.displays().into_iter().map(|display| {
        let bounds = display.bounds().map(f32::from);
        let (width, height) = (bounds.size.width as u32, bounds.size.height as u32);
        Monitor { id: display.id().into(), left: bounds.origin.x as i32, top: bounds.origin.y as i32, width, height, scale: None }
    });
    // The first of them gets the card. GPUI names them in no order: the one at the corner is the main one more often than not.
    let mut monitors: Vec<Monitor> = displays.collect();
    monitors.sort_by_key(|monitor| (monitor.left.abs() + monitor.top.abs(), monitor.left));
    monitors
}

/// Opens a window over `monitor`.
async fn open(stage: &Entity<Stage>, monitor: Monitor, cx: &mut AsyncApp) {
    let (ways, has_card) = stage.read_with(cx, |stage, _| {
        let ways = match stage.way {
            Some(Way::Alone) => vec![],
            Some(way) => vec![way],
            None if stage.desk.is_some() => vec![Way::Placed],
            None => vec![Way::Overlay, Way::Alone],
        };
        (ways, stage.card == Some(monitor.id))
    });
    for way in ways {
        let Some(kind) = way.kind(has_card) else { continue };
        let opened = cx.update(|cx| {
            let bounds = logical(&monitor, stage.read(cx).desk.as_deref(), cx);
            let options = WindowOptions {
                window_bounds: Some(if way == Way::Alone { WindowBounds::Fullscreen(bounds) } else { WindowBounds::Windowed(bounds) }),
                titlebar: None,
                kind,
                is_movable: false,
                is_resizable: false,
                is_minimizable: false,
                display_id: cx.displays().iter().map(|display| display.id()).find(|id| u64::from(*id) == monitor.id),
                window_decorations: Some(WindowDecorations::Server),
                app_id: Some(crate::APP_ID.into()),
                // The monitors without the card fade along with the one that has it.
                inactive_frame_interval: None,
                ..Default::default()
            };
            let stage = stage.clone();
            // Without the Kit's root: it draws a frame and a shadow around a window where the compositor draws none.
            cx.open_window(options, move |window, cx| cx.new(|cx| Front::new(stage, monitor.id, window, cx)))
        });
        match opened.await {
            Ok(window) => {
                return stage.update(cx, |stage, _| {
                    stage.way = Some(way);
                    stage.covers.push(Cover { monitor, window: window.into() });
                });
            }
            Err(error) => log::info!("{way:?}: no window over {}×{}: {error:#}", monitor.width, monitor.height),
        }
    }
}

impl Way {
    /// `None` where the system has no such window.
    fn kind(self, has_card: bool) -> Option<WindowKind> {
        match self {
            Way::Placed => Some(WindowKind::PopUp),
            #[cfg(any(target_os = "linux", target_os = "freebsd"))]
            Way::Overlay => {
                use gpui_kit::layer_shell::{Anchor, KeyboardInteractivity, Layer, LayerShellOptions};
                Some(WindowKind::LayerShell(LayerShellOptions {
                    namespace: "coy-pairing".into(),
                    layer: Layer::Overlay,
                    anchor: Anchor::all(),
                    exclusive_zone: Some(px(-1.)),
                    keyboard_interactivity: if has_card { KeyboardInteractivity::Exclusive } else { KeyboardInteractivity::None },
                    ..Default::default()
                }))
            }
            #[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
            Way::Overlay => {
                let _ = has_card;
                None
            }
            Way::Alone => Some(WindowKind::Normal),
        }
    }
}

/// Where GPUI is told to open the window. It counts in logical pixels, so the exact place is given afterwards.
fn logical(monitor: &Monitor, desk: Option<&Desk>, cx: &App) -> Bounds<Pixels> {
    let displays = cx.displays();
    if let Some(display) = displays.iter().find(|display| u64::from(display.id()) == monitor.id) {
        return display.bounds();
    }
    let whole = displays.first().map_or(0., |display| f32::from(display.bounds().size.width));
    let [left, top, width, height] =
        desk.map_or_else(|| [monitor.left as f32, monitor.top as f32, monitor.width as f32, monitor.height as f32], |desk| desk.logical(monitor, whole));
    Bounds::new(point(px(left), px(top)), size(px(width), px(height)))
}

/// Puts every window where its monitor is, and the keyboard with the card. Outside of GPUI's own work: the system may answer
/// before the call returns, and the answer goes to GPUI.
fn hold(stage: &Entity<Stage>, cx: &mut AsyncApp) {
    let Some(desk) = stage.read_with(cx, |stage, _| stage.desk.clone()) else { return };
    let (places, keyboard) = cx.update(|cx| {
        let covers = stage.read(cx).covers.clone();
        let card = stage.read(cx).card;
        let mut active = false;
        let places: Vec<(Handle, Monitor)> = covers
            .iter()
            .filter_map(|cover| {
                let handle = cover.window.update(cx, |_, window, _| {
                    active |= window.is_window_active();
                    desk::handle(window)
                });
                Some((handle.ok()??, cover.monitor))
            })
            .collect();
        let keyboard = places.iter().find(|(_, monitor)| Some(monitor.id) == card).map(|(handle, _)| *handle);
        (places, keyboard.filter(|_| !active))
    });
    desk.place(&places);
    if let Some(card) = keyboard {
        desk.focus(card);
    }
}

/// Once a second: a sign of life, from the thread that draws, and a look at the monitors.
async fn beat(stage: Entity<Stage>, cx: &mut AsyncApp) {
    loop {
        cx.background_executor().timer(BEAT).await;
        let (settled, ending) = stage.update(cx, |stage, _| {
            stage.out.say(Said::Alive);
            (stage.settled, matches!(stage.fade, Fade::Out(_)))
        });
        if ending {
            return;
        }
        if settled {
            follow_monitors(&stage, cx).await;
            hold(&stage, cx);
        }
    }
}

/// Windows for monitors that came, none for those that went, and the card on one that is there.
async fn follow_monitors(stage: &Entity<Stage>, cx: &mut AsyncApp) {
    let now = cx.update(|cx| monitors(stage.read(cx).desk.as_deref(), cx));
    // While all of them are off or being set up there is nothing to go by, and a window that stands alone goes where the compositor
    // takes it.
    if now.is_empty() || stage.read_with(cx, |stage, _| stage.way == Some(Way::Alone)) {
        return;
    }
    let (new, gone) = stage.update(cx, |stage, cx| {
        let mut gone: Vec<Cover> = stage.covers.extract_if(.., |cover| !now.iter().any(|monitor| monitor.id == cover.monitor.id)).collect();
        for cover in &mut stage.covers {
            cover.monitor = now.iter().find(|monitor| monitor.id == cover.monitor.id).copied().unwrap_or(cover.monitor);
        }
        if stage.card.is_none_or(|card| !now.iter().any(|monitor| monitor.id == card)) {
            stage.card = desk::chosen(&now, None);
            // An overlay is made with the keyboard or without it.
            if stage.way == Some(Way::Overlay) {
                gone.extend(stage.covers.extract_if(.., |cover| Some(cover.monitor.id) == stage.card));
            }
            cx.notify();
        }
        let new: Vec<Monitor> = now.iter().filter(|monitor| stage.cover(monitor.id).is_none()).copied().collect();
        (new, gone)
    });
    for monitor in new {
        open(stage, monitor, cx).await;
    }
    for cover in gone {
        let _ = cx.update_window(cover.window, |_, window, _| window.remove_window());
    }
}

/// What a layout depends on beside the page.
#[derive(Clone, Copy, PartialEq)]
struct Ground {
    area: Area,
    text: f32,
    turn: u64,
}

/// A page as it stands on the card.
struct Laid {
    page: Page,
    layout: Layout,
    sizes: Sizes,
}

/// What a window shows: the desktop behind, and on one of them the card.
struct Front {
    stage: Entity<Stage>,
    monitor: u64,
    focus: HashMap<Press, FocusHandle>,
    scroll: ScrollHandle,
    /// The step the focus was set for.
    turn: Option<u64>,
    laid: Option<(Ground, Rc<Laid>)>,
    code: Option<(String, Rc<Code>)>,
    _subscriptions: Vec<Subscription>,
}

impl Front {
    fn new(stage: Entity<Stage>, monitor: u64, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let handles = [Press::Start, Press::NewCode, Press::Cable, Press::Erase, Press::Connect, Press::Leave].into_iter().chain((0..=9).map(Press::Digit));
        // Closed by the window manager or the system: that is a wish to leave as well.
        window.on_window_should_close(cx, |_, cx| {
            leave(cx);
            false
        });
        let subscriptions = vec![
            cx.observe_in(&stage, window, |front, _, window, cx| front.turned(window, cx)),
            cx.observe_window_activation(window, |front, window, cx| {
                // Another program took the keyboard: Esc would go there and the person would seem to be caught.
                if !window.is_window_active() {
                    let stage = front.stage.clone();
                    cx.spawn(async move |_, cx| {
                        cx.background_executor().timer(Duration::from_millis(30)).await;
                        if stage.read_with(cx, |stage, _| !matches!(stage.fade, Fade::Out(_))) {
                            hold(&stage, cx);
                        }
                    })
                    .detach();
                }
            }),
            cx.observe_keystrokes(|front, event, window, cx| {
                front.typed(&event.keystroke, window, cx);
                front.scrolled(&event.keystroke.key, cx);
            }),
        ];
        let focus = handles.map(|press| (press, cx.focus_handle().tab_stop(true))).collect();
        let mut front = Front { stage, monitor, focus, scroll: ScrollHandle::default(), turn: None, laid: None, code: None, _subscriptions: subscriptions };
        front.turned(window, cx);
        front
    }

    /// Sets the focus for a step that came up.
    fn turned(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        let stage = self.stage.read(cx);
        let Some(step) = stage.talk.step().filter(|_| stage.card == Some(self.monitor)) else {
            self.turn = None;
            return;
        };
        if self.turn.replace(stage.talk.turn()) == Some(stage.talk.turn()) {
            return;
        }
        match step.first_focus().and_then(|press| self.focus.get(&press)).cloned() {
            Some(handle) => window.focus(&handle, cx),
            None => window.blur(cx),
        }
        self.scroll.set_offset(point(px(0.), px(0.)));
    }

    /// The digits by the keyboard, with or without its number pad, whatever has the focus. Enter is the way on once there are six; where a
    /// button has the focus, that one gets it.
    fn typed(&mut self, stroke: &Keystroke, window: &Window, cx: &mut Context<Self>) {
        if stroke.modifiers.modified() || !matches!(self.stage.read(cx).talk.step(), Some(Step::Digits { .. })) {
            return;
        }
        let press = match stroke.key.as_str() {
            "backspace" => Press::Erase,
            "enter" if window.focused(cx).is_none() => Press::Connect,
            key => match key.as_bytes() {
                [digit @ b'0'..=b'9'] => Press::Digit(digit - b'0'),
                _ => return,
            },
        };
        self.stage.update(cx, |stage, cx| stage.press(press, cx));
    }

    /// The keys that scroll, on a screen too low for the whole text.
    fn scrolled(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some((_, laid)) = self.laid.as_ref().filter(|(_, laid)| laid.layout.scrolls()) else { return };
        let seen = laid.layout.text.height;
        let by = match key {
            "down" => 40.,
            "up" => -40.,
            "pagedown" => seen * 0.8,
            "pageup" => -seen * 0.8,
            _ => return,
        };
        let now = f32::from(-self.scroll.offset().y);
        self.scroll.set_offset(point(px(0.), px(-(now + by).clamp(0., laid.layout.text_height - seen))));
        cx.notify();
    }

    fn lay(&mut self, window: &Window, cx: &App) -> Option<Rc<Laid>> {
        let stage = self.stage.read(cx);
        let step = stage.talk.step()?;
        let viewport = window.viewport_size();
        let sizes = Sizes::of(AppTheme::global(cx)).on(viewport.height.into());
        let area = Area { width: viewport.width.into(), height: viewport.height.into(), scale: window.scale_factor() };
        let ground = Ground { area, text: sizes.text, turn: stage.talk.turn() };
        if let Some((_, laid)) = self.laid.as_ref().filter(|(old, _)| *old == ground) {
            return Some(laid.clone());
        }
        let strings = cx.global::<I18n>().0;
        let page = Page::of(step, &strings);
        let measure = measure(window.text_system(), Fonts::global(cx), &sizes);
        let layout = Frame::new(area, &sizes, &Page::all(&strings), &*measure).lay_out(&page, &sizes, &*measure);
        drop(measure);
        let laid = Rc::new(Laid { page, layout, sizes });
        self.laid = Some((ground, laid.clone()));
        Some(laid)
    }

    fn code(&mut self, step: &Step) -> Option<Rc<Code>> {
        let Step::Code { invitation, .. } = step else {
            self.code = None;
            return None;
        };
        if self.code.as_ref().is_none_or(|(text, _)| text != invitation) {
            self.code = Code::of(invitation).map(|code| (invitation.clone(), Rc::new(code)));
        }
        self.code.as_ref().map(|(_, code)| code.clone())
    }

    fn card(&mut self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let stage = self.stage.read(cx);
        if stage.card != Some(self.monitor) {
            return None;
        }
        let (step, pressed, typed) = (stage.talk.step()?.clone(), stage.talk.pressed(), stage.talk.typed().to_owned());
        let laid = self.lay(window, cx)?;
        let code = self.code(&step);
        let app = AppTheme::global(cx).clone();
        let stage = self.stage.clone();
        let on_press: OnPress = Rc::new(move |press, _, cx| stage.update(cx, |stage, cx| stage.press(press, cx)));
        let focus = |press: Press| self.focus[&press].clone();
        let Laid { page, layout, sizes } = &*laid;
        Some(Card { layout, sizes, page, step: &step, code, pressed, typed: &typed, focus: &focus, on_press, scroll: &self.scroll }.draw(&app))
    }
}

/// The surface where there is no picture of the desktop: an evening sky in the theme's own colours, since a plain dark screen looks
/// like one that has failed.
fn calm(app: &AppTheme) -> Background {
    let tinted = |share: f32| app.window_band.blend(app.accent_ink.opacity(share));
    linear_gradient(180., linear_color_stop(tinted(0.05), 0.), linear_color_stop(tinted(0.26), 1.))
}

impl Render for Front {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let card = self.card(window, cx);
        let stage = self.stage.read(cx);
        let level = stage.fade.level();
        if stage.fade.moves() {
            window.request_animation_frame();
        }
        let app = AppTheme::global(cx);
        let view = stage.views.get(&self.monitor);
        let picture = |image: &Arc<RenderImage>| img(image.clone()).absolute().inset_0().size_full().object_fit(ObjectFit::Fill);
        let front = div().id("pairing").relative().size_full().overflow_hidden().bg(calm(app)).font(Fonts::global(cx).interface_font(fonts::BODY));
        let front = match view {
            Some(view) => {
                // The soft copy lies over the sharp one while there is one, and alone afterwards.
                let sharp = view.sharp.as_ref().map(&picture);
                let soft = picture(&view.soft).opacity(if sharp.is_some() { level } else { 1. });
                front.children(sharp).child(soft).child(div().absolute().inset_0().bg(app.scrim).opacity(level * DIM))
            }
            None => front,
        };
        // It is there before it can be seen, so that the fade does not wait for it.
        front.children(card.map(|card| div().absolute().inset_0().opacity(level).child(card)))
    }
}
