//! A software phone against the serving daemon, with a stand-in screen, isolated key store and a pending approval.

use crate::ssh_origin_tests::{attach, call};
use futures::{SinkExt as _, StreamExt as _};
use mixdog_core_api::ids::{Method, ServerRequestId, ThreadId};
use mixdog_core_api::server_request::PendingServerRequest;
use mixdog_core_api::{CoreHandle as _, ServerRequestSink as _};
use mixdog_reach::screen::{FromScreen, ToScreen, stand_in::StandIn};
use mixdog_reach_wire::{
    Invitation, Signer as _, SoftwareKey, contract,
    pairing::{PhoneDescription, PhoneSide},
    tls::{self, Alpn},
};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpStream;
use tokio_rustls::{TlsConnector, client::TlsStream};
use tokio_tungstenite::{
    WebSocketStream,
    tungstenite::{Message, client::IntoClientRequest as _},
};

struct Exit;
impl crate::lifecycle::Exiter for Exit {
    fn exit(&self, _: i32) {}
}
struct Phone(WebSocketStream<TlsStream<TcpStream>>);
impl Phone {
    async fn dial(inv: &Invitation, key: Arc<SoftwareKey>, alpn: Alpn) -> Self {
        let port = inv.endpoints().next().unwrap().port();
        let stream = TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, port)).await.unwrap();
        let config = tls::client_config(key, inv.host(), alpn).unwrap();
        let stream = TlsConnector::from(Arc::new(config)).connect(tls::server_name(), stream).await.unwrap();
        let mut req = format!("wss://coy.invalid{}", contract::UPGRADE_PATH).into_client_request().unwrap();
        if alpn == Alpn::Phone {
            req.headers_mut().insert(contract::CONTRACT_HEADER, contract::CONTRACT.to_string().parse().unwrap());
        }
        Self(tokio_tungstenite::client_async(req, stream).await.unwrap().0)
    }
    async fn say(&mut self, text: String) {
        self.0.send(Message::text(text)).await.unwrap();
    }
    async fn hear(&mut self) -> String {
        loop {
            if let Message::Text(text) = self.0.next().await.unwrap().unwrap() {
                return text.to_string();
            }
        }
    }
    async fn send(&mut self, id: u32, method: &str, params: Value) {
        self.say(json!({"id":id,"method":method,"params":params}).to_string()).await;
    }
    async fn answer(&mut self) -> Value {
        let reply: Value = serde_json::from_str(&self.hear().await).unwrap();
        assert!(!reply["method"].as_str().unwrap_or_default().starts_with("reach/"));
        reply
    }
    async fn connect(inv: &Invitation, key: Arc<SoftwareKey>) -> Self {
        let mut phone = Self::dial(inv, key, Alpn::Phone).await;
        phone
            .send(
                0,
                "initialize",
                json!({"clientInfo":{"kind":"phone","name":"test","version":mixdog_rt::app_version()},"capabilities":{"approvalsInbox":true}}),
            )
            .await;
        let first = phone.answer().await;
        assert_eq!(first["result"]["connection"]["origin"], "relay", "{first}");
        phone
    }
}

