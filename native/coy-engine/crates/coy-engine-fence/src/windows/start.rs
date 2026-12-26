//! Starts the program once more, with less than this process has.
use std::ffi::{OsString, c_void};
use std::io::{self, Write};
use std::mem::size_of_val;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, IntoRawHandle, OwnedHandle};
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{
    DUPLICATE_SAME_ACCESS, DuplicateHandle, ERROR_ACCESS_DENIED, HANDLE, HANDLE_FLAG_INHERIT, INVALID_HANDLE_VALUE, SetHandleInformation, WAIT_OBJECT_0,
};
use windows_sys::Win32::System::Console::{GetStdHandle, STD_ERROR_HANDLE, STD_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE};
use windows_sys::Win32::System::Environment::GetCommandLineW;
use windows_sys::Win32::System::JobObjects::{
    CreateJobObjectW, JOB_OBJECT_LIMIT_ACTIVE_PROCESS, JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOB_OBJECT_UILIMIT_DESKTOP, JOB_OBJECT_UILIMIT_DISPLAYSETTINGS, JOB_OBJECT_UILIMIT_EXITWINDOWS, JOB_OBJECT_UILIMIT_GLOBALATOMS, JOB_OBJECT_UILIMIT_HANDLES,
    JOB_OBJECT_UILIMIT_READCLIPBOARD, JOB_OBJECT_UILIMIT_SYSTEMPARAMETERS, JOB_OBJECT_UILIMIT_WRITECLIPBOARD, JOBOBJECT_BASIC_UI_RESTRICTIONS,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOBOBJECTINFOCLASS, JobObjectBasicUIRestrictions, JobObjectExtendedLimitInformation, SetInformationJobObject,
};
use windows_sys::Win32::System::StationsAndDesktops::{
    CloseDesktop, CloseWindowStation, CreateDesktopW, CreateWindowStationW, GetProcessWindowStation, GetUserObjectInformationW, HDESK, HWINSTA,
    SetProcessWindowStation, UOI_NAME,
};
use windows_sys::Win32::System::Threading::{
    CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateEventW, CreateProcessAsUserW, DETACHED_PROCESS, DeleteProcThreadAttributeList,
    EXTENDED_STARTUPINFO_PRESENT, GetCurrentProcess, GetExitCodeProcess, INFINITE, InitializeProcThreadAttributeList,
    PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY, PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROC_THREAD_ATTRIBUTE_JOB_LIST, PROC_THREAD_ATTRIBUTE_MITIGATION_POLICY,
    PROCESS_INFORMATION, ResumeThread, STARTF_USESTDHANDLES, STARTUPINFOEXW, SetThreadToken, UpdateProcThreadAttribute, WaitForMultipleObjects,
    WaitForSingleObject,
};
use windows_sys::Win32::System::WindowsProgramming::PROCESS_CREATION_CHILD_PROCESS_RESTRICTED;

use super::names::{Rights, denies_the_others, wide, worked};
use super::token::{Person, Tokens, new_name};
use crate::Kind;

/// How long the second process may take until it says that it is behind the fence, in milliseconds. It does nothing before that but load. The core
/// waits for twenty seconds until it takes an engine for one that does not start, and the first process is to have time to go on alone.
const PATIENCE: u32 = 10_000;

/// What makes it harder to turn a fault of a program into one that does somebody else's will, of all that a program can live with that makes machine
/// code as it goes. The bits are Microsoft's, which has them in no list of constants (`UpdateProcThreadAttribute`).
pub const MITIGATIONS: u64 = {
    const ALWAYS_ON: u64 = 1;
    let ends_with_a_broken_heap = ALWAYS_ON << 12;
    let lies_anywhere = ALWAYS_ON << 16;
    let anywhere_in_a_terabyte = ALWAYS_ON << 20;
    // Libraries that Windows would load into every program that has a window: old input methods, and what others hook into it.
    let takes_no_extensions = ALWAYS_ON << 32;
    let loads_nothing_from_the_network = ALWAYS_ON << 52;
    // Nor what a process like itself has written.
    let loads_nothing_of_the_low_level = ALWAYS_ON << 56;
    ends_with_a_broken_heap | lies_anywhere | anywhere_in_a_terabyte | takes_no_extensions | loads_nothing_from_the_network | loads_nothing_of_the_low_level
};

