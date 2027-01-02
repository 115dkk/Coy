//! An agent and a phone: `send_to_phone` through a whole turn of the composed core, down to the bytes, and a file from the phone that the
//! agent opens by the name a message gives it. The model is a script that makes the call its last message asks for.

use mixdog_parcel::testing::{Disk, MemoryFile, Threads};
use mixdog_parcel::{Control, Offer, Role};
use tokio::sync::mpsc;

use super::*;

const LIMIT: Duration = Duration::from_secs(60);

fn text_of(message: &Value) -> String {
    match &message["content"] {
        Value::Array(parts) => parts.iter().filter_map(|part| part["text"].as_str()).collect::<Vec<_>>().join("\n"),
        content => content.as_str().unwrap_or_default().to_owned(),
    }
}

/// The call a message asks the script for: `CALL <tool> <arguments>` on a line of its own.
fn wanted(message: &Value) -> Option<(String, Value)> {
    let text = text_of(message);
    let call = text.lines().find_map(|line| line.strip_prefix("CALL "))?;
    let (tool, args) = call.split_once(' ')?;
    Some((tool.to_owned(), serde_json::from_str(args).ok()?))
}

/// The note of a file that leaves only once the person has agreed on a card, and the card.
const AGREED: &str = "with consent";
fn consent(question: &str) -> Value {
    json!({"questions":[{"question":question,"header":"Send","options":[{"label":"Send","description":"It goes."},{"label":"Keep","description":"It stays."}]}]})
}

/// The script as a judge of auto mode: nothing over 1000 bytes leaves this computer. It goes by what the core says of the call alone.
/// For a file with [`AGREED`] it goes by what the person answered.
fn verdict(message: &Value) -> Option<Value> {
    let text = text_of(message);
    let (call, _) = text.split_once("\n\nDecide on this call.")?;
    let call = serde_json::from_str::<Value>(call).ok()?;
    if call["arguments"]["note"] == AGREED {
        let question = format!("Send {}?", call["arguments"]["paths"][0].as_str()?);
        let yes = json!([{"question":question,"chose":[{"label":"Send","description":"It goes."}],"wrote":""}]);
        let agreed = call["recent_user_messages"].as_array()?.iter().any(|said| said["questions"] == yes);
        return Some(if agreed { json!({"decision":"allow"}) } else { json!({"decision":"soft_deny","reason":"nobody agreed"}) });
    }
    let effect = call["effect"].clone();
    let large = |file: &&Value| file["bytes"].as_u64().is_some_and(|bytes| bytes > 1000);
    let found = effect["files"].as_array().into_iter().flatten().find(large).filter(|_| effect["leavesThisComputer"] == true);
    Some(match found {
        Some(file) => json!({"decision":"hard_deny","rule":"nothing large leaves","reason":format!("{} is large", file["path"].as_str().unwrap())}),
        None => json!({"decision":"allow"}),
    })
}