#[test]
#[ignore = "integration: the composed core needs MIXDOG_PG_RUNTIME"]
#[allow(clippy::disallowed_methods, reason = "a test reads discovery and opens a local socket")]
fn a_paired_phone_recovers_its_task_and_an_approval_until_removed() {
    crate::compose_test_support::in_child(
        module_path!(),
        "a_paired_phone_recovers_its_task_and_an_approval_until_removed",
        tokio::runtime::Builder::new_multi_thread(),
        |dir| async move {
            let tokens = mixdog_rt::testing::tokens();
            let log = crate::daemon_log::DaemonLog::new(dir.join("daemon.log"), tokens.maintenance_io, mixdog_rt::CancellationToken::new());
            let config = super::tests::config(&dir, log, mixdog_rt::CancellationToken::new());
            crate::compose_test_support::seed_default_model(&config.data_dir);
            let outgoing = config.outgoing.clone();
            let root = config.runtime_root.clone();
            let core = Arc::new(super::compose(&tokens, config).await.unwrap());
            let (screen, mut screens) = StandIn::new();
            assert!(core.reach().screen.set(screen).is_ok());
            let serving = crate::serving::start(
                &tokens,
                core.clone(),
                outgoing.clone(),
                crate::serving::StartIn { runtime_root: root.clone(), exiter: Arc::new(Exit), update_text: String::new(), owner: false },
            )
            .await
            .unwrap();
            serving.lifecycle.set_serving().unwrap();
            serving.discovery.flush();
            let doc: Value = serde_json::from_slice(&std::fs::read(crate::discovery::path(&root)).unwrap()).unwrap();
            let token = doc["endpoints"]["session"]["token"].as_str().unwrap();
            let port = |name: &str| u16::try_from(doc["core"][name]["port"].as_u64().unwrap()).unwrap();
            let mut pc = attach(port("rpc"), token).await;
            let mut ssh = attach(port("sshRpc"), token).await;
            let denied = call(&mut ssh, 1, "reach/read", json!({})).await;
            assert_eq!(denied["error"]["data"]["reason"], "permissionDenied", "{denied}");
            let service = core.domain_for("reach/read").unwrap();
            let internal = mixdog_core_api::CoreRequest {
                method: Method("reach/read"),
                params: json!({}),
                op: None,
                ctx: mixdog_core_api::CallContext::internal("agent"),
            };
            assert!(matches!(service.call(internal).await, Err(mixdog_core_api::CoreError::PermissionDenied { .. })));
            let free = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap().local_addr().unwrap().port();
            let state = call(&mut pc, 1, "reach/write", json!({"opId":"0190f3c2-7a31-7c00-8000-000000000520","port":free})).await;
            assert_eq!(state["result"]["port"], free, "{state}");
            let start = call(
                &mut pc,
                2,
                "reach/pairing/start",
                json!({"opId":"0190f3c2-7a31-7c00-8000-000000000521","look":{"locale":"en","theme":"dark","reducedMotion":true}}),
            )
            .await;
            assert!(start["result"]["pairingId"].is_string(), "{start}");
            let mut screen = screens.recv().await.unwrap();
            assert!(matches!(screen.shown().await, Some(ToScreen::Look(_))));
            assert_eq!(screen.shown().await, Some(ToScreen::Intro));
            screen.press(FromScreen::Ready).await;
            screen.press(FromScreen::Start).await;
            let Some(ToScreen::Code { invitation }) = screen.shown().await else { panic!("no invitation") };
            let invitation = Invitation::from_text(invitation.as_str()).unwrap();
            let key = Arc::new(SoftwareKey::generate().unwrap());
            let mut pair = Phone::dial(&invitation, key.clone(), Alpn::Pairing).await;
            let (side, hello) = PhoneSide::begin(&invitation, &key.public_key(), &PhoneDescription::new("phone", "test").unwrap()).unwrap();
            pair.say(hello).await;
            let reveal = side.challenge(&pair.hear().await).unwrap();
            pair.say(reveal.reveal()).await;
            let compares = reveal.sent();
            let Some(ToScreen::Compare { code, .. }) = screen.shown().await else { panic!("no comparison") };
            assert_eq!(compares.code(), &code);
            screen.press(FromScreen::Matches).await;
            let paired = compares.answer(&pair.hear().await).unwrap();
            assert!(matches!(screen.shown().await, Some(ToScreen::Paired { .. })));
            screen.press(FromScreen::Leave).await;
            drop(screen);
            let mut phone = Phone::connect(&invitation, key.clone()).await;
            phone.send(1, "reach/read", json!({})).await;
            assert_eq!(phone.answer().await["error"]["data"]["reason"], "permissionDenied");
            phone.send(5, "remoteAccess/deliverScreenControllerKey", json!({})).await;
            assert_eq!(phone.answer().await["error"]["data"]["reason"], "permissionDenied");
            phone.send(2, "agent/getLeadHomeRoute", json!({})).await;
            let route = phone.answer().await;
            assert_eq!(route["result"]["model"], "test-model", "{route}");
            phone.send(3,"thread/start",json!({"opId":"0190f3c2-7a31-7c00-8000-000000000522","kind":"task","draft":{"route":route["result"]},"initialInput":{"prompt":"hello","options":{"clientSubmissionId":"first"}}})).await;
            // Read only the start of the WebSocket reply, then lose the socket before the phone can parse it.
            let mut prefix = [0; 2];
            tokio::io::AsyncReadExt::read_exact(phone.0.get_mut(), &mut prefix).await.unwrap();
            drop(phone);
            let mut state = core.reach().get().unwrap().watch();
            state.wait_for(|s| !s.phones[0].connected).await.unwrap();
            let listed = call(&mut pc, 3, "thread/list", json!({})).await;
            let thread = listed["result"]["data"][0]["id"].as_str().unwrap_or_else(|| panic!("{listed}"));
            let frame = json!({"id":"approval","method":"item/tool/requestApproval","params":{"threadId":thread}});
            outgoing.publish(PendingServerRequest {
                id: ServerRequestId("approval".into()),
                method: Method("item/tool/requestApproval"),
                thread: ThreadId::from(thread),
                surface: ThreadId::from(thread),
                order: 1,
                frame: frame.to_string().into(),
            });
            let mut again = Phone::connect(&invitation, key).await;
            assert_eq!(again.answer().await, frame);
            // The session's creation is its first log record. The approval names the thread even if the reply was lost.
            again.send(4, "op/status", json!({"scope":format!("thread:{thread}"),"opIds":["0190f3c2-7a31-7c00-8000-000000000522"],"fence":true})).await;
            let status = again.answer().await;
            assert_eq!(status["result"]["ops"][0]["state"], "applied", "{status}");
            let device = format!("notifications.devices.{}", paired.association_id);
            core.real.config.write(&device, json!({"scope":"off"}), mixdog_protocol::ConfigWriteMode::Replace).await.unwrap();
            assert!(core.real.config.get(&device).is_some());
            let removed = call(&mut pc, 4, "reach/phone/remove", json!({"opId":"0190f3c2-7a31-7c00-8000-000000000523","id":paired.association_id})).await;
            assert_eq!(removed["result"]["phones"], json!([]), "{removed}");
            tokio::time::timeout(Duration::from_secs(5), async {
                while let Some(Ok(msg)) = again.0.next().await {
                    if msg.is_close() {
                        break;
                    }
                    assert!(!msg.is_text());
                }
            })
            .await
            .unwrap();
            mixdog_rt::time::timeout(Duration::from_secs(5), async {
                while core.real.config.get(&device).is_some() {
                    mixdog_rt::time::sleep(Duration::from_millis(10)).await;
                }
            })
            .await
            .expect("the removed phone's notification entry was cleared");
            let gateway = core.reach().get().unwrap();
            let (checked, observed) = tokio::sync::oneshot::channel();
            let checked = std::sync::Mutex::new(Some(checked));
            core.on_final_barrier(
                "phone listener",
                Arc::new(move || {
                    let _ = checked.lock().unwrap().take().unwrap().send(gateway.read().listener.state);
                }),
            );
            serving.lifecycle.stop(crate::lifecycle::StopMode::Force, crate::lifecycle::StopReason::Quit, None).unwrap();
            assert_eq!(observed.await.unwrap(), mixdog_reach::state::Listening::Off);
            serving.lifecycle.state().wait_for(|s| matches!(s, mixdog_core_api::CoreState::Stopped)).await.unwrap();
        },
    );
}
