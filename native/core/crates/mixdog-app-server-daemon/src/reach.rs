//! The phone listener belongs to serving, not to an in-process core. Methods exist in both,
//! but only local connections can change settings. A paired phone can ask for addresses.

use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock, Weak};

use async_trait::async_trait;
use mixdog_app_protocol::v2::reach::*;
use mixdog_app_server::{AppServer, Outgoing};
use mixdog_app_server_transport::AcceptedConnection;
use mixdog_core_api::ids::{ConnectionId, Method};
use mixdog_core_api::service::Admit;
use mixdog_core_api::{Caller, CoreError, CoreRequest, DomainService, Reply};
use mixdog_core_base::support::{OpScopes, coded, decode, wrong_method};
use mixdog_parcel_book::{Book, Line};
use mixdog_reach::{FilesStream, Gateway, GatewayIn, Look, ReachError, ScreenProgram, Settings};
use mixdog_remote::registry::DeviceRegistry;
use mixdog_rt::{DurabilityIo, TaskClass};
use mixdog_secrets::SecretStore;
use serde_json::{Value, json};

use crate::compose::ComposedCore;
use crate::lifecycle::Lifecycle;
use crate::server::Running;
use crate::serving::ServingError;

// The server holds the composed core. Only Serving holds the gateway strongly.
pub(crate) type Slot = Arc<OnceLock<Weak<Gateway>>>;
pub(crate) struct Reach {
    pub gateway: Slot,
    files: OnceLock<Arc<Book>>,
    guard: Arc<dyn mixdog_remote::web_page::PageGuard>,
    data: PathBuf,
    io: DurabilityIo,
    secrets: Arc<dyn SecretStore>,
    #[cfg(test)]
    pub screen: OnceLock<Arc<dyn mixdog_reach::PairingScreen>>,
}

impl Reach {
    pub fn new(data: PathBuf, io: DurabilityIo, secrets: Arc<dyn SecretStore>, guard: Arc<dyn mixdog_remote::web_page::PageGuard>) -> Self {
        Self {
            data,
            io,
            secrets,
            guard,
            gateway: Arc::default(),
            files: OnceLock::new(),
            #[cfg(test)]
            screen: OnceLock::new(),
        }
    }
    pub fn get(&self) -> Option<Arc<Gateway>> {
        self.gateway.get()?.upgrade()
    }
    /// The book of the files that pass between this computer and its phones. A core that serves nobody has none.
    pub fn files(&self) -> Option<Arc<Book>> {
        self.files.get().cloned()
    }
}

struct Host {
    events: Arc<crate::domain_seams::remote::SectionEvents>,
    cleanup: Arc<mixdog_rt::Gate>,
    registry: Arc<DeviceRegistry>,
    server: AppServer,
    outgoing: Arc<Outgoing>,
    lifecycle: Arc<Lifecycle>,
    reach: Arc<Reach>,
}

#[async_trait]
impl mixdog_reach::Core for Host {
    fn attach_peer(&self, generation: u64, peer_id: &str, credential: &str, name: &str) {
        self.registry.attach_peer_in(generation, peer_id, credential, name, mixdog_core_domains::notify::presence::APP_BROWSER);
    }
    fn connect_peer(&self, connection: ConnectionId, peer_id: &str, generation: u64) {
        self.registry.connect_relay_in(connection.0, peer_id, generation);
    }
    fn detach_peer(&self, generation: u64, peer_id: &str) {
        self.registry.detach_peer_in(generation, peer_id);
    }
    fn association_ended(&self, id: &str, connections: Vec<ConnectionId>) {
        let (id, events, cleanup, files) = (id.to_owned(), self.events.clone(), self.cleanup.clone(), self.reach.files());
        mixdog_rt::spawn("reach.unpair", TaskClass::Work, async move {
            if let Some(files) = files {
                files.phone_removed(&id).await;
            }
            // Two removals must not overwrite each other's notification changes.
            let Ok(_guard) = cleanup.enter(&mixdog_rt::CancellationToken::new()).await else { return };
            events.association_ended(&id, connections).await;
        });
    }
    fn serve(&self, accepted: AcceptedConnection) {
        crate::server::spawn_gateway_drive(self.server.clone(), accepted);
    }
    fn serve_page(&self, _: &str, stream: mixdog_reach::PageStream) {
        mixdog_rt::spawn("reach.page", TaskClass::Work, crate::phone_page::serve(stream, self.reach.guard.clone()));
    }
    fn serve_files(&self, association: &str, stream: FilesStream) {
        if let Some(files) = self.reach.files() {
            let line = Line { end: stream.end(), talked: stream.talked() };
            files.serve(association, stream, line);
        }
    }
    fn interfaces(&self) -> Vec<(IpAddr, u8)> {
        mixdog_core_domains::domains::desktop_residual_b::interface_networks()
            .into_iter()
            .filter_map(|(_, address, _, prefix)| Some((address.parse().ok()?, prefix)))
            .collect()
    }
    fn host_name(&self) -> String {
        crate::domain_seams::remote::host_name()
    }
    async fn store_settings(&self, settings: Settings) -> Result<(), String> {
        settings.store(&self.reach.data, self.reach.io).await
    }
    fn phone_access(&self, on: bool) {
        self.lifecycle.phone_access(on);
    }
    fn pairing_updated(&self, update: PairingUpdate) {
        self.outgoing.notify_local(Method("reach/pairing/updated"), &json!(update));
    }
}

