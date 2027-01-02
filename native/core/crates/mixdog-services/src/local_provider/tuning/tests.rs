use std::collections::VecDeque;
use std::fs;
use std::sync::Mutex;

use async_trait::async_trait;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Notify;

use super::*;
use crate::local_provider::installations::wait;
use crate::local_provider::provider::{
    Parts,
    tests::{NoNet, install_fake_bundle},
};
use crate::local_provider::server_process::{ExitInfo, Health, Launcher, LogSink, RunningProcess, Timing};
#[cfg(target_os = "linux")]
use crate::local_provider::server_process::{LoopbackHealth, SystemLauncher};
use crate::tidy::process::Processes;

const ID: &str = "qwen3.5-0.8b-q8-0";

fn speed(write: f64) -> LocalSpeeds {
    LocalSpeeds { read_per_second: 400.0, write_per_second: write }
}

#[test]
fn only_the_same_card_runtime_and_context_apply_and_caches_replace_each_other() {
    let mut gpu = Gpu { index: 0, uuid: "card".into(), vendor: "NVIDIA", name: "test".into(), memory_bytes: 12 << 30, free_memory_bytes: 8 << 30 };
    let target = Target { version: "b12977".into(), card: Some(Card::from(&gpu)), window: 16384 };
    let choices = candidates(Some(&gpu), 10 << 30, Features { moe: true, mtp: true });
    use Setting::*;
    assert_eq!(choices, [LargeBatch, ExpertCache(2048), ExpertCache(4096), DraftMtp]);
    let combined = choices[2].add_to(&choices[..2]);
    assert_eq!(combined, [LargeBatch, ExpertCache(4096)]);
    let mut args = Vec::new();
    for setting in combined {
        setting.append(&mut args);
    }
    assert_eq!(args, ["--ubatch-size", "2048", "--moe-cache-mib", "4096", "--moe-cache-cpu-share", "0.5"]);
    assert!(!target.matches(Some("b12978"), Some(&gpu), 16384));
    assert!(!target.matches(Some("b12977"), Some(&gpu), 32768));
    assert!(!target.matches(Some("b12977"), None, 16384));
    gpu.free_memory_bytes = 0;
    assert!(target.matches(Some("b12977"), Some(&gpu), 16384));
    gpu.memory_bytes /= 2;
    assert!(!target.matches(Some("b12977"), Some(&gpu), 16384));
    gpu.memory_bytes *= 2;
    gpu.uuid = "other".into();
    assert!(!target.matches(Some("b12977"), Some(&gpu), 16384));
}

#[test]
fn a_trial_far_behind_the_fastest_is_cut_short() {
    assert_eq!(limit(Duration::from_secs(20)), Patience::InAll(Duration::from_secs(70)));
}

#[derive(Clone, Copy)]
enum Response {
    Speed(f64),
    Wait,
    Dies,
}

#[derive(Default)]
struct Script {
    responses: Mutex<VecDeque<Response>>,
    starts: Mutex<Vec<Vec<String>>>,
    listener: Mutex<Option<TcpListener>>,
    entered: Arc<Notify>,
    release: Arc<Notify>,
}

struct Child(CancellationToken);

#[async_trait]
impl RunningProcess for Child {
    async fn wait(&self) -> ExitInfo {
        self.0.cancelled().await;
        ExitInfo { exit_code: Some(0), signal: None }
    }
    fn kill(&self) {
        self.0.cancel();
    }
}

#[async_trait]
impl Health for Script {
    async fn check(&self, _: u16, _: &str) -> bool {
        true
    }
    async fn free_port(&self) -> Result<u16, String> {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        *self.listener.lock().unwrap() = Some(listener);
        Ok(port)
    }
}

