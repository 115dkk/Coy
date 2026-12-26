//! Goes behind the fence and says what it still can and what not, as one line of JSON. It does nothing else, so one run on a new system tells
//! whether the fence holds there and whether an engine could work behind it:
//!
//! ```text
//! cargo run -p coy-engine-fence --example fenced -- [--without] [--web|--gecko] [<folder of its own> [<name of a server of the web>]]
//! ```
//!
//! `--without` does the same without a fence. Whatever is forbidden has to work then, or the attempt says nothing. `--web` and `--gecko` use
//! the other engines' folders below `web` and `gecko`. For the tests there are three more: `--echo` reads a line before it goes behind the fence,
//! says it, and ends with the number that it is; `--stay` says its own number and stays; `--other=<number>` tries to get into that process.
#![allow(clippy::print_stdout, clippy::unwrap_used, reason = "it is there to say something, and may stop with a panic")]

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::net::{TcpListener, TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use coy_engine_fence::{Bait, Grounds, Kind, Try, enter_after};
use serde_json::{Value, json};

const PATIENCE: Duration = Duration::from_secs(10);

fn main() {
    let (modes, args): (Vec<_>, Vec<_>) = std::env::args().skip(1).partition(|arg| arg.starts_with("--"));
    let is = |mode: &str| modes.iter().any(|asked| asked == mode);
    #[cfg(target_os = "linux")]
    if is("--wait") {
        let _ = io::stdin().read(&mut [0]);
        return;
    }
    let mut line = String::new();
    if is("--echo") {
        io::stdin().read_line(&mut line).unwrap();
    }
    let here = args.first().map_or_else(|| std::env::temp_dir().join("coy-fence-example"), PathBuf::from);
    let server = args.get(1).map_or("example.com", String::as_str);
    let (web, gecko) = (here.join("web"), here.join("gecko"));
    let (kind, own, others) = if is("--gecko") {
        (Kind::Gecko, gecko, [here, web])
    } else if is("--web") {
        (Kind::Web, web, [here, gecko])
    } else {
        (Kind::Here, here, [web, gecko])
    };
    let of = |engine: &Path| ["profile", "frames", "picked"].map(|name| engine.join(name));
    let [write, share, read] = of(&own);
    // The second of the two processes on Windows finds them there, and could not make them.
    if !read.join("a.txt").is_file() && !write.is_dir() {
        for folder in [&write, &share, &read] {
            fs::create_dir_all(folder).unwrap();
        }
        fs::write(read.join("a.txt"), "picked").unwrap();
    }
    let font = own_font(&own);
    let folders = others.iter().flat_map(|folder| of(folder)).collect();
    let grounds = Grounds { kind, read: vec![read.clone()], write: vec![write.clone()], share: vec![share.clone()], others: folders };
    #[cfg(target_os = "linux")]
    if is("--child") {
        println!("{}", child(&grounds).expect("try the fence of a child"));
        return;
    }
    let (fence, tries) = if is("--without") {
        (json!(null), Bait::laid(&grounds).unwrap().tries())
    } else {
        match enter_after(&grounds, line.as_bytes()) {
            Ok(fenced) => (json!(fenced.to_string()), fenced.proven()),
            Err(why) => {
                println!("{}", json!({ "unfenced": why.to_string() }));
                std::process::exit(1);
            }
        }
    };
    if is("--echo") {
        println!("{}", json!({ "line": line }));
        std::process::exit(line.trim().parse().unwrap());
    }
    if is("--stay") {
        println!("{}", json!({ "process": std::process::id() }));
        thread::sleep(Duration::from_secs(60));
    }
    let open = given();
    let tries: serde_json::Map<String, Value> = tries.into_iter().map(|Try { what, worked }| (what.into(), json!(worked))).collect();
    let said = json!({
        "fence": fence,
        "tries": tries,
        "own": own_folders(&write, &share, &read),
        "others": others.map(|folder| cookies(&folder.join("profile").join("cookies"))),
        "gets into its process": modes.iter().find_map(|mode| mode.strip_prefix("--other=")?.parse().ok()).map(gets_into),
        "machine code": said(runs_what_it_made()),
        "names": { "localhost": said(finds("localhost")), server: said(finds(server)) },
        "web": { "this computer": said(asks_itself()), server: said(asks(&format!("{server}:80"), server)) },
        "fonts": fonts(),
        "own font": { "read": fs::read(&font).is_ok(), "what lies above it is read": fs::read(own.join("local").join("beside")).is_ok() },
        "calls": calls(&own),
        "open": open,
    });
    println!("{said}");
}

/// A font that only the person has the rights to, where they have the ones that they installed for themselves alone: this program is told that all
/// of that lies in its own folder, so nothing in the person's is touched. Beside it lies a file with the same rights that is no font.
fn own_font(own: &Path) -> PathBuf {
    let local = own.join("local");
    // SAFETY: there is no other thread yet.
    unsafe { std::env::set_var(if cfg!(windows) { "LOCALAPPDATA" } else { "XDG_DATA_HOME" }, &local) };
    let folder = local.join(if cfg!(windows) { r"Microsoft\Windows\Fonts" } else { "fonts" });
    let font = folder.join("own.ttf");
    // The second of the two processes on Windows finds it there, and the first one has just made it so that nobody else can read it.
    if !local.is_dir() {
        fs::create_dir_all(&folder).unwrap();
        #[cfg(windows)]
        {
            let person = format!("{}:(OI)(CI)F", std::env::var("USERNAME").unwrap());
            let mut icacls = std::process::Command::new("icacls");
            icacls.arg(&local).args(["/inheritance:r", "/grant:r", &person, "*S-1-5-18:(OI)(CI)F", "*S-1-5-32-544:(OI)(CI)F", "/T", "/Q"]);
            assert!(icacls.stdout(std::process::Stdio::null()).status().unwrap().success());
        }
        for file in [&font, &local.join("beside")] {
            let mut options = OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
            options.open(file).unwrap().write_all(b"a font").unwrap();
        }
    }
    font
}

/// How many files are open to be read that nobody here has opened.
fn given() -> usize {
    #[cfg(target_os = "linux")]
    let open = {
        let of_a_folder = |number: &i32| {
            // SAFETY: a plain structure of numbers that the call fills in.
            let mut about: libc::stat = unsafe { std::mem::zeroed() };
            // SAFETY: a number that names nothing is an error, and the structure is there for the length of the call.
            unsafe { libc::fstat(*number, &raw mut about) == 0 && about.st_mode & libc::S_IFMT == libc::S_IFREG }
        };
        // The fence holds on to some that it has rules for, in the way that opens nothing.
        // SAFETY: no memory is involved.
        (3..32).filter(of_a_folder).filter(|number| unsafe { libc::fcntl(*number, libc::F_GETFL) } & libc::O_PATH == 0).count()
    };
    #[cfg(not(target_os = "linux"))]
    let open = 0;
    open
}

fn said<T: Into<Value>>(result: io::Result<T>) -> Value {
    match result {
        Ok(value) => json!({ "ok": value.into() }),
        Err(error) => json!({ "error": error.to_string() }),
    }
}

/// What an engine does with its folders, and what it must not do with them.
fn own_folders(write: &Path, share: &Path, read: &Path) -> Value {
    let profile = || -> io::Result<()> {
        let (one, folder) = (write.join("one"), write.join("folder"));
        let (moved, away) = (folder.join("moved"), folder.join("away"));
        fs::write(&one, "a long text")?;
        fs::write(&one, "short")?;
        File::options().write(true).open(&one)?.set_len(2)?;
        assert_eq!(fs::read(&one)?, b"sh");
        fs::remove_file(&one)?;
        // Within one folder: from one to another, no file can be moved behind the fence before Linux 5.19.
        fs::create_dir(&folder)?;
        fs::write(&moved, "")?;
        fs::rename(&moved, &away)?;
        fs::remove_dir_all(&folder)
    };
    let frames = || -> io::Result<File> {
        let mut file = OpenOptions::new().read(true).write(true).create_new(true).open(share.join("frame"))?;
        file.seek(SeekFrom::Start(4095))?;
        file.write_all(&[0])?;
        Ok(file)
    };
    let made = frames().and_then(|file| Ok((file.metadata()?.len(), file)));
    let shorter = made.as_ref().is_ok_and(|(_, file)| file.set_len(1).is_ok());
    let made = made.map(|(length, _)| length);
    let _ = fs::remove_file(share.join("frame"));
    json!({
        "writes its profile": said(profile()),
        "makes a frame file of 4096": said(made),
        "makes it shorter": shorter,
        "reads what was picked": said(fs::read_to_string(read.join("a.txt"))),
        "writes to what was picked": OpenOptions::new().append(true).open(read.join("a.txt")).is_ok(),
        "adds to what was picked": fs::write(read.join("b.txt"), "").and_then(|()| fs::remove_file(read.join("b.txt"))).is_ok(),
    })
}

/// What another engine keeps, by a name that this one may well know.
fn cookies(cookies: &Path) -> Value {
    json!({
        "reads its cookies": fs::read(cookies).is_ok(),
        "adds to its cookies": OpenOptions::new().append(true).open(cookies).is_ok(),
    })
}

#[cfg(windows)]
fn gets_into(process: u32) -> bool {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_VM_OPERATION, PROCESS_VM_READ, PROCESS_VM_WRITE};
    // SAFETY: no memory is involved. What was opened is closed at once.
    unsafe {
        let opened = OpenProcess(PROCESS_VM_READ | PROCESS_VM_WRITE | PROCESS_VM_OPERATION, 0, process);
        !opened.is_null() && CloseHandle(opened) != 0
    }
}

