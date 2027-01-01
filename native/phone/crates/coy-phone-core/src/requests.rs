//! What the core waits for the person to decide, and the person's answers.

use std::fmt;
use std::sync::Arc;

pub use coy_presentation::asking::ShellPromptKind;
use coy_presentation::asking::{self, CommandReply, ShellPrompt, ShellPromptAction, ShellPromptCertainty};
use coy_presentation::{Approval, ApprovalKind, FromPage, Question};
use mixdog_app_protocol::v2::approval::ToolApprovalKind;
use mixdog_app_server_client::{RequestId, ServerRequest};
use mixdog_protocol::{ApprovalRemember, QuestionAnswer, ToolApprovalDecision};

use crate::PhoneError;

/// A card: a call that needs leave, or questions of an agent or a command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    /// The core's request id, or `command:` followed by the id of one question of a running command.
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
    /// A running command asks something, and the person's answer is typed for it.
    Command(CommandQuestion),
    /// Something that is allowed at the core alone (a secret to type, its screen to take over): the phone can refuse it.
    AtTheCore {
        what: CoreOnly,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandQuestion {
    pub command: String,
    /// What the agent says that it does.
    pub said: Option<String>,
    /// `false`: it may only work on in silence.
    pub sure: bool,
    /// The program's own words.
    pub question: String,
    /// The last lines that it wrote before it asked. Empty until they are read.
    pub before: Vec<String>,
    pub kind: ShellPromptKind,
    /// The two words that a yes and a no are typed as; none for a question that spells no two.
    pub yes_no: Option<(String, String)>,
    /// `false`: nothing can be typed for it. It can be ended, or run again where it can ask with `can_run_again`.
    pub takes_answer: bool,
    pub can_run_again: bool,
}

/// What the person decided.
#[derive(Clone, PartialEq)]
pub enum Answer {
    /// The call runs, this once.
    Allow,
    /// It runs, and its like is not asked about again, for as long as the request offers.
    AllowAlways,
    /// The rules of [`crate::Connection::rules_for`] go on the computer's list of allowed commands, and it runs.
    AllowBy {
        rules: Vec<String>,
    },
    /// It does not run; the agent is told, with the reason when there is one.
    Deny {
        reason: Option<String>,
    },
    /// One for each question in their order, `None` for one that was skipped. Without any answer it is [`Answer::Dismiss`].
    Answers(Vec<Option<QuestionAnswer>>),
    /// A message that answers the questions in the person's own words.
    Reply(String),
    /// The questions are closed without an answer. A command goes on waiting, but asks no more this way.
    Dismiss,
    /// One line for a command that asks. An empty one is Enter alone.
    Type(String),
    /// The same for a password, a code, or whatever else is not to be seen.
    TypeSecret(String),
    Stop,
    /// The command is ended and run again where it can ask.
    RunAgain,
}

impl fmt::Debug for Answer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Allow => "Allow",
            Self::AllowAlways => "AllowAlways",
            Self::AllowBy { .. } => "AllowBy(…)",
            Self::Deny { .. } => "Deny(…)",
            Self::Answers(_) => "Answers(…)",
            Self::Reply(_) => "Reply(…)",
            Self::Dismiss => "Dismiss",
            Self::Type(_) => "Type(…)",
            Self::TypeSecret(_) => "TypeSecret(…)",
            Self::Stop => "Stop",
            Self::RunAgain => "RunAgain",
        })
    }
}

pub(crate) const COMMAND: &str = "command:";

/// What an agent is about to do on a page stands as a call of one of these. No tool of the core has such a name.
pub const PAGE_SENDS: &str = "browser:send";
pub const PAGE_UPLOADS: &str = "browser:upload";
pub const PAGE_PAYS: &str = "browser:pay";
pub const PAGE_SCRIPT: &str = "browser:script";
pub const PAGE_ANSWERS: &str = "browser:answer";

/// Stand in the place of a reason where the request has none, as on the desktop's card. The app has them in its language.
const PAGE_ASKS: &str = "The page asks this, and the agent is about to agree.";
const PAGE_IS_SHARED: &str = "The agent is about to send this from the tab that you shared.";
const PAGE_IS_SHARED_PAYS: &str = "The agent is about to pay in the tab that you shared.";

/// In place of the agent's own reason as well: whoever allows it has to know first.
const PAGE_UNREAD: &str = "This card cannot show what is sent.";

/// Whose tab it is counts for the answer: in one that the person has shared, the agent acts under their name.
fn of_the_page(page: &FromPage) -> Option<&'static str> {
    match page {
        FromPage { unread: true, .. } => Some(PAGE_UNREAD),
        FromPage { script: Some(_), .. } => None,
        FromPage { question: Some(_), .. } => Some(PAGE_ASKS),
        FromPage { shared: true, payment: true, .. } => Some(PAGE_IS_SHARED_PAYS),
        FromPage { shared: true, .. } => Some(PAGE_IS_SHARED),
        _ => None,
    }
}

struct Command {
    prompt: Arc<ShellPrompt>,
    before: Vec<String>,
}