const NO_WINDOWS_OF_OTHERS: u32 = JOB_OBJECT_UILIMIT_HANDLES
    | JOB_OBJECT_UILIMIT_READCLIPBOARD
    | JOB_OBJECT_UILIMIT_WRITECLIPBOARD
    | JOB_OBJECT_UILIMIT_SYSTEMPARAMETERS
    | JOB_OBJECT_UILIMIT_DISPLAYSETTINGS
    | JOB_OBJECT_UILIMIT_GLOBALATOMS
    | JOB_OBJECT_UILIMIT_DESKTOP
    | JOB_OBJECT_UILIMIT_EXITWINDOWS;

/// The second process, which is behind the fence.
pub struct Second {
    process: OwnedHandle,
    /// It ends when nobody holds this any more, so with this process.
    _job: OwnedHandle,
    _place: Place,
}

impl Second {
    #[cfg(feature = "around")]
    pub fn new(process: OwnedHandle, job: OwnedHandle, place: Place) -> Self {
        Self { process, _job: job, _place: place }
    }

    /// Waits for its end and gives the code that it ended with.
    pub fn wait(self) -> io::Result<i32> {
        let mut code = 0;
        // SAFETY: the process is open, and the place for the answer is there for the length of the call.
        unsafe {
            WaitForSingleObject(self.process.as_raw_handle(), INFINITE);
            worked(GetExitCodeProcess(self.process.as_raw_handle(), &raw mut code))?;
        }
        Ok(code as i32)
    }
}

/// Starts this program again with the same arguments, as the engine that `kind` says. `tell` puts into the variables of this process, which the second
/// one gets, how that one says that it has arrived. `read` is what it finds at its standard input; if there is none, it gets this one's.
pub fn again(person: &Person, kind: Kind, read: &[u8], tell: impl FnOnce(HANDLE)) -> io::Result<Second> {
    let name = new_name()?;
    // To the process, and to all that it makes. The other engines have the session's name as well, and could take this one's memory by it.
    let other = denies_the_others(kind, ";GA");
    let own = Rights::parse(&format!("D:(D;;GA;;;RC){other}(A;;GA;;;SY)(A;;GA;;;{})(A;;GA;;;{})(A;;GA;;;{name})", person.name, person.session))?;
    let tokens = person.tokens(kind, &name, &own)?;
    let place = Place::new(person, kind)?;

    let inherited = |handle: HANDLE| -> io::Result<OwnedHandle> {
        // SAFETY: the call only sets a mark on a handle, and one that is none is an error.
        worked(unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) })?;
        // SAFETY: the callers below have just been given the handle, and have given it away with this.
        Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
    };
    // SAFETY: an event without a name and with the rights of this process's own things, set by nobody yet.
    let event = unsafe { CreateEventW(null(), 1, 0, null()) };
    if event.is_null() {
        return Err(io::Error::last_os_error());
    }
    let arrived = inherited(event)?;
    let (mut line, input) = (None, if read.is_empty() { duplicate(STD_INPUT_HANDLE)? } else { None });
    let input = match input {
        None if !read.is_empty() => {
            let (reader, writer) = io::pipe()?;
            line = Some(writer);
            Some(inherited(OwnedHandle::from(reader).into_raw_handle())?)
        }
        input => input,
    };
    let streams = [input, duplicate(STD_OUTPUT_HANDLE)?, duplicate(STD_ERROR_HANDLE)?];
    tell(arrived.as_raw_handle());

    let start = Start { tokens: &tokens, own: &own, place: &place, streams: &streams, arrived: &arrived };
    // A job that keeps its processes away from the windows of others is what Windows may refuse to a process that is in a job already, and the core
    // keeps the engine in one. It does not have to be: the second process gets a place of its own, where there are no windows of others.
    let (process, job) = job(true).and_then(|job| start.with(&job)).or_else(|_| job(false).and_then(|job| start.with(&job)))?;
    drop(streams);
    if let Some(mut line) = line {
        // It may have ended, and then that is seen below.
        let _ = line.write_all(read);
    }
    let both = [arrived.as_raw_handle(), process.as_raw_handle()];
    // SAFETY: both are open, and the call is told that there are two.
    match unsafe { WaitForMultipleObjects(2, both.as_ptr(), 0, PATIENCE) } {
        WAIT_OBJECT_0 => Ok(Second { process, _job: job, _place: place }),
        // The end of the process, or nothing. Without its job it ends in any case.
        answer => {
            let code = if answer == WAIT_OBJECT_0 + 1 { Second { process, _job: job, _place: place }.wait().ok() } else { None };
            let how = code.map_or_else(|| "said nothing in time".into(), |code| format!("ended with {code:#x}"));
            Err(io::Error::other(format!("the process behind the fence {how}")))
        }
    }
}

