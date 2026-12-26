//! Which agents have a plugin (docs/adr/0035), through the methods a client calls: a person's decision, Coy's question beside an
//! installation, an update and a new agent, what is never asked about, and the preview that is taken over as it was shown.
#![allow(clippy::disallowed_methods, reason = "plugin folders are written on the test thread")]

use std::collections::VecDeque;

use mixdog_mcp::allot_service::Allotter;
use mixdog_mcp::allotting::AgentRole;
use tokio::sync::Notify;

use super::*;

/// A model that answers what the test hands it, once it hands it something, and the agents that exist.
#[derive(Default)]
struct Model {
    agents: Mutex<Vec<&'static str>>,
    answers: Mutex<VecDeque<Result<String, String>>>,
    asked: Mutex<Vec<Value>>,
    asked_for: Mutex<Vec<bool>>,
    /// Background work is off: only a person is answered.
    off: Mutex<bool>,
    given: Notify,
}

#[async_trait]
impl Allotter for Model {
    async fn agents(&self) -> Result<Vec<AgentRole>, String> {
        Ok(self.agents.lock().unwrap().iter().map(|id| AgentRole { id: (*id).into(), name: (*id).into(), role: format!("Works as {id}.") }).collect())
    }

    async fn ask(&self, _: &str, message: &str, asked_for: bool) -> Result<Option<String>, String> {
        if *self.off.lock().unwrap() && !asked_for {
            return Ok(None);
        }
        self.asked_for.lock().unwrap().push(asked_for);
        self.asked.lock().unwrap().push(serde_json::from_str(message).unwrap());
        loop {
            let given = self.given.notified();
            if let Some(answer) = self.answers.lock().unwrap().pop_front() {
                return answer.map(Some);
            }
            given.await;
        }
    }

    fn locale(&self) -> String {
        "en-GB".to_owned()
    }
}

impl Model {
    fn answer(&self, answer: Value) {
        self.give(Ok(answer.to_string()));
    }

    fn give(&self, answer: Result<String, String>) {
        self.answers.lock().unwrap().push_back(answer);
        self.given.notify_one();
    }

    /// The names of the plugins in each question so far.
    fn asked(&self) -> Vec<Vec<String>> {
        let names = |message: &Value| message["plugins"].as_object().unwrap().values().map(|plugin| plugin["name"].as_str().unwrap().to_owned()).collect();
        self.asked.lock().unwrap().iter().map(names).collect()
    }
}

