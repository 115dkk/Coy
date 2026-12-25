//! Where the Coy that runs is reached on Linux: a socket in the folder, which nobody else can open. The file outlives whoever made it, so only
//! the one who holds the lock takes an old one away.
use std::fs::{File, Permissions};
use std::io::{self, ErrorKind};
use std::os::fd::AsRawFd as _;
use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

const SOCKET: &str = "desktop.sock";
/// So long the one that runs waits for what a start has to say. It says that at once.
const AT_ONCE: Duration = Duration::from_secs(5);

/// The line to the other side.
pub type Line = UnixStream;

pub enum Call {
    Answered(Line),
    /// Somebody is there, and cannot take a call at the moment.
    #[allow(dead_code, reason = "only Windows says so")]
    Busy,
    Nobody,
}

pub struct Place {
    folder: PathBuf,
    /// Its name among the sockets that lie in no folder and are gone with their program.
    #[cfg(target_os = "linux")]
    name: String,
}

impl Place {
    pub fn of(folder: &Path) -> Self {
        Self {
            #[cfg(target_os = "linux")]
            name: crate::gate::name_of(folder),
            folder: folder.to_owned(),
        }
    }

    pub fn call(&self) -> Call {
        let line = self.at(|path| UnixStream::connect(path)).or_else(|_| self.call_by_name());
        line.ok().filter(is_ours).map_or(Call::Nobody, Call::Answered)
    }

    /// Opens the place, for whoever holds the lock. Nobody else is reached there, so a socket that is still in the way was left over.
    pub fn open(&self) -> io::Result<Listener> {
        let opened = self.at(|path| {
            match std::fs::remove_file(path) {
                Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
                _ => {}
            }
            let socket = UnixListener::bind(path)?;
            std::fs::set_permissions(path, Permissions::from_mode(0o600))?;
            Ok(socket)
        });
        match opened {
            Ok(socket) => Ok(Listener { socket, file: Some(self.folder.join(SOCKET)) }),
            // The folder takes no sockets.
            Err(error) => self.open_as_the_lock().map_err(|_| error),
        }
    }

    /// Opens the place where the folder knows no locks. The system gives such a name to one alone, and takes it back when that one ends.
    /// `AddrInUse` says that somebody has it.
    #[cfg(target_os = "linux")]
    pub fn open_as_the_lock(&self) -> io::Result<Listener> {
        use std::os::linux::net::SocketAddrExt as _;
        let address = std::os::unix::net::SocketAddr::from_abstract_name(&self.name)?;
        Ok(Listener { socket: UnixListener::bind_addr(&address)?, file: None })
    }

    #[cfg(not(target_os = "linux"))]
    pub fn open_as_the_lock(&self) -> io::Result<Listener> {
        Err(ErrorKind::Unsupported.into())
    }

    #[cfg(target_os = "linux")]
    fn call_by_name(&self) -> io::Result<Line> {
        use std::os::linux::net::SocketAddrExt as _;
        UnixStream::connect_addr(&std::os::unix::net::SocketAddr::from_abstract_name(&self.name)?)
    }

    #[cfg(not(target_os = "linux"))]
    fn call_by_name(&self) -> io::Result<Line> {
        Err(ErrorKind::Unsupported.into())
    }

    /// The address of a socket has room for a hundred bytes, and the folder can lie deeper. By way of the open folder it is always short.
    fn at<T>(&self, act: impl Fn(&Path) -> io::Result<T>) -> io::Result<T> {
        let path = self.folder.join(SOCKET);
        if path.as_os_str().len() <= 100 {
            return act(&path);
        }
        let folder = File::open(&self.folder)?;
        act(&PathBuf::from(format!("/proc/self/fd/{}/{SOCKET}", folder.as_raw_fd())))
    }
}

pub struct Listener {
    socket: UnixListener,
    file: Option<PathBuf>,
}

impl Listener {
    /// The next start that calls.
    pub fn next(&mut self) -> io::Result<Line> {
        let (line, _) = self.socket.accept()?;
        if !is_ours(&line) {
            return Err(ErrorKind::PermissionDenied.into());
        }
        line.set_read_timeout(Some(AT_ONCE))?;
        Ok(line)
    }

    pub fn closer(&self) -> io::Result<Closer> {
        Ok(Closer { socket: self.socket.try_clone()?, file: self.file.clone() })
    }
}

/// Closes the place while a thread waits there for the next call.
pub struct Closer {
    socket: UnixListener,
    file: Option<PathBuf>,
}

impl Closer {
    pub fn close(&self) {
        // The one who holds the lock made it.
        if let Some(file) = &self.file {
            let _ = std::fs::remove_file(file);
        }
        // SAFETY: the socket is open. Whoever waits for a call there hears that none will come.
        unsafe { libc::shutdown(self.socket.as_raw_fd(), libc::SHUT_RDWR) };
    }
}

/// The process on the other side of a line that this one called.
pub fn process_of(line: &Line) -> Option<u32> {
    other_side(line).map(|(_, process)| process).filter(|process| *process != 0)
}

/// Whether the same person is on the other side. The names that lie in no folder are open to everybody.
fn is_ours(line: &Line) -> bool {
    // SAFETY: the call takes nothing.
    other_side(line).is_none_or(|(person, _)| person == unsafe { libc::geteuid() })
}

#[cfg(target_os = "linux")]
fn other_side(line: &Line) -> Option<(u32, u32)> {
    let mut other = libc::ucred { pid: 0, uid: u32::MAX, gid: u32::MAX };
    let mut size = size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: the socket is open, and `size` is how much `other` has room for.
    let told = unsafe { libc::getsockopt(line.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PEERCRED, (&raw mut other).cast(), &mut size) };
    // Nobody has this number, so a side that is not told is not ours.
    if told == 0 { Some((other.uid, other.pid.try_into().unwrap_or(0))) } else { Some((u32::MAX, 0)) }
}

#[cfg(not(target_os = "linux"))]
fn other_side(_: &Line) -> Option<(u32, u32)> {
    None
}