/// A stream of this process for the second one, if there is one.
pub fn duplicate(stream: STD_HANDLE) -> io::Result<Option<OwnedHandle>> {
    let mut copy = null_mut();
    // SAFETY: both processes are this one, and the place for the answer is there for the length of the call.
    unsafe {
        let handle = GetStdHandle(stream);
        if handle.is_null() || handle == INVALID_HANDLE_VALUE {
            return Ok(None);
        }
        worked(DuplicateHandle(GetCurrentProcess(), handle, GetCurrentProcess(), &raw mut copy, 0, 1, DUPLICATE_SAME_ACCESS))?;
        Ok(Some(OwnedHandle::from_raw_handle(copy)))
    }
}

/// It holds one process, and ends it when this process ends.
fn job(keeps_from_windows: bool) -> io::Result<OwnedHandle> {
    // SAFETY: a job without a name and with the rights of this process's own things.
    let job = unsafe { CreateJobObjectW(null(), null()) };
    if job.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: it was made just now, and nobody else has it.
    let job = unsafe { OwnedHandle::from_raw_handle(job) };
    fn limit<T>(job: &OwnedHandle, what: JOBOBJECTINFOCLASS, to: &T) -> io::Result<()> {
        // SAFETY: both callers give the structure that belongs to `what`, and the call only reads it.
        worked(unsafe { SetInformationJobObject(job.as_raw_handle(), what, std::ptr::from_ref(to).cast(), size_of::<T>() as u32) })
    }
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags =
        JOB_OBJECT_LIMIT_ACTIVE_PROCESS | JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION;
    limits.BasicLimitInformation.ActiveProcessLimit = 1;
    limit(&job, JobObjectExtendedLimitInformation, &limits)?;
    if keeps_from_windows {
        limit(&job, JobObjectBasicUIRestrictions, &JOBOBJECT_BASIC_UI_RESTRICTIONS { UIRestrictionsClass: NO_WINDOWS_OF_OTHERS })?;
    }
    Ok(job)
}

struct Start<'a> {
    tokens: &'a Tokens,
    own: &'a Rights,
    place: &'a Place,
    streams: &'a [Option<OwnedHandle>; 3],
    arrived: &'a OwnedHandle,
}

