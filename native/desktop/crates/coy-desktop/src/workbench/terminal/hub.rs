//! What all terminals share: a connection to the core that is theirs alone, and what the core says about them.
//!
//! **Why a connection of their own.** On the program's connection every message is handed to each shell, which draws itself anew for it, and to
//! whoever follows a folder. A program that prints would redraw the whole window hundreds of times a second, and a flood of output would
//! push out the messages that others wait for: the client keeps the last 1024. Here it does neither, a gap in a terminal's output cannot
//! close the connection that the conversation stands on, and Ctrl+C does not wait behind a picture that a prompt sends.

use std::collections::HashMap;
use std::sync::Arc;

use coy_presentation::NullReducer;
use gpui_kit::*;
use mixdog_app_server_client::{CallOptions, ClientError, ConnectOptions, ProtocolClient, StoreChange, Target, connect, engine::Client, ws::WsConnector};
use mixdog_protocol::SectionName;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::{OnceCell, broadcast::error::RecvError};

use super::super::fs::{Answer, Trouble};
use crate::connection::{Core, client_info};

/// The connection of the terminals. It is made when the first of them needs it, and ends with the one of the program.
#[derive(Clone)]
pub struct Hub(Arc<Inner>);

struct Inner {
    core: Core,
    client: OnceCell<Arc<Client>>,
}

impl Hub {
    fn new(core: Core) -> Hub {
        Hub(Arc::new(Inner { core, client: OnceCell::new() }))
    }

    /// Runs on the threads of the connection. It goes on by itself.
    pub fn spawn(&self, work: impl Future<Output = ()> + Send + 'static) {
        drop(self.0.core.spawn(work));
    }

    pub async fn client(&self) -> Result<Arc<Client>, ClientError> {
        let made = self.0.client.get_or_try_init(|| async {
            let mut options = ConnectOptions::new(Target { id: "local".to_owned() }, Arc::new(WsConnector::local()), client_info());
            // Without any capability it is asked no question and shows no notification.
            options.thread_reducer = Some(Arc::new(NullReducer));
            connect(options).await.map(Arc::new)
        });
        made.await.cloned()
    }
}

/// What a program in a terminal does, as far as its shell tells (`mixdog-spawn`, `markers.rs`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Activity {
    /// The shell waits for a command.
    Idle,
    Running,
    /// A command has ended since anybody looked.
    Finished,
}

/// A terminal that the core has.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
#[derive(Default)]
pub struct Tab {
    pub id: String,
    pub shell: String,
    pub running: bool,
    pub cwd: Option<String>,
    /// How the last command ended, until the next one begins. Not every shell tells.
    pub last_exit_code: Option<i64>,
    /// Another device that shows it decides on its size.
    pub size_owner: Option<Owner>,
}

impl Tab {
    /// The code of the last command when it failed. What a person has ended with Ctrl+C did not.
    pub fn failure(&self) -> Option<i64> {
        // What Windows says of Ctrl+C has two readings, with a sign and without.
        const STOPPED: [i64; 3] = [130, 0xc000_013a, 0xc000_013a - (1 << 32)];
        self.last_exit_code.filter(|code| *code != 0 && !STOPPED.contains(code))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Owner {
    pub cols: usize,
    pub rows: usize,
}

/// A shell that the core can start.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Profile {
    pub id: String,
    pub label: String,
    pub path: String,
    pub default: bool,
}

/// What the core says of its terminals. Observe it.
pub struct Board {
    core: Option<Core>,
    hub: Option<Hub>,
    activity: HashMap<String, Activity>,
    tabs: Vec<Tab>,
    /// They stay the same while the core runs.
    profiles: Option<Arc<[Profile]>>,
    _hear: Option<Task<()>>,
}

struct Known(Entity<Board>);

impl Global for Known {}

/// The one board of the app.
pub fn board(cx: &mut App) -> Entity<Board> {
    if let Some(known) = cx.try_global::<Known>() {
        return known.0.clone();
    }
    let board = cx.new(|_| Board { core: None, hub: None, activity: HashMap::new(), tabs: Vec::new(), profiles: None, _hear: None });
    cx.set_global(Known(board.clone()));
    board
}

impl Board {
    /// The connection to the core, each time that a document or a menu knows of one.
    pub fn set_core(&mut self, core: Option<Core>, cx: &mut Context<Self>) {
        let same = match (&self.core, &core) {
            (Some(one), Some(other)) => Arc::ptr_eq(&one.client, &other.client),
            (None, None) => true,
            _ => false,
        };
        if same {
            return;
        }
        (self.hub, self.profiles, self._hear) = (core.clone().map(Hub::new), None, None);
        self.core = core;
        if let Some(core) = self.core.clone() {
            self._hear = Some(Self::hear(core, cx));
        }
        self.read(cx);
    }

    pub fn core(&self) -> Option<&Core> {
        self.core.as_ref()
    }

    pub fn hub(&self) -> Option<&Hub> {
        self.hub.as_ref()
    }

    /// `None` for a shell that does not tell.
    pub fn activity(&self, id: &str) -> Option<Activity> {
        self.activity.get(id).copied()
    }

    pub fn tab(&self, id: &str) -> Option<&Tab> {
        self.tabs.iter().find(|tab| tab.id == id)
    }

    pub fn tabs(&self) -> &[Tab] {
        &self.tabs
    }

    pub fn profiles(&self) -> Option<Arc<[Profile]>> {
        self.profiles.clone()
    }

