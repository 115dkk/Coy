//! What the agent's tool `setup` asks of the app: open a page, tell or change how the app looks and what it does. One link answers for
//! all the windows.

use std::sync::Arc;

use coy_i18n::Strings;
use coy_presentation::settings::retention::{ARCHIVE_AFTER, DELETE_AFTER, Kept};
use gpui_kit::*;
use mixdog_app_protocol::v2::thread::SetupHostRequestParams;
use mixdog_app_server_client::{ClientError, RpcNotification, ThreadReducer, engine::Client};
use mixdog_protocol::config::keys;
use serde_json::{Map, Value, json};
use tokio::sync::mpsc::UnboundedSender;

use crate::commands::Command;
use crate::connection::{Core, LinkEvent};
use crate::font_settings::FontsPanel;
use crate::fonts::{self, FontPrefs};
use crate::import_gate::{Appearance, DesktopPrefs};
use crate::import_talks::FROM_OTHER_APPS;
use crate::prefs::Prefs;
use crate::settings::Category;
use crate::standby::WhenClosed;
use crate::strings::{I18n, t};
use crate::{theme, windows};

/// Thread frames go to the reducer, not the link's connection notifications. Keep no second copy of the transcript.
pub(crate) struct Changes(pub UnboundedSender<LinkEvent>);

impl Changes {
    fn tell(&self, thread: &Value, request: &Value) {
        if let (Some(thread), Some(id)) = (thread.as_str(), request["id"].as_str()) {
            let _ = self.0.send(LinkEvent::SetupChange { thread: thread.into(), id: id.into() });
        }
    }
}

impl ThreadReducer for Changes {
    fn initial(&self, snapshot: &Value) -> Value {
        self.tell(&snapshot["thread"]["id"], &snapshot["state"]["setupUiRequest"]);
        Value::Null
    }

    fn apply(&self, _: &Value, notification: &RpcNotification) -> Value {
        if notification.method == "thread/setupUiRequest/updated"
            && let Some(params) = &notification.params
        {
            self.tell(&params["threadId"], &params["value"]);
        }
        Value::Null
    }
}

fn destination(target: &str) -> Option<Command> {
    Some(match target {
        "settings" => Command::Settings,
        "profile" => Command::Page(Category::General),
        "providers" => Command::Page(Category::Providers),
        "localmodels" => Command::Page(Category::LocalModels),
        "usage" => Command::Page(Category::Usage),
        "contextsettings" => Command::Page(Category::Context),
        "instructions" => Command::Page(Category::Instructions),
        "automode" => Command::Page(Category::AutoMode),
        "memory" => Command::Page(Category::Memory),
        "commandrules" => Command::Page(Category::Commands),
        "browser" => Command::Page(Category::Browser),
        "dictation" => Command::Page(Category::Dictation),
        "ultracode" => Command::Page(Category::Ultracode),
        "phone" => Command::Page(Category::Phone),
        "mcp" => Command::Page(Category::Mcp),
        "agents" => Command::Page(Category::Agents),
        "skills" | "plugins" => Command::Page(Category::Extensions),
        "notifications" => Command::Page(Category::Notifications),
        "theme" => Command::Page(Category::Appearance),
        "storage" => Command::Page(Category::Storage),
        "update" => Command::Page(Category::About),
        "automations" => Command::Automations,
        "import" => Command::ImportTalks,
        "model" => Command::Model,
        "context" => Command::Context,
        _ => return None,
    })
}

fn opened(command: Option<Command>, strings: &Strings) -> Value {
    let page = match command {
        Some(Command::Page(category)) => format!("{} → {}", strings.t("Settings"), strings.t(category.label())),
        Some(Command::Settings) => strings.t("Settings").into_owned(),
        Some(Command::Automations) => strings.t("Automations").into_owned(),
        Some(Command::ImportTalks) => strings.t(FROM_OTHER_APPS).into_owned(),
        Some(Command::Model) => strings.t("Model").into_owned(),
        Some(Command::Context) => strings.t("Context usage").into_owned(),
        _ => return json!({ "opened": false }),
    };
    json!({ "opened": true, "page": page })
}

#[derive(Debug, PartialEq)]
enum Request {
    Status,
    Open { thread: String, target: String },
    Change(String),
}

