//! Windows: a process has the rights that its token gives it when it is made, and cannot give one up later. So the process that the core has started
//! makes ready what the engine needs and starts the same program a second time, with a token that has less (`token.rs`), at the low level, in a job,
//! and on a desktop of its own (`start.rs`). It waits for that one and ends with it.
//!
//! The engine's own folders are opened to that token by name (`grounds.rs`), and the other engines' are shut to it by name (`names.rs`). It is
//! not an AppContainer, which Windows would cut off from `localhost`.
#[cfg(feature = "around")]
mod around;
pub mod child;
mod entries;
mod grounds;
mod job;
mod lure;
mod names;
mod start;
mod token;

use std::io;
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use std::path::PathBuf;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::Globalization::GetUserDefaultLocaleName;
use windows_sys::Win32::Security::RevertToSelf;
use windows_sys::Win32::System::JobObjects::{
    JOB_OBJECT_LIMIT_ACTIVE_PROCESS, JOBOBJECT_BASIC_UI_RESTRICTIONS, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOBOBJECTINFOCLASS, JobObjectBasicUIRestrictions,
    JobObjectExtendedLimitInformation, QueryInformationJobObject,
};
use windows_sys::Win32::System::Registry::RegDisablePredefinedCache;
use windows_sys::Win32::System::Threading::{ProcessStrictHandleCheckPolicy, SetEvent, SetProcessMitigationPolicy};

use crate::{Bait, Grounds, Unfenced};
#[cfg(feature = "around")]
pub use around::{How, around, held};
pub use lure::Lure;
use names::worked;

/// The variable by which the second process knows that it is one, and what it has to know of the first: the event with which it says that it has
/// arrived, the window that it tries to reach, and the number of that process.
const TOLD: &str = "COY_ENGINE_FENCE";

struct Arrival {
    event: usize,
    window: usize,
    process: u32,
}

impl Arrival {
    fn told() -> Option<Self> {
        let told = std::env::var(TOLD).ok()?;
        let mut parts = told.split(' ');
        let arrival = Self { event: parts.next()?.parse().ok()?, window: parts.next()?.parse().ok()?, process: parts.next()?.parse().ok()? };
        parts.next().is_none().then_some(arrival)
    }
}

/// Nothing: what a process has open is passed on by name only (`start.rs`).
pub fn prepare() -> Result<(), Unfenced> {
    Ok(())
}

/// Whether this is the second process.
pub fn is_within() -> bool {
    Arrival::told().is_some() && token::is_fenced()
}

pub fn temp() -> PathBuf {
    std::env::temp_dir()
}

pub fn enter(own: &Grounds, bait: &Bait, read: &[u8]) -> Result<String, Unfenced> {
    let said = |what: &'static str| move |error: io::Error| Unfenced(format!("{what}: {error}"));
    if let Some(arrival) = Arrival::told() {
        // Whoever has set the variable: without the token this is no second process, and it does not make a third.
        if !token::is_fenced() {
            return Err(Unfenced(format!("the process has {TOLD} and not the rights that go with it")));
        }
        return Ok(arrive(&arrival).unwrap_or_else(|error| {
            // It is neither the one nor the other. The first process sees it end, and goes on without a fence.
            eprintln!("WARN the second process cannot go behind the fence: {error}");
            std::process::exit(1)
        }));
    }
    let person = token::Person::of_this_process().map_err(said("the process does not know who it is"))?;
    grounds::close(bait.file(), &person).map_err(said("the file to try the fence with cannot be closed to others"))?;
    grounds::open(own, &person).map_err(said("the engine's folders cannot be opened to it"))?;
    grounds::open_what_it_loads(&person);
    let window = bait.lure().window();
    let tell = |event: HANDLE| {
        // SAFETY: on Windows a variable may be set at any time.
        unsafe { std::env::set_var(TOLD, format!("{} {window} {}", event as usize, std::process::id())) };
    };
    let second = start::again(&person, own.kind, read, tell);
    // SAFETY: as above.
    unsafe { std::env::remove_var(TOLD) };
    let code = second.and_then(start::Second::wait).map_err(said("the program does not start behind the fence"))?;
    std::process::exit(code)
}

/// The second process gives up what its first thread had for the start, and what it may have opened with that. From here on it is behind the fence.
fn arrive(arrival: &Arrival) -> io::Result<String> {
    // SAFETY: none of these is given memory but the last, which gets a place for the name of a language that is as long as it is told.
    unsafe {
        worked(RevertToSelf())?;
        // The person's settings may be open still, for whoever asks for them next.
        let forgotten = RegDisablePredefinedCache();
        if forgotten != 0 {
            return Err(io::Error::from_raw_os_error(forgotten as i32));
        }
        // From now on a program that uses a handle it does not have ends there. While libraries were being loaded it was too soon for that.
        let strictly: u32 = 0b11;
        worked(SetProcessMitigationPolicy(ProcessStrictHandleCheckPolicy, (&raw const strictly).cast(), size_of::<u32>()))?;
        // The person's language is among those settings. The system remembers it for the process once it was asked, and only now does it.
        let mut name = [0u16; 85];
        GetUserDefaultLocaleName(name.as_mut_ptr(), name.len() as i32);
    }
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    about_its_job(JobObjectExtendedLimitInformation, &mut limits)?;
    if limits.BasicLimitInformation.LimitFlags & JOB_OBJECT_LIMIT_ACTIVE_PROCESS == 0 {
        return Err(io::Error::other("the process is in no job that keeps it from starting others"));
    }
    // For the log alone.
    let mut windows = JOBOBJECT_BASIC_UI_RESTRICTIONS::default();
    let _ = about_its_job(JobObjectBasicUIRestrictions, &mut windows);
    // SAFETY: the first process has passed this handle on for this alone, and it is closed when this is done.
    let event = unsafe { OwnedHandle::from_raw_handle(arrival.event as HANDLE) };
    // SAFETY: it is open.
    worked(unsafe { SetEvent(std::os::windows::io::AsRawHandle::as_raw_handle(&event)) })?;
    // Its desktop keeps it from them in either case (`start.rs`).
    let job = if windows.UIRestrictionsClass == 0 { "a job that says nothing of windows" } else { "a job" };
    Ok(format!("a restricted token at the low level, {job} and a desktop of its own"))
}

fn about_its_job<T>(what: JOBOBJECTINFOCLASS, answer: &mut T) -> io::Result<()> {
    // SAFETY: both callers give the structure that belongs to the question. No job named means the one that this process is in.
    worked(unsafe { QueryInformationJobObject(null_mut(), what, std::ptr::from_mut(answer).cast(), size_of::<T>() as u32, null_mut()) })
}
