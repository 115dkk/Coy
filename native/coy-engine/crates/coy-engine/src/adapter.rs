//! Servo 0.9 behind the host's seam. Only CI compiles this, so it holds nothing that could be tested without Servo.
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use coy_engine_host::keys::{ALT, CONTROL, META, SHIFT};
use coy_engine_host::self_test::metrics::Timings;
use coy_engine_host::{
    Choice, Cookie, DialogKind, Edit, Engine, EngineError, Facts, Files, Gaps, Menu, Missing, Page, Painted, Row, SameSite, Scroll, Shows, Size, Tell, Then,
    Why, pixels,
};
use coy_frame_channel::{Damage, FrameWriter, InputEvent as Wire};
// Servo's own part that connects, in Coy's copy (../../../vendor/README.md).
use net::address_rule;
use net::failed_load::{self, FailedLoad, Fault, Reason};
use servo::{
    ClipboardAction, ClipboardDelegate, CompositionEvent, CompositionState, ContextMenu, ContextMenuAction, ContextMenuItem, CookieSource,
    CreateNewWebViewRequest, Cursor, DeviceIntRect, DeviceIntSize, DevicePoint, EmbedderControl, EmbedderControlId, EventLoopWaker, FilePicker, FilterPattern,
    Image, ImeEvent, InputEvent, InputEventId, InputEventResult, JSValue, Key, KeyState, KeyboardEvent, LoadStatus, Modifiers, MouseButton, MouseButtonAction,
    MouseButtonEvent, MouseMoveEvent, NavigationRequest, Opts, PixelFormat, Preferences, RenderingContext, SelectElement, SelectElementOption,
    SelectElementOptionOrOptgroup, Servo, ServoBuilder, SimpleDialog, SoftwareRenderingContext, StorageType, StringRequest, TraversalId, UserContentManager,
    UserScript, WebResourceLoad, WebResourceResponse, WebView, WebViewBuilder, WebViewDelegate, WebViewId, WebViewPoint, WheelDelta, WheelEvent, WheelMode,
};
use url::Url;

/// What a page is laid out for until the desktop says its size.
const FIRST: (u32, u32) = (1280, 900);
/// While a page moves, Servo has to be given a turn for every picture.
const FRAME: Duration = Duration::from_millis(16);
/// A proxy of the system is for the web. This computer's own servers are not behind it. So the engine of the web asks the proxy for none of them
/// either, and refuses them itself.
const NO_PROXY: &str = "localhost,127.0.0.0/8,::1";
/// The page of a view that has no other.
const EMPTY: &str = "about:blank";
/// Windows that were opened and have not said where they go. A script may open as many as it likes.
const WINDOWS: usize = 8;
/// How long a paste waits for the one before it. Servo asks for each in its turn, but for none that came as the page went.
const PASTES: Duration = Duration::from_secs(2);
/// How long a view may take to begin with a load it was told of. A healthy one takes milliseconds, and one that is held up never does.
const HELD_UP: Duration = Duration::from_secs(2);
/// How long an address that is being loaded is not asked for once more.
const PATIENCE: Duration = Duration::from_secs(3);
/// How many questions of a page that was left are answered for the person.
const ANSWERS: usize = 8;
/// How many pages and frames that have asked something are known at a time.
const ASKERS: usize = 8;
/// How many loads that came to nothing are kept until their view is where they led to. One of a view that has gone stays until others push it out.
const FAILURES: usize = 32;
/// How many choices, files and menus may be open at a time. Each comes of something the person has pressed, and the desktop closes the one before.
const CONTROLS: usize = 8;
/// Runs in every page and every frame of one, for two things that Servo 0.9 leaves undone.
///
/// It takes the list of a `<select>` back as soon as the field gets the keys, and a press gives it the keys after it has opened the list: the
/// first press on each field would do nothing. With this the field has them before.
///
/// A field for files goes on to say that none is chosen when the person has chosen some. It looks at what it has after any `InputEvent`, so it is
/// sent one under a name that no page listens for.
const MENDS: &str = r#"{
    const Refresh = InputEvent;
    addEventListener("pointerdown", (event) => {
        const field = event.target.closest?.("select");
        if (field && event.isTrusted && event.button === 0) field.focus({ preventScroll: true });
    }, true);
    addEventListener("change", ({ target: field, isTrusted }) => {
        if (isTrusted && field.localName === "input" && field.type === "file") field.dispatchEvent(new Refresh("coyrefresh"));
    }, true);
}"#;

/// The loads of pages that came to nothing, as Servo's threads for the network tell of them.
static FAILED: Mutex<Vec<(WebViewId, Missing)>> = Mutex::new(Vec::new());

fn has_failed(FailedLoad { view, url, reason }: FailedLoad) {
    let why = match reason {
        Reason::Name => Why::Name,
        Reason::Refused => Why::Refused,
        Reason::Silent => Why::Silent,
        Reason::NoWay => Why::NoWay,
        Reason::Rule => Why::Home,
        Reason::Proxy => Why::Proxy,
        Reason::Certificate(Fault::Expired) => Why::Expired,
        Reason::Certificate(Fault::NotYetValid) => Why::NotYetValid,
        Reason::Certificate(Fault::OtherName) => Why::OtherName,
        Reason::Certificate(Fault::UnknownIssuer) => Why::UnknownIssuer,
        Reason::Certificate(Fault::Other) => Why::Certificate,
        Reason::Unencrypted => Why::Unencrypted,
        Reason::Broken => Why::Broken,
        Reason::Redirects => Why::Redirects,
        Reason::Other => Why::Other,
    };
    let mut failed = FAILED.lock().unwrap_or_else(PoisonError::into_inner);
    failed.retain(|(known, _)| *known != view);
    if failed.len() >= FAILURES {
        failed.remove(0);
    }
    failed.push((view, Missing { at: url.origin().ascii_serialization(), why }));
}