impl Request {
    fn params(&self, id: &str) -> Value {
        let mut params = json!({ "id": id, "owner": format!("coy-desktop:{}", std::process::id()) });
        if let Self::Change(thread) = self {
            params["threadId"] = json!(thread);
        }
        params
    }
}

pub(crate) fn host(core: &Core, params: Value, cx: &mut App) {
    let Ok(params) = serde_json::from_value::<SetupHostRequestParams>(params) else { return };
    let request = match params.open {
        Some(page) => Request::Open { thread: page.thread_id.to_string(), target: page.target },
        None => Request::Status,
    };
    answer(core, params.id, request, cx);
}

pub(crate) fn change(core: &Core, thread: String, id: String, cx: &mut App) {
    answer(core, id, Request::Change(thread), cx);
}

/// The last window is the one most recently in front. A hidden tab is not a match.
fn showing<'a>(thread: &str, shown: impl DoubleEndedIterator<Item = Option<&'a str>> + ExactSizeIterator) -> Option<usize> {
    shown.enumerate().rev().find_map(|(at, session)| (session == Some(thread)).then_some(at))
}

fn window_for(thread: &str, cx: &App) -> Option<(AnyWindowHandle, Entity<crate::shell::Shell>)> {
    let mut windows = windows::all(cx);
    let at = showing(thread, windows.iter().map(|(_, shell)| shell.read(cx).shown_thread(cx).map(String::as_str)))?;
    Some(windows.swap_remove(at))
}

fn answer(core: &Core, id: String, request: Request, cx: &mut App) {
    // A page opens where the conversation is looked at. What the app looks like and does can change behind another page too.
    let here = match &request {
        Request::Status => true,
        Request::Open { thread, .. } => window_for(thread, cx).is_some(),
        Request::Change(thread) => windows::all(cx).iter().any(|(_, shell)| shell.read(cx).has_session(thread)),
    };
    if !here {
        drop(core.spawn(Core::decline_setup(core.client.clone(), id)));
        return;
    }
    let core = core.clone();
    cx.spawn(async move |cx| {
        let mut params = request.params(&id);
        let claim = core.spawn(Core::setup_call(core.client.clone(), "config/claimSetupRequest", params.clone())).await;
        let claim = match claim {
            None | Some(Ok(Value::Null)) => return,
            Some(Err(error)) => return log::warn!("config/claimSetupRequest: {error}"),
            Some(Ok(claim)) => claim,
        };
        params["receipt"] = match carry_out(&core, &request, &claim["args"], cx).await {
            Ok(result) => json!({ "result": result }),
            Err(error) => json!({ "error": error }),
        };
        if let Some(Err(error)) = core.spawn(Core::setup_call(core.client.clone(), "config/completeSetupRequest", params)).await {
            log::warn!("config/completeSetupRequest: {error}");
        }
    })
    .detach();
}

async fn carry_out(core: &Core, request: &Request, args: &Value, cx: &mut AsyncApp) -> Result<Value, String> {
    let action = args["action"].as_str().unwrap_or_default();
    match (request, action) {
        (Request::Open { thread, target }, "open") if args["target"] == *target => Ok(cx.update(|cx| {
            // The tab may have changed while the claim was on its way.
            let shown = destination(target).filter(|command| {
                let Some((handle, shell)) = window_for(thread, cx) else { return false };
                handle.update(cx, |_, window, cx| shell.update(cx, |shell, cx| shell.open_for_setup(*command, window, cx))).unwrap_or(false)
            });
            opened(shown, &cx.global::<I18n>().0)
        })),
        (Request::Status, "status") => match args["domain"].as_str().unwrap_or_default() {
            "appearance" => Ok(cx.update(|cx| appearance(Prefs::get(cx), cx.global::<I18n>().0.locale().tag()))),
            "desktop" => {
                let kept = retention(core, Vec::new()).await?;
                Ok(cx.update(|cx| desktop(Prefs::get(cx), kept)))
            }
            name => Err(format!("Coy has no {name}")),
        },
        (Request::Change(_), "set_appearance") => {
            let patch = fields(args, "appearance")?;
            let installed = if patch.contains_key("uiFont") || patch.contains_key("codeFont") {
                let system = cx.update(|cx| cx.text_system().clone());
                Some(cx.background_executor().spawn(async move { system.all_font_names() }).await)
            } else {
                None
            };
            cx.update(|cx| {
                let before = Prefs::get(cx);
                let (mode, fonts) = check_appearance(before, patch, installed.as_deref().unwrap_or_default())?;
                let result = saved(appearance(before, cx.global::<I18n>().0.locale().tag()), patch);
                if fonts != before.fonts {
                    fonts::change(cx, |value| *value = fonts);
                    if let Some(names) = installed {
                        cx.set_global(Families(names));
                    }
                }
                if mode != Prefs::get(cx).appearance {
                    Prefs::update(cx, |prefs| prefs.appearance = mode);
                    theme::apply(theme::mode_for(mode, cx.window_appearance()), cx);
                }
                Ok(result)
            })
        }
        (Request::Change(_), "set_desktop_settings") => {
            let patch = fields(args, "desktop")?;
            let edits = check_desktop(patch)?;
            // A local choice needs no configuration read. Only the keys in the patch enter the receipt.
            let kept = if edits.is_empty() { Kept::read(&Value::Null) } else { retention(core, edits).await? };
            Ok(cx.update(|cx| {
                let result = saved(desktop(Prefs::get(cx), kept), patch);
                Prefs::update(cx, |prefs| {
                    if let Some(on) = patch.get("keepAwake").and_then(Value::as_bool) {
                        prefs.sleep_while_working = !on;
                    }
                    if let Some(on) = patch.get("runInBackground").and_then(Value::as_bool) {
                        prefs.when_closed = Some(if on { WhenClosed::Wait } else { WhenClosed::Quit });
                    }
                });
                result
            }))
        }
        _ => Err(format!("Coy has no {action}")),
    }
}