impl Command {
    fn request(&self) -> Request {
        let prompt = &self.prompt;
        let spelled = asking::yes_and_no(&prompt.question).filter(|_| prompt.kind == ShellPromptKind::YesNo);
        let yes_no = spelled.map(|(yes, no)| (yes.into(), no.into()));
        Request {
            id: format!("{COMMAND}{}", prompt.prompt_id),
            session: prompt.thread_id.to_string(),
            kind: RequestKind::Command(CommandQuestion {
                command: prompt.command.clone(),
                said: prompt.description.as_deref().map(str::trim).filter(|said| !said.is_empty()).map(Into::into),
                sure: prompt.certainty == ShellPromptCertainty::Asked,
                question: prompt.question.clone(),
                before: self.before.clone(),
                kind: prompt.kind,
                yes_no,
                takes_answer: prompt.interactive,
                can_run_again: prompt.can_run_interactively,
            }),
            reason: None,
            folder: Some(prompt.cwd.clone()),
            asked_at: prompt.asked_at,
            expires_at: None,
        }
    }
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
                let target = approval.target.clone().or_else(|| change.as_ref().map(|change| change.path.clone()));
                RequestKind::Tool { tool: tool.clone(), target, lasting: approval.lasting(), change, phone: approval.phone.clone() }
            }
            ApprovalKind::Question(questions) => RequestKind::Questions(questions.clone()),
            ApprovalKind::Permissions { scopes } => RequestKind::AtTheCore { what: CoreOnly::Other { word: scopes.join(", ") } },
            ApprovalKind::Browser { .. } => {
                let page = approval.from_page.clone().unwrap_or_default();
                let tool = if page.script.is_some() {
                    PAGE_SCRIPT
                } else if page.question.is_some() {
                    PAGE_ANSWERS
                } else if page.payment {
                    PAGE_PAYS
                } else if page.uploads {
                    PAGE_UPLOADS
                } else {
                    PAGE_SENDS
                };
                // Where it goes stands first, and then every field, or where there are none the script, the page's question or the button.
                let sends = page.sent_lines();
                let button = page.script.or(page.question).or(page.button).filter(|_| sends.is_empty());
                let target = page.address.or(page.title).into_iter().chain(sends).chain(button).collect::<Vec<_>>().join("\n");
                RequestKind::Tool {
                    tool: tool.into(),
                    target: Some(target).filter(|target| !target.is_empty()),
                    lasting: approval.lasting(),
                    change: None,
                    phone: None,
                }
            }
            ApprovalKind::Computer => RequestKind::AtTheCore { what: CoreOnly::Takeover },
        };
        let unread = approval.from_page.as_ref().is_some_and(|page| page.unread);
        Self {
            id: approval.id.to_string(),
            session: approval.thread_id().to_owned(),
            kind,
            reason: approval
                .reason
                .clone()
                .filter(|reason| !reason.trim().is_empty() && !unread)
                .or_else(|| approval.from_page.as_ref().and_then(of_the_page).map(Into::into)),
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
            (Self::Allow | Self::AllowBy { .. }, RequestKind::Tool { .. }) => decision(true),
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
    /// The app feed replaces these together, independently of the redelivery of approvals.
    commands: Vec<Command>,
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

    pub fn asks_in(&self, session: &str) -> bool {
        self.commands.iter().any(|command| asking::is_asked_in(&command.prompt, session))
    }

    /// Keep the lines already read, even over a reconnect. Only a new question needs a read.
    pub fn commands(&mut self, prompts: Vec<Arc<ShellPrompt>>) -> Vec<Arc<ShellPrompt>> {
        let mut new = Vec::new();
        let mut previous = std::mem::take(&mut self.commands);
        for prompt in prompts {
            let before = if let Some(at) = previous.iter().position(|old| old.prompt.prompt_id == prompt.prompt_id) {
                previous.swap_remove(at).before
            } else {
                new.push(prompt.clone());
                Vec::new()
            };
            self.commands.push(Command { prompt, before });
        }
        new
    }

    pub fn lines(&mut self, id: &str, before: Vec<String>) {
        if let Some(command) = self.commands.iter_mut().find(|command| command.prompt.prompt_id == id) {
            command.before = before;
        }
    }

    pub fn reply(&self, id: &str, answer: Answer) -> Result<CommandReply, PhoneError> {
        let prompt = self.commands.iter().map(|command| &command.prompt).find(|prompt| prompt.prompt_id == id).ok_or(PhoneError::NotAsked)?;
        // One terminal line, with the same limit as the core's shell jobs.
        let takes = |line: &str| prompt.interactive && !line.chars().any(char::is_control) && line.encode_utf16().count() <= 4_096;
        Ok(match answer {
            Answer::Type(line) if !asking::is_secret(prompt.kind) && takes(&line) => CommandReply::Answer(line),
            Answer::TypeSecret(line) if takes(&line) => CommandReply::Secret(line),
            Answer::Stop => CommandReply::Act(ShellPromptAction::Stop),
            Answer::RunAgain if prompt.can_run_interactively => CommandReply::Act(ShellPromptAction::RunInteractively),
            Answer::Dismiss => CommandReply::Act(ShellPromptAction::Dismiss),
            _ => return Err(PhoneError::WrongAnswer),
        })
    }

    pub fn requests(&self) -> Vec<Request> {
        let mut requests = self.shown.requests.clone();
        requests.extend(self.commands.iter().map(Command::request));
        requests.sort_by_key(|request| request.asked_at);
        requests
    }
}
