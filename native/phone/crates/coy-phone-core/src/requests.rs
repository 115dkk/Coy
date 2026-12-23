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
pub enum RequestKind {
    /// A tool is to be called. `target` is what it would do: the command, the file. `lasting`: how long [`Answer::AllowAlways`] holds.
    Tool {
        tool: String,
        target: Option<String>,
        lasting: Option<ApprovalRemember>,
    },
    Questions(Vec<Question>),
    /// Something that is allowed at the core alone (a secret to type, its screen to take over): the phone can refuse it.
    AtTheCore {
        what: String,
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

impl Request {
    pub(crate) fn of(approval: &Approval) -> Self {
        let kind = match &approval.kind {
            ApprovalKind::Tool { kind: ToolApprovalKind::HumanGate, tool } => RequestKind::AtTheCore { what: tool.clone() },
            ApprovalKind::Tool { tool, .. } => RequestKind::Tool { tool: tool.clone(), target: approval.target.clone(), lasting: approval.lasting() },
            ApprovalKind::Question(questions) => RequestKind::Questions(questions.clone()),
            ApprovalKind::Permissions { scopes } => RequestKind::AtTheCore { what: scopes.join(", ") },
            ApprovalKind::Browser { action } => RequestKind::AtTheCore { what: action.clone() },
            ApprovalKind::Computer => RequestKind::AtTheCore { what: "computer".to_owned() },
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
    shown: Vec<Approval>,
    /// What a new connection has brought so far, until all of it is there.
    coming: Option<Vec<Approval>>,
}

impl Asked {
    /// A connection was lost, or is the first: what it brings is collected.
    pub fn anew(&mut self) {
        self.coming = Some(Vec::new());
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
        list.retain(|known| known.id != approval.id);
        list.push(approval);
        list.sort_by_key(|approval| approval.envelope.order);
        self.coming.is_none()
    }

    /// True when it was shown: also while others are still coming, since this one is decided.
    pub fn resolve(&mut self, id: &RequestId) -> bool {
        if let Some(coming) = &mut self.coming {
            coming.retain(|approval| approval.id != *id);
        }
        let before = self.shown.len();
        self.shown.retain(|approval| approval.id != *id);
        self.shown.len() != before
    }

    pub fn list(&self) -> &[Approval] {
        &self.shown
    }
}
