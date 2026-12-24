//! A command that the agent has left running in the background, as a terminal to look at. The core keeps what it prints and gives it from a
//! place on, waiting a moment for more; nothing can be typed into it, and it can be stopped.

use std::sync::Arc;
use std::time::Duration;

use coy_terminal::{Fair, Screen, Size};
use gpui_kit::{App, SharedString, Task};
use mixdog_app_server_client::{CallOptions, ClientError, ClientEvent, ConnectionStatus, ProtocolClient, engine::Client};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::mpsc;

use super::super::fs::{Answer, Trouble};
use super::session::{End, Flow, News, Told, parse_in};
use crate::connection::Core;

/// How long the core waits for more before it says that there is none.
const WAIT_MS: u64 = 2_000;

/// Which command it is: the session that started it, and the core's name for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Job {
    pub thread: SharedString,
    pub task: SharedString,
    /// What was run; empty when only its name is known.
    pub command: SharedString,
}

impl Job {
    /// The id of its document.
    pub fn id(&self) -> SharedString {
        format!("job:{}:{}", self.thread, self.task).into()
    }

    pub fn read(id: &str) -> Option<Job> {
        let (thread, task) = id.strip_prefix("job:")?.split_once(':')?;
        Some(Job { thread: thread.to_owned().into(), task: task.to_owned().into(), command: SharedString::default() })
    }
}

/// A command in the core's lists.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Listed {
    task_id: String,
    command: String,
    finished_at: i64,
    status: String,
    exit_code: Option<i32>,
}

/// One that has ended, and whose output the core still has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ended {
    pub job: Job,
    pub end: End,
    /// When the output goes, in milliseconds.
    pub until: i64,
}

/// The commands that a session has left running, and those that ended a while ago, the latest first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Jobs {
    pub running: Vec<Job>,
    pub ended: Vec<Ended>,
}

pub fn list(core: &Core, thread: &str) -> impl Future<Output = Answer<Jobs>> + Send + 'static + use<> {
    let (client, thread) = (core.client.clone(), thread.to_owned());
    let asking = core.spawn(async move {
        let answer = client.call_raw("thread/listShellJobs", json!({ "threadId": thread }), CallOptions::default()).await;
        answer.map(|answer| listed(&thread, &answer, chrono::Utc::now().timestamp_millis())).map_err(|error| Trouble::of(&error))
    });
    async move { asking.await.unwrap_or(Err(Trouble::Unreachable)) }
}

fn listed(thread: &str, answer: &Value, now: i64) -> Jobs {
    let read = |list: &str| serde_json::from_value::<Vec<Listed>>(answer[list].clone()).unwrap_or_default();
    let job = |listed: &Listed| Job { thread: thread.to_owned().into(), task: listed.task_id.clone().into(), command: one_line(&listed.command).into() };
    let kept = answer["outputRetentionMs"].as_i64().unwrap_or_default();
    let ended = |listed: &Listed| Ended { job: job(listed), end: end(&listed.status, listed.exit_code), until: listed.finished_at + kept };
    Jobs { running: read("jobs").iter().map(job).collect(), ended: read("finished").iter().map(ended).filter(|ended| ended.until > now).collect() }
}

/// A command as a title: its lines behind one another.
pub fn one_line(command: &str) -> String {
    command.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Stops a command. The answer is what the core says against it.
pub fn stop(core: &Core, job: &Job) -> impl Future<Output = Answer<()>> + Send + 'static + use<> {
    let (client, params) = (core.client.clone(), json!({ "threadId": job.thread, "taskId": job.task }));
    let asking = core.spawn(async move {
        client.call_raw("thread/backgroundTerminals/terminate", params, CallOptions::default()).await.map(drop).map_err(|error| Trouble::of(&error))
    });
    async move { asking.await.unwrap_or(Err(Trouble::Unreachable)) }
}

/// A command that is followed, until it is dropped.
pub struct Following {
    _goes_on: mpsc::UnboundedSender<()>,
    _parse: Task<()>,
}

impl Following {
    pub fn begin(core: &Core, job: &Job, screen: Arc<Fair<Screen>>, cx: &App) -> (Following, mpsc::UnboundedReceiver<News>) {
        let (_goes_on, goes) = mpsc::unbounded_channel();
        let (tell, told) = mpsc::unbounded_channel();
        // It answers no question of the program: nobody reads what goes there.
        let (answers, _) = mpsc::unbounded_channel();
        let flow = Arc::new(Flow::default());
        let size = screen.lock().size();
        drop(core.spawn(follow(core.client.clone(), job.clone(), size, tell, flow.clone(), goes)));
        let (_parse, news) = parse_in(screen, told, flow, answers, cx);
        (Following { _goes_on, _parse }, news)
    }
}

/// What the core says of a command's output.
#[derive(Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Piece {
    found: bool,
    running: bool,
    status: String,
    exit_code: Option<i32>,
    text: String,
    next_offset: u64,
    /// It is not what follows the last piece, but all that the core still has.
    truncated: bool,
}

/// How a piece goes to the grid. A program that writes to no terminal ends its lines without going back to their start, which a terminal
/// has to be told.
fn told(piece: &Piece, offset: u64, size: Size) -> Option<Told> {
    let text = piece.text.replace('\n', "\r\n");
    if offset == 0 || piece.truncated {
        return Some(Told::Anew { text, sizes: vec![(0, size)] });
    }
    (!text.is_empty()).then(|| Told::Output(text.into_bytes()))
}

