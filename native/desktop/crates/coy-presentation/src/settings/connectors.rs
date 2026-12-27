//! The services that the core connects by itself, and what the person does for each: sign in, or give a key. The core keeps them in
//! `mixdog-mcp/src/connectors.rs`, and a test below holds this list to it. Google Calendar and Google Drive are missing: they need a client
//! that Google has registered for Coy, and there is none.

use serde_json::Value;

use super::servers::Server;

/// What the core needs from the person before it can use a service.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Needs {
    SignIn,
    /// A secret: what it is called, how one looks, and the page that gives one.
    Key {
        called: &'static str,
        like: &'static str,
        page: Option<&'static str>,
    },
    /// An address of Gmail, and a password that Google makes for one program.
    AppPassword {
        page: &'static str,
    },
}

#[derive(Debug, PartialEq, Eq)]
pub struct Service {
    pub id: &'static str,
    pub name: &'static str,
    /// Its address, or the package that is started for it.
    place: &'static str,
    pub needs: Needs,
    /// What the agent can do with it.
    pub can: [&'static str; 2],
}

const fn signs_in(id: &'static str, name: &'static str, place: &'static str, can: [&'static str; 2]) -> Service {
    Service { id, name, place, needs: Needs::SignIn, can }
}

const API_KEY: &str = "API key";

pub static SERVICES: [Service; 14] = [
    signs_in("airtable", "Airtable", "https://mcp.airtable.com/mcp", ["Reads bases, tables and records.", "Adds and updates records."]),
    signs_in("confluence", "Confluence", "https://mcp.atlassian.com/v1/mcp/authv2", ["Searches and reads team pages.", "Creates and edits pages."]),
    signs_in("dropbox", "Dropbox", "https://mcp.dropbox.com/mcp", ["Finds and reads files in Dropbox.", "Uploads and shares files."]),
    Service {
        id: "gmail",
        name: "Gmail",
        place: "https://gmail-imap.mixdog.invalid/mcp",
        needs: Needs::AppPassword { page: "https://myaccount.google.com/apppasswords" },
        can: ["Searches, reads and organizes your mail.", "Sends mail that you have approved."],
    },
    Service {
        id: "hugging-face",
        name: "Hugging Face",
        place: "https://huggingface.co/mcp",
        needs: Needs::Key { called: API_KEY, like: "hf_…", page: Some("https://huggingface.co/settings/tokens") },
        can: ["Searches models, datasets and Spaces.", "Reads model cards and papers."],
    },
    signs_in("jira", "Jira", "https://mcp.atlassian.com/v1/mcp/authv2", ["Searches and reads issues.", "Creates issues and moves them along."]),
    signs_in("linear", "Linear", "https://mcp.linear.app/mcp", ["Finds issues, projects and cycles.", "Creates, triages and updates issues."]),
    signs_in("notion", "Notion", "https://mcp.notion.com/mcp", ["Reads pages and databases.", "Creates pages and edits their content."]),
    Service {
        id: "postgres",
        name: "Postgres",
        place: "@microsoft/postgres-mcp@0.2.0",
        needs: Needs::Key { called: "Connection string", like: "postgresql://user:password@host:5432/db", page: None },
        can: ["Reads schemas and tables.", "Runs SQL queries on your database."],
    },
    signs_in("sentry", "Sentry", "https://mcp.sentry.dev/mcp", ["Reads issues, events and stack traces.", "Helps triage production errors."]),
    Service {
        id: "stripe",
        name: "Stripe",
        place: "https://mcp.stripe.com",
        needs: Needs::Key { called: API_KEY, like: "rk_live_…", page: Some("https://dashboard.stripe.com/apikeys") },
        can: ["Looks up customers, payments and invoices.", "Issues refunds and manages subscriptions."],
    },
    signs_in("supabase", "Supabase", "https://mcp.supabase.com/mcp", ["Reads tables and runs SQL.", "Manages auth, storage and edge functions."]),
    signs_in("trello", "Trello", "https://mcp.trello.com/v1", ["Reads boards, lists and cards.", "Creates and moves cards."]),
    signs_in("vercel", "Vercel", "https://mcp.vercel.com", ["Checks projects and deployments.", "Reads build and runtime logs."]),
];

impl Service {
    /// The service that a server of the person's own stands for. The core marks those that it connected. One that was added by hand is known by
    /// its address or its package, and where two services share an address, by its name.
    pub fn of(row: &Value, config: &Value) -> Option<&'static Service> {
        if row["owner"].is_object() || row["configured"] != true {
            return None;
        }
        if let Some(marked) = row["connector"].as_str() {
            return SERVICES.iter().find(|service| service.id == marked);
        }
        let there = |service: &&Service| {
            let address = config["url"].as_str().map(|url| url.trim().trim_end_matches('/'));
            address == Some(service.place) || config["args"].as_array().is_some_and(|args| args.iter().any(|arg| arg == service.place))
        };
        let named = SERVICES.iter().filter(there).find(|service| row["name"] == service.id);
        named.or_else(|| SERVICES.iter().find(there))
    }
}

