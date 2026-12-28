//! The real `SkillPort` of the `Skill` tool: the skill catalog and its gate, plus the two
//! things only the session knows — re-arming the skill's deferred tools for the thread and
//! reading the thread's live transcript.

use std::sync::Arc;

use async_trait::async_trait;
use mixdog_core_api::domain::common::AbsPath;
use mixdog_protocol::ThreadId;
use mixdog_protocol::TurnId;
use mixdog_tools::orch::skill::ArmNotice;
use mixdog_tools::orch::skill::LoadedSkill;
use mixdog_tools::orch::skill::SkillLookup;
use mixdog_tools::orch::skill::SkillPort;
use mixdog_tools::orch::util::PortError;

use crate::skill_catalog::CatalogError;
use crate::skill_catalog::SkillCatalog;
use crate::skill_catalog::SkillLoad;
use crate::skill_deps::SkillToolDependencies;
use crate::skill_state::body_present;
use crate::skills::SkillRefusal;

/// Makes a loaded skill's tool dependencies available to the thread (the deferred tools it
/// names, and the report of those it cannot get). Called on every load, a repeat load
/// included. It returns what the model is told of them; a thread that cannot be read or
/// written is an error, never "nothing armed".
#[async_trait]
pub trait DeferredToolArm: Send + Sync {
    async fn arm(&self, thread: &ThreadId, dependencies: &SkillToolDependencies) -> Result<ArmNotice, PortError>;
}

/// The live transcript of a thread.
#[async_trait]
pub trait TranscriptTexts: Send + Sync {
    /// The text of each user message the model will see, oldest first (the live turn's
    /// messages when a turn is running, else the thread's). A transcript that cannot be read
    /// is an error, never "no texts".
    async fn user_texts(&self, thread: &ThreadId) -> Result<Vec<String>, PortError>;
}

/// The session's own record of the skills its user invoked, each with the turn it was invoked in: a skill reserved for the
/// user stays loadable by the model for the rest of a conversation whose user invoked it, through compaction and resume,
/// and no longer once that turn left the conversation (a clear, a rewind or an undo that took it).
#[async_trait]
pub trait UserInvocations: Send + Sync {
    async fn invoked(&self, thread: &ThreadId) -> Result<Vec<String>, PortError>;
    async fn record(&self, thread: &ThreadId, name: &str, turn: &TurnId) -> Result<(), PortError>;
}

/// Which plugins a session goes without because others have them (docs/adr/0035). A session that cannot be read is an error.
#[async_trait]
pub trait SessionPlugins: Send + Sync {
    /// The ids of the plugins whose skills the model of `thread` does not have.
    async fn withheld(&self, thread: &ThreadId) -> Result<Vec<String>, PortError>;
    /// A skill of `plugin` is loaded in the conversation, by its user or because its agent was given the plugin meanwhile: where the
    /// conversation began without it, its skills, the tools of its servers and its hooks are there from here on.
    async fn open(&self, thread: &ThreadId, plugin: &str) -> Result<(), PortError>;
    /// What the model is told that called the skill `skill` of `plugin`: who has it, and that asking again changes nothing.
    async fn elsewhere(&self, thread: &ThreadId, skill: &str, plugin: &str) -> Result<String, PortError>;
}

pub struct CatalogSkillPort {
    catalog: Arc<SkillCatalog>,
    arm: Arc<dyn DeferredToolArm>,
    transcript: Arc<dyn TranscriptTexts>,
    invocations: Arc<dyn UserInvocations>,
    plugins: Arc<dyn SessionPlugins>,
}

impl CatalogSkillPort {
    pub fn new(
        catalog: Arc<SkillCatalog>,
        arm: Arc<dyn DeferredToolArm>,
        transcript: Arc<dyn TranscriptTexts>,
        invocations: Arc<dyn UserInvocations>,
        plugins: Arc<dyn SessionPlugins>,
    ) -> Self {
        Self { catalog, arm, transcript, invocations, plugins }
    }
}

fn port_error(error: CatalogError) -> PortError {
    match error {
        CatalogError::Lane(mixdog_rt::SubmitWaitError::Cancelled) => PortError::Cancelled,
        CatalogError::Lane(_) => PortError::Unavailable { capability: "skills".to_owned(), message: error.to_string() },
        CatalogError::Dropped(_) | CatalogError::Read(_) => PortError::Failed { capability: "skills".to_owned(), message: error.to_string() },
    }
}

#[async_trait]
impl SkillPort for CatalogSkillPort {
    /// A skill reserved for the user loads on the model's call only once the user invoked it in this conversation, as
    /// the session recorded. A skill whose plugin is not the session's loads for the user alone, and brings its plugin along.
    async fn load(&self, thread: &ThreadId, name: &str, cwd: &AbsPath, by_user: Option<&TurnId>) -> Result<SkillLookup, PortError> {
        let withheld = self.plugins.withheld(thread).await?;
        let load =
            if by_user.is_some() { self.catalog.load(name, cwd.as_path()).await } else { self.catalog.load_for_model(name, cwd.as_path(), &withheld).await };
        Ok(match load.map_err(port_error)? {
            SkillLoad::Refused(refusal) => SkillLookup::Refused(refusal.to_string()),
            SkillLoad::NotFound => SkillLookup::NotFound,
            // Nobody's model may load it, so that others have it is no way to it.
            SkillLoad::Withheld(skill) if self.catalog.user_only(&skill) => SkillLookup::Refused(SkillRefusal::UserOnly(name.to_owned()).to_string()),
            SkillLoad::Withheld(skill) => {
                SkillLookup::Elsewhere(self.plugins.elsewhere(thread, &skill.name, skill.plugin.as_deref().unwrap_or_default()).await?)
            }
            SkillLoad::Loaded(resource) => {
                if by_user.is_some() && !resource.skill.user_invocable() {
                    return Ok(SkillLookup::Refused(format!("Skill {name} is not user-invocable.")));
                }
                let user_only = self.catalog.user_only(&resource.skill);
                if user_only && by_user.is_none() && !self.invocations.invoked(thread).await?.contains(&resource.skill.name) {
                    return Ok(SkillLookup::Refused(SkillRefusal::UserOnly(name.to_owned()).to_string()));
                }
                // Before the skill's own tools are looked for: they may be those of its plugin.
                if let Some(plugin) = &resource.skill.plugin {
                    self.plugins.open(thread, plugin).await?;
                }
                let notice = self.arm.arm(thread, &resource.skill.tool_dependencies).await?;
                if let Some(turn) = by_user.filter(|_| user_only) {
                    self.invocations.record(thread, &resource.skill.name, turn).await?;
                }
                SkillLookup::Loaded(LoadedSkill {
                    claude: resource.skill.claude.map(|c| Box::new(c.template)),
                    content: resource.body,
                    dir: Some(resource.dir),
                    source: resource.skill.source.name().to_owned(),
                    notice,
                })
            }
        })
    }

    async fn body_present(&self, thread: &ThreadId, body: &str) -> Result<bool, PortError> {
        Ok(body_present(self.transcript.user_texts(thread).await?, body))
    }
}
