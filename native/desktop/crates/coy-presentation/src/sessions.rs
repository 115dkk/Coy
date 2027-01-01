use std::collections::BTreeMap;

use indexmap::IndexMap;
use mixdog_app_protocol::v2::approval::{ApprovalEnvelope, ToolApprovalKind};
use mixdog_app_protocol::v2::cache::{CacheState, CacheStatus};
use mixdog_app_protocol::v2::thread::ThreadRoute;
use mixdog_app_server_client::{Json, ReplyAddress, RequestId, ServerRequest};
use mixdog_protocol::{ApprovalRemember, ThreadActiveFlag, ThreadStatus, ThreadSummary};
use serde::Deserialize;

use crate::ChangeSet;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lane {
    pub thread_id: String,
    pub title: String,
    pub status: Option<ThreadStatus>,
    pub working: bool,
    pub awaiting_approval: bool,
    pub awaiting_question: bool,
}

impl From<ThreadSummary> for Lane {
    fn from(s: ThreadSummary) -> Self {
        let mut lane = Self { thread_id: s.id.0, title: s.title, status: None, working: false, awaiting_approval: false, awaiting_question: false };
        if let Some(status) = s.status {
            lane.set_status(status);
        }
        lane.working = s.working.unwrap_or(lane.working) || s.lead_working == Some(true) || s.agent_working == Some(true);
        lane.awaiting_approval |= s.awaiting_approval == Some(true);
        lane.awaiting_question |= s.awaiting_question == Some(true);
        lane
    }
}

impl Lane {
    pub(crate) fn set_status(&mut self, status: ThreadStatus) {
        let flags = match &status {
            ThreadStatus::Active { active_flags } => active_flags.as_slice(),
            _ => &[],
        };
        self.working = matches!(status, ThreadStatus::Active { .. });
        self.awaiting_approval = flags.contains(&ThreadActiveFlag::WaitingOnApproval);
        self.awaiting_question = flags.contains(&ThreadActiveFlag::WaitingOnUserInput);
        self.status = Some(status);
    }
}

/// What the running turn of an open thread is doing (its snapshot's `state.runtime`, then `thread/runtime/updated`). It holds
/// what a status line says, not the counts that move with every streamed word.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Activity {
    /// The phase as the core names it: `requesting`, `model-thinking`, `thinking`, `responding`, `tool-use`, `compacting`,
    /// `reconnecting`, `local-model`.
    pub mode: String,
    /// When the turn began (epoch ms), moved on by the waits on the person that are over.
    pub since: i64,
    /// When the wait on the person that is open now began (epoch ms).
    pub paused_since: Option<i64>,
    /// The provider has sent nothing for a while.
    pub quiet: bool,
    /// Why the provider is asked again (`rate_limited`, `overloaded`, ...), from the second try on.
    pub retry: Option<String>,
    /// What holds up a local request: measurement, maintenance, another request, or a load.
    pub waits_for: Option<String>,
}

impl Activity {
    pub(crate) fn read(runtime: &Json) -> Option<Self> {
        // A compaction the person asked for is no turn: the core tells of it as a command.
        let spinner = match &runtime["commandStatus"] {
            command if runtime["busy"] != true && command["active"] == true => command,
            _ if runtime["busy"] == true => &runtime["spinner"],
            _ => return None,
        };
        let spinner = spinner.as_object()?;
        let number = |key: &str| spinner.get(key).and_then(Json::as_i64).filter(|n| *n > 0);
        let text = |key: &str| spinner.get(key).and_then(Json::as_str).filter(|s| !s.is_empty()).map(str::to_owned);
        Some(Self {
            mode: text("mode").unwrap_or_default(),
            waits_for: text("waitsFor").filter(|_| spinner.get("mode").and_then(Json::as_str) == Some("local-model")),
            since: number("startedAt")? + number("pausedMs").unwrap_or(0),
            paused_since: number("pausedSince"),
            quiet: spinner.get("quiet").is_some_and(|quiet| !quiet.is_null()),
            retry: text("reasonClass").filter(|_| number("attempt").is_some_and(|attempt| attempt > 1)),
        })
    }

    /// A summary takes the place of what was said: the person asked for it, the context was full, or nobody was there for a while.
    pub fn compacts(&self) -> bool {
        matches!(self.mode.as_str(), "compacting" | "auto-clear")
    }

