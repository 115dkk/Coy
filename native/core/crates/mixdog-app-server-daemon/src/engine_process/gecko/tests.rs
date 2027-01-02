use mixdog_ai::netproxy::stack::NetworkStack;
use mixdog_ai::transport::KeepaliveSchedule;
use mixdog_testkit as files;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use super::*;

#[test]
fn the_release_names_exactly_the_four_mozilla_builds() {
    let manifest = manifest();
    let version = &manifest.version;
    let numbers = version.strip_suffix("esr").unwrap().split('.').collect::<Vec<_>>();
    assert!(numbers.len() >= 2 && numbers.iter().all(|n| n.parse::<u32>().is_ok()));
    assert_eq!(manifest.platforms.len(), 4);
    for (name, folder) in
        [("linux-x86_64", "linux-x86_64"), ("linux-aarch64", "linux-aarch64"), ("windows-x86_64", "win64"), ("windows-aarch64", "win64-aarch64")]
    {
        let pin = &manifest.platforms[name];
        let file = if name.starts_with("linux") { format!("firefox-{version}.tar.xz") } else { format!("Firefox%20Setup%20{version}.exe") };
        assert_eq!(pin.file, format!("{folder}/en-US/{file}"));
        assert!((1..=400_000_000).contains(&pin.bytes));
        assert_eq!(pin.sha256.len(), 64);
        assert!(pin.sha256.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()));
    }
}

fn clients() -> Arc<RoutedClients> {
    let net = NetworkStack::new(KeepaliveSchedule::SPEC);
    net.policy.adopt(&json!({"mode":"off"}));
    net.clients
}

fn pin(bytes: &[u8]) -> Release {
    Release { file: "test".into(), bytes: bytes.len() as u64, sha256: format!("{:x}", Sha256::digest(bytes)) }
}

async fn serve(replies: Vec<&'static str>) -> (String, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/engine", listener.local_addr().unwrap());
    let task = tokio::spawn(async move {
        for reply in replies {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = [0; 2048];
            let n = socket.read(&mut request).await.unwrap();
            assert!(request[..n].starts_with(b"GET /engine "));
            socket.write_all(reply.as_bytes()).await.unwrap();
            socket.shutdown().await.unwrap();
        }
    });
    (url, task)
}

#[tokio::test]
async fn a_broken_connection_starts_over_and_only_the_checked_file_passes() {
    let lane = mixdog_rt::testing::tokens().cpu_bulk;
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("download");
    let clients = clients();
    let (url, server) = serve(vec!["HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\nx", "HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\nabc"]).await;
    fetch(&clients, &url, &pin(b"abc"), lane, &file, |_| {}).await.unwrap();
    server.await.unwrap();
    assert_eq!(files::read(&file), b"abc");
    for (reply, reason) in [
        ("HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\nbad", "SHA-256"),
        ("HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nxxxx", "size"),
        ("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n4\r\nxxxx\r\n0\r\n\r\n", "exceeds"),
        ("HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:1/other\r\n\r\n", "302"),
    ] {
        let (url, server) = serve(vec![reply]).await;
        let error = fetch(&clients, &url, &pin(b"abc"), lane, &file, |_| {}).await.unwrap_err();
        assert!(error.contains(reason), "{error}");
        server.await.unwrap();
    }
}

#[tokio::test]
async fn only_interruptions_without_progress_use_up_the_three_tries() {
    let lane = mixdog_rt::testing::tokens().cpu_bulk;
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("download");
    let first = "HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\na";
    let second = "HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nab";
    let last = "HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nabcd";
    let (url, server) = serve(vec![first, first, second, second, last]).await;
    fetch(&clients(), &url, &pin(b"abcd"), lane, &file, |_| {}).await.unwrap();
    server.await.unwrap();
    assert_eq!(files::read(&file), b"abcd");

    let (url, server) = serve(vec![first; 4]).await;
    let mut reports = Vec::new();
    assert!(fetch(&clients(), &url, &pin(b"abcd"), lane, &file, |n| reports.push(n)).await.is_err());
    server.await.unwrap();
    assert_eq!(reports, [1; 4]);
}

#[tokio::test(start_paused = true)]
async fn a_download_can_take_two_hours_but_cannot_stall_for_a_minute() {
    use mixdog_rt::time::sleep;

    let start = Instant::now();
    let stalled = download(next_data(std::future::pending())).await.unwrap_err();
    assert!(stalled.contains("60 seconds"));
    assert_eq!(start.elapsed(), Duration::from_secs(60));

    let start = Instant::now();
    let mut received = 0;
    let slow = download(async {
        loop {
            next_data(sleep(Duration::from_secs(59))).await?;
            received += 1;
        }
    })
    .await;
    assert_eq!(slow.unwrap_err(), "The Gecko download timed out.");
    assert_eq!(received, 7200 / 59);
    assert_eq!(start.elapsed(), Duration::from_secs(7200));
}

