//! One trip to the pairing desktop. The return guard is in place before the switch and outlives every use of the screen.
use std::io;
use std::time::Duration;

use super::Stage;

#[cfg(windows)]
#[path = "windows.rs"]
mod windows;

trait Desktop: Send + Sized + 'static {
    fn input() -> io::Result<Self>;
    fn name(&self) -> io::Result<String>;
    fn create(name: &str) -> io::Result<Self>;
    fn switch(&self) -> io::Result<()>;
    fn has_input(&self) -> io::Result<bool>;
}

fn ordinary<D: Desktop>() -> io::Result<D> {
    let input = D::input()?;
    if !input.name()?.eq_ignore_ascii_case("Default") || !input.has_input()? {
        return Err(io::Error::other("pairing needs the unlocked Default desktop"));
    }
    Ok(input)
}

struct Desktops<D> {
    back: D,
    private: D,
}

impl<D: Desktop> Desktops<D> {
    fn returned(&self) -> bool {
        // Never switch over Winlogon. An uncertain answer is a reason to wait, not to release the handles.
        if matches!(self.private.has_input(), Ok(true)) { self.back.switch().is_ok() } else { self.back.has_input().unwrap_or(false) }
    }
}

struct Trip<D: Desktop> {
    desks: Option<Desktops<D>>,
    name: String,
    shown: bool,
    retry: Duration,
}

impl<D: Desktop> Trip<D> {
    fn prepare(random: [u8; 16]) -> io::Result<Self> {
        let back = ordinary()?;
        let name = format!("CoyPair-{:032x}", u128::from_be_bytes(random));
        let private = D::create(&name)?;
        Ok(Self { desks: Some(Desktops { back, private }), name, shown: false, retry: Duration::from_millis(250) })
    }
}

impl<D: Desktop> Stage for Trip<D> {
    fn show(&mut self) -> io::Result<()> {
        // Ready may come seconds after creation. Windows could have locked meanwhile.
        let _now = ordinary::<D>()?;
        self.desks.as_ref().ok_or_else(|| io::Error::other("already left"))?.private.switch()?;
        self.shown = true;
        Ok(())
    }

    fn leave(&mut self) {
        let Some(desks) = self.desks.take() else { return };
        if !self.shown || desks.returned() {
            return;
        }
        let retry = self.retry;
        // This must outlive the screen and the async runtime. Shutdown never joins it.
        let started = std::thread::Builder::new().name("pairing-return".into()).spawn(move || {
            loop {
                std::thread::park_timeout(retry);
                if desks.returned() {
                    break;
                }
            }
        });
        if let Err(error) = started {
            tracing::warn!(%error, "could not wait for the pairing desktop");
        }
    }
}

impl<D: Desktop> Drop for Trip<D> {
    fn drop(&mut self) {
        self.leave();
    }
}

#[cfg(windows)]
pub(super) use windows::start;

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    #[derive(Default)]
    struct Station {
        input: String,
        switches: Vec<String>,
        refused: bool,
        failures: usize,
    }
    thread_local! { static STATION: RefCell<Arc<Mutex<Station>>> = RefCell::default(); }
    struct Desk(String, Arc<Mutex<Station>>);
    impl Desktop for Desk {
        fn input() -> io::Result<Self> {
            STATION.with_borrow(|station| {
                let s = station.lock().unwrap();
                if s.refused { Err(io::ErrorKind::PermissionDenied.into()) } else { Ok(Self(s.input.clone(), station.clone())) }
            })
        }
        fn name(&self) -> io::Result<String> {
            Ok(self.0.clone())
        }
        fn create(name: &str) -> io::Result<Self> {
            Ok(Self(name.into(), STATION.with_borrow(Arc::clone)))
        }
        fn switch(&self) -> io::Result<()> {
            let mut s = self.1.lock().unwrap();
            s.switches.push(self.0.clone());
            if s.failures > 0 {
                s.failures -= 1;
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            s.input.clone_from(&self.0);
            Ok(())
        }
        fn has_input(&self) -> io::Result<bool> {
            Ok(self.1.lock().unwrap().input == self.0)
        }
    }

    fn begin() -> Trip<Desk> {
        STATION.set(Arc::new(Mutex::new(Station { input: "Default".into(), ..Station::default() })));
        let trip = Trip::prepare([0xab; 16]).unwrap();
        assert_eq!(trip.name, format!("CoyPair-{}", "ab".repeat(16)));
        STATION.with_borrow(|s| assert!(s.lock().unwrap().switches.is_empty()));
        trip
    }

    #[test]
    fn only_default_both_before_start_and_after_ready() {
        for input in ["Winlogon", "ScreenSaver", "some other desktop", ""] {
            let mut trip = begin();
            STATION.with_borrow(|station| {
                let mut s = station.lock().unwrap();
                s.input = input.into();
                s.refused = input.is_empty();
            });
            assert!(trip.show().is_err());
            drop(trip);
            assert!(Trip::<Desk>::prepare([0; 16]).is_err());
            STATION.with_borrow(|s| assert!(s.lock().unwrap().switches.is_empty()));
        }
    }

    #[test]
    fn goodbye_returns_once_even_if_the_program_does_not_answer() {
        let mut trip = begin();
        trip.show().unwrap();
        trip.leave();
        STATION.with_borrow(|s| assert_eq!(s.lock().unwrap().input, "Default"));
        drop(trip);
        STATION.with_borrow(|s| assert_eq!(s.lock().unwrap().switches.len(), 2));
    }

    #[test]
    fn a_panic_returns_but_never_switches_over_another_desktop() {
        for lock in [false, true] {
            let result = std::panic::catch_unwind(|| {
                let mut trip = begin();
                trip.show().unwrap();
                if lock {
                    STATION.with_borrow(|s| s.lock().unwrap().input = "Winlogon".into());
                }
                panic!("screen task ended");
            });
            assert!(result.is_err());
            STATION.with_borrow(|s| assert_eq!(s.lock().unwrap().input, if lock { "Winlogon" } else { "Default" }));
            STATION.with_borrow(|s| s.lock().unwrap().input = "Default".into());
        }
    }

    #[test]
    fn unlock_returns_to_default_even_after_two_refusals() {
        for (ordinary, failures) in [(false, 0), (true, 0), (false, 2)] {
            let mut trip = begin();
            trip.retry = Duration::from_millis(2);
            let station = STATION.with_borrow(Arc::clone);
            let private = trip.name.clone();
            trip.show().unwrap();
            station.lock().unwrap().input = "Winlogon".into();
            trip.leave();
            trip.leave();
            drop(trip);
            assert!(Trip::<Desk>::prepare([0; 16]).is_err());
            assert!(Arc::strong_count(&station) > 2, "still holding the desktops");
            {
                let mut s = station.lock().unwrap();
                assert_eq!(s.input, "Winlogon");
                s.failures = failures;
                s.input = if ordinary { "Default".into() } else { private };
            }
            let until = Instant::now() + Duration::from_secs(2);
            while Arc::strong_count(&station) > 2 {
                assert!(Instant::now() < until);
                std::thread::park_timeout(Duration::from_millis(1));
            }
            assert_eq!(station.lock().unwrap().switches.len(), if ordinary { 1 } else { 2 + failures });
            Trip::<Desk>::prepare([0; 16]).unwrap();
        }
    }
}