/// What was told last of a view, once.
fn failure_of(view: WebViewId) -> Option<Missing> {
    let mut failed = FAILED.lock().unwrap_or_else(PoisonError::into_inner);
    let at = failed.iter().position(|(known, _)| *known == view)?;
    Some(failed.remove(at).1)
}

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
    shows: Shows,
    servo: Servo,
    scripts: Rc<UserContentManager>,
    pages: Vec<Weak<Seen>>,
}

impl ServoEngine {
    /// Starts Servo, which a process can do once. The engine of the web does not reach this computer or the house.
    pub fn new(shows: Shows, profile: &Path, wake: impl Fn() + Send + Sync + 'static) -> Result<Self, EngineError> {
        Self::with_rule((shows == Shows::Web).then_some(coy_engine_reach::lets_through), shows, profile, wake)
    }

    /// The same with another rule for the addresses that a page may load from, or with none.
    pub fn with_rule(rule: Option<fn(IpAddr) -> bool>, shows: Shows, profile: &Path, wake: impl Fn() + Send + Sync + 'static) -> Result<Self, EngineError> {
        // Before Servo starts, which may connect from then on.
        if rule.is_some_and(|rule| !address_rule::set_address_rule(rule)) {
            return Err(EngineError("there is a rule for addresses already".into()));
        }
        // Of a page of this computer the desktop finds out by itself whether anybody answers, and a wrong certificate there is one that its maker
        // knows of: Servo's own page has the button that lets it pass.
        if !failed_load::set_listener(has_failed) {
            return Err(EngineError("somebody listens for failed loads already".into()));
        }
        #[cfg_attr(not(feature = "the-web"), expect(unused_mut, reason = "a trial changes it"))]
        let mut opts = Opts { config_dir: Some(profile.to_owned()), ..Opts::default() };
        let mut prefs = Preferences::default();
        switch_on(&mut prefs);
        #[cfg(feature = "the-web")]
        for_a_trial(&mut opts, &mut prefs);
        let others = std::mem::take(&mut prefs.network_http_no_proxy);
        prefs.network_http_no_proxy = if others.is_empty() { NO_PROXY.into() } else { format!("{others},{NO_PROXY}") };
        // Asked whether a certificate is good, Windows fetches by itself what the certificate names, from any address: a page's server could have it
        // ask one of this computer's. Servo's own judge asks nobody, and knows the authorities that Mozilla trusts and no others.
        prefs.network_use_webpki_roots |= cfg!(windows) && shows == Shows::Web;
        let servo = ServoBuilder::default().opts(opts).preferences(prefs).event_loop_waker(Box::new(Wake(Arc::new(wake)))).build();
        let scripts = Rc::new(UserContentManager::new(&servo));
        scripts.add_script(Rc::new(UserScript::from(MENDS)));
        Ok(Self { shows, servo, scripts, pages: Vec::new() })
    }
}

/// What Servo has and keeps switched off, and pages do better with than without. README.md says of each what speaks for it, and of the others why they
/// stay off: a page that asks whether something is there and finds half of it is worse off than one that finds nothing.
fn switch_on(prefs: &mut Preferences) {
    for on in [
        // Pages take it for granted. GitHub's scripts all end where it is not: no menu opens there, and no list is filled.
        &mut prefs.dom_intersection_observer_enabled,
        // Without the name React tells nobody of a syllable that is being composed. The events themselves are always sent.
        &mut prefs.dom_composition_event_enabled,
        // `document.fonts` is there in any case, but not what pages do with it.
        &mut prefs.dom_fontface_enabled,
        // Without it every weight of a variable font looks alike.
        &mut prefs.layout_css_font_variations_enabled,
        // Style knows it in any case and says so to a page that asks, and only the layout passes over it.
        &mut prefs.layout_css_aspect_ratio_enabled,
        // Sheets can be made in any case, but not put to use.
        &mut prefs.dom_adoptedstylesheet_enabled,
    ] {
        *on = true;
    }
}