fn fields<'a>(args: &'a Value, name: &str) -> Result<&'a Map<String, Value>, String> {
    args[name].as_object().filter(|patch| !patch.is_empty()).ok_or_else(|| format!("{name} requires at least one setting"))
}

fn appearance(prefs: &DesktopPrefs, language: &str) -> Value {
    let theme = match prefs.appearance {
        Appearance::System => "system",
        Appearance::Dark => "dark",
        Appearance::Light => "white",
    };
    let fonts = &prefs.fonts;
    json!({
        "theme": theme, "displayLanguage": language, "uiSize": fonts.size, "codeSize": fonts.code_size, "codeLigatures": fonts.ligatures,
        "uiFont": fonts.interface.as_deref().unwrap_or_default(), "codeFont": fonts.code.as_deref().unwrap_or_default(),
    })
}

fn desktop(prefs: &DesktopPrefs, kept: Kept) -> Value {
    json!({
        "keepAwake": !prefs.sleep_while_working, "runInBackground": prefs.when_closed == Some(WhenClosed::Wait),
        "sessionAutoArchiveDays": kept.archive, "sessionAutoDeleteDays": kept.delete, "sessionAutoDeleteCheckpoints": kept.copies,
    })
}

fn saved(before: Value, patch: &Map<String, Value>) -> Value {
    let previous: Map<_, _> = patch.keys().map(|key| (key.clone(), before[key].clone())).collect();
    json!({ "saved": true, "scope": "desktop-host", "previous": previous, "appliedToCurrentSession": true })
}

fn check_appearance(prefs: &DesktopPrefs, patch: &Map<String, Value>, installed: &[String]) -> Result<(Appearance, FontPrefs), String> {
    let (mut mode, mut fonts) = (prefs.appearance, prefs.fonts.clone());
    for (key, value) in patch {
        let invalid = || format!("Invalid {key}");
        let size = || value.as_u64().and_then(|n| u16::try_from(n).ok());
        let family = |own: &str| {
            let name = value.as_str().ok_or_else(invalid)?;
            if name.is_empty() || name == own {
                Ok(None)
            } else if name == fonts::SARASA || (!name.starts_with('.') && name != fonts::CODE && installed.iter().any(|n| n == name)) {
                Ok(Some(name.to_owned()))
            } else {
                Err(invalid())
            }
        };
        match key.as_str() {
            "theme" => {
                mode = match value.as_str() {
                    Some("system") => Appearance::System,
                    Some("dark") => Appearance::Dark,
                    Some("white") => Appearance::Light,
                    _ => return Err(invalid()),
                }
            }
            "uiSize" => fonts.size = size().filter(|n| fonts::SIZES.contains(n) && n.is_multiple_of(fonts::SIZE_STEP)).ok_or_else(invalid)?,
            "codeSize" => fonts.code_size = size().filter(|n| fonts::CODE_SIZES.contains(n)).ok_or_else(invalid)?,
            "codeLigatures" => fonts.ligatures = value.as_bool().ok_or_else(invalid)?,
            "uiFont" => fonts.interface = family(fonts::INTERFACE)?,
            "codeFont" => fonts.code = family(fonts::CODE)?,
            _ => return Err(format!("Coy has no {key}")),
        }
    }
    Ok((mode, fonts))
}

