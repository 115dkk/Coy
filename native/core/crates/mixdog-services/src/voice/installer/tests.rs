//! The installer against a local release server: what a toggle-on downloads, verifies, stages
//! and publishes, and what a bad digest, a missing asset or an unknown platform leave behind.

#![allow(clippy::disallowed_methods, clippy::disallowed_types, reason = "test setup")]

use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use super::*;
use crate::voice::runtime::{RuntimeManifest, SERVER_NAME, resolve_voice_runtime};

fn hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

fn zip_of(name: &str, body: &[u8]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    writer.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
    writer.write_all(body).unwrap();
    writer.finish().unwrap().into_inner()
}

fn gz_of(body: &[u8]) -> Vec<u8> {
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    encoder.write_all(body).unwrap();
    encoder.finish().unwrap()
}

/// A release server: path to body; anything else is a 404. Every request path is logged.
async fn serve(routes: BTreeMap<String, Vec<u8>>) -> (String, Arc<Mutex<Vec<String>>>) {
    serve_on("127.0.0.1:0", routes).await
}

async fn serve_on(address: &str, routes: BTreeMap<String, Vec<u8>>) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind(address).await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let log: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen = log.clone();
    let routes = Arc::new(routes);
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let (routes, seen) = (routes.clone(), seen.clone());
            tokio::spawn(async move {
                let Some(head) = request(&mut socket).await else { return };
                let path = head.split_whitespace().nth(1).unwrap_or("/").to_owned();
                seen.lock().unwrap().push(path.clone());
                let reply = match routes.get(&path) {
                    Some(body) => {
                        let mut reply = format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", body.len()).into_bytes();
                        reply.extend_from_slice(body);
                        reply
                    }
                    None => b"HTTP/1.1 404 Not Found\r\ncontent-length: 9\r\nconnection: close\r\n\r\nnot found".to_vec(),
                };
                let _ = socket.write_all(&reply).await;
                let _ = socket.shutdown().await;
            });
        }
    });
    (base, log)
}

async fn request(socket: &mut tokio::net::TcpStream) -> Option<String> {
    let mut head = Vec::new();
    while !head.windows(4).any(|w| w == b"\r\n\r\n") {
        if socket.read_buf(&mut head).await.ok()? == 0 {
            return None;
        }
    }
    String::from_utf8(head).ok()
}

