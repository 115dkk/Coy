//! Silent sockets cannot hold the door shut. A socket within its rate limit gets a turn, at the expense of one that got least far
//! at the busiest address, or its own address if that is full. The hub counts none of these sockets. Of the 32 places,
//! eight are for addresses where a paired phone proved its key this run. An address buys time, never access. A machine
//! that dials fast enough can still delay a phone, especially one sharing its address.

use std::cmp::Reverse;
use std::net::IpAddr;
use std::net::Ipv6Addr;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;

use mixdog_rt::time::Instant;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

/// One machine may use every address of its IPv6 /64.
fn origin(address: IpAddr) -> IpAddr {
    match address.to_canonical() {
        IpAddr::V6(address) => IpAddr::V6(Ipv6Addr::from(u128::from(address) & !u128::from(u64::MAX))),
        address => address,
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Progress {
    Silent,
    Hello,
    Handshake,
}

struct Place {
    origin: IpAddr,
    familiar: bool,
    outside: bool,
    progress: Progress,
    cut: Arc<CancellationToken>,
}

#[derive(Default)]
struct Places {
    // Oldest first, so a tie goes against the oldest socket.
    held: Vec<Place>,
    proved: Vec<IpAddr>,
    // One admission spends 200 ms of credit. A fully replenished origin needs no record.
    rates: Vec<(IpAddr, Instant)>,
}

impl Places {
    fn within_rate(&mut self, origin: IpAddr, now: Instant) -> bool {
        const COST: Duration = Duration::from_millis(200);
        const BURST: Duration = Duration::from_secs(2);
        self.rates.retain(|(_, full)| *full > now);
        if let Some((_, full)) = self.rates.iter_mut().find(|(ip, _)| *ip == origin) {
            if *full + COST > now + BURST {
                return false;
            }
            *full += COST;
        } else {
            if self.rates.len() == 64 {
                // Never evict a live limit to give an origin a fresh burst. The next free
                // entry is at most two seconds away once the traffic stops.
                return false;
            }
            self.rates.push((origin, now + COST));
        }
        true
    }

    fn count(&self, origin: IpAddr) -> usize {
        self.held.iter().filter(|place| place.origin == origin).count()
    }

    fn remember(&mut self, origin: IpAddr) {
        self.rates.retain(|(ip, _)| *ip != origin);
        self.proved.retain(|address| *address != origin);
        self.proved.push(origin);
        if self.proved.len() > 64 {
            self.proved.remove(0);
        }
        // A place already granted lasts until that socket leaves, even if its address ages out.
        for place in &mut self.held {
            place.familiar |= place.origin == origin;
        }
    }
}

pub(crate) struct Strangers {
    most: usize,
    most_of_one: usize,
    places: Arc<Mutex<Places>>,
}

fn lock(places: &Mutex<Places>) -> MutexGuard<'_, Places> {
    places.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Strangers {
    pub(crate) fn new(most: usize, most_of_one: usize) -> Self {
        Self { most, most_of_one, places: Arc::default() }
    }

    #[cfg(test)]
    fn admit(&self, address: IpAddr) -> Option<Stranger> {
        self.admit_from(address, false)
    }

    pub(crate) fn admit_from(&self, address: IpAddr, outside: bool) -> Option<Stranger> {
        let origin = origin(address);
        let mut places = lock(&self.places);
        let familiar = places.proved.contains(&origin);
        if !familiar && !places.within_rate(origin, Instant::now()) {
            return None;
        }
        let own = places.count(origin) >= self.most_of_one;
        let shared_full = !familiar && places.held.iter().filter(|p| !p.familiar).count() >= self.most - self.most / 4;
        let outside_full = outside && places.held.iter().filter(|p| p.outside).count() >= 16;
        if own || outside_full || shared_full || places.held.len() >= self.most {
            let eligible = |p: &Place| (!own || p.origin == origin) && (!outside_full || p.outside) && (!shared_full || !p.familiar);
            let candidates = places.held.iter().enumerate().filter(|(_, p)| eligible(p));
            let (at, _) = candidates.min_by_key(|(_, p)| (Reverse(places.count(p.origin)), p.progress))?;
            places.held.remove(at).cut.cancel();
        }
        let cut = Arc::new(CancellationToken::new());
        places.held.push(Place { origin, outside, familiar, progress: Progress::Silent, cut: cut.clone() });
        Some(Stranger { outside, cut, places: Arc::clone(&self.places) })
    }
}

/// The token belongs to the socket, not to the place a later socket may have taken from it.
pub(crate) struct Stranger {
    pub(crate) outside: bool,
    pub(crate) cut: Arc<CancellationToken>,
    places: Arc<Mutex<Places>>,
}

impl Stranger {
    pub(crate) fn reached(&self, progress: Progress) {
        if let Some(place) = lock(&self.places).held.iter_mut().find(|p| Arc::ptr_eq(&p.cut, &self.cut)) {
            place.progress = progress;
        }
    }

    pub(crate) fn proved(&self) {
        let mut places = lock(&self.places);
        if let Some(origin) = places.held.iter().find(|p| Arc::ptr_eq(&p.cut, &self.cut)).map(|p| p.origin) {
            places.remember(origin);
        }
    }
}

impl Drop for Stranger {
    fn drop(&mut self) {
        lock(&self.places).held.retain(|p| !Arc::ptr_eq(&p.cut, &self.cut));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn address(last: u8) -> IpAddr {
        [127, 0, 0, last].into()
    }

    #[test]
    fn the_least_progress_then_the_oldest_at_the_busiest_address() {
        let strangers = Strangers::new(8, 4);
        let held = [1, 2, 2, 2, 2, 3].map(|last| strangers.admit(address(last)).unwrap());
        held[1].reached(Progress::Handshake);
        held[2].reached(Progress::Hello);
        let _next = strangers.admit(address(4));
        assert!(held[3].cut.is_cancelled());
        assert!(!held[0].cut.is_cancelled() && !held[4].cut.is_cancelled());
        held[4].reached(Progress::Handshake);
        let _next = strangers.admit(address(5));
        assert!(held[2].cut.is_cancelled());
    }

    #[test]
    fn a_machine_does_not_get_more_places_by_changing_its_ipv6_address() {
        let strangers = Strangers::new(32, 2);
        for [first, second, third] in [["2001:db8:1:2::1", "2001:db8:1:2:ffff::9", "2001:db8:1:2:3:4:5:6"], ["127.0.0.1", "::ffff:127.0.0.1", "127.0.0.1"]] {
            let [old, next, _new] = [first, second, third].map(|text| strangers.admit(text.parse().unwrap()).unwrap());
            assert!(old.cut.is_cancelled() && !next.cut.is_cancelled());
        }
    }

    #[test]
    fn eight_places_are_for_the_last_64_addresses_that_proved_a_key() {
        let strangers = Strangers::new(32, 4);
        for last in 1..=65 {
            strangers.admit(address(last)).unwrap().proved();
        }
        let oldest = strangers.admit(address(1)).unwrap();
        let held: Vec<_> = (2..=9).chain(66..=88).map(|last| strangers.admit(address(last)).unwrap()).collect();
        assert!(!oldest.cut.is_cancelled() && held.iter().all(|p| !p.cut.is_cancelled()));
        let _next = strangers.admit(address(89));
        assert!(oldest.cut.is_cancelled());
        let _next = strangers.admit(address(90));
        assert!(held[8].cut.is_cancelled() && !held[0].cut.is_cancelled());
    }

    #[test]
    fn outside_never_takes_a_seventeenth_place_even_with_proved_keys() {
        let strangers = Strangers::new(32, 4);
        let home = strangers.admit(address(1)).unwrap();
        let outside: Vec<_> = (2..=22)
            .map(|n| {
                let stranger = strangers.admit_from(address(n), true).unwrap();
                stranger.proved();
                stranger
            })
            .collect();
        assert_eq!(outside.iter().filter(|s| !s.cut.is_cancelled()).count(), 16);
        assert!(!home.cut.is_cancelled());
    }

    #[test]
    fn an_unfamiliar_origin_has_a_burst_of_ten() {
        let strangers = Strangers::new(32, 4);
        for _ in 0..10 {
            drop(strangers.admit(address(1)).unwrap());
        }
        assert!(strangers.admit(address(1)).is_none());
        strangers.admit(address(2)).unwrap().proved();
        for _ in 0..20 {
            drop(strangers.admit(address(2)).unwrap());
        }
        let mut places = Places::default();
        let now = Instant::now();
        for _ in 0..10 {
            assert!(places.within_rate(address(1), now));
        }
        assert!(!places.within_rate(address(1), now + Duration::from_millis(199)));
        assert!(places.within_rate(address(1), now + Duration::from_millis(200)));
        assert!(!places.within_rate(address(1), now + Duration::from_millis(200)));
    }

    #[test]
    fn an_origin_cannot_reset_its_burst_by_filling_the_table() {
        let mut places = Places::default();
        let now = Instant::now();
        for _ in 0..10 {
            assert!(places.within_rate(address(1), now));
        }
        for i in 2..=64 {
            assert!(places.within_rate(address(i), now));
        }
        assert!(!places.within_rate(address(65), now));
        assert!(!places.within_rate(address(1), now));
        assert!(places.within_rate(address(65), now + Duration::from_millis(200)));
    }
}
