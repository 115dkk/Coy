//! The tray of Linux: a StatusNotifierItem with its menu (`com.canonical.dbusmenu`) on the session's message bus. A watcher says whether anybody
//! shows such icons. It may come after Coy, as at the sign-in, and come and go, as when the panel starts again.
//!
//! The icon has a connection to the bus of its own. It is gone when that is closed, whichever name of it the watcher goes by.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use async_channel::{Receiver, Sender};
use futures_util::{FutureExt, StreamExt, select_biased};
use zbus::fdo::DBusProxy;
use zbus::object_server::SignalEmitter;
use zbus::zvariant::{ObjectPath, OwnedValue, Value};
use zbus::{Connection, MatchRule, MessageStream};

use super::{Act, Face, Heard, Hears, Line, picture};

const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const WATCHER_PATH: &str = "/StatusNotifierWatcher";
const ITEM_PATH: &str = "/StatusNotifierItem";
const MENU_PATH: &str = "/Menu";
/// A panel shows the size that is nearest to its own.
const SIZES: [u32; 7] = [16, 22, 24, 32, 44, 48, 64];
/// Somebody on the bus who does not answer is as nobody.
const ANSWERS: Duration = Duration::from_secs(5);

pub struct Icon {
    wants: Sender<Option<Face>>,
    thread: Option<JoinHandle<()>>,
}

impl Icon {
    pub fn follow(name: &str, hears: Hears) -> std::io::Result<Icon> {
        let (wants, wanted) = async_channel::unbounded();
        let name = name.to_owned();
        let thread = std::thread::Builder::new().name("tray".into()).spawn(move || {
            let hears: Arc<Hears> = Arc::new(hears);
            if let Err(error) = zbus::block_on(run(&name, &wanted, &hears)) {
                log::info!("there is no tray: {error}");
                hears(Heard::Can(false));
            }
        })?;
        Ok(Icon { wants, thread: Some(thread) })
    }

    pub fn show(&self, face: Option<Face>) {
        let _ = self.wants.try_send(face);
    }
}