pub(crate) async fn open(
    core: &ComposedCore,
    running: &Running,
    lifecycle: &Arc<Lifecycle>,
    route_io: mixdog_rt::InteractiveIo,
) -> Result<Arc<Gateway>, ServingError> {
    let reach = core.reach();
    let files = crate::files::open(
        reach.data.clone(),
        reach.io,
        reach.gateway.clone(),
        core.session_directory(),
        core.remote().registry.clone(),
        running.outgoing.clone(),
    )
    .await;
    reach.files.set(files.clone()).map_err(|_| ServingError::Bound("files of phones"))?;
    let host = Host {
        events: core.remote().events.clone(),
        cleanup: Arc::new(mixdog_rt::Gate::new()),
        registry: core.remote().registry.clone(),
        server: running.server.clone(),
        outgoing: running.outgoing.clone(),
        lifecycle: lifecycle.clone(),
        reach: reach.clone(),
    };
    let screen: Arc<dyn mixdog_reach::PairingScreen> = Arc::new(ScreenProgram::of_core(&std::env::current_exe().unwrap_or_default()));
    #[cfg(test)]
    let screen = reach.screen.get().cloned().unwrap_or(screen);
    let secrets = reach.secrets.clone();
    #[cfg(test)]
    let secrets: Arc<dyn SecretStore> = if reach.screen.get().is_some() { Arc::new(mixdog_secrets::MemoryStore::default()) } else { secrets };
    let gateway = Arc::new(
        Gateway::open(GatewayIn {
            data: reach.data.clone(),
            settings: Settings::load(&reach.data, reach.io).await,
            core_version: mixdog_rt::app_version().into(),
            core: Arc::new(host),
            hub: running.hub.clone(),
            secrets,
            io: reach.io,
            screen,
            options: mixdog_reach::Options { route_io: Some(route_io), ..Default::default() },
        })
        .await,
    );
    reach.gateway.set(Arc::downgrade(&gateway)).map_err(|_| ServingError::Bound("phone gateway"))?;
    let phones = gateway.read();
    // A list that could not be read says nothing about who was removed.
    if phones.problem.is_none() {
        files.only_phones(&phones.phones.into_iter().map(|phone| phone.id).collect::<Vec<_>>()).await;
    }
    // By then the gateway has cut the connections.
    core.on_stop("files of phones", async move { files.stop(std::time::Duration::from_secs(3)).await });
    let mut ways = gateway.watch_ways();
    let phones = Arc::downgrade(&gateway);
    let outgoing = running.outgoing.clone();
    mixdog_rt::spawn("reach.ways", TaskClass::Control, async move {
        while ways.changed().await.is_ok() {
            let Some(phones) = phones.upgrade() else { break };
            let value = json!(&*ways.borrow_and_update());
            for id in phones.connections() {
                let _ = mixdog_core_api::host::ConnectionNotifier::notify(&*outgoing, id, Method("reach/ways/updated"), value.clone());
            }
        }
    });
    let mut state = gateway.watch();
    let outgoing = running.outgoing.clone();
    mixdog_rt::spawn("reach.updates", TaskClass::Control, async move {
        while state.changed().await.is_ok() {
            let value = json!(&*state.borrow_and_update());
            outgoing.notify_local(Method("reach/updated"), &value);
        }
    });
    Ok(gateway)
}

