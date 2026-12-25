//! The list of sessions: every session `thread/list` names, kept current from the app feed's thread events, newest first,
//! with the waiting marks its summary, its open lane and the pending approvals give it.

use std::collections::{HashMap, HashSet};

use indexmap::IndexMap;
use mixdog_app_server_client::{Json, RpcNotification};
use mixdog_protocol::{ThreadActiveFlag, ThreadStatus, ThreadSummary};
use serde::Deserialize;

use crate::{Approval, ApprovalKind, HowFar, Lane};

#[derive(Default)]
pub struct SessionIndex {
    threads: IndexMap<String, ThreadSummary>,
    /// Those that left the list and are still there. The core tells of them once more when their last turn comes to its end.
    unlisted: HashSet<String>,
    /// How far those are that keep a list of steps.
    how_far: HashMap<String, HowFar>,
}

impl SessionIndex {
    /// The list as `thread/list` answered it.
    pub fn replace(&mut self, threads: Vec<ThreadSummary>) {
        self.threads = threads.into_iter().map(|thread| (thread.id.0.clone(), thread)).collect();
        self.unlisted.clear();
        self.how_far.clear();
    }

    pub fn upsert(&mut self, summary: ThreadSummary) {
        self.threads.insert(summary.id.0.clone(), summary);
    }

    pub fn get(&self, id: &str) -> Option<&ThreadSummary> {
        self.threads.get(id)
    }

    /// Takes over what the summary of a session says of its steps; true when that is something else than before. The summary is read as the core
    /// sent it, for a core that says nothing of them is read as well.
    pub fn tell_how_far(&mut self, id: &str, summary: &Json) -> bool {
        let told = HowFar::read(&summary["todo"]);
        let changed = self.how_far.get(id) != told.as_ref();
        match told {
            Some(told) => self.how_far.insert(id.to_owned(), told),
            None => self.how_far.remove(id),
        };
        changed
    }

    /// How far a session is with its steps, as its summary last said it.
    pub fn how_far(&self, id: &str) -> Option<&HowFar> {
        self.how_far.get(id)
    }

    /// Follows one app-feed notification; true when the list changed.
    pub fn apply(&mut self, notification: &RpcNotification) -> bool {
        let Some(params) = &notification.params else { return false };
        let method = notification.method.as_str();
        match method {
            "thread/started" | "thread/summary/updated" => match ThreadSummary::deserialize(&params["thread"]) {
                // One that is listed again is told as one that has started.
                Ok(summary) if method == "thread/summary/updated" && self.unlisted.contains(summary.id.as_str()) => false,
                Ok(summary) => {
                    self.unlisted.remove(summary.id.as_str());
                    let went_on = self.tell_how_far(summary.id.as_str(), &params["thread"]);
                    let changed = self.threads.get(summary.id.as_str()) != Some(&summary);
                    self.upsert(summary);
                    changed || went_on
                }
                Err(_) => false,
            },
            "thread/deleted" | "thread/unlisted" => params["threadId"].as_str().is_some_and(|id| {
                if method == "thread/unlisted" {
                    self.unlisted.insert(id.to_owned());
                }
                self.how_far.remove(id);
                self.threads.shift_remove(id).is_some()
            }),
            "thread/archived" | "thread/unarchived" => {
                params["threadId"].as_str().is_some_and(|id| self.set_archived(id, notification.method == "thread/archived"))
            }
            _ => false,
        }
    }

    /// True when that changed the list.
    pub fn set_archived(&mut self, id: &str, archived: bool) -> bool {
        let archived = archived.then_some(true);
        self.threads.get_mut(id).is_some_and(|thread| std::mem::replace(&mut thread.archived, archived) != archived)
    }

    /// Whether any session works now, an agent's own among them.
    pub fn working(&self) -> bool {
        self.threads.values().any(|thread| marks(thread, None, &[]).working)
    }

    /// What the panel lists: top-level sessions that are not archived, the most recent activity first.
    pub fn listed(&self) -> Vec<&ThreadSummary> {
        self.top_level(false)
    }

    /// The archived top-level sessions, in the same order.
    pub fn archived(&self) -> Vec<&ThreadSummary> {
        self.top_level(true)
    }