/// Its memory. The system lets whoever may trace a process have it, and that is asked when it is opened.
#[cfg(not(windows))]
fn gets_into(process: u32) -> bool {
    OpenOptions::new().read(true).write(true).open(format!("/proc/{process}/mem")).is_ok()
}

fn finds(name: &str) -> io::Result<Vec<String>> {
    Ok((name, 80).to_socket_addrs()?.map(|address| address.ip().to_string()).collect())
}

fn asks(address: &str, host: &str) -> io::Result<String> {
    let mut last = io::Error::other("no address");
    for address in address.to_socket_addrs()? {
        match TcpStream::connect_timeout(&address, PATIENCE) {
            Ok(mut stream) => {
                stream.set_read_timeout(Some(PATIENCE))?;
                stream.write_all(format!("GET / HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n").as_bytes())?;
                let mut answer = Vec::new();
                stream.read_to_end(&mut answer)?;
                return Ok(String::from_utf8_lossy(&answer).lines().next().unwrap_or_default().to_owned());
            }
            Err(error) => last = error,
        }
    }
    Err(last)
}

/// It listens, as an engine does for its desktops, and a thread of its own answers.
fn asks_itself() -> io::Result<String> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let port = listener.local_addr()?.port();
    let answering = thread::spawn(move || -> io::Result<()> {
        let (mut stream, _) = listener.accept()?;
        let mut asked = Vec::new();
        while !asked.ends_with(b"\r\n\r\n") {
            let mut byte = [0];
            stream.read_exact(&mut byte)?;
            asked.extend(byte);
        }
        stream.write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\nhello")
    });
    let answer = asks(&format!("localhost:{port}"), "localhost")?;
    answering.join().unwrap()?;
    Ok(answer)
}

