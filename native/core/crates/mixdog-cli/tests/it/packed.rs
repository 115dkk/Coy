//! The archive carries programs, not a JS package. Exercise a copy outside the checkout.
#![allow(clippy::disallowed_methods, reason = "process tests own the child and its temporary profile")]

use std::fs;
use std::path::PathBuf;
use std::process::{Child, Command};
use std::sync::Arc;
use std::time::Duration;

use mixdog_app_server_client::ctl::{CtlClient, StopMode, StopReason};
use mixdog_app_server_client::discovery::Discovery;
use mixdog_app_server_client::ws::{FixedEndpoint, WsConnector};
use mixdog_app_server_client::{ConnectOptions, ProtocolClient, Target, connect};
use serde_json::json;

struct Packed(tempfile::TempDir);
impl Packed {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("bin");
        fs::create_dir(&bin).unwrap();
        let exe = PathBuf::from(mixdog_testkit::bin_exe!("coyd"));
        fs::copy(&exe, bin.join(exe.file_name().unwrap())).unwrap();
        Self(dir)
    }

    fn command(&self, verb: &str) -> Command {
        let dir = self.0.path();
        let mut cmd = Command::new(dir.join("bin").join(format!("coyd{}", std::env::consts::EXE_SUFFIX)));
        cmd.arg(verb).current_dir(dir).env_clear();
        for key in ["PATH", "SystemRoot", "COMSPEC", "PATHEXT"] {
            if let Some(value) = std::env::var_os(key) {
                cmd.env(key, value);
            }
        }
        for key in ["HOME", "USERPROFILE", "APPDATA", "LOCALAPPDATA", "TMP", "TEMP", "TMPDIR"] {
            cmd.env(key, dir);
        }
        cmd.env("COY_HOME", dir.join("home")).env("COY_RUNTIME_ROOT", dir.join("runtime")).env("COY_DAEMON_SKIP_MEMORY", "1");
        cmd
    }

    fn shipped(&self) -> PathBuf {
        self.0.path().join("home/data/shipped")
    }
}