enum Reply {
    Break(usize),
    Silent,
    Range,
    Full,
    Unsatisfiable,
    BadRange(&'static str),
}

/// One model, with the server's behaviour scripted per request. Record the actual Range field, including its absence.
async fn model_server(body: &[u8], replies: Vec<Reply>) -> (Value, Arc<Mutex<Vec<Option<String>>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/model.bin", listener.local_addr().unwrap());
    let manifest = json!({"models": {"standard": {"filename": "m.bin", "url": url, "sha256": hex(body), "size": body.len()}}});
    let ranges: Arc<Mutex<Vec<Option<String>>>> = Arc::default();
    let seen = ranges.clone();
    let body = body.to_vec();
    tokio::spawn(async move {
        for reply in replies {
            let (mut socket, _) = listener.accept().await.unwrap();
            let Some(head) = request(&mut socket).await else { return };
            let range = head.lines().filter_map(|line| line.split_once(':')).find(|(k, _)| k.eq_ignore_ascii_case("range")).map(|(_, v)| v.trim().to_owned());
            let from = range.as_deref().and_then(|v| v.strip_prefix("bytes=")?.strip_suffix('-')?.parse::<usize>().ok()).unwrap_or(0);
            seen.lock().unwrap().push(range);
            let len = body.len();
            let (status, length, bytes) = match reply {
                Reply::Silent => std::future::pending().await,
                Reply::Break(n) => ("200 OK".to_owned(), len, &body[..n]),
                Reply::Full => ("200 OK".to_owned(), len, &body[..]),
                Reply::Unsatisfiable => ("416 Range Not Satisfiable".to_owned(), 0, &body[..0]),
                Reply::BadRange(value) => (format!("206 Partial Content\r\nContent-Range: {value}"), len - from, &body[from..]),
                Reply::Range => (format!("206 Partial Content\r\nContent-Range: bytes {from}-{}/{len}", len - 1), len - from, &body[from..]),
            };
            let header = format!("HTTP/1.1 {status}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n");
            let _ = socket.write_all(header.as_bytes()).await;
            let _ = socket.write_all(bytes).await;
        }
    });
    (manifest, ranges)
}

const MODEL: Missing = Missing { whisper: false, model: true, ffmpeg: false };

#[tokio::test]
async fn a_broken_download_resumes_in_a_new_installer_and_reports_whole_model_progress() {
    let (manifest, ranges) = model_server(b"model weights", vec![Reply::Break(5), Reply::Range]).await;
    let dir = tempfile::tempdir().unwrap();
    let models = dir.path().join("voice/models");
    let install = || installer(dir.path(), &manifest, "test-x64");
    install().install(MODEL, "standard", None, CancellationToken::new()).await.unwrap_err();
    assert_eq!(std::fs::read(models.join("m.bin.part")).unwrap(), b"model");
    let events = Arc::new(Mutex::new(Vec::new()));
    let log = events.clone();
    let sink: ProgressSink = Arc::new(move |p| log.lock().unwrap().push(p));
    install().install(MODEL, "standard", Some(sink), CancellationToken::new()).await.unwrap();
    assert_eq!(*ranges.lock().unwrap(), [None, Some("bytes=5-".to_owned())]);
    assert_eq!(std::fs::read(models.join("m.bin")).unwrap(), b"model weights");
    assert_eq!(names(&models), ["m.bin"]);
    let events = events.lock().unwrap();
    assert_eq!(events[0], Progress { label: "model".into(), downloaded: 5, total: 13 });
    assert!(events.iter().all(|p| p.total == 13));
    assert_eq!(events.last().unwrap().downloaded, 13);
}

#[tokio::test(start_paused = true)]
async fn silence_before_the_first_answer_times_out_after_a_minute() {
    use mixdog_rt::time::Instant;
    let (manifest, ranges) = model_server(b"model weights", vec![Reply::Silent]).await;
    let dir = tempfile::tempdir().unwrap();
    let installer = installer(dir.path(), &manifest, "test-x64");
    let install = installer.install(MODEL, "standard", None, CancellationToken::new());
    tokio::pin!(install);
    // Keep virtual time still until the real loopback socket has delivered the request.
    while ranges.lock().unwrap().is_empty() {
        tokio::select! {
            result = &mut install => panic!("ended before request: {result:?}"),
            () = tokio::task::yield_now() => {}
        }
    }
    let start = Instant::now();
    assert_eq!(install.await.unwrap_err(), "voice runtime download: no data for 60 seconds");
    assert!((Duration::from_secs(60)..Duration::from_secs(61)).contains(&start.elapsed()));
}

#[tokio::test]
async fn cancellation_keeps_the_received_prefix_for_the_next_install() {
    let body = vec![42; 256 * 1024];
    let (manifest, ranges) = model_server(&body, vec![Reply::Break(96 * 1024), Reply::Range]).await;
    let dir = tempfile::tempdir().unwrap();
    let models = dir.path().join("voice/models");
    let installer = installer(dir.path(), &manifest, "test-x64");
    let cancel = CancellationToken::new();
    let stop = cancel.clone();
    let sink: ProgressSink = Arc::new(move |p| {
        if p.downloaded > 0 {
            stop.cancel();
        }
    });
    assert_eq!(installer.install(MODEL, "standard", Some(sink), cancel).await.unwrap_err(), "cancelled");
    let prefix = std::fs::read(models.join("m.bin.part")).unwrap();
    assert!(!prefix.is_empty() && prefix.len() < body.len() && body.starts_with(&prefix));
    installer.install(MODEL, "standard", None, CancellationToken::new()).await.unwrap();
    assert_eq!(*ranges.lock().unwrap(), [None, Some(format!("bytes={}-", prefix.len()))]);
    assert_eq!(std::fs::read(models.join("m.bin")).unwrap(), body);
}

#[tokio::test]
async fn a_range_ignored_rejected_or_from_the_wrong_place_never_appends() {
    for reply in [Reply::Full, Reply::Unsatisfiable, Reply::BadRange("bytes 4-11/13"), Reply::BadRange("bytes 5-12/14")] {
        let mut expected = vec![Some("bytes=5-".to_owned())];
        if !matches!(reply, Reply::Full) {
            expected.push(None);
        }
        let (manifest, ranges) = model_server(b"model weights", vec![reply, Reply::Full]).await;
        let dir = tempfile::tempdir().unwrap();
        let models = dir.path().join("voice/models");
        std::fs::create_dir_all(&models).unwrap();
        std::fs::write(models.join("m.bin.part"), b"wrong").unwrap();
        installer(dir.path(), &manifest, "test-x64").install(MODEL, "standard", None, CancellationToken::new()).await.unwrap();
        assert_eq!(*ranges.lock().unwrap(), expected);
        assert_eq!(std::fs::read(models.join("m.bin")).unwrap(), b"model weights");
    }
}

#[tokio::test]
async fn a_damaged_prefix_fails_verification_and_the_next_install_starts_clean() {
    let (manifest, ranges) = model_server(b"model weights", vec![Reply::Range, Reply::Full]).await;
    let dir = tempfile::tempdir().unwrap();
    let models = dir.path().join("voice/models");
    std::fs::create_dir_all(&models).unwrap();
    std::fs::write(models.join("m.bin.part"), b"wrong").unwrap();
    let installer = installer(dir.path(), &manifest, "test-x64");
    let error = installer.install(MODEL, "standard", None, CancellationToken::new()).await.unwrap_err();
    assert!(error.contains("sha256 mismatch"), "{error}");
    assert!(names(&models).is_empty());
    installer.install(MODEL, "standard", None, CancellationToken::new()).await.unwrap();
    assert_eq!(*ranges.lock().unwrap(), [Some("bytes=5-".to_owned()), None]);
    assert_eq!(std::fs::read(models.join("m.bin")).unwrap(), b"model weights");
}

#[tokio::test]
async fn a_complete_part_needs_no_request_and_an_oversized_one_is_discarded_before_the_request() {
    let world = world(None).await;
    let dir = tempfile::tempdir().unwrap();
    let models = dir.path().join("voice/models");
    std::fs::create_dir_all(&models).unwrap();
    std::fs::write(models.join("m.bin.part"), b"model weights").unwrap();
    let installer = installer(dir.path(), &world.manifest, "test-x64");
    installer.install(MODEL, "standard", None, CancellationToken::new()).await.unwrap();
    assert!(world.log.lock().unwrap().is_empty());
    assert_eq!(std::fs::read(models.join("m.bin")).unwrap(), b"model weights");
    std::fs::remove_file(models.join("m.bin")).unwrap();
    std::fs::write(models.join("m.bin.part"), b"model weights!").unwrap();
    let mut missing = world.manifest;
    missing["models"]["standard"]["url"] = json!(format!("{}/missing", world.base));
    let error = self::installer(dir.path(), &missing, "test-x64").install(MODEL, "standard", None, CancellationToken::new()).await.unwrap_err();
    assert!(error.contains("404"));
    assert!(names(&models).is_empty());
}

#[tokio::test]
async fn switching_models_cleans_the_other_part_but_installing_vad_does_not() {
    let mut world = world(None).await;
    world.manifest["models"]["light"] = world.manifest["models"]["standard"].clone();
    world.manifest["models"]["light"]["filename"] = json!("small.bin");
    let dir = tempfile::tempdir().unwrap();
    let models = dir.path().join("voice/models");
    std::fs::create_dir_all(&models).unwrap();
    std::fs::write(models.join("m.bin.part"), b"model").unwrap();
    let installer = installer(dir.path(), &world.manifest, "test-x64");
    installer.install_vad().await.unwrap();
    assert_eq!(names(&models), ["m.bin.part", "v.bin"]);
    installer.install(MODEL, "light", None, CancellationToken::new()).await.unwrap();
    assert_eq!(names(&models), ["small.bin", "v.bin"]);
}

struct World {
    base: String,
    log: Arc<Mutex<Vec<String>>>,
    manifest: Value,
}

/// A manifest for platform `test-x64` whose assets the server holds; `model_sha` overrides the
/// model's digest.
async fn world(model_sha: Option<&str>) -> World {
    let whisper = zip_of(SERVER_NAME, b"server bytes");
    let ffmpeg = gz_of(b"ffmpeg bytes");
    let model = b"model weights".to_vec();
    let vad = b"silero weights".to_vec();
    let routes: BTreeMap<String, Vec<u8>> = [
        ("/whisper.zip".to_owned(), whisper.clone()),
        ("/ffmpeg.gz".to_owned(), ffmpeg.clone()),
        ("/model.bin".to_owned(), model.clone()),
        ("/vad.bin".to_owned(), vad.clone()),
    ]
    .into();
    let (base, log) = serve(routes).await;
    let model_entry = json!({
        "id": "m", "filename": "m.bin", "url": format!("{base}/model.bin"),
        "sha256": model_sha.map_or_else(|| hex(&model), str::to_owned), "size": model.len(),
    });
    let manifest = json!({
        "version": "1.0.0",
        "model": model_entry,
        "models": { "standard": model_entry },
        "vad": { "id": "v", "filename": "v.bin", "url": format!("{base}/vad.bin"), "sha256": hex(&vad), "size": vad.len() },
        "ffmpeg": { "version": "2.0", "platforms": { "test-x64": {
            "url": format!("{base}/ffmpeg.gz"), "sha256": hex(&ffmpeg), "size": ffmpeg.len(), "format": "gz", "executable": "ffmpeg",
        } } },
        "platforms": { "test-x64": { "variants": [{
            "id": "cpu", "requires": null, "url": format!("{base}/whisper.zip"), "sha256": hex(&whisper),
            "size": whisper.len(), "format": "zip", "executable": SERVER_NAME,
        }] } },
    });
    World { base, log, manifest }
}

const ALL: Missing = Missing { whisper: true, model: true, ffmpeg: true };

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> =
        std::fs::read_dir(dir).map(|r| r.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
    names.sort();
    names
}

#[test]
fn variants_are_picked_by_cuda_then_driver_then_the_catch_all_never_by_order() {
    let variants = vec![
        json!({ "id": "base", "requires": null }),
        json!({ "id": "driver", "requires": { "nvidiaDriver": true } }),
        json!({ "id": "cuda11", "requires": { "cudaMajor": 11 } }),
        json!({ "id": "cuda12", "requires": { "cudaMajor": 12 } }),
    ];
    let pick = |env: &VariantEnv| pick_variant(&variants, env).map(|v| v["id"].as_str().unwrap().to_owned());
    let env = |majors: &[u64], driver| VariantEnv { cuda_majors: majors.iter().copied().collect(), nvidia_driver: driver };
    assert_eq!(pick(&env(&[11, 12], true)).as_deref(), Some("cuda12"));
    assert_eq!(pick(&env(&[11], false)).as_deref(), Some("cuda11"));
    assert_eq!(pick(&env(&[], true)).as_deref(), Some("driver"));
    assert_eq!(pick(&env(&[], false)).as_deref(), Some("base"));
    assert_eq!(pick_variant(&variants[1..], &env(&[], false)).map(|v| v["id"].clone()), None);
}

fn installer(data: &Path, manifest: &Value, platform: &str) -> ManagedVoiceInstaller {
    let tokens = mixdog_rt::testing::tokens();
    ManagedVoiceInstaller::new(InstallerParts {
        data_dir: data.to_owned(),
        manifest: manifest.clone(),
        platform_keys: vec![platform.to_owned()],
        env_vars: Vec::new(),
        pid: std::process::id(),
        durability: tokens.durability_io,
        bulk: tokens.cpu_bulk,
        now: Arc::new(|| std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64),
    })
}
#[tokio::test]
async fn a_toggle_on_installs_every_missing_piece_and_cleans_up_after_itself() {
    let world = world(None).await;
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    // A garbage lock, a superseded runtime, an undeclared weight and a partial download, as a crashed install leaves.
    std::fs::create_dir_all(data.join("voice-runtime/whisper-0.9.0-cpu")).unwrap();
    std::fs::write(data.join("voice-runtime/.install.lock"), "garbage").unwrap();
    std::fs::create_dir_all(data.join("voice/models")).unwrap();
    std::fs::write(data.join("voice/models/old.bin"), "old").unwrap();
    std::fs::write(data.join("voice/models/.staging-1-2-m.bin"), "partial").unwrap();

    installer(data, &world.manifest, "test-x64").install(ALL, "standard", None, CancellationToken::new()).await.unwrap();

    let manifest = RuntimeManifest::from_json(&world.manifest, "test-x64", "standard").unwrap();
    let runtime = resolve_voice_runtime(data, &manifest);
    assert!(runtime.installed && !runtime.stale, "{runtime:?}");
    assert_eq!(std::fs::read_to_string(data.join("voice-runtime/active-version")).unwrap(), "whisper-1.0.0-cpu");
    assert_eq!(std::fs::read_to_string(data.join("ffmpeg-runtime/active-version")).unwrap(), "ffmpeg-2.0");
    assert_eq!(std::fs::read(data.join("ffmpeg-runtime/ffmpeg-2.0/ffmpeg")).unwrap(), b"ffmpeg bytes");
    assert_eq!(names(&data.join("voice-runtime")), ["active-version", "whisper-1.0.0-cpu"]);
    assert_eq!(names(&data.join("ffmpeg-runtime")), ["active-version", "ffmpeg-2.0"]);
    assert_eq!(names(&data.join("voice/models")), ["m.bin"]);

    // Nothing missing: nothing is fetched again.
    let before = world.log.lock().unwrap().len();
    installer(data, &world.manifest, "test-x64").install(ALL, "standard", None, CancellationToken::new()).await.unwrap();
    assert_eq!(world.log.lock().unwrap().len(), before, "an installed component is never re-fetched ({})", world.base);
}

/// Defect caught: the VAD weight was not fetched and verified beside the model, a model install swept it away as an
/// undeclared file, or a failed fetch left a partial file.
#[tokio::test]
async fn the_vad_weight_is_fetched_verified_and_kept_beside_the_model() {
    let world = world(None).await;
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    let installer = installer(data, &world.manifest, "test-x64");
    installer.install(ALL, "standard", None, CancellationToken::new()).await.unwrap();
    installer.install_vad().await.unwrap();
    assert_eq!(std::fs::read(data.join("voice/models/v.bin")).unwrap(), b"silero weights");
    let manifest = RuntimeManifest::from_json(&world.manifest, "test-x64", "standard").unwrap();
    assert_eq!(resolve_voice_runtime(data, &manifest).vad_model_path, Some(data.join("voice/models/v.bin")));

    // A model re-fetch keeps the declared VAD weight.
    std::fs::remove_file(data.join("voice/models/m.bin")).unwrap();
    installer.install(Missing { whisper: false, model: true, ffmpeg: false }, "standard", None, CancellationToken::new()).await.unwrap();
    assert_eq!(names(&data.join("voice/models")), ["m.bin", "v.bin"]);

    // A VAD weight the server no longer has fails the fetch and leaves nothing behind.
    let mut gone = world.manifest.clone();
    gone["vad"]["url"] = json!(format!("{}/gone.bin", world.base));
    std::fs::remove_file(data.join("voice/models/v.bin")).unwrap();
    let error = self::installer(data, &gone, "test-x64").install_vad().await.unwrap_err();
    assert!(error.contains("404"), "{error}");
    assert_eq!(names(&data.join("voice/models")), ["m.bin"]);
}

#[tokio::test]
async fn a_digest_that_does_not_match_fails_the_install_and_removes_the_partial_file() {
    let world = world(Some(&"0".repeat(64))).await;
    let dir = tempfile::tempdir().unwrap();
    let error = installer(dir.path(), &world.manifest, "test-x64")
        .install(Missing { whisper: false, model: true, ffmpeg: false }, "standard", None, CancellationToken::new())
        .await
        .unwrap_err();
    assert!(error.starts_with("[voice-runtime] sha256 mismatch for "), "{error}");
    assert!(error.contains(&format!("expected {}", "0".repeat(64))), "{error}");
    assert!(names(&dir.path().join("voice/models")).is_empty(), "no staging file and no lock stay behind");
}
#[tokio::test]
async fn a_live_installer_still_owns_its_part_after_thirty_minutes() {
    let dir = tempfile::tempdir().unwrap();
    let installer = installer(dir.path(), &json!({}), "x");
    let lock = installer.acquire(&dir.path().join("voice/models"), "install").await.unwrap();
    let path = lock.path.clone();
    let later = installer.now() + LOCK_MAX_AGE_MS + 1;
    let attempt = with_proof!(installer, move |proof| try_lock(proof, &path, 1, later, Waits::default())).unwrap();
    assert!(matches!(attempt, Attempt::Wait(_)));
    assert!(lock.path.exists());
}

#[tokio::test]
async fn a_lock_is_listed_while_held_and_unlinked_when_its_install_is_dropped() {
    let dir = tempfile::tempdir().unwrap();
    let installer = installer(dir.path(), &json!({}), "x");
    let (root, path) = (dir.path().join("r"), dir.path().join("r/.install.lock"));
    let lock = installer.acquire(&root, "install").await.unwrap();
    assert!(path.exists() && held().contains(&path));
    drop(lock);
    assert!(!path.exists() && !held().contains(&path), "a cancelled install leaves no lock behind");
    let lock = installer.acquire(&root, "install").await.unwrap();
    installer.release(lock).await;
    assert!(!path.exists() && !held().contains(&path));
}

/// Optional end-to-end check. Supply a local recording, and optionally a directory
/// containing the four original, pinned Linux release assets for an offline trial.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[tokio::test]
#[ignore = "downloads the managed runtime and light model; needs COY_TEST_VOICE_WAV"]
async fn real_light_dictation() {
    use crate::tidy::process::Processes;
    use crate::voice::{ProcessAudioTools, VoicePipeline, WhisperServer, pipeline::tests::Fixed};
    let wav = std::env::var_os("COY_TEST_VOICE_WAV").expect("COY_TEST_VOICE_WAV");
    let dir = tempfile::tempdir().unwrap();
    let audio = dir.path().join("take.wav");
    std::fs::copy(wav, &audio).unwrap();
    let mut manifest: Value = serde_json::from_str(include_str!("../../../../../../../src/runtime/channels/data/voice-runtime-manifest.json")).unwrap();
    let platform = "linux-x64";
    if let Some(folder) = std::env::var_os("COY_TEST_VOICE_ASSETS") {
        let files = [
            ("/platforms/linux-x64/variants/0", "whisper/server.zip"),
            ("/ffmpeg/platforms/linux-x64", "ffmpeg/ffmpeg.gz"),
            ("/models/light", "light/model.bin"),
            ("/vad", "vad/vad.bin"),
        ];
        let routes = files.iter().map(|(_, file)| (format!("/{file}"), std::fs::read(Path::new(&folder).join(file)).unwrap())).collect();
        let (base, _) = serve(routes).await;
        for (pointer, file) in files {
            manifest.pointer_mut(pointer).unwrap()["url"] = json!(format!("{base}/{file}"));
        }
    }
    let installer = installer(dir.path(), &manifest, platform);
    let started = std::time::Instant::now();
    installer.install(ALL, "light", None, CancellationToken::new()).await.unwrap();
    installer.install_vad().await.unwrap();
    eprintln!("Install: {:?}", started.elapsed());
    let processes = Processes::for_tests();
    let server = Arc::new(WhisperServer::with_defaults(&processes));
    let settings = json!({"enabled": true, "language": "ko", "transcription": {"modelId": "light", "threadCount": 4}});
    let pipeline = Arc::new(
        VoicePipeline::new(
            dir.path().to_owned(),
            RuntimeManifest::from_json(&manifest, platform, "standard").unwrap(),
            Arc::new(Fixed(settings)),
            server.clone(),
            Arc::new(ProcessAudioTools(processes)),
            mixdog_rt::testing::tokens().durability_io,
        )
        .with_light(RuntimeManifest::from_json(&manifest, platform, "light")),
    );
    for i in 1..=2 {
        let start = std::time::Instant::now();
        let text = pipeline.transcribe(&audio, None, &CancellationToken::new()).await.unwrap();
        eprintln!("Take {i}: {:?} {text:?}", start.elapsed());
        assert!(text.is_some());
    }
    server.stop().await;
}

#[tokio::test]
async fn both_declared_models_survive_a_switch() {
    let mut world = world(None).await;
    let dir = tempfile::tempdir().unwrap();
    world.manifest["models"]["light"] = world.manifest["models"]["standard"].clone();
    world.manifest["models"]["light"]["filename"] = json!("small.bin");
    let installer = installer(dir.path(), &world.manifest, "test-x64");
    for key in ["standard", "light", "standard"] {
        installer.install(ALL, key, None, CancellationToken::new()).await.unwrap();
    }
    assert_eq!(names(&dir.path().join("voice/models")), ["m.bin", "small.bin"]);
    assert_eq!(world.log.lock().unwrap().iter().filter(|path| path.as_str() == "/model.bin").count(), 2);
}
