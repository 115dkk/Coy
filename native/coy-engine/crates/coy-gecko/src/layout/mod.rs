//! A browser for the office code. The scripts have a different key and port from its callers.
mod devtools;
mod files;
mod picture;

use std::collections::HashMap;
use std::ffi::OsString;
use std::io::{self, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use coy_engine_fence::Kind;
use serde_json::{Value, json};

use crate::gecko::Child;
use crate::link::{Body, Link, Message};
use crate::proxy::Proxy;
pub(crate) use files::Documents;

type Reply = mpsc::Sender<io::Result<()>>;
struct Call {
    message: Value,
    reply: Reply,
}

// The core may kill the whole process group. Only this helper owns the temporary folder.
pub fn home() -> io::Result<()> {
    let folder = tempfile::Builder::new().prefix("coy-layout-").tempdir_in(std::env::current_dir()?)?;
    let mut output = io::stdout().lock();
    serde_json::to_writer(&mut output, folder.path())?;
    writeln!(output)?;
    io::copy(&mut io::stdin(), &mut io::sink())?;
    for _ in 0..50 {
        if std::fs::remove_dir_all(folder.path()).is_ok() || !folder.path().exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

fn folder(args: &[OsString]) -> io::Result<(std::process::Child, PathBuf)> {
    let root = args.iter().filter_map(|a| a.to_str()?.strip_prefix("--user-data-dir=")).find(|s| !s.is_empty());
    let root = root.map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    std::fs::create_dir_all(&root)?;
    let mut command = Command::new(std::env::current_exe()?);
    #[cfg(target_os = "linux")]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let mut helper = command.arg("--layout-home").current_dir(root).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
    let pipe = helper.stdout.take().ok_or(io::ErrorKind::BrokenPipe)?;
    let path: PathBuf = serde_json::Deserializer::from_reader(pipe).into_iter().next().ok_or(io::ErrorKind::BrokenPipe)??;
    Ok((helper, path.join("gecko/profile")))
}

#[cfg(target_os = "linux")]
fn pipe_gone() -> bool {
    let mut stderr = libc::pollfd { fd: 2, events: 0, revents: 0 };
    // SAFETY: one writable descriptor, no wait. A closed reader gives POLLERR.
    unsafe { libc::poll(&raw mut stderr, 1, 0) > 0 && stderr.revents != 0 }
}

pub fn run(gecko: &Path, args: &[OsString]) -> io::Result<()> {
    let gecko = std::path::absolute(gecko)?;
    let (mut helper, profile) = folder(args)?;
    let result = serve(&gecko, &profile);
    drop(helper.stdin.take());
    let _ = helper.wait();
    result
}

fn serve(gecko: &Path, profile: &Path) -> io::Result<()> {
    let _lock = coy_engine_host::for_child(profile)?;
    let documents = Arc::new(Documents::default());
    let main = std::thread::current();
    let wake = main.clone();
    let link = Link::new(Proxy::layout(documents.clone()), Arc::new(move || wake.unpark()))?;
    let (mut child, fence) = Child::start(gecko, profile, Kind::Gecko, &link).map_err(|e| io::Error::other(e.0))?;
    eprintln!("INFO Gecko layout: {fence}");
    let (end, ended) = mpsc::channel();
    #[cfg(unix)]
    let piped = {
        use std::os::unix::fs::FileTypeExt;
        std::fs::metadata("/proc/self/fd/0").is_ok_and(|m| m.file_type().is_fifo() || m.file_type().is_socket())
    };
    #[cfg(not(unix))]
    let piped = true;
    if piped {
        std::thread::Builder::new().spawn(move || {
            let _ = io::copy(&mut io::stdin(), &mut io::sink());
            let _ = end.send(());
        })?;
    }
    let until = Instant::now() + Duration::from_secs(25);
    loop {
        if ended.try_recv().is_ok() || link.closed() || child.ended() || Instant::now() > until {
            return Err(io::Error::other("Gecko did not say it was ready"));
        }
        if let Ok(Message { body: Body::Ready { .. }, .. }) = link.heard.recv_timeout(Duration::from_millis(50)) {
            break;
        }
    }
    #[cfg(target_os = "linux")]
    link.say(json!({"type":"fonts", "directories":coy_engine_fence::fonts::directories()})).map_err(|e| io::Error::other(e.0))?;
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let key = crate::link::random()?;
    let (send, calls) = mpsc::sync_channel::<Call>(64);
    let browser = devtools::Browser { documents, frames: child.frames.clone(), send, main };
    eprintln!("DevTools listening on ws://{}/{key}", listener.local_addr()?);
    std::thread::Builder::new().spawn(move || browser.listen(listener, &key))?;
    let mut waiting = HashMap::<u64, (Reply, Instant)>::new();
    let mut next = 0;
    while !child.ended() && !link.closed() && ended.try_recv().is_err() {
        #[cfg(target_os = "linux")]
        if pipe_gone() {
            break;
        }
        waiting.retain(|_, (_, deadline)| *deadline > Instant::now());
        for Call { mut message, reply } in calls.try_iter() {
            next += 1;
            message["id"] = json!(next);
            link.say(message).map_err(|e| io::Error::other(e.0))?;
            waiting.insert(next, (reply, Instant::now() + Duration::from_secs(36)));
        }
        for message in link.heard.try_iter() {
            if let Body::Layout { id, error } = message.body
                && let Some((reply, _)) = waiting.remove(&id)
            {
                let _ = reply.send(error.map_or(Ok(()), |why| Err(io::Error::other(why))));
            }
        }
        std::thread::park_timeout(Duration::from_millis(100));
    }
    child.finish(&link);
    Ok(())
}