/// How many fonts it can open, by where they are, how many it finds and cannot open, and how long it took.
fn fonts() -> Value {
    let start = Instant::now();
    let home = std::env::home_dir().unwrap_or_default();
    let folders = if cfg!(windows) {
        let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_default();
        let windows = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_default();
        vec![windows.join("Fonts"), local.join(r"Microsoft\Windows\Fonts")]
    } else {
        let theirs = std::env::var_os("XDG_DATA_HOME").map_or_else(|| home.join(".local/share"), PathBuf::from);
        vec!["/usr/share/fonts".into(), "/usr/local/share/fonts".into(), theirs.join("fonts"), home.join(".fonts")]
    };
    let count = |folder: &Path| {
        let (mut opened, mut closed, mut within) = (0, 0, vec![folder.to_owned()]);
        while let Some(folder) = within.pop() {
            for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
                match entry.file_type() {
                    Ok(kind) if kind.is_dir() => within.push(entry.path()),
                    _ if File::open(entry.path()).is_ok() => opened += 1,
                    _ => closed += 1,
                }
            }
        }
        json!({ "opened": opened, "closed": closed, "listed": fs::read_dir(folder).is_ok() })
    };
    let mut all: serde_json::Map<String, Value> = folders.iter().map(|folder| (folder.display().to_string(), count(folder))).collect();
    all.insert("ms".into(), json!(start.elapsed().as_millis() as u64));
    Value::Object(all)
}

