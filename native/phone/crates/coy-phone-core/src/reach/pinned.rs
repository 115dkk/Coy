use std::cmp::Reverse;
use std::net::SocketAddr;
use std::sync::atomic::AtomicUsize;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use mixdog_app_protocol::v2::reach::{ReachWayKind, ReachWays};
use mixdog_reach_wire::tls::Alpn;
use tokio::net::TcpStream;
use tokio::sync::watch;
use tokio::time::{Instant, timeout};
use tokio_rustls::client::TlsStream;

use super::{Association, DialFailure, Hosts, OwnNetwork, Signer, dial, hosts, own, transport};
use crate::link::ConnectedFrom;
use crate::{Connector, Target, TransportHalves};

/// One association, for one connection and its reconnects. Keep this handle for address and network changes.
pub struct PinnedConnector {
    pub(crate) pages: Arc<crate::page::Places>,
    pub(crate) oversized: Arc<AtomicUsize>,
    signer: Arc<dyn Signer>,
    hosts: Hosts,
    state: Mutex<State>,
    network: watch::Sender<()>,
    /// When the conversation last carried something: a file gives way to it.
    talk: watch::Sender<Option<Instant>>,
}

struct State {
    host: Association,
    writer: Option<watch::Sender<ReachWays>>,
    hints: Vec<(SocketAddr, Instant)>,
    version: Option<String>,
    /// The networks that this phone makes.
    own: Vec<OwnNetwork>,
    connected_from: ConnectedFrom,
    failure: Option<DialFailure>,
}

impl State {
    fn addresses(&mut self) -> Vec<SocketAddr> {
        self.hints.retain(|(_, at)| at.elapsed() < Duration::from_secs(3600));
        let mut addresses: Vec<_> = self.host.addresses.iter().map(|a| a.endpoint).collect();
        for &(hint, _) in &self.hints {
            if !addresses.contains(&hint) {
                addresses.push(hint);
            }
        }
        addresses
    }

    /// The ports at which the computer was reached in a network like this phone's own. The router's, for the ways from outside, are others.
    fn ports(&self) -> Vec<u16> {
        let ways = self.host.ways.iter().filter(|way| way.kind != ReachWayKind::Outside).filter_map(|way| way.address.parse::<SocketAddr>().ok());
        let known = self.host.addresses.iter().map(|address| address.endpoint).chain(self.hints.iter().map(|(hint, _)| *hint)).chain(ways);
        let mut ports: Vec<u16> = Vec::new();
        for endpoint in known {
            if !ports.contains(&endpoint.port()) && ports.len() < 4 {
                ports.push(endpoint.port());
            }
        }
        ports
    }

    fn discard(&mut self, endpoint: SocketAddr) {
        self.hints.retain(|(hint, _)| *hint != endpoint);
    }
}

