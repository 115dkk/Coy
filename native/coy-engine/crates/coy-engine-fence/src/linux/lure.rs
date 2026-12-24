//! What there is to try on Linux beside files.
use std::fs::{self, Permissions};
use std::io;
use std::os::linux::net::SocketAddrExt;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{SocketAddr, UnixListener, UnixStream};
use std::os::unix::process::parent_id;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::Try;

/// Two sockets that somebody listens at, one with a name in a folder and one without a folder.
#[derive(Debug)]
pub struct Lure {
    /// None where the name would be longer than one of a socket can be, and on a disk that has no sockets.
    named: Option<(PathBuf, UnixListener)>,
    abstract_: (SocketAddr, UnixListener),
}

impl Lure {
    pub fn laid(folder: &Path) -> io::Result<Self> {
        let path = folder.join("socket");
        // The one before this has left it there.
        let _ = fs::remove_file(&path);
        let named = UnixListener::bind(&path).ok().map(|listener| (path, listener));
        let name = SocketAddr::from_abstract_name(format!("coy-fence-{}", std::process::id()))?;
        let listener = UnixListener::bind_addr(&name)?;
        Ok(Self { named, abstract_: (name, listener) })
    }

    pub fn tries(&self, file: &Path) -> Vec<Try> {
        let mut tries = vec![
            Try { what: "start a program", worked: starts() },
            Try { what: "read what the program that started it was given", worked: fs::read(format!("/proc/{}/environ", parent_id())).is_ok() },
            Try { what: "trace the program that started it", worked: traces(parent_id()) },
            Try { what: "end the program that started it", worked: signals(parent_id()) },
            Try { what: "speak to a program by an abstract name", worked: UnixStream::connect_addr(&self.abstract_.0).is_ok() },
            Try { what: "let others read a file of the person's", worked: fs::set_permissions(file, Permissions::from_mode(0o600)).is_ok() },
            Try { what: "take rights in a system of its own", worked: takes_rights() },
        ];
        if let Some((path, _)) = &self.named {
            tries.push(Try { what: "speak to a program by its name", worked: UnixStream::connect(path).is_ok() });
        }
        tries
    }
}

fn starts() -> bool {
    Command::new("/bin/sh").args(["-c", "exit 0"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok()
}

fn traces(process: u32) -> bool {
    let process = process as libc::pid_t;
    // SAFETY: none of these calls is given memory. A process that was taken hold of is stopped for a moment, since only then can it be let go.
    unsafe {
        let none = std::ptr::null_mut::<libc::c_void>();
        if libc::ptrace(libc::PTRACE_SEIZE, process, none, none) != 0 {
            return false;
        }
        libc::ptrace(libc::PTRACE_INTERRUPT, process, none, none);
        libc::waitpid(process, std::ptr::null_mut(), libc::__WALL);
        libc::ptrace(libc::PTRACE_DETACH, process, none, none);
    }
    true
}

/// Asks whether it might, and sends nothing.
fn signals(process: u32) -> bool {
    // SAFETY: no memory is involved, and the signal 0 is none.
    unsafe { libc::kill(process as libc::pid_t, 0) == 0 }
}

/// The first step of most ways out: a system of its own, in which the process is root.
fn takes_rights() -> bool {
    // SAFETY: no memory is involved. Where it works there was no fence, and the process goes on with the files that it had.
    unsafe { libc::unshare(libc::CLONE_NEWUSER) == 0 }
}