    /// How long the turn has worked at `now_ms`; a wait on the person does not count.
    pub fn worked_ms(&self, now_ms: i64) -> u64 {
        u64::try_from(self.paused_since.unwrap_or(now_ms) - self.since).unwrap_or(0)
    }
}

/// Of a hundred.
const NEARLY_FULL: i64 = 80;

/// How full the context of an open thread is (its snapshot's `state.context`, then `thread/context/updated`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContextUse {
    /// Tokens, as the provider last counted them, else as the core estimates them.
    pub used: i64,
    pub estimated: bool,
    /// So many can be used.
    pub window: i64,
    /// The size that `window` is, or a part of: some models keep a rest to themselves.
    pub size: i64,
}

impl ContextUse {
    /// `None` before the first reply, and where the model's window is not known.
    pub(crate) fn read(context: &Json) -> Option<Self> {
        let first = |values: [&Json; 2]| values.into_iter().find_map(|value| value.as_i64().filter(|n| *n > 0));
        let stats = &context["stats"];
        let measured = stats["currentContextTokens"].as_i64().filter(|n| *n > 0);
        // A clear can leave an explicit zero, unlike the missing counts in older stats.
        let estimate = context["contextEstimate"]["tokens"].as_i64().filter(|n| *n >= 0);
        let used = measured.or(estimate).or_else(|| stats["currentEstimatedContextTokens"].as_i64().filter(|n| *n > 0))?;
        let window = first([&context["displayContextWindow"], &context["contextWindow"]])?;
        Some(Self { used, estimated: measured.is_none(), window, size: first([&context["rawContextWindow"], &Json::Null]).unwrap_or(window) })
    }

    /// Whether what is used has no room in a context of `size`. Then the core puts a summary in the place of the conversation before the
    /// next answer, unless the person has switched Auto-compact off.
    pub fn exceeds(&self, size: i64) -> bool {
        i128::from(self.used) * i128::from(self.size) >= i128::from(size) * i128::from(self.window)
    }

    /// Of a hundred, rounded; anything used is at least one.
    pub fn percent(&self) -> i64 {
        ((self.used * 100 + self.window / 2) / self.window).max(i64::from(self.used > 0))
    }

    /// From here on the figure warns.
    pub fn is_nearly_full(&self) -> bool {
        self.percent() >= NEARLY_FULL
    }
}

/// The size that was chosen for the thread's context, or the default of its model (`route` as for [`Route`]).
pub(crate) fn read_chosen_window(route: &Json) -> Option<i64> {
    route["selectedContextWindow"].as_i64().filter(|tokens| *tokens > 0)
}

/// Until when the provider holds the thread's prompt cache (`context` as for [`ContextUse`]). `None` where nothing was sent, and for
/// what a newer core may say of it that this one does not know.
pub(crate) fn read_cache(context: &Json) -> Option<CacheStatus> {
    CacheStatus::deserialize(context.get("cache")?).ok().filter(|cache| cache.state != CacheState::None)
}

/// A prompt sent while a turn runs, waiting for its own (the snapshot's `state.queued`, then `thread/queue/changed`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Queued {
    /// The name its sender gave it, else the queue's own. The core knows it by either, and gives it back under this one.
    pub id: String,
    pub text: String,
}

impl Queued {
    pub(crate) fn read(list: &Json) -> Vec<Self> {
        let text = |entry: &Json, key: &str| entry[key].as_str().filter(|text| !text.is_empty()).map(str::to_owned);
        let read =
            |entry: &Json| Some(Self { id: text(entry, "clientSubmissionId").or_else(|| text(entry, "id"))?, text: text(entry, "text").unwrap_or_default() });
        list.as_array().into_iter().flatten().filter_map(read).collect()
    }
}

/// A prompt that the core gives back to whoever sent it: another device stopped its turn before anything came of it, or it
/// waited in the queue and cannot go to the model (the snapshot's `state.promptRestore`, then `thread/promptRestore`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct HandedBack {
    /// The hand-back's own name: a snapshot repeats the thread's last one under it.
    pub id: String,
    /// The names its senders gave the prompts, or the queue's own.
    pub ids: Vec<String>,
    /// The words of all of them, without what was attached.
    #[serde(default)]
    pub text: String,
    /// The device it is for, by the title its client gave itself.
    pub device: String,
}

/// The route an open thread runs on (its snapshot's `state.route`, then `thread/route/updated`): the selected provider
/// and model, and the effort the route has, if any.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Route {
    pub provider: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    /// What was chosen for the model beside its effort (`modelParameters`).
    pub parameters: BTreeMap<String, String>,
}

