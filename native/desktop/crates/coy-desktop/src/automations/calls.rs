//! What the desktop asks of the core for an automation. A schedule of the core runs as a turn in the home thread of an agent, and has neither
//! a model nor rights of its own. So Coy makes an agent for each automation, of the kind that has such a thread (`bot`), and that agent has the
//! model, the folder and the rights. The person never sees it: here an automation is one thing.

use std::sync::Arc;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use mixdog_app_server_client::{CallOptions, ClientError, ProtocolClient, engine::Client, engine::new_op_id};
use serde_json::{Value, json};

use super::row::{AGENT, Row};
use super::when::When;
use crate::attachments::{self, Attachment, Kept};
use crate::composer::RouteLabel;
use crate::connection::Core;

/// What the agent of an automation is told once and for all. A question would hold the run for ever (`ask_user` has no end in the core), and
/// every later run would be passed over.
const TOLD: &str = "\
You carry out one automation that the user has set up in Coy. A message that begins with [Routine trigger] is one run of it: do what its \
instructions say, in the folder that this conversation works in, and finish within that run.

- Nobody is at the computer during a run. Never call ask_user then, and never end a run with a question: nobody can answer it, and every later \
run would be passed over while you wait. Decide yourself what you can. Where you cannot, stop, and say in your reply what you would have needed.
- The runs before this one stand above in this conversation. Where the instructions ask for news, say what is new since the last run.
- Begin your reply with the result. It has to be clear to somebody who reads nothing else. A list or a table is fine where it is easier to read.
- When the user writes to you here, answer as in any conversation.";

/// The kinds of the core's human gate that reach other people or other places. Where they are not allowed they are blocked: in a run the
/// core asks nobody, so "ask" lets them through.
const SENDS: [&str; 10] = ["comment", "review", "message", "email", "publish", "form", "trash", "browser_submit", "browser_post", "browser_upload"];

/// What a run may do without being asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct May {
    /// It has the tools that change files.
    pub edit: bool,
    pub send: bool,
}

impl Default for May {
    /// Nobody sees what a run sends until it is sent, so that has to be allowed first.
    fn default() -> Self {
        May { edit: true, send: false }
    }
}

/// An automation as the form has it.
#[derive(Clone, Debug)]
pub struct Draft {
    pub name: String,
    pub words: String,
    pub files: Vec<Value>,
    pub when: When,
    pub folder: Option<String>,
    pub route: Option<Value>,
    pub may: May,
    pub on: bool,
}

/// What its agent has, for the form.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Agent {
    pub route: Option<RouteLabel>,
    pub may: May,
}

/// An attachment as a schedule keeps it.
pub fn kept_file(file: &Attachment) -> Value {
    let (kind, mime, bytes) = file.kept();
    let (kind, mime) = match kind {
        Kept::Picture => ("image", coy_presentation::prompt::picture_mime(bytes).unwrap_or("image/png")),
        Kept::Document if file.name.to_ascii_lowercase().ends_with(".pdf") => ("pdf", "application/pdf"),
        Kept::Document => ("office", coy_presentation::prompt::document_mime(&file.name).unwrap_or("application/octet-stream")),
        Kept::Text => ("text", "text/plain"),
        Kept::TextFile => ("text", mime),
    };
    let data = if kind == "text" { String::from_utf8_lossy(bytes).into_owned() } else { STANDARD.encode(bytes) };
    json!({ "kind": kind, "name": file.name.as_ref(), "mimeType": mime, "data": data })
}

/// The attachments of a schedule again.
pub fn files_of(kept: &Value) -> Vec<Attachment> {
    let read = |file: &Value| {
        let (name, mime, data) = (file["name"].as_str()?, file["mimeType"].as_str().unwrap_or("text/plain"), file["data"].as_str()?);
        let is_pasted = name.starts_with(attachments::PASTED);
        match file["kind"].as_str()? {
            "text" => Attachment::kept_as(name, if is_pasted { Kept::Text } else { Kept::TextFile }, mime, data.as_bytes().to_vec()),
            "image" => Attachment::kept_as(name, Kept::Picture, "", STANDARD.decode(data).ok()?),
            _ => Attachment::kept_as(name, Kept::Document, "", STANDARD.decode(data).ok()?),
        }
    };
    kept.as_array().into_iter().flatten().filter_map(read).collect()
}

