use std::cmp::Reverse;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use mixdog_reach_wire::tls::Alpn;
use tokio::sync::watch;
use tokio::time::{Instant, timeout};

use super::{Association, DialFailure, Hosts, Signer, dial, hosts, transport};
use crate::{Connector, Target, TransportHalves};

/// One association, for one connection and its reconnects. Keep this handle for address and network changes.
pub struct PinnedConnector {
    signer: Arc<dyn Signer>,
    hosts: Hosts,
    state: Mutex<State>,
    network: watch::Sender<()>,
}

struct State {
    host: Association,
    hints: Vec<(SocketAddr, Instant)>,
    version: Option<String>,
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

    fn discard(&mut self, endpoint: SocketAddr) {
        self.hints.retain(|(hint, _)| *hint != endpoint);
    }
}

impl PinnedConnector {
    pub fn new(mut host: Association, hosts: Hosts, signer: Arc<dyn Signer>) -> Self {
        host.addresses.sort_by_key(|a| Reverse(a.last_worked));
        let state = State { host, hints: Vec::new(), version: None, failure: None };
        Self { signer, hosts, state: Mutex::new(state), network: watch::Sender::new(()) }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn add_hint(&self, endpoint: SocketAddr) {
        let mut state = self.state();
        state.discard(endpoint);
        state.hints.insert(0, (endpoint, Instant::now()));
        state.hints.truncate(8);
    }

    /// Probe an open socket or abandon a dial on the old network. Also wake a connection waiting on its ladder.
    pub fn network_changed(&self) {
        self.network.send_replace(());
    }

    async fn connect(&self) -> Result<TransportHalves, DialFailure> {
        let mut network = self.network.subscribe();
        let opened = loop {
            let (addresses, key) = {
                let mut state = self.state();
                (state.addresses(), state.host.host)
            };
            let race = dial::race(addresses, key, self.signer.clone(), Alpn::Phone, |endpoint| self.state().discard(endpoint));
            tokio::select! {
                _ = network.changed() => continue,
                result = race => break result?,
            }
        };
        let mut state = self.state();
        state.version = opened.version;
        state.failure = None;
        state.discard(opened.endpoint);
        state.host.worked(opened.endpoint, hosts::now());
        let (hosts, id, key) = (self.hosts.clone(), state.host.id.clone(), state.host.host);
        Ok(transport::halves(opened.socket, network, move || {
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
