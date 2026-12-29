/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Coy: this file is not in the release (../README.md).

//! Keep the public cookies even when Servo gets no chance to shut down.

use std::fs::{self, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};
use std::thread;
use std::time::Duration;

use parking_lot::{Condvar, Mutex};

use crate::http_loader::HttpState;

const JAR: &str = "cookie_jar.json";
const TEMP: &str = "cookie_jar.json.coy-tmp";
#[cfg(not(test))]
const INTERVAL: Duration = Duration::from_secs(5);
#[cfg(test)]
const INTERVAL: Duration = Duration::from_millis(30);

// Coy runs one Servo per process. A later one must not write the previous one's jar.
static LATEST: Mutex<Weak<Shared>> = Mutex::new(Weak::new());

pub(crate) struct Keeper(Arc<Shared>);

struct Shared {
    writer: Mutex<Writer>,
    stop: Condvar,
}

struct Writer {
    state: Weak<HttpState>,
    dir: PathBuf,
    warned: bool,
}

pub(crate) fn start(state: &Arc<HttpState>, dir: Option<&Path>) -> Option<Keeper> {
    let keeper = dir.map(|dir| Keeper::new(state, dir, INTERVAL));
    *LATEST.lock() = keeper.as_ref().map(|k| Arc::downgrade(&k.0)).unwrap_or_default();
    keeper
}

impl Keeper {
    fn new(state: &Arc<HttpState>, dir: &Path, interval: Duration) -> Self {
        // A kill may have left a partial file, even if the jar never changes again.
        let _ = fs::remove_file(dir.join(TEMP));
        let shared = Arc::new(Shared {
            writer: Mutex::new(Writer {
                state: Arc::downgrade(state),
                dir: dir.to_owned(),
                warned: false,
            }),
            stop: Condvar::new(),
        });
        let worker = shared.clone();
        let started = thread::Builder::new()
            .name("CookieKeeper".into())
            .stack_size(256 * 1024)
            .spawn(move || {
                let mut writer = worker.writer.lock();
                while writer.state.strong_count() != 0 {
                    if worker.stop.wait_for(&mut writer, interval).timed_out() {
                        let _ = writer.write();
                    }
                }
            });
        if started.is_err() {
            log::warn!("Could not start periodic cookie writes");
        }
        Self(shared)
    }
}

impl Drop for Keeper {
    fn drop(&mut self) {
        // A load may still hold the state, and a caller may already be waiting for this lock.
        let mut writer = self.0.writer.lock();
        let _ = writer.write();
        writer.state = Weak::new();
        self.0.stop.notify_one();
    }
}

/// Write on the calling thread, before the program says that a sign-in or its removal will last.
pub fn write_now() -> io::Result<()> {
    let shared = LATEST.lock().upgrade().ok_or(ErrorKind::NotConnected)?;
    shared.writer.lock().write()
}

impl Writer {
    fn write(&mut self) -> io::Result<()> {
        let state = self.state.upgrade().ok_or(ErrorKind::NotConnected)?;
        // Only making the snapshot needs the jar. Even comparing it can take a disk read.
        let bytes = serde_json::to_vec_pretty(&*state.cookie_jar.read());
        let result = bytes.map_err(io::Error::from).and_then(|bytes| {
            let path = self.dir.join(JAR);
            match fs::read(&path) {
                Ok(old) if old == bytes => Ok(()),
                Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
                _ => replace(&self.dir.join(TEMP), &path, &bytes),
            }
        });
        if result.is_err() && !self.warned {
            log::warn!("Could not save cookies to disk");
        }
        self.warned = result.is_err();
        result
    }
}

fn replace(temp: &Path, path: &Path, bytes: &[u8]) -> io::Result<()> {
    // Never follow a link in place of the temporary file.
    let _ = fs::remove_file(temp);
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(temp)?;
    let written = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    written
        .and_then(|()| renamed(temp, path))
        .inspect_err(|_| {
            let _ = fs::remove_file(temp);
        })
}

/// On Windows a program that looks at each new file may hold this one for a moment.
fn renamed(temp: &Path, path: &Path) -> io::Result<()> {
    for _ in 0..5 {
        match fs::rename(temp, path) {
            Err(why) if cfg!(windows) && why.kind() == ErrorKind::PermissionDenied => {
                thread::sleep(Duration::from_millis(20));
            },
            done => return done,
        }
    }
    fs::rename(temp, path)
}

#[cfg(test)]
#[path = "tests/kept_cookies.rs"]
mod tests;