/// What a trial of the web may set from outside: a certificate for a proxy that reads along, another name for the engine, and what Servo has
/// but keeps switched off.
#[cfg(feature = "the-web")]
fn for_a_trial(opts: &mut Opts, prefs: &mut Preferences) {
    let set = |name| std::env::var(name).ok().filter(|value| !value.is_empty());
    opts.certificate_path = set("COY_TRIAL_CERTIFICATES");
    if let Some(name) = set("COY_TRIAL_USER_AGENT") {
        prefs.user_agent = name;
    }
    if set("COY_TRIAL_EVERYTHING").is_some() {
        for on in [
            &mut prefs.dom_async_clipboard_enabled,
            &mut prefs.dom_cookiestore_enabled,
            &mut prefs.dom_exec_command_enabled,
            &mut prefs.dom_indexeddb_enabled,
            &mut prefs.dom_offscreen_canvas_enabled,
            &mut prefs.dom_permissions_enabled,
            &mut prefs.dom_sanitizer_enabled,
            &mut prefs.dom_storage_manager_api_enabled,
            &mut prefs.dom_visual_viewport_enabled,
            &mut prefs.dom_web_animations_enabled,
            &mut prefs.dom_webgl2_enabled,
            &mut prefs.layout_css_backdrop_filter_enabled,
            &mut prefs.layout_css_columns_enabled,
            &mut prefs.layout_css_container_queries_enabled,
            &mut prefs.layout_css_webkit_text_fill_color_enabled,
            &mut prefs.layout_css_writing_mode_enabled,
        ] {
            *on = true;
        }
    }
}

impl Engine for ServoEngine {
    type Page = ServoPage;

    fn open(&mut self, url: &Url, tell: Tell) -> Result<ServoPage, EngineError> {
        let seen = Rc::new(Seen { shows: self.shows, tell, ..Seen::default() });
        let scripts = if let Some(install) = seen.tell.installation() {
            let scripts = Rc::new(UserContentManager::new(&self.servo));
            scripts.add_script(Rc::new(UserScript::from(MENDS)));
            scripts.add_script(Rc::new(UserScript::from(install)));
            scripts
        } else {
            self.scripts.clone()
        };
        let (view, context) = view(&self.servo, &scripts, &seen, FIRST, url)?;
        view.hide();
        view.set_focused(false);
        self.pages.retain(|page| page.strong_count() > 0);
        self.pages.push(Rc::downgrade(&seen));
        let (servo, to) = (self.servo.clone(), url.clone());
        Ok(ServoPage {
            servo,
            scripts,
            view,
            context,
            seen,
            to,
            percent: 100,
            shown: false,
            focused: false,
            working: false,
            marked: None,
            times: Timings::default(),
        })
    }

    /// Servo's own calls for this wait for the thread that has the cookies, so the answer is there at once.
    fn put(&mut self, cookies: Vec<Cookie>, then: Then<usize>) {
        let sites = self.servo.site_data_manager();
        for cookie in &cookies {
            sites.set_cookie_for_url(cookie.url.clone(), for_servo(cookie), None);
        }
        // It passes over a cookie that it does not take without a word, and keeps 150 of a site. So it is asked which of them it has.
        let has = |cookie: &&Cookie| {
            let there = sites.cookies_for_url(cookie.url.clone(), CookieSource::HTTP);
            there.iter().any(|one| one.name() == cookie.name && one.value() == cookie.value)
        };
        let count = cookies.iter().filter(has).count();
        then(net::kept_cookies::write_now().map(|()| count).map_err(|_| EngineError("could not save the sign-in".into())));
    }

    fn forget(&mut self, site: &str, then: Then<()>) {
        let sites = self.servo.site_data_manager();
        sites.clear_site_data(&[site], StorageType::Cookies | StorageType::Local | StorageType::Session);
        // Clearing only marks the cookies as expired. Asking for the sites throws them away before the jar is written.
        let _ = sites.site_data(StorageType::Cookies);
        then(net::kept_cookies::write_now().map_err(|_| EngineError("could not save the sign-out".into())));
    }

    fn keeps_at_once(&self) -> bool {
        true
    }

    fn connects(&mut self, url: &Url) -> Result<(), EngineError> {
        address_rule::try_to_connect(url).map_err(|error| EngineError(error.to_string()))
    }

    fn turn(&mut self) {
        self.servo.spin_event_loop();
        for page in self.pages.iter().filter_map(Weak::upgrade) {
            page.windows.borrow_mut().retain(|(_, window)| !window.asked.get());
        }
    }
}

/// A cookie as Servo takes it, by the crate that it names in its own calls.
fn for_servo(cookie: &Cookie) -> servo_cookie::Cookie<'static> {
    let expires = servo_cookie::time::OffsetDateTime::from_unix_timestamp(cookie.expires / 1000).ok();
    let mut made = servo_cookie::Cookie::build((cookie.name.clone(), cookie.value.clone()))
        .path(cookie.path.clone())
        .expires(expires)
        .secure(cookie.secure)
        .http_only(cookie.http_only)
        .build();
    if let Some(domain) = &cookie.domain {
        made.set_domain(domain.clone());
    }
    made.set_same_site(cookie.same_site.map(|same_site| match same_site {
        SameSite::None => servo_cookie::SameSite::None,
        SameSite::Lax => servo_cookie::SameSite::Lax,
        SameSite::Strict => servo_cookie::SameSite::Strict,
    }));
    made
}

/// A view at an address, and what it paints into. Each has that for itself, for Servo gives all views of a context the same size.
fn view(
    servo: &Servo,
    scripts: &Rc<UserContentManager>,
    seen: &Rc<Seen>,
    size: (u32, u32),
    url: &Url,
) -> Result<(WebView, Rc<SoftwareRenderingContext>), EngineError> {
    let context = Rc::new(SoftwareRenderingContext::new(size.into()).map_err(|error| failed("software context")(&error))?);
    context.make_current().map_err(|error| failed("make current")(&error))?;
    let builder = WebViewBuilder::new(servo, context.clone()).delegate(seen.clone()).clipboard_delegate(seen.clone());
    Ok((builder.user_content_manager(scripts.clone()).url(url.clone()).build(), context))
}