/// Where the script answers, and every request of a turn that it gets: a title is asked for without tools.
async fn model() -> (String, mpsc::UnboundedReceiver<Value>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (sent, requests) = mpsc::unbounded_channel();
    let calls = std::sync::atomic::AtomicU32::new(0);
    tokio::spawn(crate::compose::bot_send_tests::scripted(listener, move |body| {
        if body["tools"].is_array() {
            let _ = sent.send(body.clone());
        }
        let messages = body["messages"].as_array().cloned().unwrap_or_default();
        if let Some(verdict) = messages.last().and_then(verdict) {
            return json!({"role":"assistant","content":verdict.to_string()});
        }
        let asked = messages.iter().rev().find(|message| message["role"] == "tool" || (message["role"] == "user" && wanted(message).is_some()));
        let Some((tool, args)) = asked.filter(|message| message["role"] == "user").and_then(wanted) else {
            return json!({"role":"assistant","content":"Done."});
        };
        let direct = body["tools"].as_array().into_iter().flatten().any(|defined| defined["function"]["name"] == tool.as_str());
        let (name, args) = if direct { (tool, args) } else { ("call_tool".to_owned(), json!({"name":tool,"arguments":args})) };
        let id = format!("call_{}", calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
        json!({"role":"assistant","tool_calls":[{"index":0,"id":id,"type":"function","function":{"name":name,"arguments":args.to_string()}}]})
    }));
    (base, requests)
}

/// A desktop that reads all it is told, and answers what it is asked.
struct Desk {
    socket: Socket,
    next: u64,
    /// Told since the last look.
    told: Vec<Value>,
    /// The answers to the questions about a tool, in their order, and the questions.
    answers: std::collections::VecDeque<bool>,
    asked: Vec<Value>,
    /// What is chosen on the next cards of questions.
    choices: std::collections::VecDeque<&'static str>,
}

impl Desk {
    /// The core's pings do not count as a word: they come for as long as somebody waits, and the limit would begin anew with each.
    async fn hear(&mut self) -> Value {
        mixdog_rt::time::timeout(LIMIT, self.heard()).await.expect("the core says something")
    }

    async fn heard(&mut self) -> Value {
        loop {
            let frame = self.socket.next().await.expect("it stays open").unwrap();
            let Ok(frame) = serde_json::from_str::<Value>(frame.to_text().unwrap_or_default()) else { continue };
            if frame["method"] == "item/tool/requestApproval" {
                let approved = self.answers.pop_front().unwrap_or_else(|| panic!("a question nobody expects: {frame}"));
                self.asked.push(frame["params"].clone());
                let answer = json!({"jsonrpc":"2.0","id":frame["id"],"result":{"approved":approved}});
                self.socket.send(Message::text(answer.to_string())).await.unwrap();
                continue;
            }
            if frame["method"] == "item/tool/requestUserInput" {
                let choice = self.choices.pop_front().unwrap_or_else(|| panic!("a card nobody expects: {frame}"));
                let result = json!({"approved":true,"answers":[{"selected":[choice]}]});
                self.socket.send(Message::text(json!({"jsonrpc":"2.0","id":frame["id"],"result":result}).to_string())).await.unwrap();
                continue;
            }
            return frame;
        }
    }

    async fn ask(&mut self, method: &str, params: Value) -> Value {
        self.next += 1;
        let id = self.next;
        self.socket.send(Message::text(json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}).to_string())).await.unwrap();
        loop {
            let frame = self.hear().await;
            if frame["id"] == id {
                assert!(frame["error"].is_null(), "{method}: {frame}");
                return frame["result"].clone();
            }
            self.told.push(frame);
        }
    }

    fn op(&self) -> String {
        format!("0190f3c2-7a31-7c00-8000-{:012}", 700_000 + self.next)
    }

    /// Waits until the turn of `thread` that is under way ends, and gives what the desktop was told meanwhile.
    async fn turn(&mut self, thread: &str) -> Vec<Value> {
        // A conversation starts its first turn before it tells the one who asked. A turn that is over by then is in the snapshot, at rest and
        // with the answer, and its end is not told again.
        let ends = |frame: &Value| {
            let params = &frame["params"];
            let answered = || params["items"].as_array().into_iter().flatten().any(|item| item["type"] == "agentMessage");
            match frame["method"].as_str() {
                Some("turn/completed") => params["threadId"] == thread,
                Some("thread/snapshot") => params["thread"]["id"] == thread && params["state"]["runtime"]["busy"] == false && answered(),
                _ => false,
            }
        };
        let over = async {
            while !self.told.iter().any(ends) {
                let frame = self.heard().await;
                self.told.push(frame);
            }
        };
        let over = mixdog_rt::time::timeout(LIMIT, over).await.is_ok();
        assert!(over, "the turn of {thread} does not end: {:?}", self.told);
        std::mem::take(&mut self.told)
    }

    async fn start(&mut self, project: Option<&std::path::Path>, prompt: &str) -> (String, Vec<Value>) {
        let route = self.ask("agent/getLeadHomeRoute", json!({})).await;
        let mut task =
            json!({"opId":self.op(),"kind":"task","draft":{"route":route},"initialInput":{"prompt":prompt,"options":{"clientSubmissionId":self.op()}}});
        if let Some(project) = project {
            (task["projectPath"], task["draft"]["projectPath"]) = (json!(project), json!(project));
        }
        let started = self.ask("thread/start", task).await;
        let thread = started["thread"]["id"].as_str().unwrap_or_else(|| panic!("{started}")).to_owned();
        let told = self.turn(&thread).await;
        (thread, told)
    }

    async fn say(&mut self, thread: &str, prompt: &str) -> Vec<Value> {
        let op = self.op();
        self.ask("turn/start", json!({"threadId":thread,"opId":op,"input":{"prompt":prompt}})).await;
        self.turn(thread).await
    }

    async fn transfers(&mut self) -> Vec<Value> {
        self.ask("files/list", json!({})).await["transfers"].as_array().unwrap().clone()
    }
}