/// Each service with the server that stands for it, and the servers that stand for none. Of two for one service the first is taken.
pub fn sorted(servers: &[Server]) -> (Vec<(&'static Service, Option<&Server>)>, Vec<&Server>) {
    let of = |service: &Service| servers.iter().find(|server| server.service.is_some_and(|its| its.id == service.id));
    let services: Vec<_> = SERVICES.iter().map(|service| (service, of(service))).collect();
    let others = servers.iter().filter(|server| !services.iter().any(|(_, taken)| taken.is_some_and(|taken| taken.name == server.name))).collect();
    (services, others)
}

/// Why the core could not connect a service, by its codes. The rest are in [`super::servers::FAILURES`].
pub const FAILURES: [(&str, &str); 7] = [
    ("MCP_API_KEY_REQUIRED", "Enter an API key to connect."),
    ("MCP_GMAIL_ADDRESS_INVALID", "Enter a Gmail address."),
    ("MCP_GMAIL_PASSWORD_INVALID", "An app password has 16 characters."),
    ("MCP_GMAIL_PASSWORD_REJECTED", "Google did not accept this address and app password. Check both and try again."),
    (
        "MCP_GMAIL_APP_PASSWORD_UNAVAILABLE",
        "App passwords are not available for this account. Turn on 2-Step Verification, or ask your Workspace admin whether app passwords and \
         IMAP are allowed.",
    ),
    ("MCP_GMAIL_NETWORK_ERROR", "Couldn't reach Gmail. Check your network connection and try again."),
    ("MCP_GMAIL_AUTH_FAILED", "Gmail refused the sign-in. Try again later."),
];

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::{Needs, SERVICES, Service, sorted};
    use crate::settings::servers::Server;

    /// In the core's list, and for want of a client at Google not in this one.
    const WITHOUT: [&str; 2] = ["google-calendar", "google-drive"];

    #[test]
    fn the_core_connects_each_of_them_at_the_same_place() {
        let core = include_str!("../../../../../core/crates/mixdog-mcp/src/connectors.rs");
        let model = include_str!("../../../../../core/crates/mixdog-mcp/src/connector_model.rs");
        for service in &SERVICES {
            let Service { id, name, place, .. } = service;
            let there = match service.needs {
                Needs::AppPassword { .. } => core.contains(&format!("id: \"{id}\"")) && model.contains(&format!("GMAIL_APP_PASSWORD_URL: &str = \"{place}\"")),
                Needs::Key { .. } if place.starts_with('@') => core.contains(&format!("id: \"{id}\"")) && core.contains(&format!("\"{place}\"")),
                Needs::Key { .. } => core.contains(&format!("key_over_http(\"{id}\", \"{name}\", \"{place}\")")),
                Needs::SignIn => core.contains(&format!(" plain(\"{id}\", \"{name}\", \"{place}\")")),
            };
            assert!(there, "{name}");
        }
        assert!(WITHOUT.iter().all(|id| core.contains(&format!("id: \"{id}\""))));
        assert!(core.contains(&format!("CATALOG: [Connector; {}]", SERVICES.len() + WITHOUT.len())), "the core connects a service that is not in this list");
        assert!(SERVICES.is_sorted_by_key(|service| service.name));
    }

    #[test]
    fn a_server_is_known_by_its_mark_its_address_or_its_package() {
        let of = |row: Value, config: Value| Service::of(&row, &config).map(|service| service.id);
        let own = |name: &str| json!({ "name": name, "configured": true });
        let at = |url: &str| json!({ "url": url });
        assert_eq!(of(json!({ "name": "work", "configured": true, "connector": "notion" }), Value::Null), Some("notion"));
        assert_eq!(of(json!({ "name": "drive", "configured": true, "connector": "google-drive" }), Value::Null), None);
        assert_eq!(of(own("mine"), at("https://mcp.linear.app/mcp/")), Some("linear"));
        assert_eq!(of(own("jira"), at("https://mcp.atlassian.com/v1/mcp/authv2")), Some("jira"));
        assert_eq!(of(own("db"), json!({ "command": "npx", "args": ["-y", "@microsoft/postgres-mcp@0.2.0", "run"] })), Some("postgres"));
        assert_eq!(of(own("mine"), at("https://mcp.linear.app.example/mcp")), None);
        let plugin = json!({ "name": "notion", "configured": true, "owner": { "kind": "plugin", "id": "x" } });
        assert_eq!(of(plugin, at("https://mcp.notion.com/mcp")), None, "a plugin's server goes with its plugin");
    }

    #[test]
    fn each_server_stands_in_one_place() {
        let read = |name: &str, connector: Option<&str>| {
            Server::read(&json!({ "name": name, "configured": true, "status": "connected", "connector": connector }), &Value::Null).unwrap()
        };
        let servers = [read("own", None), read("notion", Some("notion")), read("notion-2", Some("notion"))];
        let (services, others) = sorted(&servers);
        assert_eq!(
            services.iter().filter_map(|(service, server)| Some((service.id, server.as_ref()?.name.as_str()))).collect::<Vec<_>>(),
            [("notion", "notion")]
        );
        assert_eq!(others.iter().map(|server| server.name.as_str()).collect::<Vec<_>>(), ["own", "notion-2"]);
    }
}
