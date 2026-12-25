//! What the core waits for the person to decide, and the person's answers.

use coy_presentation::{Approval, ApprovalKind, Question};
use mixdog_app_protocol::v2::approval::ToolApprovalKind;
use mixdog_app_server_client::{RequestId, ServerRequest};
use mixdog_protocol::{ApprovalRemember, QuestionAnswer, ToolApprovalDecision};

use crate::PhoneError;

/// A card: a call that needs leave, or questions of an agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    /// The core's own number for it, which stays the same across its restarts and across connections.
    pub id: String,
    /// The session that shows it; a sub-agent's request shows in the session it works for.
    pub session: String,
    pub kind: RequestKind,
    /// Why it is asked, in the words of the agent or of the rule that asks.
    pub reason: Option<String>,
    /// The folder a call runs in.
    pub folder: Option<String>,
    /// When it was asked, and when it lapses (epoch ms).
    pub asked_at: i64,
    pub expires_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CoreOnly {
    /// A secret must be typed at the computer.
    Secret,
    /// The person must take over at the computer.
    Takeover,
    /// A different request, in the core's own words.
    Other { word: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RequestKind {
    /// A tool is to be called. `target` is what it would do: the command, the file. `lasting`: how long [`Answer::AllowAlways`] holds.
    Tool {
        tool: String,
        target: Option<String>,
        lasting: Option<ApprovalRemember>,
        /// Only for a call that supplies the edit itself.
        change: Option<crate::Change>,
        /// The name of the phone that the files of `target` are for.
        phone: Option<String>,
    },
    Questions(Vec<Question>),
    /// Something that is allowed at the core alone (a secret to type, its screen to take over): the phone can refuse it.
    AtTheCore {
        what: CoreOnly,
    },
}

/// What the person decided.
#[derive(Debug, Clone, PartialEq)]
pub enum Answer {
    /// The call runs, this once.
    Allow,
    /// It runs, and its like is not asked about again, for as long as the request offers.
    AllowAlways,
    /// It does not run; the agent is told, with the reason when there is one.
    Deny { reason: Option<String> },
    /// One for each question in their order, `None` for one that was skipped. Without any answer it is [`Answer::Dismiss`].
    Answers(Vec<Option<QuestionAnswer>>),
    /// A message that answers the questions in the person's own words.
    Reply(String),
    /// The questions are closed without an answer, and the agent goes on by its own judgment.
    Dismiss,
}

/// The files that a call names, one in each line. What a hook asks about has no target of its own but for a command, and the person could
/// not see which file is to be read or sent.
fn paths(args: &serde_json::Value) -> Option<String> {
    let one = ["path", "file_path"].into_iter().find_map(|key| args[key].as_str());
    let several = args["paths"].as_array().into_iter().flatten().filter_map(serde_json::Value::as_str);
    let paths = one.into_iter().chain(several).filter(|path| !path.is_empty()).collect::<Vec<_>>();
    (!paths.is_empty()).then(|| paths.join("\n"))
}

impl Request {
    pub(crate) fn of(approval: &Approval, request: &ServerRequest) -> Self {
        // The client classifies both handoffs as humanGate. Only the original card distinguishes them.
        let body = match request {
            ServerRequest::ToolRequestApproval { params, .. } => &params.request,
            _ => &serde_json::Value::Null,
        };
        let kind = match &approval.kind {
            ApprovalKind::Tool { kind: ToolApprovalKind::HumanGate, tool } => RequestKind::AtTheCore {
                what: match body["kind"].as_str().unwrap_or(tool) {
                    "secret" => CoreOnly::Secret,
                    "takeover" => CoreOnly::Takeover,
                    word => CoreOnly::Other { word: word.into() },
                },
            },
            ApprovalKind::Tool { tool, .. } => {
                let change = crate::Change::read(tool, body);
                let target = approval.target.clone().or_else(|| change.as_ref().map(|change| change.path.clone())).or_else(|| paths(&body["args"]));
                RequestKind::Tool { tool: tool.clone(), target, lasting: approval.lasting(), change, phone: approval.phone.clone() }
            }
            ApprovalKind::Question(questions) => RequestKind::Questions(questions.clone()),
            ApprovalKind::Permissions { scopes } => RequestKind::AtTheCore { what: CoreOnly::Other { word: scopes.join(", ") } },
            ApprovalKind::Browser { action } => RequestKind::AtTheCore { what: CoreOnly::Other { word: action.clone() } },
            ApprovalKind::Computer => RequestKind::AtTheCore { what: CoreOnly::Takeover },
        };
        Self {
            id: approval.id.to_string(),
            session: approval.thread_id().to_owned(),
            kind,
            reason: approval.reason.clone().filter(|reason| !reason.trim().is_empty()),
            folder: approval.folder.clone(),
            asked_at: approval.envelope.requested_at,
            expires_at: approval.envelope.expires_at,
        }
    }
}

impl Answer {
    /// The answer as the core takes it; `WrongAnswer` when it is none to this request.
    pub(crate) fn decide(&self, asked: &RequestKind) -> Result<ToolApprovalDecision, PhoneError> {
        let decision = |approved| ToolApprovalDecision {
            approved,
            reason: None,
            answers: None,
            reply: None,
            response: None,
            edited_args: None,
            remember: None,
            scope: None,
        };
        Ok(match (self, asked) {
            (Self::Allow, RequestKind::Tool { .. }) => decision(true),
            (Self::AllowAlways, RequestKind::Tool { lasting: Some(lasting), .. }) => ToolApprovalDecision { remember: Some(*lasting), ..decision(true) },
            (Self::Deny { reason }, RequestKind::Tool { .. } | RequestKind::AtTheCore { .. }) => {
                ToolApprovalDecision { reason: reason.clone(), ..decision(false) }
            }
            (Self::Answers(answers), RequestKind::Questions(questions)) if answers.len() == questions.len() && answers.iter().any(Option::is_some) => {
                ToolApprovalDecision { answers: Some(answers.clone()), ..decision(true) }
            }
            (Self::Reply(text), RequestKind::Questions(_)) if !text.trim().is_empty() => ToolApprovalDecision { reply: Some(text.clone()), ..decision(true) },
            (Self::Dismiss, RequestKind::Questions(_)) => ToolApprovalDecision { reason: Some("dismissed by user".to_owned()), ..decision(false) },
            _ => return Err(PhoneError::WrongAnswer),
        })
    }
}

/// The requests as the connection tells them. While it is being made again nothing is taken away: the core asks again on the new one,
/// and only once it has done so what is missing there is gone.
#[derive(Default)]
pub(crate) struct Asked {
    shown: Cards,
    /// What a new connection has brought so far, until all of it is there.
    coming: Option<Cards>,
}

/// Keep the display request beside the summary used for list marks, not the unbounded original arguments.
#[derive(Default, PartialEq)]
struct Cards {
    approvals: Vec<Approval>,
    requests: Vec<Request>,
}
impl Cards {
    fn remove(&mut self, id: &RequestId) -> bool {
        let Some(at) = self.approvals.iter().position(|item| item.id == *id) else { return false };
        self.approvals.remove(at);
        self.requests.remove(at);
        true
    }
}

impl Asked {
    /// A connection was lost, or is the first: what it brings is collected.
    pub fn anew(&mut self) {
        self.coming = Some(Cards::default());
    }

    /// Everything that was asked before is here; true when that changes what is shown.
    pub fn settle(&mut self) -> bool {
        let Some(coming) = self.coming.take() else { return false };
        std::mem::replace(&mut self.shown, coming) != self.shown
    }

    /// True when it is shown at once.
    pub fn ask(&mut self, request: &ServerRequest) -> bool {
        let Some(approval) = Approval::from_request(request) else { return false };
        let list = self.coming.as_mut().unwrap_or(&mut self.shown);
        list.remove(&approval.id);
        let at = list.approvals.partition_point(|card| card.envelope.order <= approval.envelope.order);
        list.requests.insert(at, Request::of(&approval, request));
        list.approvals.insert(at, approval);
        self.coming.is_none()
    }

    /// True when it was shown: also while others are still coming, since this one is decided.
    pub fn resolve(&mut self, id: &RequestId) -> bool {
        if let Some(coming) = &mut self.coming {
            coming.remove(id);
        }
        self.shown.remove(id)
    }

    pub fn list(&self) -> &[Approval] {
        &self.shown.approvals
    }

    pub fn requests(&self) -> Vec<Request> {
        self.shown.requests.clone()
    }
}
