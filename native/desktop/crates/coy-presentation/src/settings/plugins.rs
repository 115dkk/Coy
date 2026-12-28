use super::{
    allotment::Allotment,
    extensions::{self, folder_name, text},
    servers::State,
};
use serde_json::Value;
use std::path::PathBuf;
/// An MCP server that a plugin brings.
#[derive(Clone, Debug, PartialEq)]
pub struct Server {
    pub name: String,
    pub state: State,
    pub error: Option<String>,
}

/// A plugin as the core lists it.
#[derive(Clone, Debug, PartialEq)]
pub struct Plugin {
    pub id: String,
    pub title: String,
    pub version: String,
    pub description: String,
    pub enabled: bool,
    /// Its folder is not there any more, and nothing else is known of it.
    pub gone: bool,
    /// It stands in a folder of the person's own, which the core reads there.
    pub local: bool,
    /// The marketplace that it was installed from.
    pub marketplace: Option<String>,
    /// A newer version was seen where it comes from.
    pub outdated: bool,
    /// Why the last update failed, in the core's words.
    pub update_error: Option<String>,
    /// Hooks and servers that an update brought, until the person has said that they know: `hook:Stop`, `mcp:search`.
    pub added: Vec<String>,
    /// Coy updates it by itself. Only for one from a Git address of its own: the others go with their marketplace.
    pub auto_update: bool,
    pub author: String,
    pub homepage: String,
    pub license: String,
    /// The Git address it came from.
    pub address: String,
    pub root: PathBuf,
    pub updated: String,
    /// The SKILL.md files in it, whether they hold a skill or not.
    pub skill_files: i64,
    pub commands: i64,
    pub agents: i64,
    pub hooks: bool,
    pub servers: Vec<Server>,
    /// Its plugin.json cannot be read.
    pub damaged: bool,
    /// What is wrong with the servers that it declares, in the core's words.
    pub mcp_problems: Vec<String>,
    /// Where the core looked, when it found nothing in the plugin.
    pub searched: Vec<String>,
    /// The projects that it is only for.
    pub projects: Vec<String>,
    /// The agents that have it.
    pub allotment: Allotment,
}

impl Plugin {
    pub fn read(row: &Value) -> Option<Plugin> {
        let id = Some(text(row, "id")).filter(|id| !id.is_empty())?;
        let texts = |key: &str| row[key].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect();
        let server = |server: &Value| Server {
            // The name in the plugin, without the plugin's own before it.
            name: Some(text(server, "key")).filter(|key| !key.is_empty()).unwrap_or_else(|| text(server, "name")),
            state: State::read(server["status"].as_str().unwrap_or_default()),
            error: Some(text(server, "error")).filter(|error| !error.is_empty()),
        };
        let problem = |problem: &Value| {
            let parts = [folder_name(&text(problem, "source")).to_owned(), text(problem, "key"), text(problem, "message")];
            parts.into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(": ")
        };
        let local = row["sourceType"] == "local";
        let mut plugin = Plugin {
            title: [text(row, "title"), text(row, "name")].into_iter().find(|name| !name.is_empty()).unwrap_or_else(|| id.clone()),
            version: text(row, "version"),
            description: text(row, "description"),
            enabled: row["enabled"] != false,
            gone: false,
            local,
            marketplace: Some(text(row, "marketplace")).filter(|id| !id.is_empty()),
            outdated: row["updateAvailable"] == true,
            update_error: Some(text(row, "updateError")).filter(|error| !error.is_empty()),
            added: texts("added"),
            auto_update: row["autoUpdate"] == true,
            author: text(row, "author"),
            homepage: text(row, "homepage"),
            license: text(row, "license"),
            address: if local { String::new() } else { text(row, "sourceUrl") },
            root: text(row, "root").into(),
            updated: text(row, "updatedAt"),
            skill_files: row["skillCount"].as_i64().unwrap_or_default(),
            commands: row["commandCount"].as_i64().unwrap_or_default(),
            agents: row["agentCount"].as_i64().unwrap_or_default(),
            hooks: row["hooks"] == true,
            servers: row["mcpServers"].as_array().into_iter().flatten().map(server).collect(),
            damaged: row["invalid"] == true,
            mcp_problems: row["mcpErrors"].as_array().into_iter().flatten().map(problem).collect(),
            searched: texts("searchedSkillRoots"),
            projects: extensions::projects(row),
            allotment: Allotment::read(row),
            id,
        };
        // The core says of each plugin that was just installed that it is asked about, before it looks at what is in it.
        plugin.allotment.asking &= plugin.is_coys_to_allot();
        Some(plugin)
    }

    /// The plugins of an answer, those whose folder is gone last.
    pub fn list(answer: &Value) -> Vec<Plugin> {
        let rows = |key: &str| answer[key].as_array().into_iter().flatten().filter_map(Plugin::read).collect::<Vec<_>>();
        rows("plugins").into_iter().chain(rows("missing").into_iter().map(|plugin| Plugin { gone: true, ..plugin })).collect()
    }

    pub fn connecting(&self) -> bool {
        self.servers.iter().any(|server| server.state == State::Connecting)
    }

    /// Whether it has anything that one agent can have and another not.
    pub fn is_shared_out(&self) -> bool {
        !self.gone && (self.hooks || self.is_coys_to_allot())
    }

    /// Whether Coy can say who needs it. Of hooks alone it does not: only the person takes a rule from anybody.
    pub fn is_coys_to_allot(&self) -> bool {
        self.skill_files + self.commands > 0 || !self.servers.is_empty()
    }

    /// The same for one that is on: while it is off, nobody has it.
    pub fn is_offered(&self) -> bool {
        self.enabled && self.is_shared_out()
    }

    pub fn brings_agents(&self) -> bool {
        self.agents > 0
    }
}