async fn reply(socket: TcpStream, response: Response, entered: &Notify, release: &Notify) -> std::io::Result<()> {
    let mut stream = BufReader::new(socket);
    let mut line = String::new();
    let mut length = 0;
    loop {
        line.clear();
        if stream.read_line(&mut line).await? == 0 {
            return Ok(());
        }
        if line == "\r\n" {
            break;
        }
        if let Some(value) = line.to_lowercase().strip_prefix("content-length: ") {
            length = value.trim().parse().unwrap();
        }
    }
    let mut body = vec![0; length];
    stream.read_exact(&mut body).await?;
    let mut events = vec![json!({"content": "", "stop": true, "timings": {"prompt_per_second": 1.0, "predicted_per_second": 1.0}})];
    if length > 0 {
        let request: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(request["cache_prompt"], false);
        assert_eq!(request["temperature"], 0);
        if request["n_predict"] == 200 {
            assert!(request["prompt"].as_str().unwrap().contains("RequestQueue"));
            let mut begun = String::from("HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n");
            for processed in [0, 500, 1000] {
                let progress = json!({"total": 1000, "cache": 0, "processed": processed, "time_ms": processed});
                begun += &format!("data: {}\n\n", json!({"content": "", "stop": false, "tokens_predicted": 0, "prompt_progress": progress}));
            }
            stream.write_all(begun.as_bytes()).await?;
            let rate = match response {
                Response::Speed(write) => write,
                Response::Wait => {
                    entered.notify_one();
                    release.notified().await;
                    40.0
                }
                Response::Dies => unreachable!(),
            };
            events[0]["timings"] = json!({"prompt_per_second": 400.0, "predicted_per_second": rate});
            events.insert(0, json!({"content": "x", "stop": false, "tokens_predicted": 100}));
            let rest: String = events.iter().map(|event| format!("data: {event}\n\n")).collect();
            // An event may come in pieces.
            let (one, other) = rest.split_at(30);
            stream.write_all(one.as_bytes()).await?;
            tokio::task::yield_now().await;
            return stream.write_all(other.as_bytes()).await;
        }
        assert_eq!(request["n_predict"], 4);
    }
    let text: String = events.iter().map(|event| format!("data: {event}\n\n")).collect();
    let message = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}", text.len());
    stream.write_all(message.as_bytes()).await
}

#[async_trait]
impl Launcher for Script {
    async fn launch(&self, _: &str, args: &[String], _: &str, _: &[(String, String)], _: LogSink) -> Result<Arc<dyn RunningProcess>, String> {
        self.starts.lock().unwrap().push(args.to_vec());
        let response = self.responses.lock().unwrap().pop_front().unwrap_or(Response::Speed(10.0));
        if matches!(response, Response::Dies) {
            return Err("out of memory".into());
        }
        let listener = self.listener.lock().unwrap().take().unwrap();
        let (entered, release) = (self.entered.clone(), self.release.clone());
        let token = CancellationToken::new();
        let child = Arc::new(Child(token.clone()));
        tokio::spawn(async move {
            let serve = async {
                while let Ok((socket, _)) = listener.accept().await {
                    let _ = reply(socket, response, &entered, &release).await;
                }
            };
            tokio::select! { _ = token.cancelled() => {}, _ = serve => {} }
        });
        Ok(child)
    }
}

fn parts(dir: &Path, processes: Processes, launcher: Arc<dyn Launcher>, health: Arc<dyn Health>) -> Parts {
    Parts {
        data_dir: dir.into(),
        processes,
        launcher,
        health,
        fetcher: Arc::new(NoNet),
        hf_http: Box::new(NoNet),
        timing: Timing::default(),
        idle_ttl_seconds: Some(0),
        platform_key: Some("linux-x64-vulkan".into()),
        enabled: false,
    }
}

fn model(p: &LocalProvider) -> PathBuf {
    fs::create_dir_all(p.catalog.model_root()).unwrap();
    p.catalog.model_path(&p.catalog.model_entry(ID).unwrap())
}

async fn scripted(dir: &Path, script: Arc<Script>) -> Arc<LocalProvider> {
    let contents = crate::local_provider::gguf::tests::sample(32768);
    let mut manifest = crate::local_provider::more_models::manifest();
    let entry = manifest["models"].as_array_mut().unwrap().iter_mut().find(|row| row["id"] == ID).unwrap();
    entry["size"] = json!(contents.len());
    let p = LocalProvider::new_with_manifest(parts(dir, Processes::for_tests(), script.clone(), script), Some(manifest));
    p.wait_startup_ready().await;
    let runtime = p.catalog.runtime_directory().join(format!("llama-{}", p.catalog.runtime_version()));
    fs::create_dir_all(&runtime).unwrap();
    fs::write(runtime.join("llama-server"), "fake").unwrap();
    assert!(p.start_maintenance(ID, "tune").await.is_err());
    fs::write(model(&p), contents).unwrap();
    p
}

async fn start(p: &Arc<LocalProvider>) -> (String, crate::local_provider::installations::Completion) {
    let job = p.start_maintenance(ID, "tune").await.unwrap();
    let (_, _, done) = p.installs.active_job("tune", Some(ID)).unwrap();
    (job["jobId"].as_str().unwrap().to_owned(), done)
}