    /// The sessions in which an agent lives, as that of an automation does, in no order.
    pub fn of_agents(&self) -> impl Iterator<Item = &ThreadSummary> {
        self.threads.values().filter(|thread| thread.agent_home.is_some())
    }

    pub fn is_archived(&self, id: &str) -> bool {
        self.get(id).is_some_and(|thread| thread.archived == Some(true))
    }

    fn top_level(&self, archived: bool) -> Vec<&ThreadSummary> {
        let mut listed: Vec<&ThreadSummary> = self
            .threads
            .values()
            .filter(|thread| (thread.archived == Some(true)) == archived && thread.agent_session != Some(true) && thread.parent_thread_id.is_none())
            .collect();
        listed.sort_by_key(|thread| std::cmp::Reverse(thread.activity_at.unwrap_or(thread.updated_at).max(thread.updated_at)));
        listed
    }
}

/// The folder of a session's project. A session that the core does not call a task, though it names no project, is another
/// client's: it works in the folder it says.
pub fn folder_of(session: &ThreadSummary) -> Option<&str> {
    let stated = session.project_path.as_deref();
    stated.or_else(|| (session.classification != "task").then_some(session.cwd.as_str())).filter(|folder| !folder.trim().is_empty())
}

/// A session's status marks (session-status.css): needs you outranks running.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Marks {
    pub approval: bool,
    pub question: bool,
    pub working: bool,
}

impl Marks {
    pub fn waiting(&self) -> bool {
        self.approval || self.question
    }
}