impl Route {
    pub(crate) fn read(value: &Json) -> Option<Self> {
        let route = ThreadRoute::deserialize(value).ok()?;
        let route = Self {
            provider: route.provider.or(route.session_provider).filter(|s| !s.is_empty()),
            model: route.model.or(route.session_model).filter(|s| !s.is_empty()),
            effort: route.effort.filter(|s| !s.is_empty()),
            parameters: route.model_parameters.unwrap_or_default(),
        };
        (route != Self::default()).then_some(route)
    }
}

/// A question of `ask_user`, in the words of the tool's own arguments.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Question {
    pub question: String,
    pub header: Option<String>,
    #[serde(default)]
    pub options: Vec<Choice>,
    /// Several options may be picked.
    #[serde(default)]
    pub multi_select: bool,
    /// The option the agent would take, by its place.
    pub recommended: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Choice {
    pub label: String,
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApprovalKind {
    Tool { kind: ToolApprovalKind, tool: String },
    Question(Vec<Question>),
    Permissions { scopes: Vec<String> },
    Browser { action: String },
    Computer,
}

/// The lasting choices in the order in which a card prefers them (`LASTING_ORDER`): it offers the first that the request has.
const LASTING_ORDER: [ApprovalRemember; 3] = [ApprovalRemember::Always, ApprovalRemember::Agent, ApprovalRemember::Session];

/// A step that the person does themselves, in a page or a window (`handoff_user`). What it is the agent says ([`Approval::reason`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HandOver {
    /// `browser` or `computer`.
    pub surface: String,
    /// The agent's tab that it is in, by the core's name for it.
    pub tab: Option<String>,
    /// A value is to be typed into the card itself. Coy has none that takes one, so it can only be skipped.
    pub secret: bool,
}

impl HandOver {
    fn read(body: &Json) -> Option<HandOver> {
        let kind = body["kind"].as_str().filter(|kind| ["takeover", "secret"].contains(kind))?;
        let about = &body[kind];
        let text = |key: &str| about[key].as_str().map(str::trim).filter(|text| !text.is_empty()).map(str::to_owned);
        Some(HandOver { surface: text("surface").unwrap_or_default(), tab: text("tab"), secret: kind == "secret" })
    }
}

/// What the core puts where nobody has said why it asks (`DEFAULT_ASK_REASON` in policy/gate.rs).
const NO_REASON: &str = "approval requested by hook";
/// The same for a rule in `hooks.json` that gives no reason; the name of the tool follows.
const NO_REASON_OF_A_RULE: &str = "approval requested by hook rule for ";

/// What an agent is about to send from a page.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FromPage {
    /// The page is in a tab of the person's, which they have shared.
    pub shared: bool,
    pub payment: bool,
    pub uploads: bool,
    /// The title of the page, and its address without what follows the path.
    pub title: Option<String>,
    pub address: Option<String>,
    /// The button that is pressed, as the page names it.
    pub button: Option<String>,
    /// A script of the agent's own, which runs in the page.
    pub script: Option<String>,
    /// What the page asks (`confirm`), and the agent is about to agree to.
    pub question: Option<String>,
    /// The fields of the form with what is in them or is about to be, and the files. A field may have no name.
    pub sends: Vec<(String, String)>,
    /// How many characters of a long text go out that the core has left out of it here.
    pub left_out: u64,
    /// A text may go out that the core could not read.
    pub unread: bool,
}

impl FromPage {
    /// What goes out, one field or file in each line.
    pub fn sent_lines(&self) -> Vec<String> {
        self.sends.iter().map(|(name, value)| if name.is_empty() { value.clone() } else { format!("{name}: {value}") }).collect()
    }