#[tokio::test]
async fn requests_and_trials_load_the_same_bundle_and_a_missing_companion_prevents_saving() {
    let dir = tempfile::tempdir().unwrap();
    let script = Arc::new(Script::default());
    let p = scripted(dir.path(), script.clone()).await;
    let (id, [weights, shard, adapter]) = install_fake_bundle(&p).await;
    fs::write(&shard, b"x").unwrap();
    assert!(p.start_maintenance(&id, "tune").await.is_err());
    assert!(p.ensure_server(&id, None).await.is_err());
    fs::write(shard, b"ngram").unwrap();
    p.ensure_server(&id, None).await.unwrap();

    script.responses.lock().unwrap().push_back(Response::Wait);
    p.start_maintenance(&id, "tune").await.unwrap();
    let (_, _, done) = p.installs.active_job("tune", Some(&id)).unwrap();
    script.entered.notified().await;
    fs::remove_file(&adapter).unwrap();
    script.release.notify_one();
    assert!(wait(done).await.unwrap_err().message.contains("model files changed"));
    assert!(!path(dir.path(), &id).exists());
    let starts = script.starts.lock().unwrap();
    assert_eq!(starts.len(), 2);
    for args in starts.iter() {
        assert!(args.windows(2).any(|pair| pair == ["--model", weights.to_str().unwrap()]));
        assert!(args.windows(2).any(|pair| pair == ["--lora", adapter.to_str().unwrap()]));
    }
}

#[tokio::test]
async fn local_requests_report_the_current_holder_then_only_a_cold_load() {
    use crate::local_provider::installed_models::ManagedRuntime;
    use mixdog_ai::providers::local::{LocalRuntime, LocalWait};

    let dir = tempfile::tempdir().unwrap();
    let script = Arc::new(Script::default());
    let p = scripted(dir.path(), script.clone()).await;
    let runtime = ManagedRuntime(p.clone());
    let first = runtime.begin(ID, &|_| panic!("free lane")).await.unwrap();
    script.responses.lock().unwrap().push_back(Response::Wait);
    let (_, done) = start(&p).await;
    while p.queue.status()["queuedRequests"] != 1 {
        tokio::task::yield_now().await;
    }
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let report = |wait| tx.send(wait).unwrap();
    let mut next = Box::pin(runtime.begin(ID, &report));
    tokio::select! {
        _ = &mut next => panic!("passed the first request"),
        wait = rx.recv() => assert_eq!(wait, Some(LocalWait::Request)),
    }
    drop(first);
    tokio::select! {
        _ = &mut next => panic!("passed the measurement"),
        wait = rx.recv() => assert_eq!(wait, Some(LocalWait::Measurement)),
    }
    script.entered.notified().await;
    let mut behind = Box::pin(runtime.begin(ID, &report));
    tokio::select! {
        _ = &mut behind => panic!("passed the measurement"),
        wait = rx.recv() => assert_eq!(wait, Some(LocalWait::Measurement)),
    }
    drop(behind);
    script.release.notify_one();
    wait(done).await.unwrap();
    let slot = next.await.unwrap();
    runtime.ensure_server(ID, slot.startup_cancel(), &report).await.unwrap();
    assert_eq!(rx.try_recv(), Ok(LocalWait::Load));
    drop(slot);
    while p.queue.status()["activeRequests"] != 0 {
        tokio::task::yield_now().await;
    }
    let warm = runtime.begin(ID, &report).await.unwrap();
    runtime.ensure_server(ID, warm.startup_cancel(), &report).await.unwrap();
    assert!(rx.try_recv().is_err());
    drop(warm);
    p.stop().await;
}

