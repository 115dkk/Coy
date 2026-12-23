//! The bound on sockets that have not proved a key. None of them counts against the core's connections, so strangers can shut
//! each other out for a few seconds and never the desktop.

use std::collections::HashMap;
use std::net::IpAddr;
use std::net::Ipv6Addr;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;

/// Whose sockets are counted together: an IPv4 address, or the /64 of an IPv6 one, all of whose addresses one machine may use.
fn origin(address: IpAddr) -> IpAddr {
    match address.to_canonical() {
        IpAddr::V6(address) => IpAddr::V6(Ipv6Addr::from(u128::from(address) & !u128::from(u64::MAX))),
        address => address,
    }
}

#[derive(Default)]
struct Counts {
    all: usize,
    by_origin: HashMap<IpAddr, usize>,
}

pub(crate) struct Strangers {
    most: usize,
    most_of_one: usize,
    counts: Arc<Mutex<Counts>>,
}

fn lock(counts: &Mutex<Counts>) -> MutexGuard<'_, Counts> {
    counts.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Strangers {
    pub(crate) fn new(most: usize, most_of_one: usize) -> Self {
        Self { most, most_of_one, counts: Arc::default() }
    }

    /// A place for one more socket from `address`, held until the returned value is dropped; `None` when there is none.
    pub(crate) fn admit(&self, address: IpAddr) -> Option<Stranger> {
        let origin = origin(address);
        let mut counts = lock(&self.counts);
        let of_one = counts.by_origin.get(&origin).copied().unwrap_or(0);
        if counts.all >= self.most || of_one >= self.most_of_one {
            return None;
        }
        counts.all += 1;
        counts.by_origin.insert(origin, of_one + 1);
        Some(Stranger { origin, counts: Arc::clone(&self.counts) })
    }
}

/// One socket's place among the strangers.
pub(crate) struct Stranger {
    origin: IpAddr,
    counts: Arc<Mutex<Counts>>,
}

impl Drop for Stranger {
    fn drop(&mut self) {
        let mut counts = lock(&self.counts);
        counts.all -= 1;
        if let Some(of_one) = counts.by_origin.get_mut(&self.origin) {
            *of_one -= 1;
            if *of_one == 0 {
                counts.by_origin.remove(&self.origin);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn address(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    #[test]
    fn one_origin_has_few_places_and_all_have_a_bound() {
        let strangers = Strangers::new(5, 2);
        let mut held = vec![strangers.admit(address("10.0.0.1")).unwrap(), strangers.admit(address("10.0.0.1")).unwrap()];
        assert!(strangers.admit(address("10.0.0.1")).is_none());
        for other in ["10.0.0.2", "10.0.0.3", "10.0.0.4"] {
            held.push(strangers.admit(address(other)).unwrap());
        }
        assert!(strangers.admit(address("10.0.0.5")).is_none(), "five in all");
        held.remove(0);
        held.push(strangers.admit(address("10.0.0.1")).expect("a place that was left is free again"));
        drop(held);
        let counts = lock(&strangers.counts);
        assert!(counts.all == 0 && counts.by_origin.is_empty(), "nothing is kept of those that left");
    }

    #[test]
    fn a_machine_does_not_get_more_places_by_changing_its_ipv6_address() {
        let strangers = Strangers::new(32, 2);
        let _held = [strangers.admit(address("2001:db8:1:2::1")).unwrap(), strangers.admit(address("2001:db8:1:2:ffff::9")).unwrap()];
        assert!(strangers.admit(address("2001:db8:1:2:3:4:5:6")).is_none());
        assert!(strangers.admit(address("2001:db8:1:3::1")).is_some(), "another network");
        let _v4 = [strangers.admit(address("10.0.0.1")).unwrap(), strangers.admit(address("::ffff:10.0.0.1")).unwrap()];
        assert!(strangers.admit(address("10.0.0.1")).is_none(), "an IPv4 address in either form");
    }
}