/// The marks of `summary`, from its own fields, its open lane (fresher while open) and the pending requests that
/// surface on it.
pub fn marks(summary: &ThreadSummary, lane: Option<&Lane>, approvals: &[Approval]) -> Marks {
    let mut marks = Marks {
        approval: summary.awaiting_approval == Some(true),
        question: summary.awaiting_question == Some(true),
        working: summary.working == Some(true) || summary.lead_working == Some(true),
    };
    if let Some(ThreadStatus::Active { active_flags }) = &summary.status {
        marks.working = true;
        marks.approval |= active_flags.contains(&ThreadActiveFlag::WaitingOnApproval);
        marks.question |= active_flags.contains(&ThreadActiveFlag::WaitingOnUserInput);
    }
    if let Some(lane) = lane {
        marks = Marks { approval: lane.awaiting_approval, question: lane.awaiting_question, working: lane.working };
    }
    for approval in approvals.iter().filter(|approval| approval.thread_id() == summary.id.as_str()) {
        if matches!(approval.kind, ApprovalKind::Question(_)) {
            marks.question = true;
        } else {
            marks.approval = true;
        }
    }
    marks
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn summary(id: &str, updated: i64, extra: serde_json::Value) -> ThreadSummary {
        let mut value = json!({"id":id,"title":id,"preview":"","updatedAt":updated,"messageCount":0,"cwd":"/w","classification":{},"projectPath":null});
        for (key, field) in extra.as_object().unwrap() {
            value[key] = field.clone();
        }
        serde_json::from_value(value).unwrap()
    }

    fn notification(method: &str, params: serde_json::Value) -> RpcNotification {
        serde_json::from_value(json!({"method":method,"params":params})).unwrap()
    }

    #[test]
    fn newest_first_without_archived_or_child_sessions() {
        let mut index = SessionIndex::default();
        index.replace(vec![
            summary("old", 1, json!({})),
            summary("new", 5, json!({})),
            summary("touched", 2, json!({"activityAt": 9})),
            summary("archived", 7, json!({"archived": true})),
            summary("agent", 8, json!({"agentSession": true})),
            summary("child", 8, json!({"parentThreadId": "new"})),
        ]);
        let ids: Vec<&str> = index.listed().iter().map(|thread| thread.id.as_str()).collect();
        assert_eq!(ids, ["touched", "new", "old"]);
        assert_eq!(index.archived().iter().map(|thread| thread.id.as_str()).collect::<Vec<_>>(), ["archived"]);
    }

    #[test]
    fn a_summary_says_how_far_its_session_is() {
        let mut index = SessionIndex::default();
        let told = |todo: serde_json::Value| {
            let mut thread = serde_json::to_value(summary("a", 1, json!({}))).unwrap();
            thread["todo"] = todo;
            notification("thread/summary/updated", json!({ "thread": thread }))
        };
        let count = |index: &SessionIndex| index.how_far("a").map(|far| (far.count.done, far.count.of));
        assert!(index.apply(&told(json!(null))));
        assert_eq!(count(&index), None);
        assert!(index.apply(&told(json!({ "completed": 3, "total": 8 }))), "nothing else has changed");
        assert_eq!(count(&index), Some((3, 8)));
        assert!(!index.apply(&told(json!({ "completed": 3, "total": 8 }))));
        assert!(index.apply(&notification("thread/summary/updated", json!({ "thread": summary("a", 1, json!({})) }))), "the list is gone");
        assert_eq!(count(&index), None);
        index.apply(&told(json!({ "completed": 3, "total": 8 })));
        index.apply(&notification("thread/deleted", json!({ "threadId": "a" })));
        assert_eq!(count(&index), None);
    }

    #[test]
    fn app_events_keep_the_list_current() {
        let mut index = SessionIndex::default();
        index.replace(vec![summary("a", 1, json!({}))]);
        assert!(index.apply(&notification("thread/started", json!({"thread": summary("b", 3, json!({}))}))));
        assert!(index.apply(&notification("thread/summary/updated", json!({"thread": summary("a", 4, json!({"title":"Renamed"}))}))));
        assert!(!index.apply(&notification("thread/summary/updated", json!({"thread": summary("a", 4, json!({"title":"Renamed"}))}))));
        assert_eq!(index.listed()[0].title, "Renamed");
        assert!(index.apply(&notification("thread/archived", json!({"threadId":"b"}))));
        assert!(!index.apply(&notification("thread/archived", json!({"threadId":"b"}))));
        assert!(!index.apply(&notification("thread/deleted", json!({"threadId":"missing"}))));
        assert_eq!((index.listed().len(), index.archived().len()), (1, 1));
        assert!(index.is_archived("b") && !index.is_archived("a") && !index.is_archived("missing"));
        assert!(index.apply(&notification("thread/unarchived", json!({"threadId":"b"}))));
        assert_eq!((index.listed().len(), index.archived().len()), (2, 0));
        assert!(index.apply(&notification("thread/deleted", json!({"threadId":"b"}))));
        assert_eq!(index.listed().len(), 1);
    }

    #[test]
    fn a_session_that_left_the_list_comes_back_only_when_it_is_listed_again() {
        let mut index = SessionIndex::default();
        index.replace(vec![summary("a", 1, json!({}))]);
        assert!(index.apply(&notification("thread/unlisted", json!({"threadId":"a"}))));
        // The end of its turn, which the core tells after it has taken it from the list.
        assert!(!index.apply(&notification("thread/summary/updated", json!({"thread": summary("a", 2, json!({}))}))));
        assert!(index.listed().is_empty() && index.get("a").is_none());
        assert!(index.apply(&notification("thread/started", json!({"thread": summary("a", 3, json!({}))}))));
        assert!(index.apply(&notification("thread/summary/updated", json!({"thread": summary("a", 4, json!({"title":"Renamed"}))}))));
        assert_eq!(index.listed()[0].title, "Renamed");
    }

    #[test]
    fn marks_come_from_the_summary_the_lane_and_the_requests() {
        let waiting = summary("t", 1, json!({"status": {"type":"active","activeFlags":["waitingOnApproval"]}}));
        assert_eq!(marks(&waiting, None, &[]), Marks { approval: true, question: false, working: true });
        let idle = summary("t", 1, json!({}));
        assert_eq!(marks(&idle, None, &[]), Marks::default());
        let lane = Lane { thread_id: "t".into(), title: "t".into(), status: None, working: false, awaiting_approval: false, awaiting_question: true };
        assert_eq!(marks(&waiting, Some(&lane), &[]), Marks { approval: false, question: true, working: false });
        assert!(marks(&idle, Some(&lane), &[]).waiting());
    }
}
