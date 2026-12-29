//! Linux: Landlock says which files the process may open, and a filter says which calls it may make to the system at all.
//!
//! Neither would be enough. Landlock knows nothing of starting programs that may be read, of rights and times of files, and before its ninth
//! version nothing of sockets with a name, through which the session's bus starts programs for whoever asks. A filter sees the numbers that a call
//! is made with, and no path.
mod filter;
mod grounds;
mod lure;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use landlock::{
    ABI, Access, AccessFs, AccessNet, BitFlags, CompatLevel, Compatible, NetPort, PathBeneath, PathFd, Ruleset, RulesetAttr, RulesetCreated,
    RulesetCreatedAttr, RulesetStatus, Scope, make_bitflags,
};

use crate::{Bait, Grounds, Kind, Unfenced};
pub use lure::Lure;

/// What this was written for and tried with. A kernel with an older one does without what is new in this one, and a newer one changes nothing.
const NEWEST: ABI = ABI::V9;

type Files = BitFlags<AccessFs>;
const READ: Files = make_bitflags!(AccessFs::{ReadFile | ReadDir});
/// All that a file can have. The system takes no right of a folder for one.
const OF_FILES: Files = make_bitflags!(AccessFs::{ReadFile | WriteFile | Truncate | Execute});
/// No link to another place, no socket and no device: whoever else looks into the folder finds files and folders.
const SHARE: Files = make_bitflags!(AccessFs::{ReadFile | ReadDir | WriteFile | RemoveFile | RemoveDir | MakeReg | MakeDir});
const WRITE: Files = make_bitflags!(AccessFs::{ReadFile | ReadDir | WriteFile | RemoveFile | RemoveDir | MakeReg | MakeDir | Refer | Truncate});

pub fn is_within() -> bool {
    false
}

/// The one that all programs share, wherever the engine's own is.
pub fn temp() -> PathBuf {
    "/tmp".into()
}

pub fn enter(own: &Grounds, _: &Bait, _: &[u8]) -> Result<String, Unfenced> {
    fence(own, None, None)
}

/// The fence around `program`, which this process becomes next: nothing else can be started, and that one again and again.
#[cfg(feature = "around")]
pub fn enter_around(own: &Grounds, program: &Path) -> Result<String, Unfenced> {
    fence(own, Some(program), None)
}

/// Looks whether there can be a fence, before anything is given up: a system that lacks one half of it does not get the other.
pub fn prepare() -> Result<(), Unfenced> {
    let threads = fs::read_dir("/proc/self/task").map_err(|error| Unfenced(format!("the process does not know its threads: {error}")))?.count();
    if threads != 1 {
        return Err(Unfenced(format!("the process has {threads} threads already, and Landlock would hold one of them")));
    }
    landlock_version()?;
    filter::is_there()?;
    close_all_but_the_streams()
}

fn fence(own: &Grounds, around: Option<&Path>, port: Option<u16>) -> Result<String, Unfenced> {
    let version = landlock_version()?;
    let scoped_kill = port.is_some() && matches!(own.kind, Kind::Gecko | Kind::AgentGecko) && version >= 6;
    let rules = rules(own, around, port, scoped_kill).map_err(|error| Unfenced(format!("the rules of Landlock cannot be made: {error}")))?;
    give_up_capabilities()?;
    let status = rules.restrict_self().map_err(|error| Unfenced(format!("Landlock does not take the rules: {error}")))?;
    if status.ruleset == RulesetStatus::NotEnforced || !status.no_new_privs {
        return Err(Unfenced("Landlock has taken the rules and does not hold to them".into()));
    }
    filter::enter(around.is_some(), port.is_some(), scoped_kill)?;
    Ok(format!("Landlock {version} and a filter for system calls"))
}

fn failed(what: &str) -> Unfenced {
    Unfenced(format!("{what}: {}", io::Error::last_os_error()))
}

fn landlock_version() -> Result<i64, Unfenced> {
    /// LANDLOCK_CREATE_RULESET_VERSION
    const VERSION: libc::c_uint = 1;
    // SAFETY: asked for its version, the call takes neither a pointer nor a length and changes nothing.
    let version = unsafe { libc::syscall(libc::SYS_landlock_create_ruleset, std::ptr::null::<libc::c_void>(), 0usize, VERSION) };
    if version > 0 {
        return Ok(version);
    }
    Err(Unfenced(match io::Error::last_os_error().raw_os_error() {
        Some(libc::ENOSYS) => "this kernel has no Landlock (Linux 5.13 and later do)".into(),
        Some(libc::EOPNOTSUPP) => "Landlock is switched off in this kernel (the `lsm=` of its start line)".into(),
        _ => format!("the kernel does not say which Landlock it has: {}", io::Error::last_os_error()),
    }))
}