#[tokio::test]
async fn only_a_marked_current_folder_is_ready_and_the_profile_outlives_removal() {
    if release().is_none() {
        return;
    }
    let tokens = mixdog_rt::testing::tokens();
    let data = tempfile::tempdir().unwrap();
    let root = data.path().join("engine/gecko-program");
    let stale = data.path().join("render-browser/render-browser-1-0");
    files::create_dir_all(&stale);
    let old = root.join("1.0esr");
    let target = root.join(manifest().version);
    files::create_dir_all(&old);
    files::create_dir_all(&target);
    files::write(target.join(PROGRAM), "program");
    files::write(target.join(MARKER), "wrong");
    let stop = CancellationToken::new();
    let open = || Installer::open(data.path(), clients(), Outgoing::new(), tokens.maintenance_io, tokens.cpu_bulk, &stop);
    let installer = open().await;
    assert!(!files::exists(old));
    assert!(!files::exists(stale));
    assert_eq!(installer.document_folder().await.unwrap_err(), ABSENT);
    assert_eq!(locked(&installer.progress).status.state, GeckoState::Absent);
    files::write(target.join(MARKER), installer.marker());
    let installer = open().await;
    assert_eq!(locked(&installer.progress).status.state, GeckoState::Ready);
    let rig = super::super::tests::rig_for_download();
    let engines = Engines::of(&rig);
    files::remove_file(target.join(MARKER));
    assert_eq!(installer.call(READ, &engines).await.unwrap().state, GeckoState::Absent);
    files::write(target.join(MARKER), installer.marker());
    let installer = open().await;
    let profile = data.path().join("engine/gecko/profile");
    files::create_dir_all(&profile);
    let status = installer.call(REMOVE, &engines).await.unwrap();
    assert_eq!(status.state, GeckoState::Absent);
    assert!(!files::exists(target));
    assert!(files::is_dir(profile));
}

