//! State visible to the runner, without the desktop's history or the contents of a picker.
use super::*;
use coy_frame_channel::InputEvent;
use coy_page_link::{Dialog, Facts, ToDesktop, ToEngine};
use std::time::{SystemTime, UNIX_EPOCH};

fn millis() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64
}

impl Agent {
    pub fn new(id: &str, facts: &Facts) -> Self {
        let mut state = Self {
            facts: json!({"pageId":id,"seq":0,"documentId":format!("{id}:0"),"loadId":format!("{id}:0"),
                "url":facts.url,"title":facts.title,"loading":facts.loading,"mainFrameLoading":facts.loading,
                "alive":true,"crashed":false,"background":false,"visible":true,"zoom":1.0,"actor":"agent","childSessions":[],"openedPopups":[]}),
            size: SIZE,
            ..Default::default()
        };
        state.changed();
        state
    }
    fn next(&mut self) -> u64 {
        self.seq += 1;
        self.facts["seq"] = json!(self.seq);
        self.seq
    }
    pub(super) fn changed(&mut self) {
        // Reserve one place in the ledger, even when events arrive between changes.
        if self.pending_facts.is_none() {
            let seq = self.next();
            self.pending_facts = Some(self.out.len());
            self.out.push(json!({"method":"host/browser/page/facts","params":{"pageId":self.facts["pageId"],"seq":seq}}));
        }
    }
    pub(super) fn event(&mut self, method: &str, params: Value) {
        let seq = self.next();
        self.out.push(json!({"method":"host/browser/events","params":{"pageId":self.facts["pageId"],"seq":seq,
            "events":[{"method":method,"params":params,"t":millis()}]}}));
    }
    pub fn flush(&mut self, core: &mut Core) {
        if let Some(at) = self.pending_facts.take() {
            let params = &mut self.out[at]["params"];
            params["facts"] = self.facts.clone();
            params["facts"]["seq"] = params["seq"].clone();
        }
        for frame in self.out.drain(..) {
            core.notify(frame);
        }
    }
    pub fn update(&mut self, facts: &Facts, generation: (u64, u64)) {
        let before = self.facts.clone();
        if self.generation != generation || before["url"] != facts.url {
            self.snapshot = Value::Null;
            self.document += 1;
            self.facts["documentId"] = json!(format!("{}:{}", before["pageId"].as_str().unwrap_or_default(), self.document));
            if self.generation.1 != generation.1 {
                self.facts["loadId"] = self.facts["documentId"].clone();
                self.facts["refusedRequests"] = json!([]);
                self.facts["dismissedDialog"] = Value::Null;
                self.facts["crashed"] = json!(false);
            }
            self.generation = generation;
        }
        self.facts["url"] = json!(facts.url);
        self.facts["title"] = json!(facts.title);
        self.facts["favicon"] = json!(facts.icon.as_deref().map(|url| self.address(url)));
        self.facts["loading"] = json!(facts.loading);
        self.facts["mainFrameLoading"] = json!(facts.loading);
        self.facts["fault"] = json!(facts.missing.as_ref().map(|missing| format!("could not load {}: {:?}", missing.at, missing.why)));
        if before != self.facts {
            self.changed();
        }
    }
    pub fn desktop(&mut self, attached: bool) {
        self.attached = attached;
        if !attached {
            self.buttons.clear();
            self.visibility(true);
        }
        self.deadline();
    }
    fn deadline(&mut self) {
        if self.origin.is_none() && !self.dialogs.is_empty() && (!self.attached || self.facts["visible"] == false) {
            self.dismiss.get_or_insert_with(|| Instant::now() + Duration::from_secs(30));
        } else {
            self.dismiss = None;
        }
    }
    fn visibility(&mut self, on: bool) {
        if self.facts["visible"] != on {
            self.facts["visible"] = json!(on);
            self.facts["background"] = json!(!on);
            self.deadline();
            self.changed();
        }
    }
    fn address<'a>(&self, url: &'a str) -> &'a str {
        if self.origin.as_ref().is_some_and(|origin| !same_origin(&json!(url), origin)) { "" } else { url }
    }
    pub(super) fn refused(&mut self, url: &str, reason: &str) {
        let url = self.address(url);
        let url = &url[..url.floor_char_boundary(2048)];
        let refusal = json!({"url":url,"reason":reason});
        let mut list = self.facts["refusedRequests"].take().as_array().cloned().unwrap_or_default();
        if list.len() >= 16 {
            list.remove(0);
        }
        list.push(refusal);
        self.facts["refusedRequests"] = Value::Array(list);
        self.changed();
    }
    pub fn message(&mut self, message: &ToDesktop) {
        match message {
            ToDesktop::Failed { why, .. } => {
                self.facts["fault"] = json!(why);
                self.facts["crashed"] = json!(true);
                self.changed();
            }
            ToDesktop::Dialog(dialog) => self.open_dialog(dialog),
            ToDesktop::DialogGone { id } => self.closed_dialog(*id, false, false),
            ToDesktop::Open { url } if !self.attached => self.refused(url, "a popup needs a desktop"),
            ToDesktop::Elsewhere { url } => self.refused(url, "the address is outside this engine"),
            // The wire permits only dialogs and runtime events. Report native requests as host diagnostics, not new event methods.
            ToDesktop::Open { url } => {
                self.refused(url, "the person sees the popup as an offer");
                let url = self.address(url);
                self.notice("popup", Some(&url[..url.floor_char_boundary(2048)]));
            }
            ToDesktop::Files(_) => self.notice("file chooser", None),
            ToDesktop::Choice(_) => self.notice("select list", None),
            _ => {}
        }
    }
    fn notice(&mut self, kind: &str, url: Option<&str>) {
        let message = format!("Page requested a {kind}");
        self.event("Runtime.consoleAPICalled", json!({"type":"info","args":[{"type":"string","value":message}],"url":url}));
        self.console += 1;
    }
    fn open_dialog(&mut self, dialog: &Dialog) {
        let mut item = json!({"type":dialog.kind,"message":dialog.message,"defaultPrompt":dialog.value,"bridge":false,"openedAt":millis()});
        if self.origin.is_some() && !self.batch_input && !self.after_input.is_some_and(|until| Instant::now() <= until) {
            self.owned.insert(dialog.id);
            item["askedPerson"] = json!(true);
        }
        self.dialogs.push((dialog.id, item.clone()));
        if self.dialogs.len() == 1 {
            self.facts["pendingDialog"] = item.clone();
            self.deadline();
            self.changed();
        }
        self.event("Page.javascriptDialogOpening", item);
    }
    pub(super) fn closed_dialog(&mut self, id: u64, accept: bool, expired: bool) {
        let Some(at) = self.dialogs.iter().position(|(number, _)| *number == id) else { return };
        let (_, item) = self.dialogs.remove(at);
        self.owned.remove(&id);
        if self.dialogs.is_empty() {
            for work in self.running.iter_mut().filter(|w| w.method == "input/batch" && w.p["stopOnDialog"] == false) {
                work.next = Instant::now();
            }
        }
        if at == 0 {
            self.dismiss = None;
        }
        if expired {
            self.facts["dismissedDialog"] = json!({"type":item["type"],"message":item["message"],"at":millis(),"reason":"timeout"});
        }
        self.facts["pendingDialog"] = self.dialogs.first().map(|(_, d)| d.clone()).unwrap_or_default();
        self.deadline();
        self.changed();
        self.event("Page.javascriptDialogClosed", json!({"result":accept}));
    }
    pub fn person(&mut self, message: &ToEngine) {
        self.person_event();
        match message {
            ToEngine::Visible { on } => self.visibility(*on),
            ToEngine::Zoom { percent } => {
                self.facts["zoom"] = json!(f64::from((*percent).clamp(25, 500)) / 100.);
                self.changed();
            }
            ToEngine::Answer { id, accept, .. } => {
                self.user("dialog");
                self.closed_dialog(*id, *accept, false);
            }
            ToEngine::Picked { .. } => self.user("filePicker"),
            ToEngine::Paste { .. } | ToEngine::Edit { .. } => self.user("key"),
            ToEngine::ScrollTo { .. } | ToEngine::Choose { .. } => self.user("pointer"),
            ToEngine::Navigate { .. } | ToEngine::Back | ToEngine::Forward | ToEngine::Reload | ToEngine::Stop => self.user("takeover"),
            _ => {}
        }
    }
    pub fn touch(&mut self, event: &InputEvent) {
        use InputEvent::*;
        self.person_event();
        match event {
            PointerMove { .. } if self.buttons.is_empty() => return,
            PointerDown { button, .. } => {
                self.buttons.insert(*button);
            }
            PointerUp { button, .. } => {
                self.buttons.remove(button);
            }
            DialogEdit { id } => {
                if self.dialogs.first().is_some_and(|d| d.0 == *id) {
                    self.user("dialog");
                }
                return;
            }
            _ => {}
        }
        self.user(match event {
            PointerDown { .. } | PointerUp { .. } | PointerMove { .. } | Scroll { .. } => "pointer",
            _ => "key",
        });
    }
    pub fn person_event(&mut self) {
        self.batch_input = false;
        self.after_input = None;
    }
    fn user(&mut self, reason: &'static str) {
        // Whoever begins to answer keeps the question. In a shared tab the core hears of that before it asks them for the agent's answer.
        if let Some((id, item)) = self.dialogs.first_mut()
            && self.owned.insert(*id)
            && self.origin.is_some()
        {
            item["askedPerson"] = json!(true);
            self.facts["pendingDialog"] = item.clone();
            self.changed();
        }
        let now = millis();
        let repeat = self.hold.is_some_and(|(_, last)| last == reason) && self.facts["userInputAt"].as_u64().is_some_and(|at| now.saturating_sub(at) < 16);
        self.hold = Some((Instant::now() + Duration::from_secs(1), reason));
        for work in self.running.iter_mut().chain(&mut self.queue) {
            work.interrupted = true;
        }
        if repeat {
            return;
        }
        self.facts["actor"] = json!("person");
        self.facts["userInputAt"] = json!(now);
        self.changed();
        self.notify_user(reason, true, Some(now + 1000));
    }
    pub(super) fn notify_user(&mut self, reason: &str, held: bool, until: Option<u64>) {
        // The hold and the facts describe one change. Only facts and events advance the ledger cursor.
        self.out.push(json!({"method":"host/browser/userInput","params":{"pageId":self.facts["pageId"],"seq":self.seq,
            "held":held,"reason":reason,"until":until}}));
    }
    pub(super) fn check(&self, p: &Value, required: bool) -> Result<(), Refusal> {
        let e = &p["expect"];
        if e.is_null() && !required {
            return Ok(());
        }
        let origin = Url::parse(self.facts["url"].as_str().unwrap_or_default()).ok().map(|url| url.origin().ascii_serialization());
        let reason = if e["documentId"] != self.facts["documentId"] {
            "document"
        } else if !e["origin"].is_null() && e["origin"] != json!(origin) {
            "origin"
        } else if !e["url"].is_null() && e["url"] != self.facts["url"] {
            "url"
        } else if !e["childSessions"].is_null() && e["childSessions"] != json!([]) {
            "childSession"
        } else if !e["receiverKey"].is_null() {
            "receiver"
        } else if !e["snapshotId"].is_null() && e["snapshotId"] != self.snapshot {
            "snapshot"
        } else {
            return Ok(());
        };
        Err(Refusal { code: -32010, message: format!("the page changed: {reason}"), data: json!({"reason":reason,"facts":self.facts}) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn one_turn_tells_one_bounded_list_of_refusals() {
        let mut agent = Agent::new("page", &Facts::default());
        for i in 0..20 {
            agent.refused(&format!("{i}:{}", "한".repeat(1000)), "not here");
        }
        let list = agent.facts["refusedRequests"].as_array().unwrap();
        assert_eq!(list.len(), 16);
        assert!(list.iter().all(|r| r["url"].as_str().unwrap().len() <= 2048));
        assert_eq!(agent.out.len(), 1);
    }

    #[test]
    fn hover_does_not_take_the_page_but_drag_does() {
        use InputEvent::*;
        let mut agent = Agent::new("page", &Facts::default());
        let moving = PointerMove { x: 1., y: 1. };
        agent.touch(&moving);
        assert_eq!(agent.facts["actor"], "agent");
        agent.touch(&PointerDown { x: 1., y: 1., button: 0, clicks: 1 });
        agent.hold = None;
        agent.touch(&moving);
        assert!(agent.hold.is_some());
        agent.touch(&PointerUp { x: 1., y: 1., button: 0 });
        let before = agent.hold;
        agent.touch(&moving);
        assert_eq!(agent.hold, before);
    }

    #[test]
    fn a_same_address_push_retires_refs_but_keeps_the_load() {
        let facts = Facts { url: "http://localhost/".into(), ..Facts::default() };
        let mut agent = Agent::new("page", &facts);
        assert_eq!(agent.facts["seq"], 1);
        agent.update(&facts, (1, 1));
        let before = agent.facts.clone();
        agent.snapshot = json!("s1");
        agent.update(&facts, (2, 1));
        assert_eq!(before["loadId"], agent.facts["loadId"]);
        assert_ne!(before["documentId"], agent.facts["documentId"]);
        assert!(agent.snapshot.is_null());
        let document = &agent.facts["documentId"];
        for (key, value, reason) in [
            ("origin", json!("https://example.com"), "origin"),
            ("url", json!("about:blank"), "url"),
            ("childSessions", json!(["child"]), "childSession"),
            ("receiverKey", json!("file"), "receiver"),
            ("snapshotId", json!("s1"), "snapshot"),
        ] {
            let p = json!({"expect":{"documentId":document,key:value}});
            let error = agent.check(&p, true).unwrap_err();
            assert_eq!(error.data["reason"], reason);
        }
    }

    #[test]
    fn only_this_site_is_named_in_refusals_and_popup_notices() {
        let facts = Facts { url: "https://here.test/".into(), icon: Some("https://away.test/icon".into()), ..Facts::default() };
        let mut agent = Agent::new("page", &facts);
        agent.origin = Some("https://here.test".into());
        agent.update(&facts, (1, 1));
        agent.desktop(true);
        for url in ["https://away.test/a", "https://here.test:443/b"] {
            agent.message(&ToDesktop::Open { url: url.into() });
        }
        agent.message(&ToDesktop::Elsewhere { url: "https://away.test/c".into() });
        let refused = &agent.facts["refusedRequests"];
        assert_eq!(refused[0]["url"], "");
        assert_eq!(refused[1]["url"], "https://here.test:443/b");
        assert_eq!(refused[2]["url"], "");
        assert!(!agent.facts.to_string().contains("away.test"));
        assert!(!json!(agent.out).to_string().contains("away.test"));
    }

    #[test]
    fn a_shared_question_has_no_deadline_and_only_recent_agent_input_can_claim_it() {
        let mut agent = Agent::new("page", &Facts::default());
        agent.origin = Some("https://here.test".into());
        agent.desktop(true);
        agent.person(&ToEngine::Visible { on: false });
        let ask = |agent: &mut Agent| {
            agent.message(&ToDesktop::Dialog(Dialog { id: 7, kind: coy_page_link::DialogKind::Confirm, message: "Sure?".into(), value: None }));
            assert!(agent.due(Keyboard::Free).is_none());
            let result = agent.begin(json!(1), "page/dialog/answer", json!({"accept":false}));
            agent.message(&ToDesktop::DialogGone { id: 7 });
            result
        };
        agent.after_input = Some(Instant::now() - Duration::from_millis(1));
        assert!(ask(&mut agent).is_err());
        agent.after_input = Some(Instant::now() + Duration::from_millis(500));
        agent.person(&ToEngine::Zoom { percent: 125 });
        assert!(ask(&mut agent).is_err());
        agent.after_input = Some(Instant::now() + Duration::from_millis(500));
        assert!(ask(&mut agent).is_ok());
    }
}
