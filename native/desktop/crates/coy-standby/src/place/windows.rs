//! Where the Coy that runs is reached on Windows: a pipe that belongs to this person, and that nobody else can open. It is gone with whoever made
//! it. All programs of a computer share the names of pipes, so whoever calls looks whose the pipe is.
use std::fs::File;
use std::io::{self, ErrorKind};
use std::os::windows::fs::OpenOptionsExt as _;
use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle};
use std::path::Path;
use std::ptr::null_mut;
use std::time::Duration;

use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, INVALID_HANDLE_VALUE, LocalFree};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, GetSecurityInfo, SDDL_REVISION_1, SE_KERNEL_OBJECT,
};
use windows_sys::Win32::Security::{
    GetTokenInformation, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER, TokenUser,
};
use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX, SECURITY_IDENTIFICATION};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeServerProcessId, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES,
    PIPE_WAIT,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

/// What one side may have said before the other has read it.
const ROOM: u32 = 64 * 1024;

/// The line to the other side.
pub type Line = File;

pub enum Call {
    Answered(Line),
    /// Somebody is there, and cannot take a call at the moment.
    Busy,
    Nobody,
}

pub struct Place {
    name: String,
}

impl Place {
    pub fn of(folder: &Path) -> Self {
        Self { name: format!(r"\\.\pipe\{}", crate::gate::name_of(folder)) }
    }

    pub fn call(&self) -> Call {
        // Whoever has made the pipe may learn who calls, and nothing more.
        match File::options().read(true).write(true).security_qos_flags(SECURITY_IDENTIFICATION).open(&self.name) {
            Ok(line) if is_ours(&line).unwrap_or(false) => Call::Answered(line),
            Err(error) if error.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) => Call::Busy,
            _ => Call::Nobody,
        }
    }

    /// Opens the place, for whoever holds the lock.
    pub fn open(&self) -> io::Result<Listener> {
        self.open_as_the_lock()
    }

    /// Opens the place where the folder knows no locks. The system lets one alone make the first pipe of a name. `AddrInUse` says that somebody
    /// has it.
    pub fn open_as_the_lock(&self) -> io::Result<Listener> {
        let person = person()?;
        let first = pipe(&self.name, &person, FILE_FLAG_FIRST_PIPE_INSTANCE)
            .map_err(|error| if error.raw_os_error() == Some(ERROR_ACCESS_DENIED as i32) { ErrorKind::AddrInUse.into() } else { error })?;
        Ok(Listener { name: self.name.clone(), person, free: Some(first) })
    }
}

/// Each line has a pipe of its own, and one more waits for the next call.
pub struct Listener {
    name: String,
    person: String,
    free: Option<File>,
}

impl Listener {
    /// The next start that calls. One that says nothing keeps its line until it ends, and nobody else waits for it.
    pub fn next(&mut self) -> io::Result<Line> {
        let line = self.free.take().map_or_else(|| pipe(&self.name, &self.person, 0), Ok)?;
        // SAFETY: the handle is open, and was made without what the second argument is for.
        let called = if unsafe { ConnectNamedPipe(line.as_raw_handle(), null_mut()) } != 0 { Ok(()) } else { Err(io::Error::last_os_error()) };
        // Before this one can go: as long as there is a pipe, nobody else can make the first one.
        self.free = pipe(&self.name, &self.person, 0).ok();
        match called {
            // Somebody was faster than the call before.
            Err(error) if error.raw_os_error() != Some(ERROR_PIPE_CONNECTED as i32) => Err(error),
            _ => Ok(line),
        }
    }

    pub fn closer(&self) -> io::Result<Closer> {
        Ok(Closer { name: self.name.clone() })
    }
}

/// Closes the place while a thread waits there for the next call.
pub struct Closer {
    name: String,
}

impl Closer {
    /// The thread hears of it by a call.
    pub fn close(&self) {
        for _ in 0..20 {
            match File::options().read(true).write(true).open(&self.name) {
                Err(error) if error.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) => std::thread::sleep(Duration::from_millis(10)),
                _ => return,
            }
        }
    }
}

/// The process on the other side of a line that this one called.
pub fn process_of(line: &Line) -> Option<u32> {
    let mut process = 0;
    // SAFETY: the handle is open, and `process` has room for the number.
    let told = unsafe { GetNamedPipeServerProcessId(line.as_raw_handle(), &mut process) };
    (told != 0 && process != 0).then_some(process)
}

