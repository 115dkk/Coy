//! The Gecko engine on this computer: whether it is there, how far its download is, and what the person has done with it. All tabs and the settings
//! show the same one, so it is held once for the whole program. The core has it and tells of each change (docs/adr/0040).

use gpui_kit::{App, AppContext, Context, Entity, Global, SharedString};
use mixdog_app_protocol::v1::CapabilityState;
use mixdog_app_protocol::v2::browser_surface::{GeckoState, GeckoStatus};
use mixdog_app_server_client::{CallOptions, ClientError, ProtocolClient, ProtocolClientExt, RpcNotification};
use serde_json::json;

use super::{engines, link};
use crate::account::error_text;
use crate::connection::Core;

/// The core's message that it stands otherwise.
pub const UPDATED: &str = "browser/gecko/updated";

const READ: &str = "browser/gecko/read";
const INSTALL: &str = "browser/gecko/install";
const CANCEL: &str = "browser/gecko/cancel";
const REMOVE: &str = "browser/gecko/remove";

/// How it stands.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Stands {
    /// This computer cannot have it, or there is no core to ask. Then nothing of it is shown.
    #[default]
    Never,
    /// The core has not said yet.
    Unknown,
    /// It can be downloaded: so many bytes.
    Absent(u64),
    Comes {
        received: u64,
        size: u64,
    },
    /// All of it is here and is being unpacked.
    Unpacks,
    Ready(SharedString),
    /// The person has it removed.
    Goes(SharedString),
    /// It did not come, for this reason in the words of the core.
    Failed(SharedString),
}

impl Stands {
    /// `trouble`: why the core did not do what it was asked for.
    fn of(offered: bool, status: Option<&GeckoStatus>, goes: bool, trouble: Option<&SharedString>) -> Stands {
        let Some(status) = status.filter(|_| offered) else { return if offered { Stands::Unknown } else { Stands::Never } };
        let (size, version) = (u64::from(status.bytes), || SharedString::from(status.version.clone()));
        match status.state {
            GeckoState::Unsupported => Stands::Never,
            GeckoState::Ready if goes => Stands::Goes(version()),
            GeckoState::Ready => Stands::Ready(version()),
            GeckoState::Downloading => Stands::Comes { received: status.received.map_or(0, u64::from).min(size), size },
            GeckoState::Unpacking => Stands::Unpacks,
            GeckoState::Failed => Stands::Failed(status.error.clone().unwrap_or_default().into()),
            GeckoState::Absent => trouble.cloned().map_or(Stands::Absent(size), Stands::Failed),
        }
    }

    pub fn is_ready(&self) -> bool {
        matches!(self, Stands::Ready(_))
    }

    /// Whether it is worth asking the core for a page of it.
    pub fn may_be_ready(&self) -> bool {
        matches!(self, Stands::Ready(_) | Stands::Unknown)
    }

    pub fn for_a_site(&self) -> engines::Gecko {
        match self {
            Stands::Never => engines::Gecko::Never,
            Stands::Ready(_) => engines::Gecko::There,
            _ => engines::Gecko::NotYet,
        }
    }
}

#[derive(Default)]
pub struct Gecko {
    core: Option<Core>,
    offered: bool,
    status: Option<GeckoStatus>,
    /// How often the core has told of it. An answer to a question from before that may be older.
    told: u64,
    /// It is being removed.
    goes: bool,
    trouble: Option<SharedString>,
}

#[derive(Default)]
struct Shared(Option<Entity<Gecko>>);

impl Global for Shared {}

impl Gecko {
    /// The one that the whole program has.
    pub fn shared(cx: &mut App) -> Entity<Gecko> {
        if let Some(gecko) = &cx.default_global::<Shared>().0 {
            return gecko.clone();
        }
        let gecko = cx.new(|_| Gecko::default());
        cx.default_global::<Shared>().0 = Some(gecko.clone());
        gecko
    }

    /// How it stands now, for whoever only looks.
    pub fn stands(cx: &App) -> Stands {
        cx.try_global::<Shared>().and_then(|shared| shared.0.as_ref()).map(|gecko| gecko.read(cx).now()).unwrap_or_default()
    }

    fn now(&self) -> Stands {
        Stands::of(self.offered, self.status.as_ref(), self.goes, self.trouble.as_ref())
    }

    /// The version that this Coy has or would download, where it can be had.
    pub fn version(&self) -> Option<String> {
        self.status.as_ref().filter(|_| self.now() != Stands::Never).map(|status| status.version.clone())
    }

    /// Why it was not removed.
    pub fn trouble(&self) -> Option<SharedString> {
        self.trouble.clone().filter(|_| self.now().is_ready())
    }

    pub fn set_core(&mut self, core: Option<Core>, cx: &mut Context<Self>) {
        let offered = core.as_ref().is_some_and(|core| link::is_offered(core) && has_gecko(core));
        *self = Gecko { offered, core, ..Gecko::default() };
        self.read_again(cx);
        cx.notify();
    }

    /// The core has told of it by itself.
    pub fn is_told(&mut self, notification: &RpcNotification, cx: &mut Context<Self>) {
        let Some(status) = notification.params.clone().and_then(|params| serde_json::from_value(params).ok()) else { return };
        self.told += 1;
        self.takes(status, cx);
    }