pub(crate) struct Service {
    pub reach: Arc<Reach>,
    pub ops: OpScopes,
}

fn refused(error: ReachError) -> CoreError {
    let code = match error {
        ReachError::NoSuchPhone => "noSuchPhone",
        ReachError::NoSuchPairing => "noSuchPairing",
        ReachError::Name => "name",
        ReachError::Port => "port",
        ReachError::Way => "way",
        ReachError::Look => "look",
        ReachError::PairingUnderWay => "pairingUnderWay",
        ReachError::TooManyPhones => "tooManyPhones",
        ReachError::Phones(_) => "phones",
        ReachError::Listener(_) => "listener",
        ReachError::Screen(_) => "screen",
        ReachError::Storage(_) => "storage",
        ReachError::Stopping => "stopping",
    };
    coded("reach", code, error.to_string())
}

async fn change(gateway: &Gateway, req: &CoreRequest) -> Result<Value, CoreError> {
    let state = match req.method.as_str() {
        "reach/write" => {
            let ReachWriteParams { enabled, port, outside, .. } = decode(req)?;
            gateway.configure(enabled, port, outside).await
        }
        "reach/phone/rename" => {
            let ReachPhoneRenameParams { id, name, .. } = decode(req)?;
            gateway.rename(&id, &name).await
        }
        "reach/phone/remove" => {
            let ReachPhoneRemoveParams { id, .. } = decode(req)?;
            gateway.remove(&id).await
        }
        "reach/pairing/start" => {
            let ReachPairingStartParams { look: ReachLook { theme, locale, reduced_motion }, .. } = decode(req)?;
            let pairing_id = gateway.start_pairing(Look { theme, locale, reduced_motion }).await.map_err(refused)?;
            return Ok(json!(ReachPairingStarted { pairing_id }));
        }
        "reach/pairing/cancel" => {
            let ReachPairingCancelParams { pairing_id, .. } = decode(req)?;
            gateway.cancel_pairing(&pairing_id).map_err(refused)?;
            return Ok(json!({}));
        }
        other => return Err(wrong_method("reach", other)),
    }
    .map_err(refused)?;
    Ok(json!(state))
}

#[async_trait]
impl DomainService for Service {
    fn methods(&self) -> &'static [&'static str] {
        &["reach/ways", "reach/read", "reach/write", "reach/pairing/start", "reach/pairing/cancel", "reach/phone/rename", "reach/phone/remove"]
    }
    async fn call(&self, req: CoreRequest) -> Result<Reply, CoreError> {
        if req.method.as_str() == "reach/ways" {
            if let Caller::Connection(id) = req.ctx.caller
                && req.ctx.origin == mixdog_protocol::Origin::Relay
                && let Some(gateway) = self.reach.get()
                && gateway.connections().contains(&id)
            {
                return Ok(Reply::Value(json!(&*gateway.watch_ways().borrow())));
            }
            return Err(CoreError::PermissionDenied { method: req.method.as_str().into(), origin: req.ctx.origin });
        }
        // Internal producers also have Local origin. They are not people at this PC.
        if !matches!(req.ctx.caller, Caller::Connection(_)) || req.ctx.origin != mixdog_protocol::Origin::Local {
            return Err(CoreError::PermissionDenied { method: req.method.as_str().into(), origin: req.ctx.origin });
        }
        let gateway = self.reach.get().ok_or_else(|| refused(ReachError::Stopping))?;
        if req.method.as_str() == "reach/read" {
            return Ok(Reply::Value(json!(gateway.read())));
        }
        self.ops.run(&req, None, || change(&gateway, &req), || async { Ok(json!(gateway.read())) }).await
    }
    fn notify(&self, _: Method, _: Value, _: ConnectionId) -> Admit {
        Admit::Accepted
    }
}