/// The requests of the model so far.
fn heard(requests: &mut mpsc::UnboundedReceiver<Value>) -> Vec<Value> {
    std::iter::from_fn(|| requests.try_recv().ok()).collect()
}

/// What the model got back for the call of these requests' turn.
fn result(requests: &[Value]) -> String {
    let mut last = requests.iter().rev().filter_map(|request| request["messages"].as_array()?.last());
    let result = last.find(|message| message["role"] == "tool");
    text_of(result.unwrap_or_else(|| panic!("no result in {} requests", requests.len())))
}

/// What a request says before the conversation: the definitions of the tools, and the instructions.
fn standing(request: &Value) -> (Value, Vec<String>) {
    let instructions = request["messages"].as_array().unwrap().iter().filter(|message| message["role"] == "system").map(text_of);
    (request["tools"].clone(), instructions.collect())
}

/// The structured part of the call of a turn, as the item of the transcript has it.
fn shown(told: &[Value]) -> Value {
    fn meta(value: &Value) -> Option<Value> {
        match value {
            Value::Object(fields) => {
                let own = fields.get("toolMeta").filter(|meta| meta["code"] == "send-to-phone").cloned();
                own.or_else(|| fields.values().find_map(meta))
            }
            Value::Array(items) => items.iter().find_map(meta),
            _ => None,
        }
    }
    told.iter().rev().find_map(meta).unwrap_or_else(|| panic!("no item with the files in {} messages", told.len()))
}

impl Handset {
    /// Takes the file of `transfer` as the phone's app does: agrees to it, dials for it, and has it whole.
    async fn receive(&self, phone: &mut Phone, transfer: &str) -> (Value, Vec<u8>) {
        let id = 1000 + rand::random::<u16>() as u32;
        let accept = json!({"opId":uuid::Uuid::now_v7().to_string(),"id":transfer,"accept":true});
        let (accepted, _) = phone.ask(id, "files/answer", accept).await;
        let seen = accepted["result"]["transfer"].clone();
        let offer = json!({"id":seen["id"],"name":seen["name"],"size":seen["size"],"stamp":seen["stamp"],"from":seen["from"]});
        let offer: Offer = serde_json::from_value(offer).unwrap_or_else(|error| panic!("{error}: {accepted}"));
        let disk = Disk::new();
        let mut line = self.line().await;
        mixdog_parcel::open(&mut line, offer.id, Role::Receiver).await.unwrap();
        let progress = tokio::sync::watch::channel(mixdog_parcel::Progress::default()).0;
        mixdog_parcel::receive(line, disk.store(&offer), offer.facts(), &Threads::default(), Control::new(), progress).await.unwrap();
        (seen, disk.landed()[0].1.clone())
    }

    /// A connection for the bytes of a file.
    async fn line(&self) -> TlsStream<TcpStream> {
        let port = self.invitation.endpoints().next().unwrap().port();
        let stream = TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, port)).await.unwrap();
        let config = tls::client_config(self.key.clone(), self.invitation.host(), Alpn::Files).unwrap();
        TlsConnector::from(Arc::new(config)).connect(tls::server_name(), stream).await.unwrap()
    }
}