fn rules(own: &Grounds, around: Option<&Path>, port: Option<u16>, scoped_kill: bool) -> Result<RulesetCreated, Box<dyn std::error::Error>> {
    let rules = Ruleset::default()
        // The first version is asked for in earnest, and what came later where it is there.
        .set_compatibility(CompatLevel::HardRequirement)
        .handle_access(AccessFs::from_all(ABI::V1))?
        .set_compatibility(CompatLevel::BestEffort)
        .handle_access(AccessFs::from_all(NEWEST))?
        .handle_access(AccessNet::BindTcp)?
        .scope(Scope::from_all(NEWEST))?;
    // Only give up the filter's check on kill if the kernel takes this rule in its place.
    let rules = if scoped_kill {
        rules.set_compatibility(CompatLevel::HardRequirement).scope(Scope::Signal)?.set_compatibility(CompatLevel::BestEffort)
    } else {
        rules
    };
    let rules = if port.is_some() { rules.handle_access(AccessNet::ConnectTcp)? } else { rules };
    let mut rules = rules
        .create()?
        // The process tries what it may not at every start. That is nothing for the system's journal.
        .log_same_exec(false)?;
    rules = match port {
        Some(port) => rules.add_rule(NetPort::new(port, AccessNet::ConnectTcp))?,
        // It listens where the system finds room, for the desktops. A port that it chose could be the one that a page of the person's is on.
        None => rules.add_rule(NetPort::new(0, AccessNet::BindTcp))?,
    };
    let mut allow = |path: PathBuf, rights: Files, needed: bool| -> Result<(), Box<dyn std::error::Error>> {
        // Most systems lack some of what others have.
        let open = match PathFd::new(&path) {
            Ok(open) => open,
            Err(error) if needed => return Err(error.into()),
            Err(_) => return Ok(()),
        };
        let rights = if path.is_dir() { rights } else { rights & OF_FILES };
        (&mut rules).add_rule(PathBeneath::new(&open, rights))?;
        if path.starts_with("/proc") {
            // The rule is for the file that is there now. The system makes files here as they are asked for, and another one, which no rule
            // knows, when it needed the room meanwhile. One that is open stays.
            std::mem::forget(open);
        }
        Ok(())
    };
    for path in grounds::to_read(port.is_none()) {
        allow(path, READ, false)?;
    }
    if port.is_some() {
        // Each new process has a different /proc/self. The C library finds its stack there.
        allow("/proc".into(), READ, true)?;
    }
    allow("/dev/null".into(), READ | AccessFs::WriteFile, false)?;
    for (folders, rights) in [(&own.read, READ), (&own.share, SHARE), (&own.write, WRITE)] {
        for folder in folders {
            allow(folder.clone(), rights, true)?;
        }
    }
    if let Some(program) = around {
        // The program, and the one that loads its libraries.
        for path in [program, "/lib64/ld-linux-x86-64.so.2".as_ref(), "/lib/ld-linux-aarch64.so.1".as_ref()] {
            allow(path.to_owned(), READ | AccessFs::Execute, path == program)?;
        }
    }
    Ok(rules)
}

/// Whatever the core has passed on without knowing. The fence says what may be opened, and nothing of what is open.
fn close_all_but_the_streams() -> Result<(), Unfenced> {
    // SAFETY: the caller of `enter` was told that these are closed, this crate has opened none yet, and there is no other thread.
    let closed = unsafe { libc::syscall(libc::SYS_close_range, 3u32, u32::MAX, 0u32) };
    if closed == 0 { Ok(()) } else { Err(failed("what is open cannot be closed")) }
}

/// Only a process of root has any. They would go around the rights of files, which the fence counts on for what everybody may read.
fn give_up_capabilities() -> Result<(), Unfenced> {
    /// _LINUX_CAPABILITY_VERSION_3 and the calling thread, then twice no right that works, that may be taken or that is passed on.
    const HEADER: [u32; 2] = [0x2008_0522, 0];
    const NONE: [u32; 6] = [0; 6];
    // SAFETY: the header and the data have the sizes that the third version has, and the call only reads both.
    let given_up = unsafe { libc::syscall(libc::SYS_capset, HEADER.as_ptr(), NONE.as_ptr()) };
    if given_up == 0 { Ok(()) } else { Err(failed("the rights of root cannot be given up")) }
}

/// Called in the single-threaded second start. `programs` is the verified installation, never a folder the child can write in.
pub fn enter_child(own: &Grounds, programs: &Path, port: u16) -> Result<String, Unfenced> {
    use std::net::{TcpListener, TcpStream};
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::process::Command;

    prepare()?;
    let proof = |error: io::Error| Unfenced(format!("cannot try the child's fence: {error}"));
    let bait = Bait::laid(own).map_err(proof)?;
    let other = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).map_err(proof)?;
    use std::os::linux::net::SocketAddrExt;
    let name = std::os::unix::net::SocketAddr::from_abstract_name(format!("coy-child-{}", std::process::id())).map_err(proof)?;
    let named = UnixListener::bind_addr(&name).map_err(proof)?;
    let version = landlock_version()?;
    let how = fence(own, Some(programs), Some(port))?;
    if fs::File::open(bait.file()).is_ok()
        || crate::bait::siblings(&own.others).into_iter().any(|attempt| attempt.worked)
        || Command::new("/bin/true").status().is_ok()
        || (version >= 4 && TcpStream::connect(other.local_addr().map_err(proof)?).is_ok())
        || UnixStream::connect_addr(&named.local_addr().map_err(proof)?).is_ok()
    {
        return Err(Unfenced("the child's fence did not hold".into()));
    }
    let reach = if version >= 4 { "TCP to the proxy port only" } else { "this kernel cannot limit TCP connections" };
    Ok(format!("{how}, {reach}"))
}