fn pipe(name: &str, person: &str, first: u32) -> io::Result<File> {
    let rights = Rights::of(person)?;
    let attributes = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: rights.0,
        // The core outlives the desktop, and must not have it.
        bInheritHandle: 0,
    };
    let mode = PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS;
    // SAFETY: the name ends with a zero, and the attributes and what they point to live until the call is over.
    let pipe = unsafe { CreateNamedPipeW(wide(name).as_ptr(), PIPE_ACCESS_DUPLEX | first, mode, PIPE_UNLIMITED_INSTANCES, ROOM, ROOM, 0, &attributes) };
    if pipe == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the handle was just made, and nobody else closes it.
    Ok(unsafe { OwnedHandle::from_raw_handle(pipe) }.into())
}

/// Who owns a thing, and what they may do with it. Nobody else may do anything.
struct Rights(PSECURITY_DESCRIPTOR);

impl Rights {
    fn of(person: &str) -> io::Result<Self> {
        let (text, mut rights) = (wide(&format!("O:{person}D:P(A;;GA;;;{person})")), null_mut());
        // SAFETY: the text ends with a zero, and `rights` has room for where the answer lies.
        let made = unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(text.as_ptr(), SDDL_REVISION_1, &mut rights, null_mut()) };
        if made != 0 { Ok(Self(rights)) } else { Err(io::Error::last_os_error()) }
    }
}

impl Drop for Rights {
    fn drop(&mut self) {
        // SAFETY: Windows has made it for this one.
        unsafe { LocalFree(self.0) };
    }
}

fn is_ours(line: &Line) -> io::Result<bool> {
    let (mut owner, mut rights): (PSID, _) = (null_mut(), null_mut());
    let nothing = null_mut();
    // SAFETY: the handle is open, and there is room for both answers. The others are not asked for.
    let error = unsafe {
        GetSecurityInfo(line.as_raw_handle(), SE_KERNEL_OBJECT, OWNER_SECURITY_INFORMATION, &mut owner, nothing, null_mut(), null_mut(), &mut rights)
    };
    if error != 0 {
        return Err(io::Error::from_raw_os_error(error as i32));
    }
    let _rights = Rights(rights);
    Ok(name(owner)? == person()?)
}

/// The person that this process belongs to, by the name that Windows has for them.
fn person() -> io::Result<String> {
    let mut token = null_mut();
    // SAFETY: the process's own handle needs no closing, and `token` has room for the answer.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the handle was just opened, and nobody else closes it.
    let token = unsafe { OwnedHandle::from_raw_handle(token) };
    // A number at the front, and behind it what that points to. Numbers of eight bytes, so that it lies as Windows wants it.
    let mut user = [0_u64; 32];
    let mut length = 0;
    // SAFETY: the handle is open, and `user` has as much room as is said.
    if unsafe { GetTokenInformation(token.as_raw_handle(), TokenUser, user.as_mut_ptr().cast(), size_of_val(&user) as u32, &mut length) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: Windows has written this there.
    name(unsafe { (*user.as_ptr().cast::<TOKEN_USER>()).User.Sid })
}

fn name(person: PSID) -> io::Result<String> {
    let mut text = null_mut();
    // SAFETY: the caller has it from Windows, and `text` has room for where the answer lies.
    if unsafe { ConvertSidToStringSidW(person, &mut text) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the text is there and ends with a zero.
    let name = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(text, (0..).take_while(|&at| *text.add(at) != 0).count()) });
    // SAFETY: the text was made for this call and is copied by now.
    unsafe { LocalFree(text.cast()) };
    Ok(name)
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pipe_is_known_by_the_person_it_belongs_to() {
        let folder = tempfile::tempdir().unwrap();
        let place = Place::of(folder.path());
        assert!(matches!(place.call(), Call::Nobody));
        let _open = place.open().unwrap();
        assert!(person().unwrap().starts_with("S-1-5-"));
        let line = File::options().read(true).write(true).open(&place.name).unwrap();
        assert!(is_ours(&line).unwrap());
        assert_eq!(process_of(&line), Some(std::process::id()));
        assert_eq!(place.open().err().unwrap().kind(), ErrorKind::AddrInUse, "there is one first pipe of a name");
    }
}