const RETENTION: [(&str, &str); 3] = [
    ("sessionAutoArchiveDays", keys::DESKTOP_SESSION_AUTO_ARCHIVE_DAYS),
    ("sessionAutoDeleteDays", keys::DESKTOP_SESSION_AUTO_DELETE_DAYS),
    ("sessionAutoDeleteCheckpoints", keys::DESKTOP_SESSION_AUTO_DELETE_CHECKPOINTS),
];

type Edit = (&'static str, Value);

fn check_desktop(patch: &Map<String, Value>) -> Result<Vec<Edit>, String> {
    let mut edits = Vec::new();
    for (key, value) in patch {
        let valid = match key.as_str() {
            "keepAwake" | "runInBackground" | "sessionAutoDeleteCheckpoints" => value.is_boolean(),
            "sessionAutoArchiveDays" => value.as_i64().is_some_and(|n| ARCHIVE_AFTER.contains(&n)),
            "sessionAutoDeleteDays" => value.as_i64().is_some_and(|n| DELETE_AFTER.contains(&n)),
            _ => return Err(format!("Coy has no {key}")),
        };
        if !valid {
            return Err(format!("Invalid {key}"));
        }
        if let Some((_, path)) = RETENTION.iter().find(|(name, _)| key == name) {
            edits.push((*path, value.clone()));
        }
    }
    Ok(edits)
}

async fn retention(core: &Core, edits: Vec<Edit>) -> Result<Kept, String> {
    core.spawn(keep_sessions(core.client.clone(), edits)).await.ok_or("The link closed")?.map_err(|error| error.to_string())
}

/// Read the actual keys as General does. Several edits go to the same config writer as one transaction.
async fn keep_sessions(client: Arc<Client>, edits: Vec<Edit>) -> Result<Kept, ClientError> {
    let paths = RETENTION.map(|(_, path)| path);
    let answer = Core::setup_call(client.clone(), "config/read", json!({ "keys": paths })).await?;
    let kept = Kept::read(&answer["config"]);
    match edits.as_slice() {
        [] => {}
        [(path, value)] => Core::write_config(client, path, value.clone()).await?,
        _ => {
            let edits: Vec<_> = edits.iter().map(|(path, value)| json!({ "path": path, "value": value })).collect();
            Core::setup_call(client, "config/batchWrite", json!({ "edits": edits })).await?;
        }
    }
    Ok(kept)
}

/// The two lists keep their own selection. Refill them in every window that already has an Appearance page.
struct Families(Vec<String>);
impl Global for Families {}

pub(crate) fn follow_fonts(cx: &App) -> Subscription {
    cx.observe_new::<FontsPanel>(|_, window, cx| {
        let Some(window) = window else { return };
        cx.observe_global_in::<Families>(window, |panel, window, cx| {
            let names = cx.global::<Families>().0.clone();
            let own = ["Pretendard", "JetBrains Mono + Sarasa Mono K"].map(|fonts| SharedString::from(format!("{} ({fonts})", t(cx, "Default"))));
            panel.fill(&names, own, window, cx);
        })
        .detach();
    })
}

#[cfg(test)]
mod tests {
    use coy_i18n::{Locale, Strings};
    use mixdog_app_server_client::ThreadReducer;
    use serde_json::{Value, json};

    use super::{Changes, Request, appearance, check_appearance, check_desktop, desktop, destination, opened, saved, showing};
    use crate::commands::Command;
    use crate::connection::{
        Core, LinkEvent,
        tests::{answered, connected, sent},
    };
    use crate::fonts;
    use crate::import_gate::{Appearance, DesktopPrefs};
    use crate::settings::Category;
    use crate::standby::WhenClosed;
    use coy_presentation::settings::retention::Kept;

    #[test]
    fn the_last_window_showing_the_thread_answers_even_if_another_is_in_front() {
        let windows = [Some("a"), None, Some("b"), Some("a"), Some("c")];
        assert_eq!(showing("a", windows.into_iter()), Some(3));
        assert_eq!(showing("b", windows.into_iter()), Some(2));
        assert_eq!(showing("hidden", windows.into_iter()), None);
    }

    #[test]
    fn the_page_is_named_by_the_catalog_only_when_it_opened() {
        let strings = Strings::new(Locale::Ko);
        assert_eq!(destination("settings"), Some(Command::Settings));
        assert_eq!(destination("profile"), Some(Command::Page(Category::General)));
        assert_eq!(destination("localmodels"), Some(Command::Page(Category::LocalModels)));
        assert_eq!(destination("skills"), destination("plugins"));
        assert_eq!(destination("import"), Some(Command::ImportTalks));
        assert_eq!(destination("contextsettings"), Some(Command::Page(Category::Context)));
        assert_eq!(destination("browser"), Some(Command::Page(Category::Browser)));
        assert_eq!(destination("commandrules"), Some(Command::Page(Category::Commands)));
        assert_eq!(opened(destination("dictation"), &strings)["page"], "설정 → 받아쓰기");
        assert_eq!(destination("model"), Some(Command::Model));
        assert_eq!(destination("context"), Some(Command::Context));
        assert_eq!(opened(destination("missing"), &strings), json!({ "opened": false }));
        let name = format!("{} → {}", strings.t("Settings"), strings.t("Providers"));
        assert_eq!(opened(destination("providers"), &strings), json!({ "opened": true, "page": name }));
    }

    #[test]
    fn the_snapshot_and_the_next_change_reach_the_link_but_clearing_the_section_does_not() {
        let (send, mut receive) = tokio::sync::mpsc::unbounded_channel();
        let changes = Changes(send);
        let state = changes.initial(&json!({ "thread": { "id": "s" }, "state": { "setupUiRequest": { "id": "first" } } }));
        for value in [Value::Null, json!({ "id": "second" })] {
            let note = json!({ "method": "thread/setupUiRequest/updated", "params": { "threadId": "s", "value": value } });
            changes.apply(&state, &serde_json::from_value(note).unwrap());
        }
        for expected in ["first", "second"] {
            let LinkEvent::SetupChange { thread, id } = receive.try_recv().unwrap() else { panic!("not a change") };
            assert_eq!((thread.as_str(), id.as_str()), ("s", expected));
        }
        assert!(receive.try_recv().is_err());
    }

    #[test]
    fn invalid_fonts_sizes_or_language_refuse_the_whole_patch() {
        let prefs = DesktopPrefs::default();
        for bad in [
            json!({"uiSize": 80}),
            json!({"uiSize": 101}),
            json!({"uiSize": 155}),
            json!({"codeSize": 21}),
            json!({"codeSize": 9}),
            json!({"theme": "light"}),
            json!({"codeLigatures": 1}),
            json!({"codeFont": "missing"}),
            json!({"uiFont": false}),
        ] {
            assert!(check_appearance(&prefs, bad.as_object().unwrap(), &[]).is_err(), "{bad}");
        }
        let patch = json!({"theme": "white", "displayLanguage": "ko"});
        assert_eq!(check_appearance(&prefs, patch.as_object().unwrap(), &[]).unwrap_err(), "Coy has no displayLanguage");
        let valid = json!({"theme": "white", "uiSize": 150, "codeSize": 10, "uiFont": "Installed", "codeFont": fonts::SARASA, "codeLigatures": false});
        let (appearance_mode, chosen) = check_appearance(&prefs, valid.as_object().unwrap(), &["Installed".into()]).unwrap();
        assert_eq!(appearance_mode, Appearance::Light);
        let mut after = appearance(&DesktopPrefs { appearance: appearance_mode, fonts: chosen, ..prefs }, "ko");
        assert_eq!(after.as_object_mut().unwrap().shift_remove("displayLanguage"), Some(json!("ko")));
        assert_eq!(after, valid);
    }

    #[test]
    fn only_the_days_in_general_are_accepted_and_only_named_values_are_returned() {
        for bad in [
            json!({"keepAwake": 0}),
            json!({"sessionAutoArchiveDays": 2}),
            json!({"sessionAutoDeleteDays": 1, "runInBackground": true}),
            json!({"sessionAutoDeleteCheckpoints": "true"}),
            json!({"runInBackground": null}),
        ] {
            assert!(check_desktop(bad.as_object().unwrap()).is_err(), "{bad}");
        }
        let kept = Kept::read(&json!({}));
        let prefs = DesktopPrefs::default();
        let before = desktop(&prefs, kept);
        assert_eq!(before["runInBackground"], false);
        assert_eq!(desktop(&DesktopPrefs { when_closed: Some(WhenClosed::Wait), ..prefs }, kept)["runInBackground"], true);
        let patch = json!({"keepAwake": false, "sessionAutoArchiveDays": 1, "sessionAutoDeleteDays": 7});
        let patch = patch.as_object().unwrap();
        assert_eq!(check_desktop(patch).unwrap().len(), 2);
        assert_eq!(
            saved(before, patch),
            json!({ "saved": true, "scope": "desktop-host", "appliedToCurrentSession": true,
            "previous": { "keepAwake": true, "sessionAutoArchiveDays": 0, "sessionAutoDeleteDays": 0 } })
        );
    }

    #[tokio::test]
    async fn retention_reads_before_writing_and_saves_several_changes_together() {
        let (client, conn, _) = connected().await;
        let paths = super::RETENTION.map(|(_, path)| path);
        let before = json!({ "config": { "desktop.sessionAutoArchiveDays": 14, "desktop.sessionAutoDeleteDays": 30 } });
        let patch = json!({ "keepAwake": true, "sessionAutoDeleteDays": 7, "sessionAutoDeleteCheckpoints": false });
        let edits = check_desktop(patch.as_object().unwrap()).unwrap();
        let change = tokio::spawn(super::keep_sessions(client.clone(), edits));
        let (read, params) = answered(&conn, before.clone()).await;
        assert_eq!(read, "config/read");
        assert_eq!(params["keys"], json!(paths));
        let (write, params) = answered(&conn, json!({})).await;
        assert_eq!(write, "config/batchWrite");
        assert!(params["opId"].is_string());
        let edits = params["edits"].as_array().unwrap();
        assert_eq!(edits.len(), 2);
        assert!(edits.contains(&json!({"path": paths[1], "value": 7})));
        assert!(edits.contains(&json!({"path": paths[2], "value": false})));
        assert_eq!(change.await.unwrap().unwrap(), Kept { archive: Some(14), delete: Some(30), copies: true });

        let change = tokio::spawn(super::keep_sessions(client, vec![(paths[0], json!(0))]));
        assert_eq!(answered(&conn, before).await.0, "config/read");
        let (write, params) = answered(&conn, json!({})).await;
        assert_eq!(write, "config/value/write");
        assert_eq!(params["path"], paths[0]);
        assert_eq!(params["value"], 0);
        change.await.unwrap().unwrap();
    }

    #[tokio::test]
    async fn only_a_change_names_the_thread_and_each_call_gets_its_own_operation() {
        let (client, conn, hello) = connected().await;
        assert_eq!(hello["capabilities"]["openPages"], true);
        assert!(Request::Status.params("r").get("threadId").is_none());
        let request = Request::Open { thread: "s".into(), target: "model".into() };
        assert!(request.params("r").get("threadId").is_none());
        let mut params = Request::Change("s".into()).params("r");
        let claim = tokio::spawn(Core::setup_call(client.clone(), "config/claimSetupRequest", params.clone()));
        let (method, first) = answered(&conn, json!({ "args": { "action": "set_appearance" } })).await;
        assert_eq!(method, "config/claimSetupRequest");
        assert_eq!(first["threadId"], "s");
        assert_eq!(claim.await.unwrap().unwrap()["args"]["action"], "set_appearance");
        params["receipt"] = json!({"result": {"saved": true}});
        let done = tokio::spawn(Core::setup_call(client.clone(), "config/completeSetupRequest", params));
        let (method, second) = answered(&conn, json!(true)).await;
        assert_eq!(method, "config/completeSetupRequest");
        assert_eq!(first["owner"], second["owner"]);
        assert_ne!(first["opId"], second["opId"]);
        assert_eq!(done.await.unwrap().unwrap(), true);
        Core::decline_setup(client, "other".into()).await;
        let decline = sent(&conn).await;
        assert_eq!(decline["method"], "setup/declined");
        assert_eq!(decline["params"], json!({ "id": "other" }));
    }
}