impl Start<'_> {
    fn with(&self, job: &OwnedHandle) -> io::Result<(OwnedHandle, OwnedHandle)> {
        let streams = self.streams.each_ref().map(|stream| stream.as_ref().map_or(null_mut(), AsRawHandle::as_raw_handle));
        // Whatever else this process has open and was marked to be passed on stays here.
        let handles: Vec<HANDLE> = streams.into_iter().filter(|stream| !stream.is_null()).chain([self.arrived.as_raw_handle()]).collect();
        let (jobs, starts_nothing) = ([job.as_raw_handle()], PROCESS_CREATION_CHILD_PROCESS_RESTRICTED);
        let mut attributes = Attributes::new(4)?;
        attributes.add(PROC_THREAD_ATTRIBUTE_HANDLE_LIST, handles.as_slice())?;
        attributes.add(PROC_THREAD_ATTRIBUTE_JOB_LIST, jobs.as_slice())?;
        attributes.add(PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY, std::slice::from_ref(&starts_nothing))?;
        attributes.add(PROC_THREAD_ATTRIBUTE_MITIGATION_POLICY, std::slice::from_ref(&MITIGATIONS))?;

        let program = wide(std::env::current_exe()?.as_os_str());
        // SAFETY: the system keeps the line of arguments for as long as the process lives, and it ends with a zero.
        let mut arguments: Vec<u16> = unsafe {
            let line = GetCommandLineW();
            (0..).map(|at| *line.add(at)).take_while(|&letter| letter != 0).chain([0]).collect()
        };
        // A process holds on to the folder that it is in, and the system's is one that it may read.
        let folder = wide(&std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into()));
        let mut desktop = wide(&self.place.name);
        let mut start = STARTUPINFOEXW::default();
        start.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        start.StartupInfo.lpDesktop = desktop.as_mut_ptr();
        start.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        [start.StartupInfo.hStdInput, start.StartupInfo.hStdOutput, start.StartupInfo.hStdError] = streams;
        start.lpAttributeList = attributes.list();
        // No console: one would be another program to speak to.
        let flags = CREATE_SUSPENDED | CREATE_UNICODE_ENVIRONMENT | EXTENDED_STARTUPINFO_PRESENT | DETACHED_PROCESS;
        let (own, mut started) = (self.own.attributes(), PROCESS_INFORMATION::default());
        // SAFETY: every text ends with a zero, and the arguments may be written to. The attributes, and all that they point to, live until the end
        // of this function. No variables given means those of this process.
        worked(unsafe {
            CreateProcessAsUserW(
                self.tokens.kept.as_raw_handle(),
                program.as_ptr(),
                arguments.as_mut_ptr(),
                &raw const own,
                &raw const own,
                1,
                flags,
                null(),
                folder.as_ptr(),
                (&raw const start).cast(),
                &raw mut started,
            )
        })?;
        // SAFETY: the call has just given both, and nobody else has them.
        let (process, thread) = unsafe { (OwnedHandle::from_raw_handle(started.hProcess), OwnedHandle::from_raw_handle(started.hThread)) };
        let first = thread.as_raw_handle();
        // SAFETY: the thread and the token are open. It has not run yet, and is ended with its job if it never does.
        worked(unsafe { SetThreadToken(&raw const first, self.tokens.first.as_raw_handle()) })?;
        // SAFETY: the thread is open.
        if unsafe { ResumeThread(first) } == u32::MAX {
            return Err(io::Error::last_os_error());
        }
        Ok((process, job.try_clone()?))
    }
}

/// What a process is started with besides its program.
pub struct Attributes(Vec<u64>);

impl Attributes {
    pub fn new(count: u32) -> io::Result<Self> {
        let mut size = 0;
        // SAFETY: asked with no room, the call says how much there has to be.
        unsafe { InitializeProcThreadAttributeList(null_mut(), count, 0, &raw mut size) };
        let mut room = vec![0u64; size.div_ceil(8)];
        // SAFETY: the room is as large as the call has said.
        worked(unsafe { InitializeProcThreadAttributeList(room.as_mut_ptr().cast(), count, 0, &raw mut size) })?;
        Ok(Self(room))
    }

    pub fn list(&mut self) -> *mut c_void {
        self.0.as_mut_ptr().cast()
    }

    /// The values are not copied: they have to be there until the process is started.
    pub fn add<T>(&mut self, what: u32, values: &[T]) -> io::Result<()> {
        // SAFETY: the list was made for as many as are added, and the values are as long as the call is told.
        worked(unsafe { UpdateProcThreadAttribute(self.list(), 0, what as usize, values.as_ptr().cast(), size_of_val(values), null_mut(), null()) })
    }
}