impl Alone {
    /// A desktop beside the one that pairs phones.
    #[allow(clippy::disallowed_methods, reason = "a test reads discovery")]
    async fn desk(&self, dir: &std::path::Path) -> Desk {
        let doc: Value = serde_json::from_slice(&std::fs::read(crate::discovery::path(&dir.join("runtime"))).unwrap()).unwrap();
        let port = u16::try_from(doc["core"]["rpc"]["port"].as_u64().unwrap()).unwrap();
        let socket = attach(port, doc["endpoints"]["session"]["token"].as_str().unwrap()).await;
        Desk { socket, next: 0, told: Vec::new(), answers: Default::default(), asked: Vec::new(), choices: Default::default() }
    }

    async fn stop(self) {
        self.serving.lifecycle.stop(crate::lifecycle::StopMode::Force, crate::lifecycle::StopReason::Quit, None).unwrap();
        self.serving.lifecycle.state().wait_for(|s| matches!(s, mixdog_core_api::CoreState::Stopped)).await.unwrap();
    }
}

/// A session begins before there is a phone. The tool is there from its first request, in the one line that lists it, and neither
/// the definitions nor the instructions change with the phones that come. What it sends reaches the phone whole, and what `read` may
/// not open does not leave.
#[test]
#[ignore = "integration: the composed core needs MIXDOG_PG_RUNTIME"]
#[allow(clippy::disallowed_methods, reason = "a test makes files and looks at them")]
fn an_agent_sends_files_to_the_phone_that_is_meant() {
    crate::compose_test_support::in_child(
        module_path!(),
        "an_agent_sends_files_to_the_phone_that_is_meant",
        tokio::runtime::Builder::new_multi_thread(),
        |dir| async move {
            let project = dir.join("project");
            std::fs::create_dir_all(project.join("private")).unwrap();
            let app: Vec<u8> = (0..700_000_u32).flat_map(|at| at.to_le_bytes()).collect();
            for (name, content) in [("app.apk", &app[..]), (".env", b"KEY=1"), ("private/plan.md", b"a plan"), ("notes.md", b"notes")] {
                std::fs::write(project.join(name), content).unwrap();
            }
            let rule = json!({"toolBefore":[{"tool":"read","match":"private","action":"deny","reason":"that folder is private"}]});
            std::fs::create_dir(dir.join("data")).unwrap();
            std::fs::write(dir.join("data/hooks.json"), rule.to_string()).unwrap();
            let (base, mut requests) = model().await;
            let mut alone = without_phones(&dir, Some(&base)).await;
            let mut desk = alone.desk(&dir).await;
            let send = |args: Value| format!("CALL send_to_phone {args}");

            let (thread, _) = desk.start(Some(&project), &send(json!({"paths":["app.apk"]}))).await;
            let none = heard(&mut requests);
            assert!(result(&none).contains("No phone is paired with this computer, so nothing was sent."), "{}", result(&none));
            let (tools, instructions) = standing(&none[0]);
            let listed: Vec<&str> = instructions.iter().flat_map(|text| text.lines()).filter(|line| line.contains("send_to_phone")).collect();
            assert_eq!(listed, ["- send_to_phone: Send files from this computer to the user's own paired phone: a build, a video, an archive."]);
            assert!(!tools.to_string().contains("send_to_phone"), "it is loaded when it is needed");

            let pixel = alone.pair(0, "Pixel").await;
            let mut phone = Phone::connect(&pixel.invitation, pixel.key.clone()).await;
            let told = desk.say(&thread, &send(json!({"paths":["app.apk", "gone.txt"], "note":"the build"}))).await;
            let one = heard(&mut requests);
            let answer = result(&one);
            assert!(answer.starts_with("Offered 1 of 2 files to \"Pixel\". The phone fetches it by itself"), "{answer}");
            assert!(answer.ends_with("- app.apk (2.8 MB): offered\n- gone.txt: not sent: there is no such file"), "{answer}");
            let meta = shown(&told);
            assert_eq!((&meta["phone"], &meta["files"][1]), (&json!(pixel.paired.association_id), &json!({"name":"gone.txt","why":"noSuchFile"})), "{meta}");
            let id = meta["files"][0]["transfer"].as_str().unwrap_or_else(|| panic!("{meta}"));
            let listed = desk.transfers().await;
            let agent = json!({"kind":"agent","session":thread});
            assert_eq!((listed.len(), &listed[0]["id"], &listed[0]["from"], &listed[0]["state"]), (1, &json!(id), &agent, &json!("offered")));
            let (seen, bytes) = pixel.receive(&mut phone, id).await;
            assert_eq!((&seen["name"], &seen["note"], &seen["from"]), (&json!("app.apk"), &json!("the build"), &agent));
            assert!(bytes == app, "{} bytes landed", bytes.len());

            // A hook keeps `read` out of a folder. The person is asked about what can hold a secret, and says no, then yes.
            desk.answers.push_back(false);
            desk.say(&thread, &send(json!({"paths":[".env", "private/plan.md"]}))).await;
            let kept = result(&heard(&mut requests));
            assert!(kept.starts_with("Error: none of the 2 files was offered to \"Pixel\"."), "{kept}");
            assert!(kept.contains("- .env: not sent: it can hold credentials, and the user did not agree"), "{kept}");
            assert!(kept.contains("- private/plan.md: not sent: this session may not read it: ") && kept.contains("that folder is private"), "{kept}");
            assert_eq!(desk.transfers().await.len(), 1);
            let [question] = &desk.asked[..] else { panic!("one question: {:?}", desk.asked) };
            let card = &question["card"];
            assert_eq!((&card["name"], card["target"].as_str(), &card["remember"]), (&json!("send_to_phone"), project.join(".env").to_str(), &json!(["once"])));
            desk.answers.push_back(true);
            desk.say(&thread, &send(json!({"paths":[".env"]}))).await;
            assert!(result(&heard(&mut requests)).starts_with("Offered 1 file to \"Pixel\"."));

            // With a second phone it has to be said which.
            let fold = alone.pair(1, "Fold").await;
            desk.say(&thread, &send(json!({"paths":["notes.md"]}))).await;
            let which = result(&heard(&mut requests));
            assert!(which.contains("Several phones are paired: \"Pixel\", \"Fold\". Nothing was sent."), "{which}");
            assert_eq!(desk.transfers().await.len(), 2);
            desk.say(&thread, &send(json!({"paths":["notes.md"], "phone":"Fold"}))).await;
            let last = heard(&mut requests);
            assert!(result(&last).contains("to \"Fold\", ") || result(&last).contains("to \"Fold\". The phone is not connected now."), "{}", result(&last));
            let newest = desk.transfers().await[0].clone();
            assert_eq!((&newest["name"], &newest["phone"]), (&json!("notes.md"), &json!(fold.paired.association_id)));

            // The whole time the model was told the same before the conversation, which is what its provider keeps.
            for request in one.iter().chain(&last) {
                assert!(standing(request) == (tools.clone(), instructions.clone()), "the standing part of a request changed");
            }
            assert!(!instructions.iter().any(|text| text.contains("Pixel")) && !none[0].to_string().contains("Pixel"));
            drop(phone);
            alone.stop().await;
        },
    );
}