pub struct ServoPage {
    servo: Servo,
    scripts: Rc<UserContentManager>,
    view: WebView,
    context: Rc<SoftwareRenderingContext>,
    seen: Rc<Seen>,
    /// Where it was last sent.
    to: Url,
    /// The size it is laid out at.
    percent: u16,
    shown: bool,
    focused: bool,
    working: bool,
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

    /// Sends the page to an address, and answers whether the view is to be told. While Servo 0.9 waits for the answer of one address it passes
    /// over every other without a word, and has no way to give the first one up. A script that asks a person again and again, or never ends,
    /// holds up all that comes from the same server. So it is watched whether the view begins with the load ([`Self::paint`]).
    fn sets_out(&mut self, to: Url) -> bool {
        let loads = self.seen.begun.borrow().as_ref().is_some_and(|(url, since)| same(url, &to) && since.elapsed() < PATIENCE);
        self.to = to.clone();
        if loads && !self.seen.closed.get() {
            return false;
        }
        // Before its first page is there a view can be told nothing, and after its last one either.
        if self.seen.closed.get() || self.view.url().is_none() {
            self.renew(&to);
            return false;
        }
        self.seen.sent.set(true);
        self.seen.asked.replace(Some((to, Instant::now())));
        // Servo tells of a load only once the server has answered.
        self.seen.tell.facts(|facts| facts.loading = true);
        true
    }

    /// Goes to an address with a new view, which nothing holds up. It has nothing to go back to.
    fn renew(&mut self, url: &Url) {
        let size = self.context.size();
        let (view, context) = match view(&self.servo, &self.scripts, &self.seen, (size.width, size.height), url) {
            Ok(new) => new,
            Err(error) => return self.seen.tell.failed(&error.0),
        };
        view.set_hidpi_scale_factor(self.view.hidpi_scale_factor());
        view.set_page_zoom(f32::from(self.percent) / 100.);
        if !self.shown {
            view.hide();
        }
        view.set_focused(self.focused);
        // The one before closes as it is dropped, and is not heard any more.
        (self.view, self.context, self.marked) = (view, context, None);
        self.seen.starts_over(url);
    }

    /// Asks the page how large it is and where it stands, when it is time to.
    fn asks_where(&self) {
        let Some((number, script)) = self.seen.scroll.borrow_mut().ask(Instant::now()) else { return };
        let (seen, scale) = (Rc::downgrade(&self.seen), self.view.hidpi_scale_factor().get());
        self.view.evaluate_javascript(script, move |answer| {
            let Some(seen) = seen.upgrade() else { return };
            let answer = if let Ok(JSValue::String(answer)) = &answer { Some(answer.as_str()) } else { None };
            let extent = seen.scroll.borrow_mut().hears(number, answer, scale, Instant::now());
            if let Some(extent) = extent {
                seen.tell.extent(extent);
            }
        });
    }

    fn compose(&self, state: CompositionState, data: String) {
        self.sends(InputEvent::Ime(ImeEvent::Composition(CompositionEvent { state, data })));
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
        self.sends(InputEvent::Keyboard(event));
    }

    fn sends(&self, event: InputEvent) {
        self.seen.unhandled.set(Some(self.view.notify_input_event(event)));
    }
}

impl Page for ServoPage {
    fn sharing(&mut self, origin: Option<&str>) {
        if let Some(script) = self.seen.tell.shared_script(origin.is_some()) {
            self.view.evaluate_javascript(script, |_| {});
        }
    }

    fn working(&mut self, on: bool, _input: bool) {
        self.working = on;
        self.visible(self.shown);
    }

    fn ask(&mut self, id: u64, script: coy_engine_host::Ask) {
        let seen = Rc::downgrade(&self.seen);
        self.view.evaluate_javascript(script.servo, move |result| {
            if let Some(page) = seen.upgrade() {
                page.tell.told(
                    id,
                    match result {
                        Ok(JSValue::String(text)) => Ok(text),
                        Ok(_) => Err("the page agent did not return text".into()),
                        Err(_) => Err("Servo could not evaluate the page script".into()),
                    },
                );
            }
        });
    }

    fn navigate(&mut self, url: &Url) {
        if self.sets_out(url.clone()) {
            self.view.load(url.clone());
        }
    }

    fn back(&mut self) {
        if self.view.can_go_back() {
            self.seen.leaves_for(self.seen.place.get().saturating_sub(1));
            let _ = self.view.go_back(1);
        }
    }

    fn forward(&mut self) {
        if self.view.can_go_forward() {
            self.seen.leaves_for(self.seen.place.get() + 1);
            let _ = self.view.go_forward(1);
        }
    }

    fn reload(&mut self) {
        if self.sets_out(self.view.url().unwrap_or_else(|| self.to.clone())) {
            self.view.reload();
        }
    }

    fn stop(&mut self) {
        // Servo 0.9 has no call for it. This ends what the page itself loads. For an address that does not answer there is nothing, but a
        // person who has given it up may go elsewhere or load it anew.
        self.view.evaluate_javascript("window.stop()", |_| {});
        self.seen.sent.set(false);
        self.seen.asked.take();
        self.seen.tell.facts(|facts| facts.loading = false);
    }