impl Drop for Icon {
    fn drop(&mut self) {
        self.wants.close();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

async fn run(name: &str, wanted: &Receiver<Option<Face>>, hears: &Arc<Hears>) -> zbus::Result<()> {
    let bus = zbus::connection::Builder::session()?.method_timeout(ANSWERS).build().await?;
    let of_watcher = MatchRule::builder().msg_type(zbus::message::Type::Signal).interface(WATCHER)?.build();
    let mut of_watcher = MessageStream::for_match_rule(of_watcher, &bus, None).await?.fuse();
    let names = DBusProxy::new(&bus).await?;
    let mut owners = names.receive_name_owner_changed_with_args(&[(0, WATCHER)]).await?.fuse();
    let mut face = None;
    let mut up: Option<Up> = None;
    let mut said = None;
    let mut shown = is_shown(&bus, &names).await;
    loop {
        up = match (face.clone(), up) {
            (Some(face), Some(up)) if shown => up.say(face).await.inspect_err(|error| log::warn!("the tray's icon is lost: {error}")).ok(),
            (Some(face), None) if shown => Up::put(name, face, hears).await.inspect_err(|error| log::warn!("no icon in the tray: {error}")).ok(),
            _ => None,
        };
        let can = shown && (face.is_none() || up.is_some());
        if said.replace(can) != Some(can) {
            hears(Heard::Can(can));
        }
        select_biased! {
            want = wanted.recv().fuse() => match want {
                Ok(want) => face = want,
                Err(_) => return Ok(()),
            },
            told = of_watcher.next() => {
                if told.is_none() {
                    return Err(zbus::Error::InputOutput(Arc::new(std::io::ErrorKind::ConnectionReset.into())));
                }
                shown = is_shown(&bus, &names).await;
            }
            owner = owners.next() => {
                // Another watcher knows nothing of what the one before was told.
                if owner.is_some_and(|owner| owner.args().is_ok_and(|owner| owner.new_owner().is_some())) {
                    up = None;
                }
                shown = is_shown(&bus, &names).await;
            }
        }
    }
}

/// Whether there is somebody who shows icons.
async fn is_shown(bus: &Connection, names: &DBusProxy<'_>) -> bool {
    let name = zbus::names::BusName::try_from(WATCHER).expect("a valid name");
    if !names.name_has_owner(name).await.unwrap_or_default() {
        return false;
    }
    let ask = ("org.kde.StatusNotifierWatcher", "IsStatusNotifierHostRegistered");
    let answer = bus.call_method(Some(WATCHER), WATCHER_PATH, Some("org.freedesktop.DBus.Properties"), "Get", &ask).await;
    let shown = answer.and_then(|answer| Ok(bool::try_from(answer.body().deserialize::<Value>()?)?));
    shown.inspect_err(|error| log::info!("the tray does not say whether it shows icons: {error}")).unwrap_or_default()
}

/// The icon that is up.
struct Up {
    bus: Connection,
    held: Arc<Mutex<Held>>,
}

struct Held {
    name: String,
    face: Face,
    /// Of the menu: each has a number of its own.
    revision: u32,
    /// What the desktop has given for the next thing that the person does.
    token: Option<String>,
    hears: Arc<Hears>,
}

impl Held {
    fn act(held: &Mutex<Held>, act: Act) {
        let (token, hears) = {
            let mut held = lock(held);
            (held.token.take(), held.hears.clone())
        };
        hears(Heard::Act(act, token));
    }
}

fn lock(held: &Mutex<Held>) -> MutexGuard<'_, Held> {
    held.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Up {
    async fn put(name: &str, face: Face, hears: &Arc<Hears>) -> zbus::Result<Up> {
        let held = Arc::new(Mutex::new(Held { name: name.to_owned(), face, revision: 1, token: None, hears: hears.clone() }));
        let called = format!("org.kde.StatusNotifierItem-{}-1", std::process::id());
        let bus = zbus::connection::Builder::session()?
            .method_timeout(ANSWERS)
            .serve_at(ITEM_PATH, Item(held.clone()))?
            .serve_at(MENU_PATH, Menu(held.clone()))?
            .name(called.clone())?
            .build()
            .await?;
        bus.call_method(Some(WATCHER), WATCHER_PATH, Some(WATCHER), "RegisterStatusNotifierItem", &called).await?;
        Ok(Up { bus, held })
    }

    async fn say(self, face: Face) -> zbus::Result<Up> {
        let (before, revision) = {
            let mut held = lock(&self.held);
            if held.face == face {
                return Ok({
                    drop(held);
                    self
                });
            }
            held.revision += u32::from(held.face.menu != face.menu);
            (std::mem::replace(&mut held.face, face.clone()), held.revision)
        };
        let (item, menu) = (SignalEmitter::new(&self.bus, ITEM_PATH)?, SignalEmitter::new(&self.bus, MENU_PATH)?);
        if before.tooltip != face.tooltip {
            Item::new_tool_tip(&item).await?;
            Item::new_title(&item).await?;
        }
        if before.marked != face.marked {
            Item::new_icon(&item).await?;
            Item::new_status(&item, status(&face)).await?;
        }
        if before.menu != face.menu {
            Menu::layout_updated(&menu, revision, 0).await?;
        }
        Ok(self)
    }
}

fn status(face: &Face) -> &'static str {
    if face.marked { "NeedsAttention" } else { "Active" }
}

type Pictures = Vec<(i32, i32, Vec<u8>)>;

/// ARGB, the alpha first.
fn pictures(marked: bool) -> Pictures {
    let of_size = |size: u32| {
        let argb = picture::draw(size, marked).as_chunks::<4>().0.iter().flat_map(|rgba| [rgba[3], rgba[0], rgba[1], rgba[2]]).collect();
        (size as i32, size as i32, argb)
    };
    SIZES.into_iter().map(of_size).collect()
}

struct Item(Arc<Mutex<Held>>);

#[zbus::interface(name = "org.kde.StatusNotifierItem")]
impl Item {
    #[zbus(property)]
    fn category(&self) -> &str {
        "ApplicationStatus"
    }