/// A judge weighs what the core found out about the files, which the arguments of the call do not show.
#[test]
#[ignore = "integration: the composed core needs MIXDOG_PG_RUNTIME"]
#[allow(clippy::disallowed_methods, reason = "a test makes files")]
fn a_judge_of_auto_mode_hears_how_much_would_leave_the_computer() {
    crate::compose_test_support::in_child(
        module_path!(),
        "a_judge_of_auto_mode_hears_how_much_would_leave_the_computer",
        tokio::runtime::Builder::new_multi_thread(),
        |dir| async move {
            let project = dir.join("project");
            std::fs::create_dir(&project).unwrap();
            std::fs::write(project.join("large.bin"), [0; 1001]).unwrap();
            std::fs::write(project.join("small.txt"), "small").unwrap();
            let (base, mut requests) = model().await;
            let mut alone = without_phones(&dir, Some(&base)).await;
            let judge = json!({"provider":"custom-test","model":"test-model"});
            let auto = json!({"enabled":true,"judge":judge,"onJudgeFailure":"block","rules":{"hardDeny":["nothing large leaves"]}});
            alone.core.real.config.write("autoMode", auto, mixdog_protocol::ConfigWriteMode::Replace).await.unwrap();
            let mut desk = alone.desk(&dir).await;
            alone.pair(0, "Pixel").await;
            let (thread, _) = desk.start(Some(&project), &format!("CALL send_to_phone {}", json!({"paths":["large.bin"]}))).await;
            let denied = result(&heard(&mut requests));
            assert!(denied.contains("denied by auto mode") && denied.contains(&format!("{} is large", project.join("large.bin").display())), "{denied}");
            desk.say(&thread, &format!("CALL send_to_phone {}", json!({"paths":["small.txt"]}))).await;
            assert!(result(&heard(&mut requests)).starts_with("Offered 1 file to \"Pixel\"."));
            assert_eq!(desk.transfers().await.len(), 1);
            alone.stop().await;
        },
    );
}