fn end(status: &str, exit_code: Option<i32>) -> End {
    let signal = (status == "cancelled").then(|| STOPPED.to_owned());
    End { code: exit_code.filter(|_| signal.is_none()), signal }
}

/// Stands for the signal of a command that somebody stopped.
pub const STOPPED: &str = "stopped";

async fn follow(client: Arc<Client>, job: Job, size: Size, tell: mpsc::UnboundedSender<Told>, flow: Arc<Flow>, mut goes: mpsc::UnboundedReceiver<()>) {
    let mut events = client.events();
    let mut offset = 0;
    let mut began = false;
    loop {
        let params = json!({ "threadId": job.thread, "taskId": job.task, "offset": offset, "waitMs": if began { WAIT_MS } else { 0 } });
        let answer = tokio::select! {
            answer = client.call_raw("thread/backgroundTerminals/output", params, CallOptions::default()) => answer,
            _ = goes.recv() => return,
        };
        let piece: Piece = match answer {
            Ok(answer) => serde_json::from_value(answer).unwrap_or_default(),
            // That says nothing of the command: it is asked once more when the connection is back.
            Err(ClientError::ConnectionLost) => {
                let _ = tell.send(Told::News(News::Connected(false)));
                loop {
                    tokio::select! {
                        event = events.recv() => match event {
                            Ok(ClientEvent::Status(ConnectionStatus::Ready { .. })) => break,
                            Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
                            _ => {}
                        },
                        _ = goes.recv() => return,
                    }
                }
                let _ = tell.send(Told::News(News::Connected(true)));
                continue;
            }
            Err(error) => {
                let _ = tell.send(Told::News(News::Failed(Trouble::of(&error))));
                return;
            }
        };
        if !piece.found {
            let _ = tell.send(Told::News(News::Gone));
            return;
        }
        if !std::mem::replace(&mut began, true) {
            let _ = tell.send(Told::News(News::Begun));
        }
        let told = told(&piece, offset, size);
        let idle = told.is_none() && piece.next_offset == offset;
        if let Some(told) = told {
            let bytes = match &told {
                Told::Anew { text, .. } => text.len(),
                Told::Output(bytes) => bytes.len(),
                Told::News(_) => 0,
            };
            flow.came(bytes);
            if tell.send(told).is_err() {
                return;
            }
        }
        offset = piece.next_offset;
        if !piece.running {
            let _ = tell.send(Told::News(News::Ended(end(&piece.status, piece.exit_code))));
            return;
        }
        flow.room().await;
        // The core may answer at once though it has nothing.
        if idle {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

    use super::*;

    #[test]
    fn a_job_is_found_by_its_id() {
        let job = Job { thread: "sess_1".into(), task: "bg:7".into(), command: "cargo watch".into() };
        assert_eq!(job.id(), "job:sess_1:bg:7");
        assert_eq!(Job::read(&job.id()), Some(Job { command: SharedString::default(), ..job }));
        assert_eq!(Job::read("term_1"), None);
    }

    #[test]
    fn a_piece_that_does_not_follow_the_last_one_takes_the_place_of_all() {
        let size = Size { columns: 80, lines: 24 };
        let piece = |text: &str, truncated| Piece { found: true, running: true, text: text.into(), truncated, ..Piece::default() };
        let anew = |text: &str| Some(Told::Anew { text: text.to_owned(), sizes: vec![(0, size)] });
        assert_eq!(told(&piece("a\nb", false), 0, size), anew("a\r\nb"));
        assert_eq!(told(&piece("c", false), 3, size), Some(Told::Output(b"c".to_vec())));
        assert_eq!(told(&piece("z", true), 3, size), anew("z"));
        assert_eq!(told(&piece("", false), 3, size), None);
    }

    #[test]
    fn a_command_that_was_stopped_has_no_code() {
        assert_eq!(end("completed", Some(0)), End { code: Some(0), signal: None });
        assert_eq!(end("failed", Some(2)), End { code: Some(2), signal: None });
        assert_eq!(end("cancelled", Some(143)), End { code: None, signal: Some(STOPPED.into()) });
    }

    #[test]
    fn the_list_of_the_core_is_read() {
        let answer = json!({ "jobs": [{ "taskId": "t1", "command": "npm run\n  dev", "cwd": "/w", "startedAt": 1 }] });
        assert_eq!(
            listed("s", &answer, 0),
            Jobs { running: vec![Job { thread: "s".into(), task: "t1".into(), command: "npm run dev".into() }], ended: vec![] }
        );
        assert_eq!(listed("s", &json!({}), 0), Jobs::default());
        let ended =
            |task: &str, at: i64| json!({ "taskId": task, "command": "npm test", "startedAt": 1, "finishedAt": at, "status": "completed", "exitCode": 1 });
        let answer = json!({ "jobs": [], "outputRetentionMs": 1_000, "finished": [ended("t3", 5_000), ended("t2", 4_000)] });
        let known = listed("s", &answer, 5_000).ended;
        assert_eq!(known.iter().map(|ended| (&*ended.job.task, ended.until, ended.end.code)).collect::<Vec<_>>(), [("t3", 6_000, Some(1))]);
    }
}