    fn takes(&mut self, status: GeckoStatus, cx: &mut Context<Self>) {
        if self.status.as_ref() != Some(&status) {
            self.status = Some(status);
            cx.notify();
        }
    }

    pub fn read_again(&mut self, cx: &mut Context<Self>) {
        self.ask(READ, cx);
    }

    /// Downloads it. Whoever else has asked for it gets the same one.
    pub fn install(&mut self, cx: &mut Context<Self>) {
        self.ask(INSTALL, cx);
    }

    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        self.ask(CANCEL, cx);
    }

    /// Removes the program. What its pages have stored stays, as it does with an update.
    pub fn remove(&mut self, cx: &mut Context<Self>) {
        self.goes = true;
        self.ask(REMOVE, cx);
    }

    fn ask(&mut self, method: &'static str, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone().filter(|_| self.offered) else { return };
        let (client, told) = (core.client.clone(), self.told);
        let asked = core.spawn(async move { client.call_typed::<_, GeckoStatus>(method, &json!({}), CallOptions::default()).await });
        if method != READ {
            self.trouble = None;
            cx.notify();
        }
        cx.spawn(async move |this, cx| {
            let answer = asked.await;
            let _ = this.update(cx, |gecko, cx| {
                // Another core has taken the place of the one that was asked.
                if gecko.core.as_ref().is_none_or(|now| !std::sync::Arc::ptr_eq(&now.client, &core.client)) {
                    return;
                }
                if method == REMOVE {
                    gecko.goes = false;
                    cx.notify();
                }
                match answer {
                    Some(Ok(status)) if gecko.told == told => gecko.takes(status, cx),
                    Some(Err(error)) => gecko.is_refused(method, &error, cx),
                    _ => {}
                }
            });
        })
        .detach();
    }

    fn is_refused(&mut self, method: &str, error: &ClientError, cx: &mut Context<Self>) {
        log::warn!("{method}: {error}");
        if method != READ {
            self.trouble = Some(error_text(error).into());
            cx.notify();
        }
    }
}

fn has_gecko(core: &Core) -> bool {
    core.client.server().capabilities.browser_gecko == CapabilityState::Available
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

    use serde_json::Value;

    use super::*;

    fn status(told: Value) -> GeckoStatus {
        serde_json::from_value(told).unwrap()
    }

    #[test]
    fn what_the_core_tells_is_what_is_shown() {
        let of = |told: Value| Stands::of(true, Some(&status(told)), false, None);
        let told = |state: &str| json!({ "state": state, "version": "153.9.0esr", "bytes": 85_495_448 });
        assert_eq!(of(told("absent")), Stands::Absent(85_495_448));
        assert_eq!(of(told("downloading")), Stands::Comes { received: 0, size: 85_495_448 });
        let mut half = told("downloading");
        half["received"] = json!(31_000_000);
        assert_eq!(of(half), Stands::Comes { received: 31_000_000, size: 85_495_448 });
        assert_eq!(of(told("unpacking")), Stands::Unpacks);
        assert_eq!(of(told("ready")), Stands::Ready("153.9.0esr".into()));
        let mut broken = told("failed");
        broken["error"] = json!("The Gecko download timed out.");
        assert_eq!(of(broken), Stands::Failed("The Gecko download timed out.".into()));
        assert_eq!(of(told("unsupported")), Stands::Never);
    }

    #[test]
    fn where_it_cannot_be_had_there_is_nothing_of_it() {
        let ready = status(json!({ "state": "ready", "version": "153.9.0esr", "bytes": 1 }));
        assert_eq!(Stands::of(false, Some(&ready), false, None), Stands::Never);
        assert_eq!(Stands::of(false, None, false, None).for_a_site(), engines::Gecko::Never);
        assert_eq!(Stands::of(true, None, false, None), Stands::Unknown);
    }

    #[test]
    fn a_page_is_asked_for_where_it_may_be_there_and_a_site_goes_by_what_is_certain() {
        let ready = status(json!({ "state": "ready", "version": "153.9.0esr", "bytes": 1 }));
        for (stands, may_be, certain) in [
            (Stands::of(true, Some(&ready), false, None), true, engines::Gecko::There),
            // While it is removed its pages end, and nobody is to say that they have crashed.
            (Stands::of(true, Some(&ready), true, None), false, engines::Gecko::NotYet),
            (Stands::Unknown, true, engines::Gecko::NotYet),
            (Stands::Absent(1), false, engines::Gecko::NotYet),
            (Stands::Comes { received: 1, size: 2 }, false, engines::Gecko::NotYet),
            (Stands::Unpacks, false, engines::Gecko::NotYet),
            (Stands::Failed("".into()), false, engines::Gecko::NotYet),
        ] {
            assert_eq!((stands.may_be_ready(), stands.for_a_site()), (may_be, certain), "{stands:?}");
        }
    }

    #[test]
    fn what_the_core_refused_is_said_where_it_was_asked_for() {
        let of = |state: &str| {
            let status = status(json!({ "state": state, "version": "153.9.0esr", "bytes": 7 }));
            Stands::of(true, Some(&status), false, Some(&"the disk is full".into()))
        };
        assert_eq!(of("absent"), Stands::Failed("the disk is full".into()));
        assert_eq!(of("ready"), Stands::Ready("153.9.0esr".into()), "it was not removed, and is there");
    }
}