impl Drop for Attributes {
    fn drop(&mut self) {
        // SAFETY: `new` gives none that was not made.
        unsafe { DeleteProcThreadAttributeList(self.list()) };
    }
}

/// A window station and a desktop for the second process alone. The clipboard belongs to a station, and a program can only reach windows, and see
/// what is on the screen, on its own desktop.
pub struct Place {
    station: HWINSTA,
    desktop: HDESK,
    /// As a process is told it.
    pub name: OsString,
}

impl Place {
    pub fn new(person: &Person, kind: Kind) -> io::Result<Self> {
        /// What this process needs of the station: to look at it, and to put a desktop there. GENERIC_READ and WINSTA_CREATEDESKTOP; the other is
        /// WINSTA_READATTRIBUTES in the place of the first, for a station that is there already.
        const WANTED: [u32; 2] = [0x8000_0000 | 0x8, 0x2 | 0x8];
        const EVERYTHING: u32 = 0x1000_0000;
        let open = format!("(A;;GA;;;SY)(A;;GA;;;{})(A;;GA;;;{})S:(ML;;NW;;;LW)", person.name, person.session);
        // The station is one for all engines, as is said below, and whichever comes first makes it. The desktop is this one's alone.
        let (of_station, of_desktop) = (Rights::parse(&format!("D:{open}"))?, Rights::parse(&format!("D:{}{open}", denies_the_others(kind, ";GA")))?);
        let (attributes, of_desktop) = (of_station.attributes(), of_desktop.attributes());
        let mut place = Self { station: null_mut(), desktop: null_mut(), name: OsString::new() };
        for wanted in WANTED {
            // Only administrators may choose the name. Without one the system makes it from the person's session, so all such stations of this
            // session are one: Chromium has its own processes there too.
            // SAFETY: the rights are there for the length of the call.
            place.station = unsafe { CreateWindowStationW(null(), 0, wanted, &raw const attributes) };
            if !place.station.is_null() || io::Error::last_os_error().raw_os_error() != Some(ERROR_ACCESS_DENIED as i32) {
                break;
            }
        }
        if place.station.is_null() {
            return Err(io::Error::last_os_error());
        }
        let desktop = OsString::from(format!("coy-engine-{}", std::process::id()));
        // SAFETY: a desktop is put where the process is, so it goes there and comes back before anything else is done. Its window stays where it
        // is. The name ends with a zero, and the rights are there for the length of the call.
        unsafe {
            let before = GetProcessWindowStation();
            worked(SetProcessWindowStation(place.station))?;
            place.desktop = CreateDesktopW(wide(&desktop).as_ptr(), null(), null(), 0, EVERYTHING, &raw const of_desktop);
            let made = if place.desktop.is_null() { Err(io::Error::last_os_error()) } else { Ok(()) };
            worked(SetProcessWindowStation(before))?;
            made?;
        }
        place.name = name_of(place.station)?;
        place.name.push(r"\");
        place.name.push(desktop);
        Ok(place)
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        // SAFETY: both were made by this process, which uses neither. Each stays as long as another process does.
        unsafe {
            if !self.desktop.is_null() {
                CloseDesktop(self.desktop);
            }
            if !self.station.is_null() {
                CloseWindowStation(self.station);
            }
        }
    }
}

/// What a window station is called.
pub fn name_of(station: HWINSTA) -> io::Result<OsString> {
    let (mut name, mut needed) = ([0u16; 256], 0);
    // SAFETY: the room is as large as the call is told.
    worked(unsafe { GetUserObjectInformationW(station.cast(), UOI_NAME, name.as_mut_ptr().cast(), size_of_val(&name) as u32, &raw mut needed) })?;
    let length = name.iter().position(|&letter| letter == 0).unwrap_or(name.len());
    Ok(OsString::from_wide(&name[..length]))
}