/// The entry of `channel/saveSchedule` for `draft`, which takes the place of the automation `before`.
fn entry(draft: &Draft, before: Option<&Row>, agent: &str) -> Value {
    let mut entry = json!({
        "name": before.map_or(&draft.name, |before| &before.name),
        "instructions": draft.words,
        "attachments": draft.files,
        "enabled": draft.on,
        "owner": agent,
        // The agent does it itself. A schedule that was brought over may have had another one do the work.
        "executorAgentId": null,
        "overwrite": before.is_some(),
    });
    if before.is_some_and(|before| before.name != draft.name) {
        entry["newName"] = json!(draft.name);
    }
    if let Some(folder) = &draft.folder {
        entry["cwd"] = json!(folder);
    }
    match (&draft.when, draft.when.line()) {
        (When::Once(at), _) => entry["at"] = json!(at.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)),
        (_, line) => entry["time"] = json!(line),
    }
    // One that was written for the clock of another place stays there.
    if let Some(zone) = before.filter(|before| !matches!(before.when, When::Once(_))).and_then(|before| before.zone_name.as_ref()) {
        entry["timezone"] = json!(zone);
    }
    entry
}

async fn call(client: &Client, method: &str, params: Value) -> Result<Value, ClientError> {
    client.call_raw(method, params, CallOptions::default()).await
}

impl Core {
    pub async fn automations(client: Arc<Client>) -> Result<Vec<Row>, ClientError> {
        call(&client, "channel/getChannelSetup", json!({})).await.map(|setup| Row::list(&setup))
    }

    /// The model and the rights that an automation's agent has.
    pub async fn automations_agent(client: Arc<Client>, agent: String) -> Result<Agent, ClientError> {
        let held = call(&client, "agent/getAgentDefinition", json!({ "agentId": agent })).await?;
        let rights = call(&client, "agent/getAgentPermissions", json!({ "agentId": agent })).await?;
        let blocked = rights.as_array().into_iter().flatten().any(|right| right["mode"] == "block");
        Ok(Agent { route: RouteLabel::from_value(&held["route"]), may: May { edit: held["noFileEdits"] != true, send: !blocked } })
    }

    /// Makes the agent `id` as `draft` wants it, and its thread in the folder. `before`: what it is so far, when there is such an agent.
    async fn prepare(client: &Client, id: &str, draft: &Draft, before: Option<&Row>) -> Result<(), ClientError> {
        let mut agent = json!({
            "id": id, "name": draft.name, "description": "Carries out an automation of Coy's desktop.", "body": TOLD, "noFileEdits": !draft.may.edit,
        });
        if let Some(route) = &draft.route {
            agent["route"] = route.clone();
        }
        if before.is_none() {
            agent["kind"] = json!("bot");
        }
        call(client, "agent/saveAgentDefinition", json!({ "payload": agent })).await?;
        let mode = if draft.may.send { "ask" } else { "block" };
        for action in SENDS {
            call(client, "agent/setAgentPermission", json!({ "agentId": id, "action": action, "mode": mode })).await?;
        }
        let home = call(client, "agent/home/open", json!({ "agentId": id })).await?;
        let thread = home["sessionId"].as_str().unwrap_or_default();
        // The core refuses to move a thread while it works, so it is asked only for a move.
        let moves = before.is_none_or(|before| before.folder != draft.folder);
        let folder = match &draft.folder {
            Some(folder) => moves.then(|| json!(folder)),
            None if moves && before.is_some() => Some(call(client, "project/taskWorkspace", json!({})).await?["path"].clone()),
            None => None,
        };
        if let Some(folder) = folder {
            call(client, "thread/setCwd", json!({ "threadId": thread, "path": folder })).await?;
        }
        call(client, "thread/name/set", json!({ "threadId": thread, "title": draft.name })).await.map(drop)
    }

    /// Saves an automation, in the place of `before` when it was one already.
    pub async fn save_automation(client: Arc<Client>, draft: Draft, before: Option<Row>) -> Result<(), ClientError> {
        let new = || format!("{AGENT}{}", new_op_id().replace('-', ""));
        let own = before.as_ref().filter(|before| before.is_own());
        let mut agent = own.map_or_else(new, |own| own.agent.clone());
        let mut ready = Self::prepare(&client, &agent, &draft, own).await;
        // Where its thread was deleted, the core cannot make one for the same agent until it starts anew.
        let mut left = None;
        if let (Some(own), Err(error)) = (own, &ready)
            && error.to_string().contains("was released")
        {
            (left, agent) = (Some(own.agent.clone()), new());
            ready = Self::prepare(&client, &agent, &draft, None).await;
        }
        let saved = match ready {
            Ok(()) => call(&client, "channel/saveSchedule", json!({ "entry": entry(&draft, before.as_ref(), &agent) })).await.map(drop),
            Err(error) => Err(error),
        };
        let gone = if saved.is_ok() { left } else { Some(agent).filter(|agent| own.is_none_or(|own| own.agent != *agent)) };
        if let Some(agent) = gone {
            Self::drop_agent(&client, &agent).await;
        }
        saved
    }

    /// Deletes an agent that no automation has any more. Its thread goes to the archive.
    async fn drop_agent(client: &Client, agent: &str) {
        for method in ["agent/deleteAgentDefinition", "agent/purgeAgentDefinition"] {
            if let Err(error) = call(client, method, json!({ "agentId": agent })).await {
                log::warn!("{method}: {error}");
                return;
            }
        }
    }