    #[zbus(property)]
    fn id(&self) -> String {
        lock(&self.0).name.to_lowercase()
    }

    #[zbus(property)]
    fn title(&self) -> String {
        lock(&self.0).name.clone()
    }

    #[zbus(property)]
    fn status(&self) -> &str {
        status(&lock(&self.0).face)
    }

    #[zbus(property)]
    fn window_id(&self) -> i32 {
        0
    }

    #[zbus(property)]
    fn icon_name(&self) -> &str {
        ""
    }

    #[zbus(property)]
    fn icon_pixmap(&self) -> Pictures {
        pictures(lock(&self.0).face.marked)
    }

    #[zbus(property)]
    fn overlay_icon_name(&self) -> &str {
        ""
    }

    #[zbus(property)]
    fn overlay_icon_pixmap(&self) -> Pictures {
        Vec::new()
    }

    #[zbus(property)]
    fn attention_icon_name(&self) -> &str {
        ""
    }

    /// Shown in place of the other one while somebody waits.
    #[zbus(property)]
    fn attention_icon_pixmap(&self) -> Pictures {
        pictures(true)
    }

    #[zbus(property)]
    fn attention_movie_name(&self) -> &str {
        ""
    }

    #[zbus(property)]
    fn tool_tip(&self) -> (String, Pictures, String, String) {
        let held = lock(&self.0);
        let (title, more) = held.face.tooltip.split_once('\n').unwrap_or((&held.face.tooltip, ""));
        (String::new(), Vec::new(), title.to_owned(), more.to_owned())
    }

    #[zbus(property)]
    fn item_is_menu(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn menu(&self) -> ObjectPath<'_> {
        ObjectPath::from_static_str_unchecked(MENU_PATH)
    }

    fn activate(&self, _x: i32, _y: i32) {
        Held::act(&self.0, Act::Open);
    }

    fn secondary_activate(&self, _x: i32, _y: i32) {
        Held::act(&self.0, Act::Open);
    }

    /// Whoever shows the icon shows its menu too.
    fn context_menu(&self, _x: i32, _y: i32) {}

    fn scroll(&self, _delta: i32, _orientation: &str) {}

    /// Under Wayland a window comes to the front only by this. It is said right before what the person does.
    fn provide_xdg_activation_token(&self, token: String) {
        lock(&self.0).token = Some(token);
    }

    #[zbus(signal)]
    async fn new_title(item: &SignalEmitter<'_>) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn new_icon(item: &SignalEmitter<'_>) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn new_tool_tip(item: &SignalEmitter<'_>) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn new_status(item: &SignalEmitter<'_>, status: &str) -> zbus::Result<()>;
}

type Properties = HashMap<String, OwnedValue>;
type Layout = (i32, Properties, Vec<OwnedValue>);

/// The menu itself.
const ROOT: i32 = 0;
/// A line that does something has the same number in every menu. So a panel that still shows the last one does what stands there.
const ACTS: [Act; 6] = [Act::Open, Act::Answer, Act::NewTask, Act::NewWindow, Act::QuitNow, Act::Last];
const OTHERS: i32 = 100;

fn number(at: usize, line: &Line) -> i32 {
    match line {
        Line::Does(act, _) => ACTS.iter().position(|known| known == act).map_or(OTHERS, |at| at as i32 + 1),
        Line::Says(_) | Line::Rule => OTHERS + at as i32,
    }
}

fn properties(line: &Line) -> Properties {
    let label = |words: &str| Value::from(words.replace('_', "__"));
    let said = match line {
        Line::Rule => vec![("type", Value::from("separator"))],
        Line::Says(words) => vec![("label", label(words)), ("enabled", Value::from(false))],
        Line::Does(_, words) => vec![("label", label(words))],
    };
    said.into_iter().filter_map(|(name, value)| Some((name.to_owned(), OwnedValue::try_from(value).ok()?))).collect()
}

fn of_root() -> Properties {
    let submenu = OwnedValue::try_from(Value::from("submenu")).map(|value| ("children-display".to_owned(), value));
    submenu.into_iter().collect()
}

struct Menu(Arc<Mutex<Held>>);

impl Menu {
    fn lines(&self) -> Vec<(i32, Properties)> {
        lock(&self.0).face.menu.iter().enumerate().map(|(at, line)| (number(at, line), properties(line))).collect()
    }
}

#[zbus::interface(name = "com.canonical.dbusmenu")]
impl Menu {
    #[zbus(property)]
    fn version(&self) -> u32 {
        3
    }