impl PinnedConnector {
    pub fn new(mut host: Association, hosts: Hosts, signer: Arc<dyn Signer>) -> Self {
        host.addresses.sort_by_key(|a| Reverse(a.last_worked));
        let state = State { host, writer: None, hints: Vec::new(), version: None, own: Vec::new(), connected_from: ConnectedFrom::Home, failure: None };
        Self {
            pages: crate::page::Places::new(),
            oversized: Arc::default(),
            signer,
            hosts,
            state: Mutex::new(state),
            network: watch::Sender::new(()),
            talk: watch::Sender::new(None),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn connected_from(&self) -> ConnectedFrom {
        self.state().connected_from
    }

    pub(crate) fn learn(&self, answer: ReachWays) {
        if answer.ways.len() > 32 || answer.ways.iter().any(|w| w.address.len() > 260) {
            return;
        }
        let mut state = self.state();
        state.host.ways.clone_from(&answer.ways);
        if let Some(writer) = &state.writer {
            writer.send_replace(answer);
            return;
        }
        let (writer, mut pending) = watch::channel(answer);
        state.writer = Some(writer);
        let (hosts, id, key) = (self.hosts.clone(), state.host.id.clone(), state.host.host);
        // One write in flight. changed() still delivers the last unseen value after the connector drops.
        tokio::spawn(async move {
            loop {
                let ways = pending.borrow_and_update().ways.clone();
                let (hosts, id) = (hosts.clone(), id.clone());
                let _ = tokio::task::spawn_blocking(move || hosts.ways(&id, key, ways)).await;
                if pending.changed().await.is_err() {
                    break;
                }
            }
        });
    }

    pub fn add_hint(&self, endpoint: SocketAddr) {
        let mut state = self.state();
        state.discard(endpoint);
        state.hints.insert(0, (endpoint, Instant::now()));
        state.hints.truncate(8);
    }

    /// The networks that this phone makes are these now. Whoever tells it says so with every change; the same ones again change nothing.
    /// Whether they are others than before.
    pub fn set_own_networks(&self, networks: Vec<OwnNetwork>) -> bool {
        let changed = std::mem::replace(&mut self.state().own, networks.clone()) != networks;
        if changed {
            self.network_changed();
        }
        changed
    }

    /// Probe an open socket or abandon a dial on the old network. Also wake a connection waiting on its ladder.
    pub fn network_changed(&self) {
        self.network.send_replace(());
    }

    /// Changes each time the network does.
    pub(crate) fn network(&self) -> watch::Receiver<()> {
        self.network.subscribe()
    }

    /// A connection for a file, with the same key and to the same addresses as the conversation's.
    pub(crate) async fn open_for_file(&self) -> Result<TlsStream<TcpStream>, DialFailure> {
        let mut network = self.network.subscribe();
        let racing = async {
            loop {
                let (addresses, key) = {
                    let mut state = self.state();
                    (dial::Addresses { numeric: state.addresses(), ways: state.host.ways.clone() }, state.host.host)
                };
                let race = dial::race_for_file(addresses, key, self.signer.clone(), |endpoint| self.state().discard(endpoint));
                tokio::select! {
                    _ = network.changed() => continue,
                    result = race => break result,
                }
            }
        };
        let opened = timeout(dial::ALL, racing).await.unwrap_or(Err(DialFailure::Unreachable))?;
        self.state().host.worked(opened.endpoint, hosts::now());
        Ok(opened.stream)
    }

    pub(crate) async fn open_for_page(&self, only: Option<SocketAddr>) -> Result<(SocketAddr, TlsStream<TcpStream>), crate::PageRefusal> {
        let mut network = self.network.subscribe();
        let racing = async {
            loop {
                let (addresses, key) = {
                    let mut state = self.state();
                    let addresses = match only {
                        Some(endpoint) => dial::Addresses { numeric: vec![endpoint], ways: Vec::new() },
                        None => dial::Addresses { numeric: state.addresses(), ways: state.host.ways.clone() },
                    };
                    (addresses, state.host.host)
                };
                let race = dial::race_for_page(addresses, key, self.signer.clone(), |endpoint| self.state().discard(endpoint));
                tokio::select! {
                    _ = network.changed(), if only.is_none() => continue,
                    result = race => break result,
                }
            }
        };
        let opened = timeout(dial::ALL, racing).await.map_err(|_| crate::PageRefusal::Unreachable)??;
        self.state().host.worked(opened.endpoint, hosts::now());
        Ok((opened.endpoint, opened.stream))
    }

    pub(crate) fn talked(&self) -> watch::Receiver<Option<Instant>> {
        self.talk.subscribe()
    }

    async fn connect(&self) -> Result<TransportHalves, DialFailure> {
        let mut network = self.network.subscribe();
        let opened = loop {
            let (addresses, key, own, ports) = {
                let mut state = self.state();
                let addresses = dial::Addresses { numeric: state.addresses(), ways: state.host.ways.clone() };
                (addresses, state.host.host, state.own.clone(), state.ports())
            };
            let race = |addresses| dial::race(addresses, key, self.signer.clone(), Alpn::Phone, |endpoint| self.state().discard(endpoint));
            let search = own::search(&own, &ports, |endpoint| race(dial::Addresses { numeric: vec![endpoint], ways: Vec::new() }));
            tokio::select! {
                _ = network.changed() => continue,
                result = own::beside(race(addresses), search) => break result?,
            }
        };
        let mut state = self.state();
        let own = state.own.iter().find(|own| own.holds(opened.endpoint.ip()));
        state.connected_from = match own {
            Some(OwnNetwork { cable: true, .. }) => ConnectedFrom::Cable,
            Some(_) => ConnectedFrom::Hotspot,
            None => opened.kind.into(),
        };
        state.version = opened.version;
        state.failure = None;
        state.discard(opened.endpoint);
        state.host.worked(opened.endpoint, hosts::now());
        let (hosts, id, key) = (self.hosts.clone(), state.host.id.clone(), state.host.host);
        Ok(transport::halves(opened.socket, network, self.talk.clone(), self.oversized.clone(), move || {
            // A slow disk must not hold up the greeting. A failed write leaves the previous good addresses in place.
            let _ = hosts.online(&id, key, opened.endpoint, hosts::now());
        }))
    }
}

#[async_trait]
impl Connector for PinnedConnector {
    async fn open(&self, _: &Target) -> Result<TransportHalves, String> {
        let result = timeout(dial::ALL, self.connect()).await.unwrap_or(Err(DialFailure::Unreachable));
        result.map_err(|why| {
            let mut state = self.state();
            state.version = None;
            state.failure = Some(why.clone());
            why.to_string()
        })
    }

    fn version(&self) -> Option<String> {
        self.state().version.clone()
    }

    fn failure(&self) -> Option<DialFailure> {
        self.state().failure.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reach::{Address, AssociationId, SoftwareKey};

    #[tokio::test]
    async fn locked_store_does_not_delay_learning_and_drop_keeps_the_last_list() {
        use mixdog_app_protocol::v2::reach::ReachWay;
        let folder = tempfile::tempdir().unwrap();
        let hosts = Hosts::open(folder.path()).unwrap().0;
        let host = Association {
            id: AssociationId::random().unwrap(),
            host: SoftwareKey::generate().unwrap().public_key().digest(),
            name: None,
            host_name: None,
            addresses: Vec::new(),
            ways: Vec::new(),
            paired_at: 1,
            last_online: None,
        };
        hosts.add(host.clone()).unwrap();
        let connector = PinnedConnector::new(host, hosts.clone(), Arc::new(SoftwareKey::generate().unwrap()));
        let lock = hosts::lock_folder(folder.path()).unwrap();
        let answer = |port| ReachWays { ways: vec![ReachWay { address: format!("home.test:{port}"), kind: ReachWayKind::Outside }] };
        for port in 1..=3 {
            connector.learn(answer(port));
            assert_eq!(connector.state().host.ways, answer(port).ways);
            tokio::task::yield_now().await;
        }
        drop(connector);
        drop(lock);
        timeout(Duration::from_secs(3), async {
            while hosts.list().unwrap()[0].ways != answer(3).ways {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn successes_then_invitation_order_then_only_eight_recent_hints() {
        let folder = tempfile::tempdir().unwrap();
        let hosts = Hosts::open(folder.path()).unwrap().0;
        let addr = |port| SocketAddr::from(([127, 0, 0, 1], port));
        let addresses =
            [(1, None), (2, Some(20)), (3, None), (4, Some(40))].into_iter().map(|(port, last_worked)| Address { endpoint: addr(port), last_worked }).collect();
        let host = Association {
            id: AssociationId::random().unwrap(),
            host: SoftwareKey::generate().unwrap().public_key().digest(),
            name: None,
            host_name: None,
            addresses,
            ways: Vec::new(),
            paired_at: 1,
            last_online: None,
        };
        let connector = PinnedConnector::new(host, hosts, Arc::new(SoftwareKey::generate().unwrap()));
        for port in 5..=13 {
            connector.add_hint(addr(port));
        }
        let ports = || connector.state().addresses().iter().map(SocketAddr::port).collect::<Vec<_>>();
        assert_eq!(ports(), [4, 2, 1, 3, 13, 12, 11, 10, 9, 8, 7, 6]);
        tokio::time::advance(Duration::from_secs(3599)).await;
        connector.add_hint(addr(8));
        tokio::time::advance(Duration::from_secs(1)).await;
        assert_eq!(ports(), [4, 2, 1, 3, 8]);
        connector.state().discard(addr(8));
        assert_eq!(ports(), [4, 2, 1, 3]);
    }
}
