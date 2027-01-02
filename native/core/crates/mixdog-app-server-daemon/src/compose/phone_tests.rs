//! A software phone against the serving daemon, with a stand-in screen, isolated key store and a pending approval.

use crate::ssh_origin_tests::{attach, call};
use futures::{SinkExt as _, StreamExt as _};
use mixdog_core_api::ids::{Method, ServerRequestId, ThreadId};
use mixdog_core_api::server_request::PendingServerRequest;
use mixdog_core_api::{CoreHandle as _, ServerRequestSink as _};
use mixdog_reach::screen::{Digits, FromScreen, ToScreen, stand_in::StandIn};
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

mod agent;

type Socket = WebSocketStream<TcpStream>;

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
    /// The answer to a call, and the news of files that came before it.
    async fn ask(&mut self, id: u32, method: &str, params: Value) -> (Value, Vec<Value>) {
        self.send(id, method, params).await;
        let mut news = Vec::new();
        loop {
            let heard: Value = serde_json::from_str(&self.hear().await).unwrap();
            if heard["id"] == id {
                return (heard, news);
            }
            if heard["method"] == "files/changed" {
                news.push(heard["params"]["transfer"].clone());
            }
        }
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

/// A core that serves, with a desktop, an ssh client and a phone that was paired over the stand-in screen.
struct World {
    core: Arc<super::ComposedCore>,
    serving: crate::serving::Serving,
    outgoing: Arc<mixdog_app_server::Outgoing>,
    pc: Socket,
    ssh: Socket,
    invitation: Invitation,
    key: Arc<SoftwareKey>,
    paired: mixdog_reach_wire::pairing::Paired,
}

async fn world(dir: &std::path::Path) -> World {
    let mut alone = without_phones(dir, None).await;
    let Handset { invitation, key, paired } = alone.pair(0, "phone").await;
    let Alone { core, serving, outgoing, pc, ssh, screens: _ } = alone;
    World { core, serving, outgoing, pc, ssh, invitation, key, paired }
}

/// The same core before anybody paired a phone.
struct Alone {
    core: Arc<super::ComposedCore>,
    serving: crate::serving::Serving,
    outgoing: Arc<mixdog_app_server::Outgoing>,
    pc: Socket,
    ssh: Socket,
    screens: tokio::sync::mpsc::UnboundedReceiver<mixdog_reach::screen::stand_in::StandInScreen>,
}

/// What a phone keeps of its pairing.
struct Handset {
    invitation: Invitation,
    key: Arc<SoftwareKey>,
    paired: mixdog_reach_wire::pairing::Paired,
}

/// `model`: where the provider of the sessions answers; nowhere without one.
#[allow(clippy::disallowed_methods, reason = "a test reads discovery, writes settings and opens a local socket")]
async fn without_phones(dir: &std::path::Path, model: Option<&str>) -> Alone {
    let tokens = mixdog_rt::testing::tokens();
    let log = crate::daemon_log::DaemonLog::new(dir.join("daemon.log"), tokens.maintenance_io, mixdog_rt::CancellationToken::new());
    let config = super::tests::config(dir, log, mixdog_rt::CancellationToken::new());
    crate::compose_test_support::seed_default_model(&config.data_dir);
    if let Some(model) = model {
        let settings = config.data_dir.join("mixdog-config.json");
        std::fs::write(&settings, std::fs::read_to_string(&settings).unwrap().replace("http://127.0.0.1:9", model)).unwrap();
    }
    let outgoing = config.outgoing.clone();
    let root = config.runtime_root.clone();
    let core = Arc::new(super::compose(&tokens, config).await.unwrap());
    let (screen, screens) = StandIn::new();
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
    let ssh = attach(port("sshRpc"), token).await;
    let free = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap().local_addr().unwrap().port();
    let state = call(&mut pc, 1, "reach/write", json!({"opId":"0190f3c2-7a31-7c00-8000-000000000520","port":free})).await;
    assert_eq!(state["result"]["port"], free, "{state}");
    Alone { core, serving, outgoing, pc, ssh, screens }
}

impl Alone {
    /// Pairs the `nth` phone over the stand-in screen.
    async fn pair(&mut self, nth: u64, name: &str) -> Handset {
        let start = call(
            &mut self.pc,
            2 + nth,
            "reach/pairing/start",
            json!({"opId":format!("0190f3c2-7a31-7c00-8000-0000000005{}1", 2 + nth),"look":{"locale":"en","theme":"dark","reducedMotion":true}}),
        )
        .await;
        assert!(start["result"]["pairingId"].is_string(), "{start}");
        let mut screen = self.screens.recv().await.unwrap();
        assert!(matches!(screen.shown().await, Some(ToScreen::Look(_))));
        assert_eq!(screen.shown().await, Some(ToScreen::Intro));
        screen.press(FromScreen::Ready).await;
        screen.press(FromScreen::Start).await;
        let Some(ToScreen::Code { invitation }) = screen.shown().await else { panic!("no invitation") };
        let invitation = Invitation::from_text(invitation.as_str()).unwrap();
        let key = Arc::new(SoftwareKey::generate().unwrap());
        let mut pair = Phone::dial(&invitation, key.clone(), Alpn::Pairing).await;
        let (side, hello) = PhoneSide::begin(&invitation, &key.public_key(), &PhoneDescription::new(name, "test").unwrap()).unwrap();
        pair.say(hello).await;
        let reveal = side.challenge(&pair.hear().await).unwrap();
        pair.say(reveal.reveal()).await;
        let compares = reveal.sent();
        let Some(ToScreen::Digits { phone, again: false }) = screen.shown().await else { panic!("no digits prompt") };
        assert_eq!(phone, PhoneDescription::new(name, "test").unwrap());
        screen.press(FromScreen::Typed(Digits::read(compares.code().as_str()).unwrap())).await;
        let paired = compares.answer(&pair.hear().await).unwrap();
        assert!(matches!(screen.shown().await, Some(ToScreen::Paired { .. })));
        screen.press(FromScreen::Leave).await;
        Handset { invitation, key, paired }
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
            let World { core, serving, outgoing, mut pc, mut ssh, invitation, key, paired } = world(&dir).await;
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
            let mut phone = Phone::connect(&invitation, key.clone()).await;
            let (ways, _) = phone.ask(101, "reach/ways", json!({})).await;
            assert!(ways["result"]["ways"].is_array(), "{ways}");
            let settings = json!({"opId":"0190f3c2-7a31-7c00-8000-000000000591","outside":{"on":true,"way":"fixed home.iptime.org:22690"}});
            assert_eq!(phone.ask(102, "reach/write", settings.clone()).await.0["error"]["data"]["reason"], "permissionDenied");
            let changed = call(&mut pc, 101, "reach/write", settings).await;
            assert_eq!(changed["result"]["outside"]["on"], true, "{changed}");
            let news: Value = serde_json::from_str(&phone.hear().await).unwrap();
            assert_eq!(news["method"], "reach/ways/updated");
            assert_eq!(news["params"]["ways"][0], json!({"address":"home.iptime.org:22690", "kind":"outside"}));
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

/// The composed guard sees the process behind this listener even when a paired phone asks through the real gateway.
#[test]
#[ignore = "integration: the composed core needs MIXDOG_PG_RUNTIME"]
fn a_phone_cannot_open_the_cores_own_page() {
    crate::compose_test_support::in_child(
        module_path!(),
        "a_phone_cannot_open_the_cores_own_page",
        tokio::runtime::Builder::new_multi_thread(),
        |dir| async move {
            use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
            let world = world(&dir).await;
            let port = world.invitation.endpoints().next().unwrap().port();
            let stream = TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, port)).await.unwrap();
            let config = tls::client_config(world.key.clone(), world.invitation.host(), Alpn::Page).unwrap();
            let mut line = TlsConnector::from(Arc::new(config)).connect(tls::server_name(), stream).await.unwrap();
            tls::peer(line.get_ref().1, Alpn::Page).unwrap();
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let request = mixdog_reach_wire::page::request(listener.local_addr().unwrap().port()).unwrap();
            line.write_all(request.as_bytes()).await.unwrap();
            line.flush().await.unwrap();
            let _accepted = listener.accept().await.unwrap();
            let mut answer = [0; 13];
            line.read_exact(&mut answer).await.unwrap();
            assert_eq!(&answer, b"{\"no\":\"own\"}\n");
            world.serving.lifecycle.stop(crate::lifecycle::StopMode::Force, crate::lifecycle::StopReason::Quit, None).unwrap();
            world.serving.lifecycle.state().wait_for(|s| matches!(s, mixdog_core_api::CoreState::Stopped)).await.unwrap();
        },
    );
}

/// Whoever is asked: a phone has its own files alone and hears no path, a desktop has both sides' news and no stamp, and nobody
/// speaks for the other. The bytes go through the gateway of this very core.
#[test]
#[ignore = "integration: the composed core needs MIXDOG_PG_RUNTIME"]
#[allow(clippy::disallowed_methods, reason = "a test makes files and looks at them")]
fn files_pass_both_ways_between_a_paired_phone_and_this_computer() {
    crate::compose_test_support::in_child(
        module_path!(),
        "files_pass_both_ways_between_a_paired_phone_and_this_computer",
        tokio::runtime::Builder::new_multi_thread(),
        |dir| async move {
            use mixdog_parcel::testing::{Disk, MemoryFile, Threads};
            use mixdog_parcel::{Control, Offer, Role};
            let World { core, serving, mut pc, mut ssh, invitation, key, paired, .. } = world(&dir).await;
            let op = |n: u32| format!("0190f3c2-7a31-7c00-8000-0000000006{n:02}");
            let project = dir.join("project");
            std::fs::create_dir(&project).unwrap();
            let mut phone = Phone::connect(&invitation, key.clone()).await;
            let (route, _) = phone.ask(1, "agent/getLeadHomeRoute", json!({})).await;
            let task = json!({"opId":op(1),"kind":"task","projectPath":project,"draft":{"route":route["result"],"projectPath":project},"initialInput":{"prompt":"hello","options":{"clientSubmissionId":"first"}}});
            let (started, _) = phone.ask(2, "thread/start", task).await;
            let thread = started["result"]["thread"]["id"].as_str().unwrap_or_else(|| panic!("{started}")).to_owned();

            let change = |n, keep| json!({"threadId":thread, "opId":op(n), "keep":keep});
            for (id, keep) in [(40, false), (41, false), (42, true)] {
                let (answer, _) = phone.ask(id, "thread/setCacheKeep", change(id, keep)).await;
                assert!(answer["result"]["state"].is_string(), "{answer}");
            }
            let answer = call(&mut pc, 43, "thread/setCacheKeep", change(43, true)).await;
            assert!(answer["result"]["state"].is_string(), "{answer}");

            // From the phone, into the folder of the session.
            let content: Vec<u8> = (0..3_000_000_u32).flat_map(|at| at.to_le_bytes()).collect();
            let file = MemoryFile::new(content.clone());
            let id: mixdog_parcel::OfferId = "0123456789abcdef0123456789abcdef".parse().unwrap();
            let offered = json!({"opId":op(2),"id":id,"name":"../photo.raw","size":content.len(),"stamp":file.facts().stamp,"threadId":thread});
            let (agreed, _) = phone.ask(3, "files/offer", offered.clone()).await;
            let transfer = &agreed["result"]["transfer"];
            assert_eq!((&transfer["state"], &transfer["name"], &transfer["way"]), (&json!("waiting"), &json!("photo.raw"), &json!("toComputer")), "{agreed}");
            assert_eq!(phone.ask(4, "files/offer", offered).await.0["result"], agreed["result"], "the same operation");
            let dial = async || {
                let port = invitation.endpoints().next().unwrap().port();
                let stream = TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, port)).await.unwrap();
                let config = tls::client_config(key.clone(), invitation.host(), Alpn::Files).unwrap();
                TlsConnector::from(Arc::new(config)).connect(tls::server_name(), stream).await.unwrap()
            };
            let progress = || tokio::sync::watch::channel(mixdog_parcel::Progress::default()).0;
            let mut line = dial().await;
            mixdog_parcel::open(&mut line, id, Role::Sender).await.unwrap();
            mixdog_parcel::send(line, file.source(), &Threads::default(), Control::new(), progress()).await.unwrap();
            assert_eq!(std::fs::read(project.join("photo.raw")).unwrap(), content);
            let (own, news) = phone.ask(5, "files/list", json!({})).await;
            let own = &own["result"]["transfers"][0];
            assert_eq!((&own["state"], &own["held"]), (&json!("done"), &json!(content.len())), "{own}");
            assert!(own["stamp"].is_string() && !own.to_string().contains("project"), "a phone hears no path: {own}");
            let states: Vec<_> = news.iter().map(|transfer| transfer["state"].as_str().unwrap()).collect();
            assert!(states.first() == Some(&"waiting") || states.first() == Some(&"moving"), "{states:?}");
            assert_eq!(states.last(), Some(&"done"));
            let seen = call(&mut pc, 10, "files/list", json!({})).await;
            let seen = &seen["result"]["transfers"][0];
            assert_eq!((seen["place"].as_str(), &seen["phone"]), (project.join("photo.raw").to_str(), &json!(paired.association_id)), "{seen}");
            assert!(seen["stamp"].is_null());

            // To the phone, which has to want it.
            let made = dir.join("app.apk");
            std::fs::write(&made, b"an app").unwrap();
            let sent = call(&mut pc, 11, "files/send", json!({"opId":op(3),"phone":paired.association_id,"path":made,"note":"the build"})).await;
            let sent = sent["result"]["transfer"].clone();
            assert_eq!((&sent["state"], &sent["from"]["kind"]), (&json!("offered"), &json!("person")), "{sent}");
            let (accepted, news) = phone.ask(6, "files/answer", json!({"opId":op(4),"id":sent["id"],"accept":true})).await;
            assert_eq!((&news[0]["state"], &news[0]["note"]), (&json!("offered"), &json!("the build")), "{news:?}");
            let accepted = &accepted["result"]["transfer"];
            assert_eq!(accepted["state"], "waiting", "{accepted}");
            let offer: Offer = serde_json::from_value(
                json!({"id":accepted["id"],"name":accepted["name"],"size":accepted["size"],"stamp":accepted["stamp"],"from":accepted["from"]}),
            )
            .unwrap();
            let disk = Disk::new();
            let mut line = dial().await;
            mixdog_parcel::open(&mut line, offer.id, Role::Receiver).await.unwrap();
            let landed = mixdog_parcel::receive(line, disk.store(&offer), offer.facts(), &Threads::default(), Control::new(), progress()).await.unwrap();
            assert_eq!((landed.name.as_str(), disk.landed()[0].1.as_slice()), ("app.apk", &b"an app"[..]));

            // Who may not, and what is refused.
            let reason = |answer: &Value| answer["error"]["data"]["reason"].as_str().unwrap_or_default().to_owned();
            let code = |answer: &Value| answer["error"]["data"]["code"].as_str().unwrap_or_default().to_owned();
            for (at, (method, params)) in [
                ("files/list", json!({})),
                ("files/send", json!({"opId":op(10),"phone":paired.association_id,"path":made})),
                ("files/cancel", json!({"opId":op(11),"id":sent["id"]})),
            ]
            .into_iter()
            .enumerate()
            {
                assert_eq!(reason(&call(&mut ssh, 20 + at as u64, method, params).await), "permissionDenied", "{method}");
            }
            assert_eq!(reason(&call(&mut pc, 12, "files/answer", json!({"opId":op(12),"id":sent["id"],"accept":true})).await), "permissionDenied");
            assert_eq!(reason(&phone.ask(7, "files/send", json!({"opId":op(13),"phone":paired.association_id,"path":made})).await.0), "permissionDenied");
            let offering = |n: u32, change: Value| {
                let mut params = json!({"opId":op(n),"id":format!("{n:032x}"),"name":"a","size":1,"stamp":"s"});
                params.as_object_mut().unwrap().extend(change.as_object().unwrap().clone());
                params
            };
            assert_eq!(code(&phone.ask(8, "files/offer", offering(20, json!({"threadId":"sess_nobody"}))).await.0), "noSuchSession");
            assert_eq!(code(&phone.ask(9, "files/offer", offering(21, json!({"size":1_u64 << 62}))).await.0), "noSpace");
            assert_eq!(reason(&phone.ask(10, "files/offer", offering(22, json!({"id":"../../x"}))).await.0), "invalidParams");
            assert_eq!(code(&call(&mut pc, 13, "files/pause", json!({"opId":op(23),"id":"00".repeat(16)})).await), "noSuchTransfer");
            assert_eq!(code(&call(&mut pc, 14, "files/send", json!({"opId":op(24),"phone":"nobody","path":made})).await), "noSuchPhone");
            assert_eq!(code(&call(&mut pc, 15, "files/send", json!({"opId":op(25),"phone":paired.association_id,"path":project})).await), "notAFile");
            assert!(call(&mut pc, 16, "thread/archive", json!({"opId":op(26),"threadId":thread})).await["result"].is_object());
            let archived = loop {
                phone.send(11, "files/offer", offering(27, json!({"threadId":thread}))).await;
                let heard: Value = serde_json::from_str(&phone.hear().await).unwrap();
                if heard["id"] == 11 {
                    break heard;
                }
            };
            assert_eq!(code(&archived), "sessionArchived", "{archived}");

            // A phone that is removed takes what was still to come with it.
            let last =
                call(&mut pc, 17, "files/send", json!({"opId":op(30),"phone":paired.association_id,"path":made})).await["result"]["transfer"]["id"].clone();
            call(&mut pc, 18, "reach/phone/remove", json!({"opId":op(31),"id":paired.association_id})).await;
            let mut found = Value::Null;
            for at in 0..500 {
                let list = call(&mut pc, 100 + at, "files/list", json!({})).await;
                found = list["result"]["transfers"].as_array().unwrap().iter().find(|transfer| transfer["id"] == last).unwrap().clone();
                if found["state"] == "failed" {
                    break;
                }
                mixdog_rt::time::sleep(Duration::from_millis(10)).await;
            }
            assert_eq!((&found["state"], &found["why"]), (&json!("failed"), &json!("phoneRemoved")), "{found}");
            serving.lifecycle.stop(crate::lifecycle::StopMode::Force, crate::lifecycle::StopReason::Quit, None).unwrap();
            serving.lifecycle.state().wait_for(|s| matches!(s, mixdog_core_api::CoreState::Stopped)).await.unwrap();
            drop(core);
        },
    );
}