struct Daemon(Child);
impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[tokio::test]
async fn the_packed_daemon_serves_its_own_skills_and_rules() {
    let packed = Packed::new();
    let mut daemon = Daemon(packed.command("serve").spawn().unwrap());
    let discovery = packed.0.path().join("runtime/daemon.json");
    tokio::time::timeout(Duration::from_secs(90), async {
        let doc = loop {
            assert_eq!(daemon.0.try_wait().unwrap(), None, "serve exited before discovery");
            if let Ok(doc) = Discovery::read(&discovery)
                && doc.core.state == "serving"
            {
                break doc;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        };
        let connector = WsConnector::new(Arc::new(FixedEndpoint(doc.rpc_endpoint().unwrap())));
        let info = serde_json::from_value(json!({"name":"archive", "version":env!("CARGO_PKG_VERSION"), "kind":"desktop"})).unwrap();
        let client = connect(ConnectOptions::new(Target { id: "local".into() }, Arc::new(connector), info)).await.unwrap();
        let status = client.call_raw("skills/skillsStatus", json!({}), Default::default()).await.unwrap();
        let skill = status["skills"].as_array().unwrap().iter().find(|row| row["name"] == "skill-creator" && row["owner"]["kind"] == "builtin").unwrap();
        let tree = fs::read_dir(packed.shipped()).unwrap().next().unwrap().unwrap().path();
        assert_eq!(fs::read_to_string(tree.join("hash")).unwrap(), tree.file_name().unwrap().to_str().unwrap());
        let source = tree.join("src/defaults/skills/skill-creator/SKILL.md");
        assert_eq!(fs::canonicalize(skill["filePath"].as_str().unwrap()).unwrap(), source.canonicalize().unwrap());
        let rules = client.call_raw("instructions/listInstructionFiles", json!({"group":"shared"}), Default::default()).await.unwrap();
        assert!(rules.as_array().unwrap().iter().any(|row| row["id"] == "05-tool-calls" && row["defaultBody"].as_str().is_some_and(|s| !s.is_empty())));
        client.close().await;
        CtlClient::new(doc.control_endpoint()).stop(StopMode::WhenIdle, StopReason::Quit, None).await.unwrap();
        while daemon.0.try_wait().unwrap().is_none() {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(daemon.0.wait().unwrap().success());
    })
    .await
    .expect("archive daemon deadline");
}

#[test]
fn only_a_persons_script_requires_javascript() {
    let packed = Packed::new();
    let script = packed.0.path().join("own.mjs");
    fs::write(&script, "console.log('not shipped')").unwrap();
    let out = packed.command("skill-run").arg(script).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    let error = String::from_utf8_lossy(&out.stderr);
    assert!(error.contains("js_runtime_required") && error.contains("JavaScript runtime"), "{error}");
}

#[test]
fn migrate_unpacks_after_locking_and_shipped_scripts_stay_native() {
    let packed = Packed::new();
    let data = packed.shipped().parent().unwrap().to_owned();
    let owner = mixdog_app_server_daemon::ownership::acquire(&data).unwrap();
    assert!(!packed.command("migrate").output().unwrap().status.success());
    assert!(!packed.shipped().exists());
    drop(owner);
    let out = packed.command("migrate").output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(serde_json::from_slice::<serde_json::Value>(&out.stdout).unwrap()["manifest_sha256"].is_string());
    let tree = fs::read_dir(packed.shipped()).unwrap().next().unwrap().unwrap().path();
    let skill = tree.join("src/defaults/skills/skill-creator");
    let out = packed.command("skill-run").arg(skill.join("scripts/validate-skill.mjs")).arg(skill).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(String::from_utf8_lossy(&out.stdout).contains("Valid skill: skill-creator"));
}

#[test]
fn an_explicit_root_skips_unpack_but_does_not_hide_a_broken_manifest() {
    let packed = Packed::new();
    let mut cmd = packed.command("migrate");
    cmd.env("COY_ROOT", packed.0.path().join("custom"));
    assert!(cmd.output().unwrap().status.success());
    assert!(!packed.shipped().exists());
    fs::write(packed.0.path().join("bin/js-runtime.json"), r#"{"program":"./missing","packageRoot":"."}"#).unwrap();
    let out = cmd.output().unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("does not exist"));
}

/// A local chat endpoint for one headless turn, including the provider's optional discovery calls.
async fn provider(listener: tokio::net::TcpListener) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    loop {
        let (mut socket, _) = listener.accept().await.unwrap();
        tokio::spawn(async move {
            let mut request = Vec::new();
            let mut block = [0; 8192];
            loop {
                let Ok(n) = socket.read(&mut block).await else { return };
                if n == 0 {
                    return;
                }
                request.extend_from_slice(&block[..n]);
                let mut headers = [httparse::EMPTY_HEADER; 64];
                let mut parsed = httparse::Request::new(&mut headers);
                let httparse::Status::Complete(offset) = parsed.parse(&request).unwrap() else { continue };
                let length = parsed
                    .headers
                    .iter()
                    .find(|h| h.name.eq_ignore_ascii_case("content-length"))
                    .map_or(0, |h| std::str::from_utf8(h.value).unwrap().parse::<usize>().unwrap());
                if request.len() < offset + length {
                    continue;
                }
                let reply = if parsed.path == Some("/v1/chat/completions") {
                    concat!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n",
                        "data: {\"id\":\"c1\",\"model\":\"m\",\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":\"archive-ok\"},\"finish_reason\":\"stop\"}]}\n\n",
                        "data: [DONE]\n\n"
                    )
                } else {
                    "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                };
                let _ = socket.write_all(reply.as_bytes()).await;
                return;
            }
        });
    }
}

#[tokio::test]
async fn exec_completes_a_turn_beside_the_owner_without_retiring_its_tree() {
    let packed = Packed::new();
    let old = packed.shipped().join("other-build");
    fs::create_dir_all(&old).unwrap();
    let _owner = mixdog_app_server_daemon::ownership::acquire(packed.shipped().parent().unwrap()).unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let config = json!({"custom-x":{"type":"custom","schemaVersion":2,"name":"X","protocol":"openai-chat",
        "baseURL":format!("http://{}/v1",listener.local_addr().unwrap()),"apiKeyEnv":"PACKED_KEY"}});
    let server = tokio::spawn(provider(listener));
    let mut cmd = packed.command("exec");
    cmd.env("PACKED_KEY", "local").args(["--provider", "custom-x", "--model", "m", "--provider-config", &config.to_string(), "hi"]);
    let out = tokio::task::spawn_blocking(move || cmd.output().unwrap()).await.unwrap();
    server.abort();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "archive-ok");
    assert!(old.is_dir());
    assert!(fs::read_dir(packed.shipped()).unwrap().any(|tree| tree.unwrap().path().join("src/defaults/plugin.json").is_file()));
}
