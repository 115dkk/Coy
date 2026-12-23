//! One trip to the pairing desktop. The return guard is in place before the switch and outlives every use of the screen.
use std::io;

use super::Stage;

#[cfg(windows)]
#[path = "windows.rs"]
mod windows;

trait Desktop: Send + Sized {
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

struct Trip<D: Desktop> {
    back: D,
    private: D,
    name: String,
}

impl<D: Desktop> Trip<D> {
    fn prepare(random: [u8; 16]) -> io::Result<Self> {
        let back = ordinary()?;
        let name = format!("CoyPair-{:032x}", u128::from_be_bytes(random));
        let private = D::create(&name)?;
        Ok(Self { back, private, name })
    }

    fn restore(&self) -> io::Result<()> {
        // Query our own handle. There is no need to open Winlogon or even to know its name.
        if self.private.has_input()? {
            self.back.switch()?;
        }
        Ok(())
    }
}

impl<D: Desktop> Stage for Trip<D> {
    fn show(&mut self) -> io::Result<()> {
        // Ready may come seconds after creation. Windows could have locked meanwhile.
        let _now = ordinary::<D>()?;
        self.private.switch()
    }

    fn leave(&mut self) {
        if let Err(error) = self.restore() {
            tracing::warn!(%error, "could not return from the pairing desktop");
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

    #[derive(Default)]
    struct Station {
        input: String,
        switches: Vec<String>,
        refused: bool,
    }
    thread_local! { static STATION: RefCell<Station> = RefCell::default(); }
    struct Desk(String);
    impl Desktop for Desk {
        fn input() -> io::Result<Self> {
            STATION.with_borrow(|s| if s.refused { Err(io::ErrorKind::PermissionDenied.into()) } else { Ok(Self(s.input.clone())) })
        }
        fn name(&self) -> io::Result<String> {
            Ok(self.0.clone())
        }
        fn create(name: &str) -> io::Result<Self> {
            Ok(Self(name.into()))
        }
        fn switch(&self) -> io::Result<()> {
            STATION.with_borrow_mut(|s| {
                s.switches.push(self.0.clone());
                s.input.clone_from(&self.0);
            });
            Ok(())
        }
        fn has_input(&self) -> io::Result<bool> {
            Ok(STATION.with_borrow(|s| s.input == self.0))
        }
    }

    fn begin() -> Trip<Desk> {
        STATION.set(Station { input: "Default".into(), ..Station::default() });
        let trip = Trip::prepare([0xab; 16]).unwrap();
        assert_eq!(trip.name, format!("CoyPair-{}", "ab".repeat(16)));
        STATION.with_borrow(|s| assert!(s.switches.is_empty()));
        trip
    }

    #[test]
    fn only_default_both_before_start_and_after_ready() {
        for input in ["Winlogon", "ScreenSaver", "some other desktop", ""] {
            let mut trip = begin();
            STATION.with_borrow_mut(|s| {
                s.input = input.into();
                s.refused = input.is_empty();
            });
            assert!(trip.show().is_err());
            drop(trip);
            assert!(Trip::<Desk>::prepare([0; 16]).is_err());
            STATION.with_borrow(|s| assert!(s.switches.is_empty()));
        }
    }

    #[test]
    fn goodbye_returns_once_even_if_the_program_does_not_answer() {
        let mut trip = begin();
        trip.show().unwrap();
        trip.leave();
        STATION.with_borrow(|s| assert_eq!(s.input, "Default"));
        drop(trip);
        STATION.with_borrow(|s| assert_eq!(s.switches.len(), 2));
    }

    #[test]
    fn a_panic_returns_but_never_switches_over_another_desktop() {
        for lock in [false, true] {
            let result = std::panic::catch_unwind(|| {
                let mut trip = begin();
                trip.show().unwrap();
                if lock {
                    STATION.with_borrow_mut(|s| s.input = "Winlogon".into());
                }
                panic!("screen task ended");
            });
            assert!(result.is_err());
            STATION.with_borrow(|s| assert_eq!(s.input, if lock { "Winlogon" } else { "Default" }));
        }
    }
}