#[cfg(windows)]
#[tokio::test]
async fn only_an_install_or_start_needs_protection_and_a_failed_walk_can_be_retried() {
    let tokens = mixdog_rt::testing::tokens();
    let data = tempfile::tempdir().unwrap();
    let stop = CancellationToken::new();
    let mut installer = Installer::open(data.path(), clients(), Outgoing::new(), tokens.maintenance_io, tokens.cpu_bulk, &stop).await;
    Arc::get_mut(&mut installer).unwrap().url.clear();
    assert!(!files::exists(&installer.root));
    assert_eq!(installer.folder().await, Err(NoPage::GeckoNotInstalled));
    assert!(!files::exists(&installer.root));
    let folder = installer.target();
    files::create_dir_all(&folder);
    files::write(folder.join(PROGRAM), "program");
    files::write(folder.join(MARKER), installer.marker());
    let obstacle = data.path().join("engine/web");
    files::write(&obstacle, "not a folder");
    let error = installer.install(&stop, &Engines::of(&super::super::tests::rig_for_download())).await.unwrap_err();
    assert!(error.contains("Could not protect Coy's data folder"));
    assert!(matches!(installer.folder().await, Err(NoPage::FailedToStart(_))));
    files::remove_file(obstacle);
    let (a, b) = tokio::join!(installer.protect(), installer.protect());
    a.unwrap();
    b.unwrap();
    let marker = installer.root.join(walk::COMPLETE);
    files::remove_file(&marker);
    assert_eq!(installer.folder().await.unwrap(), folder);
    assert!(!files::exists(marker), "one successful walk suffices for this run");
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_bad_download_leaves_no_program_and_a_fresh_attempt_publishes_one() {
    use base64::Engine;
    use base64::engine::general_purpose::STANDARD;

    // A tar.xz with two five-byte files, firefox/firefox and firefox/firefox-bin.
    let bytes = STANDARD
        .decode(concat!(
            "/Td6WFoAAATm1rRGAgAhAQwAAACPmEGc4Cf/AHFdADMaSqrnr3bOnFWetx+j96ldqa6vditJ5Pt2NVlLkD1D29JcO1UevlBgWLh6nuwj3IUlEaEB",
            "I30sn7lqViLw3Se3gwGJ8EA9UhLloaXyMJqkN35CaXKmS2u/pe7plRahyQStQg1Go9yElSQqpYIpGyIAAAAAACrKtnum1m1/AAGNAYBQAADgYv7dscRn+wIAAAAABFla"
        ))
        .unwrap();
    let tokens = mixdog_rt::testing::tokens();
    let data = tempfile::tempdir().unwrap();
    let stop = CancellationToken::new();
    let mut installer = Installer::open(data.path(), clients(), Outgoing::new(), tokens.maintenance_io, tokens.cpu_bulk, &stop).await;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let setup = Arc::get_mut(&mut installer).unwrap();
    setup.url = format!("http://{}/engine", listener.local_addr().unwrap());
    setup.pin = Some(pin(&bytes));
    locked(&setup.progress).status.bytes = bytes.len() as u32;
    let rig = super::super::tests::rig_for_download();
    let engines = Engines::of(&rig);
    for (body, state) in [(vec![0; bytes.len()], GeckoState::Failed), (bytes, GeckoState::Ready)] {
        let status = installer.call(INSTALL, &engines).await.unwrap();
        assert_eq!(status.state, GeckoState::Downloading);
        assert_eq!(installer.document_folder().await.unwrap_err(), INSTALLING);
        let finished = locked(&installer.progress).transfer.as_ref().unwrap().finished.clone();
        let (mut socket, _) = timeout(Duration::from_secs(30), listener.accept()).await.unwrap().unwrap();
        let mut request = [0; 2048];
        assert!(socket.read(&mut request).await.unwrap() > 0);
        let header = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
        socket.write_all(header.as_bytes()).await.unwrap();
        socket.write_all(&body).await.unwrap();
        timeout(Duration::from_secs(30), finished.cancelled()).await.unwrap();
        let status = installer.call(READ, &engines).await.unwrap();
        assert_eq!(status.state, state, "{status:?}");
        if state == GeckoState::Failed {
            assert_eq!(installer.document_folder().await.unwrap_err(), ABSENT);
        }
        assert_eq!(installer.ready().await, state == GeckoState::Ready);
        assert_eq!(files::exists(installer.target()), state == GeckoState::Ready);
    }
    assert_eq!(files::read(installer.folder().await.unwrap().join(PROGRAM)), b"gecko");
}

#[tokio::test]
async fn a_second_install_joins_and_cancel_waits_for_the_partial_to_go() {
    let tokens = mixdog_rt::testing::tokens();
    let data = tempfile::tempdir().unwrap();
    let stop = CancellationToken::new();
    let mut installer = Installer::open(data.path(), clients(), Outgoing::new(), tokens.maintenance_io, tokens.cpu_bulk, &stop).await;
    if installer.pin.is_none() {
        return;
    }
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    Arc::get_mut(&mut installer).unwrap().url = format!("http://{}/engine", listener.local_addr().unwrap());
    let rig = super::super::tests::rig_for_download();
    let engines = Engines::of(&rig);
    let call = |method| installer.call(method, &engines);
    let first = call(INSTALL).await.unwrap();
    assert_eq!(first.state, GeckoState::Downloading);
    let (_socket, _) = timeout(Duration::from_secs(30), listener.accept()).await.unwrap().unwrap();
    assert_eq!(call(INSTALL).await.unwrap(), first);
    let kept = if cfg!(windows) { vec![std::ffi::OsString::from(walk::COMPLETE)] } else { vec![] };
    assert_eq!(files::entry_names(&installer.root).len(), kept.len() + 1);
    assert_eq!(call(CANCEL).await.unwrap().state, GeckoState::Absent);
    assert_eq!(files::entry_names(&installer.root), kept);
    assert_eq!(call(INSTALL).await.unwrap().state, GeckoState::Downloading);
    assert_eq!(call(CANCEL).await.unwrap().state, GeckoState::Absent);
}

/// Windows goes on ending the engine's other processes for a moment after the engine is gone, and refuses to delete a program that runs.
#[tokio::test(start_paused = true)]
async fn a_removal_waits_until_the_system_has_let_go_of_the_files() {
    let tries = std::cell::Cell::new(0);
    let refused = |until: u32, kind: io::ErrorKind| {
        tries.set(0);
        let tries = &tries;
        move || async move {
            tries.set(tries.get() + 1);
            if tries.get() > until { Ok(()) } else { Err(io::Error::from(kind)) }
        }
    };
    once_let_go(refused(3, io::ErrorKind::ResourceBusy)).await.unwrap();
    assert_eq!(tries.get(), 4);

    let began = Instant::now();
    let error = once_let_go(refused(u32::MAX, io::ErrorKind::ResourceBusy)).await.unwrap_err();
    assert_eq!((error.kind(), began.elapsed()), (io::ErrorKind::ResourceBusy, LET_GO), "it says so in the end");

    // What no waiting changes is told at once.
    once_let_go(refused(u32::MAX, io::ErrorKind::StorageFull)).await.unwrap_err();
    assert_eq!(tries.get(), 1);
}
