//! One owner at a time. An old route must give its mapping back before a new one can take it.
use super::{Arc, Duration, Gateway, Heard, Inner, Listener, Listening, Live, ReachOutside, ReachOutsideState, ReachState, ReachWays, Way};
use mixdog_app_protocol::v2::reach::{ReachOutsideReason as Reason, ReachWay, ReachWayKind as Kind};
use mixdog_core_api::ids::ConnectionId;
use mixdog_reach_way::{DirectFailure, DirectGatewayOwner, DirectGatewayState, global, local_endpoint};
use std::net::{IpAddr, SocketAddr};
use tokio::sync::watch;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Route {
    port: u16,
    way: String,
}

#[derive(Default, PartialEq, Eq)]
pub(super) enum Status {
    #[default]
    Opening,
    Open(String),
    Closed(Reason),
}

pub(super) fn route(live: &Live, heard: &Heard) -> Option<Route> {
    let settings = &live.settings;
    if !settings.outside_on() || live.stopping || heard.listener.state != Listening::Listening || heard.of.port != Some(settings.port) {
        return None;
    }
    Some(Route { port: settings.port, way: settings.outside.as_ref()?.way.clone() })
}

pub(super) fn state(live: &Live, listener: &Listener) -> ReachOutside {
    let settings = live.settings.outside.as_ref();
    let mut result = ReachOutside {
        on: settings.is_some_and(|s| s.on),
        way: settings.map_or_else(|| "auto".into(), |s| s.way.clone()),
        last_came_at: live.phones.iter().filter_map(|p| p.last_came_at).max(),
        ..ReachOutside::default()
    };
    if live.settings.outside_on() && !live.stopping {
        let status = match listener.state {
            Listening::Failed => &Status::Closed(Reason::NoNetwork),
            Listening::Off => &Status::Opening,
            Listening::Listening => &live.opening,
        };
        result.state = match status {
            Status::Opening => ReachOutsideState::Opening,
            Status::Open(address) => {
                result.address = Some(address.clone());
                ReachOutsideState::Open
            }
            Status::Closed(why) => {
                result.reason = Some(*why);
                ReachOutsideState::Closed
            }
        };
    }
    result
}

pub(super) fn ways(state: &ReachState, interfaces: &[(IpAddr, u8)]) -> ReachWays {
    let mut ways = Vec::new();
    let mut add = |address: String, kind| {
        if !ways.iter().any(|w: &ReachWay| w.address == address) {
            ways.push(ReachWay { address, kind });
        }
    };
    if let Some(address) = &state.outside.address {
        add(address.clone(), Kind::Outside);
    }
    if state.enabled && state.listener.state == Listening::Listening {
        // A port change is published before bind. Never send the old port in place of the new one.
        for address in &state.listener.addresses {
            let Ok(endpoint) = address.parse::<SocketAddr>() else { continue };
            if endpoint.port() != state.port {
                continue;
            }
            let kind = match endpoint.ip() {
                IpAddr::V4(ip) if matches!(ip.octets(), [100, 64..=127, _, _]) => Kind::Vpn,
                IpAddr::V6(ip) if ip.segments()[..3] == [0xfd7a, 0x115c, 0xa1e0] => Kind::Vpn,
                ip if global(ip) && state.outside.on => Kind::Outside,
                _ => Kind::Home,
            };
            add(address.clone(), kind);
        }
        // The invitation has room for only eight addresses. A global IPv6 must not fall off its end.
        if state.outside.on {
            for &(ip, _) in interfaces.iter().filter(|(ip, _)| ip.is_ipv6() && global(*ip)).take(8) {
                add(SocketAddr::new(ip, state.port).to_string(), Kind::Outside);
            }
        }
    }
    ReachWays { ways }
}

impl Gateway {
    pub fn watch_ways(&self) -> watch::Receiver<ReachWays> {
        self.inner.ways.subscribe()
    }

    pub fn connections(&self) -> Vec<ConnectionId> {
        self.inner.live().connections.iter().filter(|c| !c.sink.is_closed()).map(|c| c.id).collect()
    }
}

fn snapshot(owner: &DirectGatewayOwner) -> Status {
    let snapshot = owner.snapshot();
    if let Some(address) = snapshot.external() {
        return Status::Open(address.to_string());
    }
    if snapshot.state == DirectGatewayState::Discovering {
        return Status::Opening;
    }
    Status::Closed(match snapshot.failure() {
        Some(DirectFailure::PrivateExternalAddress) => Reason::BehindAnother,
        Some(DirectFailure::Refused) => Reason::Refused,
        Some(DirectFailure::PublicAddressUnavailable) => Reason::PublicAddressUnavailable,
        _ if snapshot.state == DirectGatewayState::Unavailable => Reason::NoNetwork,
        _ => Reason::NoRouter,
    })
}

pub(super) async fn keep(inner: Arc<Inner>) {
    let mut routes = inner.route.subscribe();
    let mut interfaces = inner.interfaces.subscribe();
    let mut owed = mixdog_reach_way::MappingObligations::default();
    while !inner.stop.is_cancelled() {
        let selected = routes.borrow_and_update().clone();
        let Some(route) = selected else {
            tokio::select! { _ = routes.changed() => {}, () = inner.stop.cancelled() => break }
            continue;
        };
        interfaces.borrow_and_update();
        let mut owner: Option<DirectGatewayOwner> = None;
        let mut source = None;
        let way = Way::parse(&route.way);
        let mut changes = route_checks();
        loop {
            let check_route = tokio::select! {
                biased;
                () = inner.stop.cancelled() => break,
                _ = routes.changed() => break,
                _ = interfaces.changed() => true,
                _ = changes.tick() => true,
                () = async { if let Some(old) = &mut owner { old.changed().await; } }, if owner.is_some() => false,
            };
            let status = match &way {
                Some(Way::Fixed(_)) if inner.invitation_addresses().is_empty() => Status::Closed(Reason::NoNetwork),
                Some(Way::Fixed(address)) => Status::Open((*address).to_owned()),
                Some(Way::Discover(access)) => {
                    let current = if check_route { local_endpoint(route.port).ok() } else { source };
                    if current != source {
                        if let Some(old) = owner.take() {
                            owed = DirectGatewayOwner::stop(old).await;
                        }
                        source = current;
                    }
                    if owner.is_none() && !inner.stop.is_cancelled() && !routes.has_changed().unwrap_or(true) {
                        owner = source.and_then(|addr| DirectGatewayOwner::start(inner.options.route_io, addr, *access, &mut owed).ok());
                    }
                    owner.as_ref().map_or(Status::Closed(Reason::NoNetwork), snapshot)
                }
                None => Status::Closed(Reason::Refused),
            };
            let mut live = inner.live();
            if routes.has_changed().unwrap_or(true) {
                break;
            }
            if live.opening != status {
                live.opening = status;
                inner.publish_of(&live);
            }
        }
        if let Some(old) = owner {
            owed = old.stop().await;
        }
    }
}

fn route_checks() -> mixdog_rt::time::Interval {
    mixdog_rt::time::interval(Duration::from_secs(30))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn quiet_routes_do_not_poll_every_second() {
        let mut checks = route_checks();
        checks.tick().await;
        let start = mixdog_rt::time::Instant::now();
        checks.tick().await;
        assert!(start.elapsed() >= Duration::from_secs(30));
    }
}