#[tokio::test]
async fn the_winner_reaches_a_waiting_request_and_a_cancelled_rerun_preserves_it() {
    use Response::*;
    let dir = tempfile::tempdir().unwrap();
    let script = Arc::new(Script::default());
    let p = scripted(dir.path(), script.clone()).await;
    script.responses.lock().unwrap().extend([Speed(10.0), Wait, Speed(42.0)]);
    let busy = p.queue.try_acquire_idle().unwrap();
    let (_, done) = start(&p).await;
    while p.queue.status()["queuedRequests"] != 1 {
        tokio::task::yield_now().await;
    }
    assert!(script.starts.lock().unwrap().is_empty());
    drop(busy);
    script.entered.notified().await;
    let job = p.installs.status().pop().unwrap();
    assert_eq!(job["candidate"], "ubatch-2048");
    assert_eq!((job["done"].as_u64(), job["total"].as_u64()), (Some(1), Some(4)));
    // One of four trials, and the whole text of the second is read.
    while p.installs.status().pop().unwrap()["percent"].as_f64() != Some(37.0) {
        tokio::task::yield_now().await;
    }
    let request = {
        let p = p.clone();
        tokio::spawn(async move { p.queue.run(None, |cancel| p.ensure_server(ID, Some(cancel))).await.unwrap().unwrap() })
    };
    while p.queue.status()["queuedRequests"] != 1 {
        tokio::task::yield_now().await;
    }
    assert!(!request.is_finished());
    script.release.notify_one();
    wait(done).await.unwrap();
    request.await.unwrap();
    let record = Record::read(dir.path(), ID).unwrap();
    assert_eq!(record.settings, [Setting::LargeBatch]);
    assert_eq!(record.best, speed(40.0));
    assert_eq!(record.before, speed(10.0));
    let args = script.starts.lock().unwrap().last().unwrap().clone();
    assert!(args.contains(&"--ubatch-size".to_owned()) && !args.contains(&"--spec-type".to_owned()));
    let saved = path(dir.path(), ID);
    let old = fs::read(&saved).unwrap();
    script.responses.lock().unwrap().extend([Speed(20.0), Wait]);
    let (id, done) = start(&p).await;
    script.entered.notified().await;
    p.installs.cancel(&id).unwrap();
    assert!(wait(done).await.is_err());
    assert_eq!(fs::read(&saved).unwrap(), old);
    p.discard_installation("tune", Some(ID)).await.unwrap();
    assert_eq!(p.server.status()["running"], false);
    p.set_context(ID, Some(16384)).await.unwrap();
    let status = p.status().await.unwrap();
    let row = status["models"].as_array().unwrap().iter().find(|m| m["id"] == ID).unwrap();
    assert_eq!(row["tuning"]["applies"], false);
    let token = p.model_details(ID).await.unwrap()["confirmationToken"].as_str().unwrap().to_owned();
    p.delete_model(&token).await.unwrap();
    assert!(!saved.exists());
}

#[tokio::test]
async fn a_computer_that_was_busy_during_the_first_run_makes_no_winner() {
    use Response::*;
    let dir = tempfile::tempdir().unwrap();
    let script = Arc::new(Script::default());
    let p = scripted(dir.path(), script.clone()).await;
    script.responses.lock().unwrap().extend([Speed(1.0), Speed(20.0), Speed(19.0), Speed(20.0)]);
    wait(start(&p).await.1).await.unwrap();
    let record = Record::read(dir.path(), ID).unwrap();
    assert_eq!(record.settings, []);
    assert_eq!((record.before, record.best), (speed(20.0), speed(20.0)));
    assert!(!script.starts.lock().unwrap().last().unwrap().contains(&"--ubatch-size".to_owned()));

    // A real winner stays, and what it is compared with is the better of the two runs.
    script.responses.lock().unwrap().extend([Speed(1.0), Speed(40.0), Speed(40.0), Speed(20.0)]);
    wait(start(&p).await.1).await.unwrap();
    let record = Record::read(dir.path(), ID).unwrap();
    assert_eq!(record.settings, [Setting::LargeBatch]);
    assert_eq!((record.before, record.best), (speed(20.0), speed(40.0)));
}

#[tokio::test]
async fn only_a_failed_baseline_fails_the_job() {
    use Response::*;
    let dir = tempfile::tempdir().unwrap();
    let script = Arc::new(Script::default());
    let p = scripted(dir.path(), script.clone()).await;
    script.responses.lock().unwrap().extend([Dies, Speed(10.0), Dies, Speed(20.0)]);
    assert!(wait(start(&p).await.1).await.unwrap_err().message.contains("out of memory"));
    wait(start(&p).await.1).await.unwrap();
    let record = Record::read(dir.path(), ID).unwrap();
    assert_eq!(record.settings, [Setting::NgramMod]);
    assert!(record.attempts[1].speeds.is_none());
    assert_eq!(record.best, speed(20.0));
}

#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs COY_TUNE_RUNTIME (pinned llama runtime folder) and COY_TUNE_MODEL (GGUF)"]
async fn measure_pinned_cpu() {
    let dir = tempfile::tempdir().unwrap();
    let processes = Processes::for_tests();
    let launcher = Arc::new(SystemLauncher::new(&processes));
    let p = LocalProvider::new(parts(dir.path(), processes, launcher, Arc::new(LoopbackHealth::default())));
    p.wait_startup_ready().await;
    let rt = p.catalog.runtime_directory();
    fs::create_dir_all(&rt).unwrap();
    std::os::unix::fs::symlink(std::env::var_os("COY_TUNE_RUNTIME").unwrap(), rt.join(format!("llama-{}", p.catalog.runtime_version()))).unwrap();
    std::os::unix::fs::symlink(std::env::var_os("COY_TUNE_MODEL").unwrap(), model(&p)).unwrap();
    wait(start(&p).await.1).await.unwrap();
    let record = Record::read(dir.path(), ID).unwrap();
    assert!(record.target.card.is_none());
    println!("{}", serde_json::to_string_pretty(&record).unwrap());
}