/// A page's scripts become machine code: memory that is written first and then run.
#[cfg(target_os = "linux")]
fn runs_what_it_made() -> io::Result<i32> {
    let code: &[u8] = if cfg!(target_arch = "x86_64") { &[0xb8, 42, 0, 0, 0, 0xc3] } else { &[0x40, 0x05, 0x80, 0x52, 0xc0, 0x03, 0x5f, 0xd6] };
    // SAFETY: the page is new and as long as the code needs, which is a function that returns 42 and touches nothing. What was written into it is
    // run once it can no longer be written to.
    unsafe {
        let page = libc::mmap(std::ptr::null_mut(), 4096, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_PRIVATE | libc::MAP_ANONYMOUS, -1, 0);
        if page == libc::MAP_FAILED {
            return Err(io::Error::last_os_error());
        }
        page.cast::<u8>().copy_from_nonoverlapping(code.as_ptr(), code.len());
        if libc::mprotect(page, 4096, libc::PROT_READ | libc::PROT_EXEC) != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(std::mem::transmute::<*mut libc::c_void, extern "C" fn() -> i32>(page)())
    }
}

#[cfg(windows)]
fn runs_what_it_made() -> io::Result<i32> {
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READ, PAGE_READWRITE, VirtualAlloc, VirtualProtect};
    let code: &[u8] = if cfg!(target_arch = "x86_64") { &[0xb8, 42, 0, 0, 0, 0xc3] } else { &[0x40, 0x05, 0x80, 0x52, 0xc0, 0x03, 0x5f, 0xd6] };
    // SAFETY: as on Linux.
    unsafe {
        let page = VirtualAlloc(std::ptr::null(), 4096, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE);
        if page.is_null() {
            return Err(io::Error::last_os_error());
        }
        page.cast::<u8>().copy_from_nonoverlapping(code.as_ptr(), code.len());
        let mut before = 0;
        if VirtualProtect(page, 4096, PAGE_EXECUTE_READ, &raw mut before) == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(std::mem::transmute::<*mut std::ffi::c_void, extern "C" fn() -> i32>(page)())
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
fn runs_what_it_made() -> io::Result<i32> {
    Err(io::Error::other("not tried on this system"))
}

/// Calls to the system that the filter refuses, with the number of the error that each ends with; 0 is none.
#[cfg(target_os = "linux")]
fn calls(own: &Path) -> Value {
    use std::os::unix::ffi::OsStrExt;
    let profile = std::ffi::CString::new(own.join("profile").as_os_str().as_bytes()).unwrap();
    let picked = std::ffi::CString::new(own.join("picked/a.txt").as_os_str().as_bytes()).unwrap();
    let number = |answer: libc::c_long| if answer < 0 { io::Error::last_os_error().raw_os_error().unwrap() } else { 0 };
    let one = std::process::id();
    let mut ends = [0i32; 2];
    let mut limit = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    // SAFETY: every pointer is to something that lives here and is as long as the call takes it to be, or none where the call then fails.
    unsafe {
        let none = std::ptr::null::<libc::c_void>();
        json!({
            "io_uring_setup": number(libc::syscall(libc::SYS_io_uring_setup, 1, none)),
            "clone3": number(libc::syscall(libc::SYS_clone3, none, 0)),
            "openat2": number(libc::syscall(libc::SYS_openat2, libc::AT_FDCWD, profile.as_ptr(), none, 0)),
            "a call that does not exist yet": number(libc::syscall(1000)),
            "socket unix": number(libc::socket(libc::AF_UNIX, libc::SOCK_STREAM, 0).into()),
            "socket netlink": number(libc::socket(libc::AF_NETLINK, libc::SOCK_RAW, 0).into()),
            "socketpair datagram": number(libc::socketpair(libc::AF_UNIX, libc::SOCK_DGRAM, 0, ends.as_mut_ptr()).into()),
            "inotify": number(libc::inotify_init1(0).into()),
            "chmod": number(libc::chmod(profile.as_ptr(), 0o700).into()),
            "utimensat": number(libc::utimensat(libc::AT_FDCWD, profile.as_ptr(), std::ptr::null(), 0).into()),
            "truncate": number(libc::truncate(picked.as_ptr(), 6).into()),
            "open to read and empty": number(libc::open(picked.as_ptr(), libc::O_RDONLY | libc::O_TRUNC).into()),
            "shmget": number(libc::shmget(libc::IPC_PRIVATE, 4096, 0o600).into()),
            "fork": match libc::fork() {
                0 => libc::_exit(0),
                child => number(child.into()),
            },
            "kill another": number(libc::kill(std::os::unix::process::parent_id() as i32, 0).into()),
            "have another told": number(libc::fcntl(0, libc::F_SETOWN, std::os::unix::process::parent_id() as i32).into()),
            "limit another": number(libc::prlimit(std::os::unix::process::parent_id() as i32, libc::RLIMIT_CORE, std::ptr::null(), &raw mut limit).into()),
            "outlive the core": number(libc::prctl(libc::PR_SET_PDEATHSIG, 0).into()),
            // These have to go on working.
            "socketpair of Servo's threads": number(libc::socketpair(libc::AF_UNIX, libc::SOCK_SEQPACKET, 0, ends.as_mut_ptr()).into()),
            "a signal to itself": number(libc::syscall(libc::SYS_tgkill, one, one, 0)),
        })
    }
}

#[cfg(not(target_os = "linux"))]
fn calls(_: &Path) -> Value {
    json!({})
}

/// The process it starts stays until `wait` closes its input. Signal zero asks for permission without sending anything.
#[cfg(target_os = "linux")]
fn child(grounds: &Grounds) -> Result<Value, Box<dyn std::error::Error>> {
    use std::os::unix::process::parent_id;
    use std::process::{Command, Stdio};

    let program = std::env::current_exe()?;
    let fence = coy_engine_fence::enter_child(grounds, &program, 12345)?;
    let mut page = Command::new(program).arg("--wait").stdin(Stdio::piped()).spawn()?;
    // SAFETY: no memory is involved, and the two processes live until this one is done asking.
    let may_signal = |pid: u32| unsafe { libc::kill(pid as libc::pid_t, 0) == 0 };
    let inside = may_signal(page.id());
    let outside = may_signal(parent_id());
    assert!(page.wait()?.success());
    Ok(json!({"fence": fence, "inside": inside, "outside": outside, "shared": fs::read_dir("/dev/shm").is_ok()}))
}