    pub async fn delete_automation(client: Arc<Client>, row: Row) -> Result<(), ClientError> {
        call(&client, "channel/deleteSchedule", json!({ "name": row.name })).await?;
        if row.is_own() {
            Self::drop_agent(&client, &row.agent).await;
        }
        Ok(())
    }

    pub async fn switch_automation(client: Arc<Client>, name: String, on: bool) -> Result<(), ClientError> {
        call(&client, "channel/setScheduleEnabled", json!({ "name": name, "enabled": on })).await.map(drop)
    }

    /// Runs it at once. The core answers when the run has ended.
    pub async fn run_automation(client: Arc<Client>, name: String) -> Result<(), ClientError> {
        call(&client, "channel/runScheduleNow", json!({ "name": name })).await.map(drop)
    }

    /// The end of the run that failed at `at` (epoch ms), as an item of the conversation. The schedule itself does not say why, and the person
    /// may have written in the thread since: it is the failed turn that ended nearest to then.
    pub async fn failed_run(client: Arc<Client>, thread: String, at: i64) -> Option<Value> {
        let turns = call(&client, "thread/turns/list", json!({ "threadId": thread, "limit": 20 })).await.ok()?;
        let failed = turns["data"].as_array()?.iter().filter(|turn| turn["status"] == "failed");
        let ended = |turn: &Value| turn["completedAt"].as_i64().map(|ended| (ended - at).abs());
        let nearest = failed.filter(|turn| ended(turn).is_some_and(|apart| apart < 30_000)).min_by_key(|turn| ended(turn))?;
        let (error, id) = (&nearest["error"], &nearest["id"]);
        let said = &error["message"];
        Some(json!({ "type": "turnEnd", "id": id, "status": "failed", "elapsedMs": 0, "detail": said, "errorDetails": said, "errorKind": error["data"] }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft(when: &str) -> Draft {
        let when = When::of_line(when);
        Draft { name: "New".into(), words: "Look".into(), files: Vec::new(), when, folder: None, route: None, may: May::default(), on: true }
    }

    fn row(more: Value) -> Row {
        let mut row = json!({ "name": "Old", "whenCron": "0 9 * * *", "timezone": "Europe/Berlin", "owner": "automation-1" });
        more.as_object().unwrap().iter().for_each(|(key, value)| row[key] = value.clone());
        Row::read(&row).unwrap()
    }

    #[test]
    fn a_new_one_is_not_written_over_another_and_an_old_one_keeps_its_place() {
        let new = entry(&draft("0 9 * * *"), None, "automation-2");
        assert_eq!((&new["name"], &new["overwrite"], &new["time"], &new["owner"]), (&json!("New"), &json!(false), &json!("0 9 * * *"), &json!("automation-2")));
        assert!(new.get("newName").is_none() && new.get("cwd").is_none() && new.get("at").is_none() && new.get("timezone").is_none());
        let old = entry(&draft("0 8 * * *"), Some(&row(json!({}))), "automation-1");
        assert_eq!((&old["name"], &old["newName"], &old["overwrite"]), (&json!("Old"), &json!("New"), &json!(true)));
        assert_eq!(old["timezone"], "Europe/Berlin", "the clock that it was written for");
        let mut once = draft("");
        once.when = When::Once("2026-12-26T05:00:00Z".parse().unwrap());
        let once = entry(&once, Some(&row(json!({}))), "automation-1");
        assert_eq!((&once["at"], once.get("time")), (&json!("2026-12-26T05:00:00.000Z"), None));
    }

    #[test]
    fn what_is_attached_comes_back_as_it_was() {
        let png = [&[0x89, b'P', b'N', b'G', 13, 10, 26, 10][..], &[0; 8]].concat();
        let files = [
            Attachment::kept_as("shot.png", Kept::Picture, "", png).unwrap(),
            Attachment::kept_as("plan.pdf", Kept::Document, "", b"%PDF-1".to_vec()).unwrap(),
            Attachment::kept_as("notes.docx", Kept::Document, "", b"PK".to_vec()).unwrap(),
            Attachment::kept_as("Pasted text · 2 lines", Kept::Text, "", b"a\nb".to_vec()).unwrap(),
            Attachment::kept_as("a.csv", Kept::TextFile, "text/csv", b"1,2".to_vec()).unwrap(),
        ];
        let kept: Vec<Value> = files.iter().map(kept_file).collect();
        assert_eq!(kept.iter().map(|file| file["kind"].as_str().unwrap()).collect::<Vec<_>>(), ["image", "pdf", "office", "text", "text"]);
        assert_eq!((&kept[3]["data"], &kept[4]["mimeType"]), (&json!("a\nb"), &json!("text/csv")));
        let again = files_of(&json!(kept));
        assert_eq!(again.iter().map(kept_file).collect::<Vec<_>>(), kept);
    }
}