    /// Asks the core which shells there are, once.
    pub fn read_profiles(&self, cx: &mut Context<Self>) -> Task<Answer<Arc<[Profile]>>> {
        if let Some(known) = self.profiles.clone() {
            return Task::ready(Ok(known));
        }
        let Some(core) = self.core.clone() else { return Task::ready(Err(Trouble::Unreachable)) };
        let client = core.client.clone();
        let asking = core.spawn(async move { client.call_raw("terminal/profiles", json!({}), CallOptions::default()).await });
        cx.spawn(async move |this, cx| {
            let answer = asking.await.unwrap_or(Err(ClientError::ClientClosed)).map_err(|error| Trouble::of(&error))?;
            let profiles: Arc<[Profile]> = told_apart(serde_json::from_value(answer).unwrap_or_default()).into();
            let _ = this.update(cx, |this, _| {
                if this.core.as_ref().is_some_and(|now| Arc::ptr_eq(&now.client, &core.client)) {
                    this.profiles = Some(profiles.clone());
                }
            });
            Ok(profiles)
        })
    }

    fn hear(core: Core, cx: &mut Context<Self>) -> Task<()> {
        let mut changes = core.client.store().subscribe();
        cx.spawn(async move |this, cx| {
            loop {
                match changes.recv().await {
                    Ok(StoreChange::Section { section: SectionName::TerminalActivity | SectionName::TerminalTabs, .. }) | Err(RecvError::Lagged(_)) => {}
                    Ok(_) => continue,
                    Err(RecvError::Closed) => return,
                }
                if this.update(cx, |this, cx| this.read(cx)).is_err() {
                    return;
                }
            }
        })
    }

    fn read(&mut self, cx: &mut Context<Self>) {
        fn of<T: Default + serde::de::DeserializeOwned>(core: Option<&Core>, section: SectionName) -> T {
            core.and_then(|core| core.section(section, None)).and_then(|value: Value| serde_json::from_value(value).ok()).unwrap_or_default()
        }
        let core = self.core.as_ref();
        let (activity, tabs) = (of(core, SectionName::TerminalActivity), of(core, SectionName::TerminalTabs));
        if self.activity != activity || self.tabs != tabs {
            (self.activity, self.tabs) = (activity, tabs);
            cx.notify();
        }
    }
}

/// The shells for a menu: each of them once, though Linux has most in `/bin` and in `/usr/bin`, which are one folder there, and with where
/// it lies when two have one name.
fn told_apart(found: Vec<Profile>) -> Vec<Profile> {
    let place = |profile: &Profile| profile.path.strip_prefix("/usr/bin/").or(profile.path.strip_prefix("/bin/")).map_or(profile.path.clone(), str::to_owned);
    let mut kept: Vec<Profile> = Vec::new();
    for profile in found {
        if !kept.iter().any(|known| known.label == profile.label && place(known) == place(&profile)) {
            kept.push(profile);
        }
    }
    let twice: Vec<bool> = kept.iter().map(|one| kept.iter().filter(|other| other.label == one.label).count() > 1).collect();
    for (profile, _) in kept.iter_mut().zip(twice).filter(|(_, twice)| *twice) {
        profile.label = format!("{} ({})", profile.label, profile.path);
    }
    kept
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

    use super::*;

    #[test]
    fn a_shell_stands_in_the_menu_once() {
        let shell = |id: &str, label: &str, path: &str| Profile { id: id.into(), label: label.into(), path: path.into(), default: false };
        let found = vec![shell("a", "bash", "/bin/bash"), shell("b", "bash", "/usr/bin/bash"), shell("c", "sh", "/bin/sh"), shell("d", "sh", "/opt/sh")];
        let names: Vec<_> = told_apart(found).into_iter().map(|profile| (profile.id, profile.label)).collect();
        let name = |id: &str, label: &str| (id.to_owned(), label.to_owned());
        assert_eq!(names, [name("a", "bash"), name("c", "sh (/bin/sh)"), name("d", "sh (/opt/sh)")]);
    }

    #[test]
    fn what_the_core_says_of_terminals_is_read() {
        let tabs: Vec<Tab> = serde_json::from_value(json!([
            { "id": "term_a", "shell": "bash", "running": true, "cwd": "/w", "terminal": { "core": "x", "incarnation": 1 }, "sizeOwner": null },
            { "id": "term_b", "tab": false, "running": false, "sizeOwner": { "cols": 40, "rows": 20, "owner": "3" } },
        ]))
        .unwrap();
        assert_eq!((tabs[0].cwd.as_deref(), tabs[0].size_owner), (Some("/w"), None));
        let failure = |code: Value| serde_json::from_value::<Tab>(json!({ "id": "a", "lastExitCode": code })).unwrap().failure();
        assert_eq!([json!(2), json!(-1), json!(0), json!(null)].map(failure), [Some(2), Some(-1), None, None]);
        assert_eq!([json!(130), json!(3221225786_u32), json!(-1073741510)].map(failure), [None; 3], "somebody has stopped it");
        assert_eq!(tabs[0].failure(), None);
        assert_eq!(tabs[1].size_owner, Some(Owner { cols: 40, rows: 20 }));
        let activity: HashMap<String, Activity> = serde_json::from_value(json!({ "term_a": "running", "term_b": "finished" })).unwrap();
        assert_eq!(activity["term_b"], Activity::Finished);
    }
}
