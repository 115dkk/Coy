/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Coy: this file is not in the release (../../README.md).

#[path = "scaffold/embedder.rs"]
mod embedder;

use std::sync::LazyLock;
use std::time::{Instant, UNIX_EPOCH};

use cookie::Cookie;
use embedder_traits::GenericEmbedderProxy;
use net_traits::{AsyncRuntime, CookieSource, CoreResourceMsg, ResourceThreads};
use profile_traits::{mem, time};
use servo_base::generic_channel;
use servo_url::ServoUrl;

use super::*;
use crate::async_runtime::init_async_runtime;
use crate::cookie_storage::CookieStorage;
use crate::protocols::ProtocolRegistry;
use crate::resource_thread::new_core_resource_thread;

// Both Servo's runtime and the last resource thread are process-wide.
static RUNTIME: LazyLock<Mutex<Box<dyn AsyncRuntime>>> = LazyLock::new(|| {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    Mutex::new(init_async_runtime())
});

fn start_threads(dir: Option<&Path>) -> (ResourceThreads, ResourceThreads) {
    let (public, private) = new_core_resource_thread(
        None,
        time::ProfilerChan(None),
        mem::ProfilerChan(generic_channel::channel().unwrap().0),
        GenericEmbedderProxy {
            sender: crossbeam_channel::unbounded().0,
            event_loop_waker: Box::new(embedder::Waker),
        },
        dir.map(Path::to_owned),
        Default::default(),
        false,
        Arc::new(ProtocolRegistry::with_internal_protocols()),
    );
    (ResourceThreads::new(public), ResourceThreads::new(private))
}

fn exit(thread: &ResourceThreads) {
    let (send, receive) = generic_channel::oneshot().unwrap();
    thread.core_thread.send(CoreResourceMsg::Exit(send)).unwrap();
    receive.recv().unwrap();
}

fn disconnected() {
    assert_eq!(write_now().unwrap_err().kind(), ErrorKind::NotConnected);
}

fn site() -> ServoUrl {
    ServoUrl::parse("https://one.test/").unwrap()
}

fn put(thread: &ResourceThreads, value: &'static str) {
    thread.set_cookie_for_url_sync(site(), Cookie::new("test", value), CookieSource::HTTP);
}

fn on_disk(dir: &Path) -> Option<String> {
    let mut jar: CookieStorage = servo_base::read_json_from_file(dir, JAR).ok()?;
    jar.cookies_for_url(&site(), CookieSource::HTTP)
}

fn within_a_tick(dir: &Path, expected: &str) {
    // Allow for scheduling on a busy builder, but not for the real five-second wait.
    let until = Instant::now() + INTERVAL * 20;
    while on_disk(dir).as_deref() != Some(expected) {
        assert!(Instant::now() < until, "the jar did not change in time");
        thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn only_the_public_jar_is_kept_and_exit_is_the_last_write() {
    let _runtime = RUNTIME.lock();
    let folder = tempfile::tempdir().unwrap();
    let dir = folder.path();
    let path = dir.join(JAR);
    let (public, private) = start_threads(Some(dir));
    put(&private, "private");
    put(&public, "first");
    within_a_tick(dir, "test=first");
    put(&public, "second");
    within_a_tick(dir, "test=second");

    // Give the file a time that no replacement can have, even on a coarse clock.
    let file = OpenOptions::new().write(true).open(&path).unwrap();
    file.set_modified(UNIX_EPOCH).unwrap();
    drop(file);
    let before = path.metadata().unwrap().modified().unwrap();
    put(&private, "changed");
    thread::sleep(INTERVAL * 3);
    write_now().unwrap();
    assert_eq!(path.metadata().unwrap().modified().unwrap(), before);

    // A load and a caller of write_now may both outlive the resource thread.
    let shared = LATEST.lock().upgrade().unwrap();
    let state = shared.writer.lock().state.upgrade().unwrap();
    put(&public, "last");
    exit(&private);
    disconnected();
    assert_eq!(on_disk(dir).as_deref(), Some("test=last"));
    state.cookie_jar.write().clear_storage(None);
    thread::sleep(INTERVAL * 3);
    assert_eq!(on_disk(dir).as_deref(), Some("test=last"));
}

#[test]
fn write_now_is_readable_before_exit_and_without_a_folder_there_is_no_writer() {
    let _runtime = RUNTIME.lock();
    let folder = tempfile::tempdir().unwrap();
    let dir = folder.path();
    let (public, _) = start_threads(Some(dir));
    put(&public, "kept");
    write_now().unwrap();
    assert_eq!(on_disk(dir).as_deref(), Some("test=kept"));
    // The next thread reads a copy made before Exit. Neither thread owns the other's file.
    let copy = tempfile::tempdir().unwrap();
    fs::copy(dir.join(JAR), copy.path().join(JAR)).unwrap();
    let (next, _) = start_threads(Some(copy.path()));
    let found = next.cookies_for_url(site(), CookieSource::HTTP);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].value(), "kept");
    exit(&public);
    put(&next, "newer");
    write_now().unwrap();
    assert_eq!(on_disk(copy.path()).as_deref(), Some("test=newer"));
    assert_eq!(on_disk(dir).as_deref(), Some("test=kept"));
    exit(&next);
    disconnected();

    let (memory, _) = start_threads(None);
    put(&memory, "memory");
    disconnected();
    exit(&memory);
}

#[test]
fn a_large_jar_matches_the_release_byte_for_byte() {
    let _runtime = RUNTIME.lock();
    let folder = tempfile::tempdir().unwrap();
    let dir = folder.path();
    let (public, _) = start_threads(Some(dir));
    let mut sites = Vec::new();
    for host in 0..20 {
        let url = ServoUrl::parse(&format!("https://site{host}.test/")).unwrap();
        for n in 0..100 {
            let text = format!("id{n}=0123456789abcdef; Max-Age=3600; Path=/; Secure; HttpOnly");
            public.set_cookie_for_url_sync(
                url.clone(),
                Cookie::parse(text).unwrap(),
                CookieSource::HTTP,
            );
        }
        sites.push(url);
    }
    // Compare the two writers on the very same jar. Reading it back can reorder the hosts.
    let shared = LATEST.lock().upgrade().unwrap();
    let state = shared.writer.lock().state.upgrade().unwrap();
    for url in &sites {
        assert_eq!(public.cookies_for_url(url.clone(), CookieSource::HTTP).len(), 100);
    }
    write_now().unwrap();
    servo_base::write_json_to_file(&*state.cookie_jar.read(), dir, "release.json");
    let bytes = fs::read(dir.join(JAR)).unwrap();
    assert!(bytes == fs::read(dir.join("release.json")).unwrap());
    exit(&public);
}

#[test]
fn a_failed_write_preserves_the_old_jar_and_the_next_tick_retries() {
    let _runtime = RUNTIME.lock();
    let folder = tempfile::tempdir().unwrap();
    let dir = folder.path();
    let (public, _) = start_threads(Some(dir));
    put(&public, "before");
    write_now().unwrap();
    let old = fs::read(dir.join(JAR)).unwrap();
    // Even root cannot create a file here with this name.
    fs::create_dir(dir.join(TEMP)).unwrap();
    put(&public, "after");
    assert!(write_now().is_err());
    assert_eq!(fs::read(dir.join(JAR)).unwrap(), old);
    fs::remove_dir(dir.join(TEMP)).unwrap();
    within_a_tick(dir, "test=after");
    exit(&public);

    // If the rename itself fails, no temporary file is left behind either.
    assert!(replace(&dir.join(TEMP), dir, b"test").is_err());
    assert!(!dir.join(TEMP).exists());
}