    fn read(action: &str, body: &Json) -> FromPage {
        let text = |key: &str| body[key].as_str().map(str::trim).filter(|text| !text.is_empty()).map(str::to_owned);
        let pair = |item: &Json, [name, value]: [&str; 2]| Some((item[name].as_str()?.to_owned(), item[value].as_str()?.to_owned()));
        let all = |key: &str, names: [&'static str; 2]| body[key].as_array().into_iter().flatten().filter_map(|item| pair(item, names)).collect::<Vec<_>>();
        let files = all("files", ["name", "path"]);
        // What the same call fills in first is not in the form yet.
        let mut sends = all("steps", ["label", "value"]);
        // The text of a message comes as a field without a name, and is none of those that the call fills in.
        let filled = |name: &str| !name.is_empty() && sends.iter().any(|(filled, _)| filled == name);
        let there = all("formFields", ["label", "value"]).into_iter().filter(|(name, _)| !filled(name));
        let there: Vec<_> = there.collect();
        sends.extend(there);
        // The target is that of the first step, which may be a field.
        let pressed = body["steps"].as_array().into_iter().flatten().rev().find(|step| step["value"].is_null()).and_then(|step| step["label"].as_str());
        let button =
            pressed.map(str::to_owned).filter(|name| !name.is_empty()).or_else(|| text("target").filter(|name| !sends.iter().any(|(field, _)| field == name)));
        let said = |by: &str| (action == by).then(|| text("target")).flatten();
        let (script, question) = (said("evaluate"), said("handle_dialog"));
        FromPage {
            shared: body["shared"] == true,
            payment: body["payment"] == true,
            uploads: !files.is_empty(),
            title: text("pageTitle"),
            address: text("url"),
            button: button.filter(|_| script.is_none() && question.is_none()),
            script,
            question,
            sends: sends.into_iter().chain(files).collect(),
            left_out: body["sendTextOmitted"].as_u64().unwrap_or_default(),
            unread: body["sendTextUnread"] == true,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Approval {
    pub id: RequestId,
    pub envelope: ApprovalEnvelope,
    pub kind: ApprovalKind,
    pub reason: Option<String>,
    pub target: Option<String>,
    /// The whole command of a call in Coy's own shell, where the person's lists of commands hold.
    pub command: Option<String>,
    /// The folder a call runs in, when the request names one.
    pub folder: Option<String>,
    /// The name of the phone that the files of `target` are for.
    pub phone: Option<String>,
    pub hand_over: Option<HandOver>,
    pub from_page: Option<FromPage>,
    /// The remember scopes the request offers beyond answering once.
    pub remember: Vec<ApprovalRemember>,
    pub can_answer: bool,
}

/// The files that a call names, one in each line. What a hook asks about has no target of its own, and the person could not see which file is to
/// be read or sent.
fn files(args: &Json) -> Option<String> {
    let one = ["path", "file_path"].into_iter().find_map(|key| args[key].as_str());
    let several = args["paths"].as_array().into_iter().flatten().filter_map(Json::as_str);
    let files: Vec<_> = one.into_iter().chain(several).filter(|path| !path.is_empty()).collect();
    (!files.is_empty()).then(|| files.join("\n"))
}

impl Approval {
    pub fn thread_id(&self) -> &str {
        self.envelope.surface_thread_id.as_ref().unwrap_or(&self.envelope.thread_id).as_str()
    }

    /// The command that rules can be proposed for. What the core has answered once each time gets none: an unattended run's, and what cannot
    /// be remembered.
    pub fn command_for_rules(&self) -> Option<&str> {
        self.command.as_deref().filter(|_| !self.remember.is_empty())
    }

    /// How long an answer can hold beyond this once, as the card offers it.
    pub fn lasting(&self) -> Option<ApprovalRemember> {
        // The core remembers a tool and not a command: "always" for one command would answer every later question about any other, in all
        // conversations. The rules for commands are the lasting answer there, and for this conversation all of them can be allowed.
        let every = |scope: &ApprovalRemember| self.command.is_none() || *scope == ApprovalRemember::Session;
        LASTING_ORDER.into_iter().filter(every).find(|scope| self.remember.contains(scope))
    }

    /// The card a server request shows, outside the model (a preview, a test): it has no reply address to answer to.
    pub fn from_request(request: &ServerRequest) -> Option<Self> {
        Self::parse(request, false)
    }

    fn parse(request: &ServerRequest, can_answer: bool) -> Option<Self> {
        let (envelope, kind, body) = match request {
            ServerRequest::ToolRequestApproval { params, .. } => {
                (&params.envelope, ApprovalKind::Tool { kind: params.kind, tool: params.tool.clone() }, &params.request)
            }
            ServerRequest::ToolRequestUserInput { params, .. } => {
                let questions = params
                    .questions
                    .iter()
                    .map(|q| {
                        Question::deserialize(q).unwrap_or_else(|_| Question {
                            question: q.as_str().map(str::to_owned).unwrap_or_else(|| q.to_string()),
                            header: None,
                            options: vec![],
                            multi_select: false,
                            recommended: None,
                        })
                    })
                    .collect();
                (&params.envelope, ApprovalKind::Question(questions), &Json::Null)
            }
            ServerRequest::PermissionsRequestApproval { params, .. } => {
                let scopes = params.scopes.iter().filter_map(|s| s.as_str().or_else(|| s["id"].as_str())).map(str::to_owned).collect();
                (&params.envelope, ApprovalKind::Permissions { scopes }, &params.request)
            }
            ServerRequest::BrowserRequestApproval { params, .. } => {
                (&params.envelope, ApprovalKind::Browser { action: params.action.clone() }, &params.request)
            }
            ServerRequest::ComputerRequestApproval { params, .. } => (&params.envelope, ApprovalKind::Computer, &params.request),
            _ => return None,
        };
        let text = |key: &str| body[key].as_str().map(str::to_owned);
        let arg = |key: &str| body["args"][key].as_str().map(str::to_owned);
        let remember = body["remember"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|scope| ApprovalRemember::deserialize(scope).ok())
            .filter(|scope| *scope != ApprovalRemember::Once)
            // A page's request has no list of them, and says whether an answer can hold for the conversation.
            .chain((body["remember"]["session"] == true).then_some(ApprovalRemember::Session))
            .collect();
        let hand_over = matches!(kind, ApprovalKind::Tool { kind: ToolApprovalKind::HumanGate, .. }).then(|| HandOver::read(body)).flatten();
        let from_page = if let ApprovalKind::Browser { action } = &kind { Some(FromPage::read(action, body)) } else { None };
        // Another agent's program runs its commands itself, and the person's lists do not reach them.
        let by_its_own_shell = !matches!(kind, ApprovalKind::Tool { kind: ToolApprovalKind::Shell, .. }) || body["agent"].is_object();
        let asked = || ["takeover", "secret"].into_iter().find_map(|kind| body[kind]["instructions"].as_str()).map(str::to_owned);
        Some(Self {
            id: request.id().clone(),
            envelope: envelope.clone(),
            kind,
            // Of a step for the person the core says no reason of its own. Where nobody gave one, it says so in words of its own.
            reason: asked().or_else(|| text("reason")).filter(|reason| reason != NO_REASON && !reason.starts_with(NO_REASON_OF_A_RULE)),
            target: text("target").or_else(|| arg("command")).or_else(|| files(&body["args"])),
            command: if by_its_own_shell { None } else { arg("command").filter(|command| !command.trim().is_empty()) },
            hand_over,
            from_page,
            folder: text("cwd").or_else(|| arg("cwd")).or_else(|| arg("workdir")).filter(|folder| !folder.is_empty()),
            phone: arg("phone").filter(|phone| !phone.is_empty()),
            remember,
            can_answer,
        })
    }
}

#[derive(Default)]
pub(crate) struct Pending(IndexMap<RequestId, (Approval, Option<ReplyAddress>)>);

impl Pending {
    pub fn list(&self) -> Vec<Approval> {
        let mut list: Vec<_> = self.0.values().map(|(approval, _)| approval.clone()).collect();
        list.sort_by_key(|a| a.envelope.order);
        list
    }

    pub fn address(&self, id: &RequestId) -> Option<ReplyAddress> {
        self.0.get(id)?.1.clone()
    }

    pub fn overlay(&self, mut lane: Lane) -> Lane {
        for (a, _) in self.0.values().filter(|(a, _)| a.thread_id() == lane.thread_id) {
            if matches!(a.kind, ApprovalKind::Question(_)) {
                lane.awaiting_question = true;
            } else {
                lane.awaiting_approval = true;
            }
        }
        lane
    }

    pub fn insert(&mut self, request: &ServerRequest, address: Option<ReplyAddress>) -> Option<ChangeSet> {
        let approval = Approval::parse(request, address.is_some())?;
        let mut change = ChangeSet::thread(approval.thread_id());
        change.approvals_changed = true;
        let entry = (approval, address);
        if self.0.get(request.id()) == Some(&entry) {
            return None;
        }
        self.0.insert(request.id().clone(), entry);
        Some(change)
    }

    pub fn remove(&mut self, id: &RequestId) -> Option<ChangeSet> {
        let (a, _) = self.0.shift_remove(id)?;
        let mut change = ChangeSet::thread(a.thread_id());
        change.approvals_changed = true;
        Some(change)
    }
}