fn world(agents: &[&'static str]) -> (tempfile::TempDir, Registry, Arc<Model>) {
    let (scratch, registry) = registry();
    let model = Arc::new(Model { agents: Mutex::new(agents.to_vec()), ..Model::default() });
    registry.service.bind_allotter(model.clone());
    (scratch, registry, model)
}

impl Registry {
    fn skill(&self, folder: &str, name: &str) {
        let at = self.base.join("src").join(folder).join("skills").join(name);
        std::fs::create_dir_all(&at).unwrap();
        std::fs::write(at.join("SKILL.md"), format!("---\nname: {name}\ndescription: Does {name}.\n---\nText.\n")).unwrap();
    }

    /// Adds a local plugin with one server and one skill, both of its name, and answers its id.
    async fn add(&self, name: &str) -> String {
        let source = self.plugin_folder(name, name, name);
        self.skill(name, name);
        self.call("plugins/addPlugin", json!({ "source": source })).await.unwrap()["plugin"]["id"].as_str().unwrap().to_owned()
    }

    async fn row(&self, id: &str) -> Value {
        let status = self.call("plugins/pluginsStatus", json!({})).await.unwrap();
        status["plugins"].as_array().unwrap().iter().find(|row| row["id"] == id).unwrap().clone()
    }

    /// `(agents, agentsBy, agentsError)` of the row once no question about it is under way.
    async fn settled(&self, id: &str) -> (Value, Value, Value) {
        for _ in 0..500 {
            let row = self.row(id).await;
            if row["agentsAsking"].is_null() {
                return (row["agents"].clone(), row["agentsBy"].clone(), row["agentsError"].clone());
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the question about {id} did not end");
    }

    fn entry(&self, id: &str) -> Value {
        self.config.agent()["extensionAgents"]["plugins"][id].clone()
    }

    async fn settle(&self, done: impl Fn() -> bool) {
        for _ in 0..500 {
            if done() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("it did not come to that");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_person_says_who_has_a_plugin_and_every_status_shows_it() {
    let (_scratch, registry) = registry();
    let id = registry.add("pdf").await;
    assert_eq!(registry.settled(&id).await, (Value::Null, Value::Null, Value::Null), "without an entry it is everybody's, and nobody decided it");
    let status = registry.call("config/setExtensionAgents", json!({ "plugin": "pdf", "agents": ["worker", "gone"] })).await.unwrap();
    let row = &status["plugins"][0];
    assert_eq!((&row["agents"], &row["agentsBy"], &row["activeHere"]), (&json!(["worker", "gone"]), &json!("person"), &json!(true)));
    assert_eq!(registry.events(), ["save", "invalidateSkills", "surface"]);
    registry.call("config/setExtensionAgents", json!({ "plugin": id, "agents": [] })).await.unwrap();
    assert_eq!(registry.settled(&id).await.0, json!([]), "nobody is a choice");
    registry.call("config/setExtensionAgents", json!({ "plugin": id, "agents": null })).await.unwrap();
    assert_eq!(registry.settled(&id).await, (Value::Null, json!("person"), Value::Null), "and so is everybody");
    let refused = registry.call("config/setExtensionAgents", json!({ "plugin": "ghost", "agents": [] })).await.unwrap_err();
    assert_eq!(refused, "plugin not registered: ghost");
    let refused = registry.call("config/setExtensionAgents", json!({ "plugin": id, "agents": "lead" })).await.unwrap_err();
    assert_eq!(refused, "agents must be a list of agent ids, or null for everybody");
}

/// Adding a plugin answers before the model does; the answer is stored as Coy's, and an update asks again only when the skills or
/// servers are others.
#[tokio::test(flavor = "multi_thread")]
async fn an_installed_plugin_is_allotted_beside_the_installation_and_again_when_an_update_changed_what_it_has() {
    let (_scratch, registry, model) = world(&["worker", "writer"]);
    let id = registry.add("pdf").await;
    let row = registry.row(&id).await;
    assert_eq!((&row["agents"], &row["agentsAsking"]), (&Value::Null, &json!(true)), "the installation did not wait: everybody has it meanwhile");
    model.answer(json!({ "p1": { "agents": ["writer", "root"], "why": "Texts" } }));
    assert_eq!(registry.settled(&id).await, (json!(["writer"]), json!("coy"), Value::Null));
    assert_eq!(model.asked(), [["pdf"]]);

    registry.call("plugins/updatePlugin", json!({ "plugin": id })).await.unwrap();
    registry.call("plugins/setPluginEnabled", json!({ "plugin": id, "enabled": false })).await.unwrap();
    registry.skill("pdf", "forms");
    registry.call("plugins/setPluginEnabled", json!({ "plugin": id, "enabled": true })).await.unwrap();
    model.answer(json!({ "p1": { "agents": ["worker"] } }));
    registry.settle(|| registry.entry(&id)["agents"] == json!(["worker"])).await;
    assert_eq!(*model.asked_for.lock().unwrap(), [true, false], "an update that changed nothing asked nothing, and what one brings is no person's doing");
    assert_eq!(model.asked.lock().unwrap()[1]["plugins"]["p1"]["skills"], json!([["forms", "Does forms."], ["pdf", "Does pdf."]]));

    // The person's decision ends it.
    registry.call("config/setExtensionAgents", json!({ "plugin": id, "agents": ["lead"] })).await.unwrap();
    registry.skill("pdf", "merge");
    registry.call("plugins/updatePlugin", json!({ "plugin": id })).await.unwrap();
    registry.service.agents_listed(["worker".to_owned()]);
    registry.service.agents_listed(["worker".to_owned(), "reviewer".to_owned()]);
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!((model.asked().len(), registry.entry(&id)["agents"].clone()), (2, json!(["lead"])));
}

/// While background work is off, a plugin that a person installs is allotted all the same. What an update brings is not, which is no failure.
#[tokio::test(flavor = "multi_thread")]
async fn without_background_work_an_update_asks_nobody_and_an_installation_does() {
    let (_scratch, registry, model) = world(&["worker", "writer"]);
    *model.off.lock().unwrap() = true;
    let id = registry.add("pdf").await;
    model.answer(json!({ "p1": { "agents": ["writer"] } }));
    assert_eq!(registry.settled(&id).await, (json!(["writer"]), json!("coy"), Value::Null));
    registry.skill("pdf", "forms");
    registry.call("plugins/updatePlugin", json!({ "plugin": id })).await.unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(registry.settled(&id).await, (json!(["writer"]), json!("coy"), Value::Null), "as it was, and without an error");
    assert_eq!(model.asked().len(), 1);
}

/// A person's decision is handed back to Coy by naming the plugin.
#[tokio::test(flavor = "multi_thread")]
async fn a_person_hands_a_plugin_back() {
    let (_scratch, registry) = registry();
    let id = registry.add("pdf").await;
    registry.call("config/setExtensionAgents", json!({ "plugin": id, "agents": ["lead"] })).await.unwrap();
    let model = Arc::new(Model { agents: Mutex::new(vec!["worker", "writer"]), ..Model::default() });
    registry.service.bind_allotter(model.clone());
    let refused = registry.call("plugins/allotAgents", json!({ "apply": true, "anew": true })).await.unwrap_err();
    assert_eq!(refused, "which plugins are to be allotted anew has to be said");
    let kept = registry.call("plugins/allotAgents", json!({ "plugins": [id], "apply": true })).await.unwrap();
    assert_eq!((&kept["plugins"][0]["kept"], model.asked().len()), (&json!(true), 0));
    model.answer(json!({ "p1": { "agents": ["writer"], "why": "Texts" } }));
    let handed = registry.call("plugins/allotAgents", json!({ "plugins": [id], "apply": true, "anew": true })).await.unwrap();
    let row = &handed["plugins"][0];
    assert_eq!((&row["kept"], &row["agents"], &row["proposed"]), (&json!(false), &json!(["lead"]), &json!(["writer"])));
    assert_eq!(registry.settled(&id).await, (json!(["writer"]), json!("coy"), Value::Null));
}

/// A question that fails, or an answer that cannot be read, stores nothing: everybody has the plugin and its row says why.
#[tokio::test(flavor = "multi_thread")]
async fn a_failed_question_leaves_the_plugin_with_everybody_and_says_so() {
    let (_scratch, registry, model) = world(&["worker"]);
    for (name, answer, why) in [
        ("one", Err("no route".to_owned()), "no route"),
        ("two", Ok("I would rather not.".to_owned()), "the answer was no JSON object"),
        ("three", Ok(r#"{"p1":{"agents":["everybody"]}}"#.to_owned()), "the answer named no agent that exists"),
    ] {
        let id = registry.add(name).await;
        model.give(answer);
        assert_eq!(registry.settled(&id).await, (Value::Null, Value::Null, json!(why)));
    }
    assert!(!registry.config.agent().contains_key("extensionAgents"));
}

/// With no agent there is nothing to ask. The first one that is added is the reason, for the plugins that Coy may decide about;
/// one that was there before and has no entry stays everybody's.
#[tokio::test(flavor = "multi_thread")]
async fn a_new_agent_has_the_plugins_that_coy_allotted_asked_about_again_and_no_other() {
    let (_scratch, registry) = registry();
    let old = registry.add("old").await;
    let model = Arc::new(Model::default());
    registry.service.bind_allotter(model.clone());
    registry.service.agents_listed([]);
    let id = registry.add("pdf").await;
    assert_eq!(registry.settled(&id).await, (Value::Null, json!("coy"), Value::Null));
    assert!(model.asked().is_empty());

    *model.agents.lock().unwrap() = vec!["writer"];
    model.answer(json!({ "p1": { "agents": ["writer"] } }));
    registry.service.agents_listed(["writer".to_owned()]);
    registry.settle(|| registry.entry(&id)["agents"] == json!(["writer"])).await;
    registry.service.agents_listed([]);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(model.asked(), [["pdf"]], "one that left is no reason, and the old plugin was not asked about");
    assert_eq!(registry.settled(&old).await, (Value::Null, Value::Null, Value::Null));
}

/// `plugins/allotAgents` shows what would become of each plugin and changes nothing; taken over, it becomes what was shown,
/// without a second question. A person's decision is shown and kept.
#[tokio::test(flavor = "multi_thread")]
async fn a_preview_is_taken_over_as_it_was_shown() {
    let (_scratch, registry) = registry();
    let (pdf, plan, mine) = (registry.add("pdf").await, registry.add("plan").await, registry.add("mine").await);
    registry.call("config/setExtensionAgents", json!({ "plugin": mine, "agents": ["worker"] })).await.unwrap();
    let model = Arc::new(Model { agents: Mutex::new(vec!["worker", "writer"]), ..Model::default() });
    registry.service.bind_allotter(model.clone());
    let before = registry.config.agent();
    model.answer(json!({ "p1": { "agents": ["writer"], "why": "Writes documents" }, "p2": { "agents": ["nobody"] } }));
    let shown = registry.call("plugins/allotAgents", json!({ "apply": false })).await.unwrap();
    let rows = shown["plugins"].as_array().unwrap();
    let by_id = |id: &str| rows.iter().find(|row| row["plugin"] == id).unwrap().clone();
    let (first, second) = if model.asked()[0][0] == "pdf" { (&pdf, &plan) } else { (&plan, &pdf) };
    assert_eq!(
        by_id(first),
        json!({ "plugin": first, "title": model.asked()[0][0], "agents": null, "agentsBy": null, "changes": true, "proposed": ["writer"], "why": "Writes documents", "kept": false, "undecided": false })
    );
    let left = by_id(second);
    assert_eq!((&left["proposed"], &left["changes"], &left["undecided"]), (&Value::Null, &json!(false), &json!(true)));
    let kept = by_id(&mine);
    assert_eq!((&kept["agents"], &kept["proposed"], &kept["kept"], &kept["changes"]), (&json!(["worker"]), &json!(["worker"]), &json!(true), &json!(false)));
    assert_eq!((shown["applied"].clone(), registry.config.agent()), (json!(false), before), "a preview stores nothing");

    let applied = registry.call("plugins/allotAgents", json!({ "apply": true })).await.unwrap();
    assert_eq!((applied["applied"].clone(), model.asked_for.lock().unwrap().clone()), (json!(true), vec![true]), "what was shown is taken over");
    assert_eq!((registry.entry(first)["agents"].clone(), registry.entry(first)["by"].clone()), (json!(["writer"]), json!("coy")));
    assert_eq!((registry.entry(second), registry.entry(&mine)["by"].clone()), (Value::Null, json!("person")));

    // Shown for other agents than there are now, it is no longer what was shown.
    model.answer(json!({ "p1": { "agents": ["writer"] } }));
    registry.call("plugins/allotAgents", json!({ "plugins": [first], "apply": false })).await.unwrap();
    *model.agents.lock().unwrap() = vec!["worker"];
    model.answer(json!({ "p1": { "agents": ["worker"] } }));
    registry.call("plugins/allotAgents", json!({ "plugins": [first], "apply": true })).await.unwrap();
    assert_eq!((model.asked().len(), registry.entry(first)["agents"].clone()), (3, json!(["worker"])));

    let refused = registry.call("plugins/allotAgents", json!({ "plugins": ["ghost"], "apply": false })).await.unwrap_err();
    assert_eq!(refused, "plugin not registered: ghost");
    model.agents.lock().unwrap().clear();
    assert!(registry.call("plugins/allotAgents", json!({ "apply": true })).await.unwrap_err().contains("no agent"));
}