    fn resize(&mut self, size: Size) {
        let mut scale = self.view.hidpi_scale_factor();
        scale.0 = size.scale;
        self.view.set_hidpi_scale_factor(scale);
        self.view.resize((size.width, size.height).into());
    }

    fn zoom(&mut self, percent: u16) {
        self.percent = percent;
        self.view.set_page_zoom(f32::from(percent) / 100.);
    }

    fn scroll_to(&mut self, x: f32, y: f32) {
        if !self.seen.missing.get() {
            self.seen.scroll.borrow_mut().go(x, y, Instant::now());
            self.asks_where();
        }
    }

    fn input(&mut self, event: Wire) {
        if matches!(event, Wire::PointerDown { .. } | Wire::KeyDown { .. } | Wire::Scroll { .. }) {
            self.seen.scroll.borrow_mut().touched(Instant::now());
        }
        if matches!(event, Wire::PointerDown { .. } | Wire::KeyDown { .. }) {
            self.seen.touched.set(true);
        }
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
            // The last letter was taken back. Servo's own `Dismissed` is for the keyboard of a phone that is put away: it takes the caret out of
            // the field, and what was composed stays in it.
            Wire::ImeDismissed => {
                if self.marked.take().is_some() {
                    self.compose(CompositionState::Update, String::new());
                    self.compose(CompositionState::End, String::new());
                }
                return;
            }
            Wire::Resize { .. } | Wire::Ping { .. } | Wire::DialogEdit { .. } => return,
        };
        self.sends(event);
    }

    fn settled(&self) -> bool {
        self.seen.unhandled.get().is_none()
    }

    fn visible(&mut self, on: bool) {
        self.shown = on;
        if on || self.working {
            self.view.show();
            self.seen.ready.set(true);
        } else {
            self.view.hide();
        }
    }

    fn focus(&mut self, on: bool) {
        self.focused = on;
        self.view.set_focused(on);
    }

    fn paste(&mut self, text: String) {
        let mut pasted = self.seen.pasted.borrow_mut();
        pasted.retain(|(at, _)| at.elapsed() < PASTES);
        pasted.push_back((Instant::now(), text));
        drop(pasted);
        self.sends(InputEvent::EditingAction(ClipboardAction::Paste));
    }

    fn answer(&mut self, id: u64, accept: bool, text: Option<String>) {
        let mut dialogs = self.seen.dialogs.borrow_mut();
        let Some(at) = dialogs.iter().position(|(number, ..)| *number == id) else {
            return;
        };
        answer(dialogs.remove(at).2, accept, text);
    }

    fn choose(&mut self, id: u64, mut options: Vec<usize>) {
        if let Some(Control::Choice(mut field, shown)) = self.seen.closes(id) {
            options.extend(field.selected_options().into_iter().filter(|option| *option >= shown));
            field.select(options);
            field.submit();
        }
    }

    fn pick(&mut self, id: u64, paths: Vec<PathBuf>) {
        if let Some(Control::Files(mut picker)) = self.seen.closes(id) {
            picker.select(&paths);
            picker.submit();
        }
    }

    fn edit(&mut self, id: u64, edit: Edit) {
        let action = match edit {
            Edit::Cut => ContextMenuAction::Cut,
            Edit::Copy => ContextMenuAction::Copy,
            Edit::SelectAll => ContextMenuAction::SelectAll,
            Edit::Unknown => return self.leave(id),
        };
        if let Some(Control::Menu(menu)) = self.seen.closes(id) {
            menu.select(action);
        }
    }

    fn leave(&mut self, id: u64) {
        drop(self.seen.closes(id));
    }

    fn capture(&mut self, _id: u64, frames: &mut FrameWriter) -> Result<Painted, EngineError> {
        self.seen.ready.set(true);
        self.paint(frames)
    }

    fn paint(&mut self, frames: &mut FrameWriter) -> Result<Painted, EngineError> {
        let held_up = self.seen.asked.borrow().as_ref().is_some_and(|(_, since)| since.elapsed() >= HELD_UP);
        if held_up && let Some((to, _)) = self.seen.asked.take() {
            self.renew(&to);
        }
        if self.seen.bare.take()
            && let Ok(empty) = Url::parse(EMPTY)
        {
            self.to = empty.clone();
            self.renew(&empty);
        }
        // What Servo says of a page that is missing is not shown: the desktop has its own words for it.
        // A still document needs another picture only when the host asks for one.
        if self.seen.missing.get() || (!self.seen.ready.replace(false) && !self.seen.tell.alone()) {
            self.asks_where();
            return Ok(Painted::Nothing);
        }
        self.context.make_current().map_err(|error| failed("make current")(&error))?;
        let start = Instant::now();
        self.view.paint();
        self.times.paint.add(start.elapsed());
        let size = self.context.size();
        let start = Instant::now();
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
        if !self.seen.tell.alone() {
            self.seen.scroll.borrow_mut().painted();
            self.asks_where();
        }
        Ok(Painted::Frame)
    }

    fn pace(&self) -> Option<Duration> {
        // To see whether a load has begun.
        let asked = self.seen.asked.borrow().as_ref().map(|(_, since)| HELD_UP.saturating_sub(since.elapsed()).max(FRAME));
        let asks = self.seen.scroll.borrow().due(Instant::now()).map(|wait| wait.max(FRAME));
        if self.seen.moves.get() {
            Some(FRAME)
        } else if self.seen.tell.alone() {
            None
        } else {
            asked.into_iter().chain(asks).min()
        }
    }
}

