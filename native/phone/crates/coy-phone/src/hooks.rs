//! The shared page and card, without any of the words a screen puts around them.

use coy_phone_core::{self as core, presentation::hooks as shared};

use crate::{CoreConnection, Here, PhoneFailure, run};

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum HookTarget {
    Page { project: Option<String> },
    Card { place: Here },
}

impl From<HookTarget> for core::HookTarget {
    fn from(target: HookTarget) -> Self {
        match target {
            HookTarget::Page { project } => Self::Page(project),
            HookTarget::Card { place } => Self::Card(place.into()),
        }
    }
}

impl From<core::HookTarget> for HookTarget {
    fn from(target: core::HookTarget) -> Self {
        match target {
            core::HookTarget::Page(project) => Self::Page { project },
            core::HookTarget::Card(core::Place::Session(id)) => Self::Card { place: Here::Session { id } },
            core::HookTarget::Card(core::Place::Folder(path)) => Self::Card { place: Here::Folder { path } },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum HookFailure {
    OldComputer,
    Busy,
    Refused { reason: String },
    Away,
    Unknown,
    Failed,
}

impl From<core::HookFailure> for HookFailure {
    fn from(why: core::HookFailure) -> Self {
        match why {
            core::HookFailure::OldComputer => Self::OldComputer,
            core::HookFailure::Busy => Self::Busy,
            core::HookFailure::Refused(reason) => Self::Refused { reason },
            core::HookFailure::Away => Self::Away,
            core::HookFailure::Unknown => Self::Unknown,
            core::HookFailure::Failed => Self::Failed,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum HookView {
    Page { page: HookPage },
    Card { card: Option<HookCard> },
    Failed { why: HookFailure },
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct HookPage {
    pub all: HookSwitch,
    pub groups: Vec<HookGroup>,
    pub folder: Option<HookFolder>,
    pub problems: Vec<HookProblem>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct HookProblem {
    pub file: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct HookSwitch {
    pub on: bool,
    pub is_changing: bool,
    pub refused: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct HookCard {
    pub path: String,
    pub rows: Vec<HookRow>,
    pub is_changing: bool,
    pub refused: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct HookFolder {
    pub path: String,
    pub answer: FolderAnswer,
    pub is_changing: bool,
    pub refused: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct HookGroup {
    pub owner: HookOwner,
    pub rows: Vec<HookRow>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum HookOwner {
    Own,
    Env,
    Plugin { id: String, title: String },
    Project { path: String },
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct HookRow {
    pub name: String,
    pub moment: HookMoment,
    pub event: String,
    pub matcher: Option<String>,
    pub runs: HookRuns,
    pub switch: HookSwitch,
    pub quiet: Option<HookQuiet>,
    /// None for every agent, an empty list for nobody.
    pub agents: Option<Vec<String>>,
    pub by_model: bool,
    pub is_new: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum HookRuns {
    Program { line: String, name: String },
    Address { line: String },
    Tool { line: String },
    Question { line: String },
    Rule { action: HookRule },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum HookMoment {
    BeforeTool,
    AfterTool,
    ToolFailed,
    AfterTools,
    MessageSent,
    TurnEnds,
    TurnFails,
    AgentStarts,
    AgentEnds,
    ConversationOpens,
    ConversationCloses,
    BeforeCompaction,
    AfterCompaction,
    FolderChanges,
    /// The original name is in the row's `event`.
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum HookRule {
    Allow,
    Ask,
    Refuse,
    Change,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum HookQuiet {
    AllOff,
    Unanswered,
    Refused,
    PluginOff,
    OtherSystem,
    OffInFile,
    UnknownMoment,
    Nobody,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FolderAnswer {
    None,
    Yes,
    No,
}

impl From<shared::Moment> for HookMoment {
    fn from(moment: shared::Moment) -> Self {
        match moment {
            shared::Moment::BeforeTool => Self::BeforeTool,
            shared::Moment::AfterTool => Self::AfterTool,
            shared::Moment::ToolFailed => Self::ToolFailed,
            shared::Moment::AfterTools => Self::AfterTools,
            shared::Moment::MessageSent => Self::MessageSent,
            shared::Moment::TurnEnds => Self::TurnEnds,
            shared::Moment::TurnFails => Self::TurnFails,
            shared::Moment::AgentStarts => Self::AgentStarts,
            shared::Moment::AgentEnds => Self::AgentEnds,
            shared::Moment::ConversationOpens => Self::ConversationOpens,
            shared::Moment::ConversationCloses => Self::ConversationCloses,
            shared::Moment::BeforeCompaction => Self::BeforeCompaction,
            shared::Moment::AfterCompaction => Self::AfterCompaction,
            shared::Moment::FolderChanges => Self::FolderChanges,
            shared::Moment::Unknown(_) => Self::Unknown,
        }
    }
}

impl From<shared::Quiet> for HookQuiet {
    fn from(why: shared::Quiet) -> Self {
        match why {
            shared::Quiet::AllOff => Self::AllOff,
            shared::Quiet::Unanswered => Self::Unanswered,
            shared::Quiet::Refused => Self::Refused,
            shared::Quiet::PluginOff => Self::PluginOff,
            shared::Quiet::OtherSystem => Self::OtherSystem,
            shared::Quiet::OffInFile => Self::OffInFile,
            shared::Quiet::UnknownMoment => Self::UnknownMoment,
            shared::Quiet::Nobody => Self::Nobody,
        }
    }
}

impl From<shared::Runs> for HookRuns {
    fn from(runs: shared::Runs) -> Self {
        match runs {
            shared::Runs::Program(line) => Self::Program { name: shared::program_name(&line).into(), line },
            shared::Runs::Address(line) => Self::Address { line },
            shared::Runs::Tool(line) => Self::Tool { line },
            shared::Runs::Question(line) => Self::Question { line },
            shared::Runs::Rule(action) => Self::Rule {
                action: match action {
                    shared::RuleAction::Allow => HookRule::Allow,
                    shared::RuleAction::Ask => HookRule::Ask,
                    shared::RuleAction::Refuse => HookRule::Refuse,
                    shared::RuleAction::Change => HookRule::Change,
                },
            },
        }
    }
}

impl From<shared::Switch> for HookSwitch {
    fn from(switch: shared::Switch) -> Self {
        Self { on: switch.on, is_changing: switch.is_changing, refused: switch.refused }
    }
}

impl From<shared::Row> for HookRow {
    fn from(row: shared::Row) -> Self {
        Self {
            name: row.name,
            moment: row.moment.into(),
            event: row.event,
            matcher: row.matcher,
            runs: row.runs.into(),
            switch: row.switch.into(),
            quiet: row.quiet.map(Into::into),
            agents: match row.who {
                shared::Who::Everybody => None,
                shared::Who::These(ids) => Some(ids),
            },
            by_model: row.by_model,
            is_new: row.is_new,
        }
    }
}

impl From<shared::Group> for HookGroup {
    fn from(group: shared::Group) -> Self {
        let owner = match group.owner {
            shared::Owner::Own => HookOwner::Own,
            shared::Owner::Env => HookOwner::Env,
            shared::Owner::Plugin { id, title } => HookOwner::Plugin { id, title },
            shared::Owner::Project { path } => HookOwner::Project { path },
        };
        Self { owner, rows: group.rows.into_iter().map(Into::into).collect() }
    }
}

impl From<core::HookView> for HookView {
    fn from(view: core::HookView) -> Self {
        match view {
            core::HookView::Failed(why) => Self::Failed { why: why.into() },
            core::HookView::Card(card) => Self::Card {
                card: card.map(|card| HookCard {
                    path: card.path,
                    rows: card.rows.into_iter().map(Into::into).collect(),
                    is_changing: card.is_changing,
                    refused: card.refused,
                }),
            },
            core::HookView::Page(page) => Self::Page {
                page: HookPage {
                    all: page.all.into(),
                    groups: page.groups.into_iter().map(Into::into).collect(),
                    folder: page.folder.map(|folder| HookFolder {
                        path: folder.path,
                        answer: match folder.answer {
                            shared::FolderAnswer::None => FolderAnswer::None,
                            shared::FolderAnswer::Yes => FolderAnswer::Yes,
                            shared::FolderAnswer::No => FolderAnswer::No,
                        },
                        is_changing: folder.is_changing,
                        refused: folder.refused,
                    }),
                    problems: page.problems.into_iter().map(|problem| HookProblem { file: problem.file, text: problem.text }).collect(),
                },
            },
        }
    }
}

impl CoreConnection {
    async fn change_hooks(&self, change: shared::Change) -> Result<Option<HookFailure>, PhoneFailure> {
        let connection = self.connection.clone();
        run(async move { Ok(connection.change_hooks(change).await.err().map(Into::into)) }).await
    }
}

#[uniffi::export]
impl CoreConnection {
    pub fn watch_hooks(&self, target: HookTarget) {
        self.connection.watch_hooks(target.into());
    }

    pub fn unwatch_hooks(&self, target: HookTarget) {
        self.connection.unwatch_hooks(&target.into());
    }

    pub async fn set_hook(&self, name: String, on: bool) -> Result<Option<HookFailure>, PhoneFailure> {
        self.change_hooks(shared::Change::Switch { name, on }).await
    }

    pub async fn set_all_hooks(&self, on: bool) -> Result<Option<HookFailure>, PhoneFailure> {
        self.change_hooks(shared::Change::All { on }).await
    }

    pub async fn answer_hook_folder(&self, path: String, answer: FolderAnswer) -> Result<Option<HookFailure>, PhoneFailure> {
        let answer = match answer {
            FolderAnswer::None => shared::FolderAnswer::None,
            FolderAnswer::Yes => shared::FolderAnswer::Yes,
            FolderAnswer::No => shared::FolderAnswer::No,
        };
        self.change_hooks(shared::Change::Answer { path, answer }).await
    }

    pub async fn mark_hooks_seen(&self, path: String) -> Result<Option<HookFailure>, PhoneFailure> {
        self.change_hooks(shared::Change::Seen { path }).await
    }
}