/// The refusal tells the agent to ask. What the person then chooses on the card reaches the judge, and nothing that only looks like it.
#[test]
#[ignore = "integration: the composed core needs MIXDOG_PG_RUNTIME"]
#[allow(clippy::disallowed_methods, reason = "a test makes files")]
fn a_judge_of_auto_mode_hears_what_the_person_answered_on_a_card() {
    crate::compose_test_support::in_child(
        module_path!(),
        "a_judge_of_auto_mode_hears_what_the_person_answered_on_a_card",
        tokio::runtime::Builder::new_multi_thread(),
        |dir| async move {
            let project = dir.join("project");
            std::fs::create_dir(&project).unwrap();
            for name in ["a.txt", "b.txt"] {
                std::fs::write(project.join(name), "small").unwrap();
            }
            let (base, mut requests) = model().await;
            let mut alone = without_phones(&dir, Some(&base)).await;
            let judge = json!({"provider":"custom-test","model":"test-model"});
            let auto = json!({"enabled":true,"judge":judge,"onJudgeFailure":"block","rules":{"softDeny":["a file leaves"]}});
            alone.core.real.config.write("autoMode", auto, mixdog_protocol::ConfigWriteMode::Replace).await.unwrap();
            let mut desk = alone.desk(&dir).await;
            alone.pair(0, "Pixel").await;
            let send = |name: &str| format!("CALL send_to_phone {}", json!({"paths":[name],"note":AGREED}));
            let (thread, _) = desk.start(Some(&project), &send("a.txt")).await;
            let denied = result(&heard(&mut requests));
            assert!(denied.contains("nobody agreed") && denied.contains("You may ask the user for explicit permission"), "{denied}");

            desk.choices.extend(["Keep", "Send"]);
            for (chosen, sent) in [("Keep", false), ("Send", true)] {
                desk.say(&thread, &format!("CALL ask_user {}", consent("Send a.txt?"))).await;
                let told = result(&heard(&mut requests));
                assert!(told.contains(&format!("\"Send a.txt?\"=\"{chosen}\"")), "{told}");
                desk.say(&thread, &send("a.txt")).await;
                let answer = result(&heard(&mut requests));
                assert_eq!(answer.starts_with("Offered 1 file to \"Pixel\"."), sent, "{chosen}: {answer}");
            }
            // The answer was about the one file.
            desk.say(&thread, &send("b.txt")).await;
            let denied = result(&heard(&mut requests));
            assert!(denied.contains("nobody agreed"), "{denied}");
            assert_eq!(desk.transfers().await.len(), 1);
            alone.stop().await;
        },
    );
}