    #[zbus(property)]
    fn text_direction(&self) -> &str {
        "ltr"
    }

    #[zbus(property)]
    fn status(&self) -> &str {
        "normal"
    }

    #[zbus(property)]
    fn icon_theme_path(&self) -> Vec<String> {
        Vec::new()
    }

    fn get_layout(&self, parent: i32, depth: i32, _names: Vec<String>) -> zbus::fdo::Result<(u32, Layout)> {
        let revision = lock(&self.0).revision;
        if parent != ROOT {
            let line = self.lines().into_iter().find(|(number, _)| *number == parent);
            let (number, properties) = line.ok_or_else(|| zbus::fdo::Error::InvalidArgs("there is no such line".into()))?;
            return Ok((revision, (number, properties, Vec::new())));
        }
        let lines = if depth == 0 { Vec::new() } else { self.lines() };
        let lines = lines.into_iter().filter_map(|(number, properties)| OwnedValue::try_from(Value::from((number, properties, Vec::<OwnedValue>::new()))).ok());
        Ok((revision, (ROOT, of_root(), lines.collect())))
    }

    fn get_group_properties(&self, numbers: Vec<i32>, _names: Vec<String>) -> Vec<(i32, Properties)> {
        let wanted = |number: i32| numbers.is_empty() || numbers.contains(&number);
        std::iter::once((ROOT, of_root())).chain(self.lines()).filter(|(number, _)| wanted(*number)).collect()
    }

    fn get_property(&self, number: i32, name: &str) -> zbus::fdo::Result<OwnedValue> {
        let line = std::iter::once((ROOT, of_root())).chain(self.lines()).find(|(known, _)| *known == number);
        line.and_then(|(_, mut properties)| properties.remove(name)).ok_or_else(|| zbus::fdo::Error::InvalidArgs("it has no such property".into()))
    }

    fn event(&self, number: i32, event: &str, _data: Value<'_>, _at: u32) {
        let act = usize::try_from(number - 1).ok().and_then(|at| ACTS.get(at));
        if let Some(act) = act.filter(|_| event == "clicked") {
            Held::act(&self.0, *act);
        }
    }

    fn event_group(&self, events: Vec<(i32, String, OwnedValue, u32)>) -> Vec<i32> {
        for (number, event, _, at) in events {
            self.event(number, &event, Value::from(0), at);
        }
        Vec::new()
    }

    fn about_to_show(&self, _number: i32) -> bool {
        false
    }

    fn about_to_show_group(&self, _numbers: Vec<i32>) -> (Vec<i32>, Vec<i32>) {
        (Vec::new(), Vec::new())
    }

    #[zbus(signal)]
    async fn layout_updated(menu: &SignalEmitter<'_>, revision: u32, parent: i32) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn items_properties_updated(menu: &SignalEmitter<'_>, updated: Vec<(i32, Properties)>, removed: Vec<(i32, Vec<String>)>) -> zbus::Result<()>;
}