fn answer(dialog: SimpleDialog, accept: bool, text: Option<String>) {
    match dialog {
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

/// What a person answers without a script that waits. Dropped, each says that nothing has changed.
enum Control {
    /// With how many of its options are shown.
    Choice(SelectElement, usize),
    Files(FilePicker),
    Menu(ContextMenu),
}

/// The lines of a list, with the options in the order of their numbers.
fn rows(field: &SelectElement) -> Vec<Row> {
    let chosen = field.selected_options();
    let line = |option: &SelectElementOption, within: bool| Row {
        label: option.label.clone(),
        within,
        disabled: option.is_disabled,
        chosen: chosen.contains(&option.id),
        ..Row::default()
    };
    let mut rows = Vec::new();
    for one in field.options() {
        match one {
            SelectElementOptionOrOptgroup::Option(option) => rows.push(line(option, false)),
            SelectElementOptionOrOptgroup::Optgroup { label, options } => {
                rows.push(Row { label: label.clone(), heading: true, ..Row::default() });
                rows.extend(options.iter().map(|option| line(option, true)));
            }
        }
    }
    rows
}

fn menu_of(menu: &ContextMenu, scale: f32) -> Menu {
    let (at, about) = (place(menu.position(), scale), menu.element_info());
    let can =
        |wanted: ContextMenuAction| menu.items().iter().any(|item| matches!(item, ContextMenuItem::Item { action, enabled: true, .. } if *action == wanted));
    let edits = [(ContextMenuAction::Cut, Edit::Cut), (ContextMenuAction::Copy, Edit::Copy), (ContextMenuAction::SelectAll, Edit::SelectAll)];
    Menu {
        x: at[0],
        y: at[1],
        link: about.link_url.as_ref().map(Url::to_string),
        picture: about.image_url.as_ref().map(Url::to_string),
        writes: can(ContextMenuAction::Paste),
        edits: edits.into_iter().filter(|(action, _)| can(*action)).map(|(_, edit)| edit).collect(),
        ..Menu::default()
    }
}

/// Left, top, width and height in logical pixels.
fn place(place: DeviceIntRect, scale: f32) -> [f32; 4] {
    [place.min.x, place.min.y, place.width(), place.height()].map(|pixels| pixels as f32 / scale)
}

/// A page that has asked something and was gone back or forward from. Servo keeps it for the way to it, and its script may go on.
struct Left {
    /// One of its questions, which names it.
    page: EmbedderControlId,
    /// Where in the history it is.
    place: usize,
    answered: usize,
    held: Vec<(EmbedderControlId, SimpleDialog)>,
}

/// What Servo says of a page.
#[derive(Default)]
struct Seen {
    shows: Shows,
    tell: Tell,
    /// There is something new to paint.
    ready: Cell<bool>,
    moves: Cell<bool>,
    /// The scripts that wait, by the number the desktop has for them.
    dialogs: RefCell<Vec<(u64, EmbedderControlId, SimpleDialog)>>,
    /// The choices, files and menus that are open, in the same way.
    controls: RefCell<Vec<(u64, EmbedderControlId, Control)>>,
    /// Which entry of the history is there.
    place: Cell<usize>,
    /// The page and the frames that have asked something, each by its last question, and which entry was there.
    askers: RefCell<Vec<(EmbedderControlId, usize)>>,
    /// The person has pressed something since the page came. No list, files or menu can come of anything else.
    touched: Cell<bool>,
    left: RefCell<Vec<Left>>,
    /// The field that takes text.
    field: Cell<Option<EmbedderControlId>>,
    /// The last event that the page was sent, until Servo says that it was handled. Servo handles them in order, and may drop a movement of the
    /// pointer that another follows.
    unhandled: Cell<Option<InputEventId>>,
    /// What a person has pasted, each for the one time Servo asks for it.
    pasted: RefCell<VecDeque<(Instant, String)>>,
    windows: RefCell<Vec<(WebView, Rc<NewWindow>)>>,
    /// The address the view was told to load and has not begun with, and since when.
    asked: RefCell<Option<(Url, Instant)>>,
    /// The one that it has begun with and that is not there yet.
    begun: RefCell<Option<(Url, Instant)>>,
    /// A person has sent the page somewhere, and it is still where it was.
    sent: Cell<bool>,
    /// Nothing can be loaded into its view any more.
    closed: Cell<bool>,
    /// Its first load came to nothing, so there is no page in it at all.
    bare: Cell<bool>,
    /// The places in the history whose page could not be loaded, and whether it is at one. Servo shows a page of its own there.
    gaps: RefCell<Gaps>,
    missing: Cell<bool>,
    /// What the page is asked of its extent and the place that it is scrolled to, for Servo says neither.
    scroll: RefCell<Scroll>,
}

impl Seen {
    /// Another view has taken the place of the one that all this was seen in.
    fn starts_over(&self, url: &Url) {
        self.tell.top(None);
        self.moves.set(false);
        self.closed.set(false);
        self.sent.set(false);
        self.bare.set(false);
        self.gaps.take();
        self.missing.set(false);
        self.scroll.borrow_mut().starts_over();
        self.asked.take();
        self.begun.take();
        self.unhandled.set(None);
        self.pasted.take();
        self.windows.take();
        for (number, ..) in self.dialogs.take() {
            self.tell.gone(number);
        }
        self.closes_all();
        self.place.set(0);
        self.askers.take();
        self.left.take();
        if self.field.take().is_some() {
            self.tell.caret(None);
        }
        self.tell.facts(|facts| *facts = Facts { url: url.to_string(), loading: true, ..Facts::default() });
    }

    /// Servo is about to give up the load of the page, for the redirect that it met leads elsewhere. The page stays where it was, and one that was
    /// nowhere yet is given the empty page.
    fn goes_nowhere(&self, view: &WebView) {
        self.begun.take();
        self.sent.set(false);
        self.bare.set(view.url().is_none());
        self.tell.facts(|facts| facts.loading = !self.bare.get() && loads(view.load_status()));
    }

    /// A person goes to another entry of the history. What the page there had still to ask is shown now.
    fn leaves_for(&self, place: usize) {
        self.closes_all();
        let from = self.place.replace(place);
        let mut left = self.left.borrow_mut();
        let askers = self.askers.take().into_iter().filter(|(_, at)| *at == from);
        left.extend(askers.map(|(page, _)| Left { page, place: from, answered: 0, held: Vec::new() }));
        let back: Vec<_> = left.extract_if(.., |page| page.place == place).collect();
        drop(left);
        for (id, dialog) in back.into_iter().flat_map(|page| page.held) {
            self.show(id, dialog);
        }
    }

    /// Gives the question back if the page that asks is there. One that was left is told "no", as it was when it was left, for the page that
    /// is there now may share its thread. One that asks on and on is let wait, or the two would keep a processor busy.
    fn of_the_page_there(&self, id: EmbedderControlId, dialog: SimpleDialog) -> Option<SimpleDialog> {
        let mut left = self.left.borrow_mut();
        let Some(page) = left.iter_mut().find(|left| left.page.pipeline_id == id.pipeline_id) else {
            return Some(dialog);
        };
        if page.answered < ANSWERS {
            page.answered += 1;
            answer(dialog, false, None);
        } else {
            page.held.push((id, dialog));
        }
        None
    }

    fn asks(&self, id: EmbedderControlId) {
        let (mut askers, place) = (self.askers.borrow_mut(), self.place.get());
        askers.retain(|(known, at)| *at == place && known.pipeline_id != id.pipeline_id);
        if askers.len() >= ASKERS {
            askers.remove(0);
        }
        askers.push((id, place));
    }

    /// Asks the person without a script that waits. A page that was left asks nobody, and one that is known by nothing yet may be that one until
    /// the person has pressed something in the page that is there.
    fn opens(&self, id: EmbedderControlId, ask: impl FnOnce(&Tell) -> (u64, Control)) {
        if !self.touched.get() || self.left.borrow().iter().any(|left| left.page.pipeline_id == id.pipeline_id) {
            return;
        }
        self.asks(id);
        let (number, control) = ask(&self.tell);
        let mut controls = self.controls.borrow_mut();
        controls.push((number, id, control));
        let over = (controls.len() > CONTROLS).then(|| controls.remove(0));
        drop(controls);
        if let Some((number, ..)) = over {
            self.tell.gone(number);
        }
    }

    /// What was open under the number, which it is no more.
    fn closes(&self, number: u64) -> Option<Control> {
        let mut controls = self.controls.borrow_mut();
        let at = controls.iter().position(|(known, ..)| *known == number)?;
        Some(controls.remove(at).2)
    }

    /// Another page is there. What was open belongs to the one before.
    fn closes_all(&self) {
        self.touched.set(false);
        for (number, ..) in self.controls.take() {
            self.tell.gone(number);
        }
    }

    fn show(&self, id: EmbedderControlId, dialog: SimpleDialog) {
        let (kind, value) = match &dialog {
            SimpleDialog::Alert(_) => (DialogKind::Alert, None),
            SimpleDialog::Confirm(_) => (DialogKind::Confirm, None),
            SimpleDialog::Prompt(prompt) => (DialogKind::Prompt, Some(prompt.current_value().to_owned())),
        };
        self.asks(id);
        let number = self.tell.dialog(kind, dialog.message().to_owned(), value);
        self.dialogs.borrow_mut().push((number, id, dialog));
    }
}

impl WebViewDelegate for Seen {
    fn notify_new_frame_ready(&self, _: WebView) {
        self.ready.set(true);
    }

    fn notify_input_event_handled(&self, _: WebView, event: InputEventId, _: InputEventResult) {
        if self.unhandled.get() == Some(event) {
            self.unhandled.set(None);
        }
    }

    fn notify_animating_changed(&self, _: WebView, moves: bool) {
        self.moves.set(moves);
    }

    fn notify_url_changed(&self, _: WebView, url: Url) {
        self.tell.top(Some(&url));
        self.tell.facts(|facts| facts.url = url.into());
    }

    fn notify_history_changed(&self, view: WebView, entries: Vec<Url>, current: usize) {
        let loaded = self.begun.take().is_some();
        self.tell.document(loaded);
        let missing = self.gaps.borrow_mut().at(current, entries.len(), loaded, failure_of(view.id()));
        self.tell.top(entries.get(current).filter(|_| missing.is_none()));
        if missing.is_none()
            && let Some(script) = self.tell.shared_script(true)
        {
            view.evaluate_javascript(script, |_| {});
        }
        // Local errors still show Servo's own page. They cannot be shared.
        let missing = missing.filter(|_| self.shows == Shows::Web);
        if self.missing.replace(missing.is_some()) {
            // What was painted meanwhile was passed over.
            self.ready.set(true);
        }
        if missing.is_some() {
            self.scroll.borrow_mut().starts_over();
        }
        self.place.set(current);
        // The empty page is not fetched from anywhere.
        self.asked.borrow_mut().take_if(|(url, _)| entries.get(current).is_some_and(|here| same(url, here)));
        if self.sent.take() {
            self.tell.facts(|facts| facts.loading = loads(view.load_status()));
        }
        self.tell.facts(|facts| (facts.back, facts.forward, facts.missing) = (current > 0, current + 1 < entries.len(), missing));
    }

    fn notify_page_title_changed(&self, _: WebView, title: Option<String>) {
        self.tell.facts(|facts| facts.title = title.unwrap_or_default());
    }

    fn notify_load_status_changed(&self, _: WebView, status: LoadStatus) {
        // While it is on its way this is still said of the page that it leaves.
        self.tell.facts(|facts| facts.loading = self.sent.get() || loads(status));
    }

    /// The page that was gone back to is there as it was left, and Servo says nothing of its load. What it said last was of the other page.
    fn notify_traversal_complete(&self, _: WebView, _: TraversalId) {
        self.closes_all();
        self.tell.facts(|facts| facts.loading = false);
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
        self.closed.set(true);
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

    /// Every address the page itself is to be loaded from passes here before anyone is asked for it. That of a redirect does too, for in Coy's copy of
    /// `servo-net` it is named by where it leads.
    fn load_web_resource(&self, view: WebView, load: WebResourceLoad) {
        let (url, is_redirect) = (load.request().url.as_url().clone(), load.request().is_redirect);
        // What Servo shows for a wrong certificate has a button that lets it pass all the same. On the web there is no way past it (docs/adr/0030).
        if self.shows == Shows::Web && url.scheme() == "chrome" {
            return load.intercept(WebResourceResponse::new(url)).cancel();
        }
        if !load.request().is_for_main_frame {
            return;
        }
        if self.tell.may_load(&url) {
            self.asked.borrow_mut().take_if(|(asked, _)| same(asked, &url));
            // What is still told of the load before this one is not meant.
            drop(failure_of(view.id()));
            let begun = self.begun.take().filter(|_| is_redirect).map(|(first, _)| first);
            // A redirect goes on with the load of the address that was asked for.
            self.begun.replace(Some((begun.unwrap_or(url), Instant::now())));
        } else {
            if is_redirect {
                self.goes_nowhere(&view);
            }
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

    /// What is not taken here is answered as if the person had closed it: a field for a colour keeps the one that it has.
    fn show_embedder_control(&self, view: WebView, control: EmbedderControl) {
        let (id, scale) = (control.id(), view.hidpi_scale_factor().get());
        match control {
            EmbedderControl::SimpleDialog(dialog) => {
                if let Some(dialog) = self.of_the_page_there(id, dialog) {
                    self.show(id, dialog);
                }
            }
            EmbedderControl::InputMethod(field) => {
                self.field.set(Some(id));
                self.tell.caret(Some(place(field.position(), scale)));
            }
            EmbedderControl::SelectElement(field) => {
                let [x, y, width, height] = place(field.position(), scale);
                let choice = Choice { x, y, width, height, multiple: field.allow_select_multiple(), rows: rows(&field), ..Choice::default() };
                self.opens(id, |tell| {
                    let (number, shown) = tell.choice(choice);
                    (number, Control::Choice(field, shown))
                });
            }
            EmbedderControl::FilePicker(picker) => {
                let kinds = picker.filter_patterns().iter().map(|FilterPattern(kind)| kind.clone()).collect();
                let files = Files { multiple: picker.allow_select_multiple(), folder: picker.select_directory(), kinds, ..Files::default() };
                self.opens(id, |tell| (tell.files(files), Control::Files(picker)));
            }
            EmbedderControl::ContextMenu(menu) => {
                let about = menu_of(&menu, scale);
                self.opens(id, |tell| (tell.menu(about), Control::Menu(menu)));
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
                self.tell.gone(*number);
            }
            *known != id
        });
        let number = self.controls.borrow().iter().find(|(_, known, _)| *known == id).map(|(number, ..)| *number);
        if let Some(number) = number {
            drop(self.closes(number));
            self.tell.gone(number);
        }
        for page in self.left.borrow_mut().iter_mut() {
            page.held.retain(|(known, _)| *known != id);
        }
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

    fn notify_closed(&self, _: WebView) {
        self.asked.set(true);
    }
}

/// Whether two addresses are of one page, whatever place in it they name.
fn same(one: &Url, other: &Url) -> bool {
    let bare = |url: &Url| {
        let mut url = url.clone();
        url.set_fragment(None);
        url
    };
    bare(one) == bare(other)
}

fn loads(status: LoadStatus) -> bool {
    matches!(status, LoadStatus::Started | LoadStatus::HeadParsed)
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