/// The person knows the session they gave the work to, not the sub-agent that did it.
#[test]
#[ignore = "integration: the composed core needs MIXDOG_PG_RUNTIME"]
#[allow(clippy::disallowed_methods, reason = "a test makes a file")]
fn a_sub_agents_file_comes_from_the_session_that_the_person_sees() {
    crate::compose_test_support::in_child(
        module_path!(),
        "a_sub_agents_file_comes_from_the_session_that_the_person_sees",
        tokio::runtime::Builder::new_multi_thread(),
        |dir| async move {
            let project = dir.join("project");
            std::fs::create_dir(&project).unwrap();
            std::fs::write(project.join("notes.md"), "notes").unwrap();
            let (base, mut requests) = model().await;
            let mut alone = without_phones(&dir, Some(&base)).await;
            let mut desk = alone.desk(&dir).await;
            alone.pair(0, "Pixel").await;
            let brief = format!("CALL send_to_phone {}", json!({"paths":["notes.md"]}));
            let spawn = json!({"action":"spawn","agent":"worker","tag":"sender","prompt":brief});
            let (thread, _) = desk.start(Some(&project), &format!("CALL agent {spawn}")).await;
            let sent = mixdog_rt::time::timeout(LIMIT, async {
                loop {
                    if let Some(transfer) = desk.transfers().await.pop() {
                        return transfer;
                    }
                    mixdog_rt::time::sleep(Duration::from_millis(50)).await;
                }
            });
            let sent = sent.await.unwrap_or_else(|_| panic!("the worker sent nothing: {:#?}", heard(&mut requests).last()));
            assert_eq!((&sent["name"], &sent["from"]), (&json!("notes.md"), &json!({"kind":"agent","session":thread})));
            alone.stop().await;
        },
    );
}

/// A message names a file from the phone by its way from the session's folder. That holds without a project too: such a session works
/// in a folder of the core's, and the file lands there.
#[test]
#[ignore = "integration: the composed core needs MIXDOG_PG_RUNTIME"]
fn a_session_without_a_project_opens_a_file_from_the_phone_by_the_name_in_the_message() {
    crate::compose_test_support::in_child(
        module_path!(),
        "a_session_without_a_project_opens_a_file_from_the_phone_by_the_name_in_the_message",
        tokio::runtime::Builder::new_multi_thread(),
        |dir| async move {
            let (base, mut requests) = model().await;
            let mut alone = without_phones(&dir, Some(&base)).await;
            let mut desk = alone.desk(&dir).await;
            let pixel = alone.pair(0, "Pixel").await;
            let mut phone = Phone::connect(&pixel.invitation, pixel.key.clone()).await;
            let (thread, _) = desk.start(None, "hello").await;
            for (nth, name) in ["voice.txt", "voice (2).txt"].into_iter().enumerate() {
                let words = format!("word {nth}");
                let file = MemoryFile::new(words.clone().into_bytes());
                let id: mixdog_parcel::OfferId = format!("{:032x}", 0xabc + nth).parse().unwrap();
                let offered =
                    json!({"opId":uuid::Uuid::now_v7().to_string(),"id":id,"name":"voice.txt","size":words.len(),"stamp":file.facts().stamp,"threadId":thread});
                let (agreed, _) = phone.ask(10 + nth as u32, "files/offer", offered).await;
                assert_eq!(agreed["result"]["transfer"]["threadId"], json!(thread), "it goes to the session, not to the downloads: {agreed}");
                let mut line = pixel.line().await;
                mixdog_parcel::open(&mut line, id, Role::Sender).await.unwrap();
                let progress = tokio::sync::watch::channel(mixdog_parcel::Progress::default()).0;
                mixdog_parcel::send(line, file.source(), &Threads::default(), Control::new(), progress).await.unwrap();
                let (own, _) = phone.ask(20 + nth as u32, "files/list", json!({})).await;
                assert_eq!(own["result"]["transfers"][0]["name"], name, "the phone hears what it is called there");
                heard(&mut requests);
                desk.say(&thread, &format!("Write this down\n\n`./{name}`\nCALL read {}", json!({"file_path":format!("./{name}")}))).await;
                let read = result(&heard(&mut requests));
                assert!(read.contains(&words), "{name}: {read}");
            }
            alone.stop().await;
        },
    );
}
