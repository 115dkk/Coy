//! What the core's check of itself found (`diagnostics/runDoctor`), in a person's words and in the order that counts. The core has a row for
//! each part: how it stands with it, and clauses in English with a key for the catalogs. Mixdog's catalogs word most of the clauses. Those that
//! only its developers would understand have a sentence of Coy's here, and those that say nothing to a person are left out.

use coy_i18n::{Arg, Strings};
use serde_json::Value;

use super::hidden::Hidden;
use crate::network::Outcome;
use crate::settings::Category;
use crate::strings::{WIRE, listed};

/// How it stands with a part, what counts most first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Fails,
    /// Something is missing that a part needs, or is not as it should be.
    Warns,
    /// The core did not look, or got no answer.
    Unknown,
    /// It is not set up or turned off.
    Unused,
    Fine,
}

impl Level {
    /// A level that this app does not know is no good news.
    fn read(level: &str) -> Level {
        match level {
            "fail" => Level::Fails,
            "ok" => Level::Fine,
            "notApplicable" => Level::Unused,
            "notChecked" => Level::Unknown,
            _ => Level::Warns,
        }
    }

    pub fn is_problem(self) -> bool {
        self <= Level::Warns
    }
}

/// How many there are of the parts that are no problem, by level.
pub const COUNTS: [(Level, &str); 3] =
    [(Level::Fine, "Fine: {{number}}"), (Level::Unused, "Not in use: {{number}}"), (Level::Unknown, "Not checked: {{number}}")];
pub const PROBLEMS: &str = "Problems: {{number}}";

/// A sentence or a clause with its values.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Said {
    pub key: String,
    pub args: Vec<(String, String)>,
}

impl Said {
    fn plain(key: &str) -> Said {
        Said { key: key.to_owned(), args: Vec::new() }
    }

    fn read(phrase: &Value) -> Option<Said> {
        let args = phrase["args"].as_object().into_iter().flatten();
        let args = args.filter_map(|(name, value)| Some((name.clone(), value.as_str()?.to_owned()))).collect();
        Some(Said { key: phrase["text"].as_str().filter(|text| !text.is_empty())?.to_owned(), args })
    }

    /// The core's clause as the tables here have it.
    fn clause(&self) -> String {
        self.key.replace(WIRE, " | ")
    }

    /// In the language of the app. What the core joins with a dot are facts of their own.
    fn facts(&self, strings: &Strings) -> Vec<String> {
        let args: Vec<_> = self.args.iter().map(|(name, value)| (name.as_str(), Arg::Str(value))).collect();
        // Taken apart before it is filled: a value may have the dot in it.
        strings.t(&self.key).split(WIRE).map(|part| strings.t_with(part, &args)).collect()
    }
}

/// Where something can be done about a problem.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// A page of the settings.
    Page(Category),
    Proxy,
}

/// One part of Coy, and how it stands with it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    pub id: String,
    pub level: Level,
    /// The catalog key of its name.
    pub label: String,
    pub says: Vec<Said>,
    pub advice: Option<Said>,
    pub way: Option<Way>,
}

/// The parts by the core's ids: the name, and the page. The core's own version is not among them, for the same page says whether there is a
/// newer one.
const PARTS: [(&str, &str, Option<Category>); 19] = [
    ("node", "Node.js", None),
    ("providers", "Providers", Some(Category::Providers)),
    ("mcp", "MCP", Some(Category::Mcp)),
    ("memory", "Memory", None),
    ("localProvider", "Local Provider", Some(Category::LocalModels)),
    ("git", "Git", None),
    ("office", "Office", None),
    ("tidy", "Tidy", None),
    ("browser", "Browser Use", None),
    ("computer", "Computer Use", None),
    ("voice", "Voice transcription", Some(Category::General)),
    ("automation", "Automations", None),
    ("skills", "Skills", Some(Category::Extensions)),
    ("plugins", "Plugins", Some(Category::Extensions)),
    ("hooks", "Hooks", None),
    ("data", "Data folder", None),
    ("config", "Config file", None),
    ("logs", "Logs", None),
    ("sessionLog", "Session log", None),
];
const VERSION: &str = "mixdog";

const NOT_CONNECTED: &str = "{{route}} is not connected.";
const NOT_USABLE: &str = "{{route}} cannot be used now.";
const STILL_READ: &str = "The sign-ins are still being read.";
const CONNECT: &str = "Connect the provider, or choose another model for new conversations.";
const RESTART: &str = "Quit Coy, then start it again.";
const AGAIN: &str = "Correct the file, then check again.";
const NOT_ABLE: &str = "It is turned on, but this computer cannot do it now.";
pub const NETWORK: &str = "Network connection";

/// The core's clauses that have a sentence of Coy's. In these tables a `|` stands where the core has its dot ([`Said::clause`]).
const PLAIN: [(&str, &str); 21] = [
    ("route {{route}} requires sign-in again", "The sign-in to {{route}} has expired."),
    ("route {{route}} has no auth", NOT_CONNECTED),
    ("route {{route}} is disabled", NOT_CONNECTED),
    ("route {{route}} has an invalid configuration ({{error}})", "The settings of {{route}} are not valid."),
    ("route {{route}} has no installed runtime/model", NOT_USABLE),
    ("route {{route}} is not usable", NOT_USABLE),
    ("route {{route}} (not listed)", NOT_USABLE),
    ("route {{route}}", "New conversations use {{route}}"),
    ("route unknown", "No model is chosen for new conversations."),
    ("credentials still loading | route {{route}} | run /doctor again when ready", STILL_READ),
    ("credentials still loading | route unknown | run /doctor again when ready", STILL_READ),
    ("installed | enabled | no git executable found", "Git was not found on this computer."),
    ("installed | enabled | no model installed", "No local model is installed."),
    ("browser use is off", "disabled"),
    ("computer use is off", "disabled"),
    ("browser use is on but no desktop app serves its bridge", NOT_ABLE),
    ("computer use is on but no desktop app or helper can serve it", NOT_ABLE),
    ("enabled | runtime or model not installed", "It is turned on, but something that it needs is not installed."),
    ("schedule worker stopped with active automation", "The automations that are turned on do not run."),
    ("not found | {{path}}", "The folder {{path}} does not exist."),
    ("not writable | {{path}}", "Coy cannot write to the folder {{path}}."),
];

/// What to do, where the core's own hint is for its developers or there is none. `None` for a hint that leads nowhere in this app.
const ADVICE: [(&str, Option<&str>); 8] = [
    ("fix the file, then run /doctor again", Some(AGAIN)),
    ("install Git", Some("Install Git, then check again.")),
    ("enabled schedules and webhooks are not running", Some(RESTART)),
    ("open the Coy desktop app", None),
    ("reinstall voice from Settings", None),
    ("/providers", Some(CONNECT)),
    ("/mcp", Some("Check the address and the sign-in of the server.")),
    ("/memory", Some(RESTART)),
];
const NO_ANSWER: [&str; 2] = ["no response within {{seconds}}s", "check failed (error details omitted)"];

/// What says nothing to a person.
const NOISE: [&str; 8] = [
    "default route (no session)",
    "{{message}}",
    "upgrade steps: {{steps}}",
    "migration: {{verified}} verified, {{retired}} retired, {{retained}} retained, {{dangling}} dangling, {{expected}} quarantined as expected, \
     {{unexpected}} quarantined unexpectedly",
    "channel bridge connected",
    "channel bridge not connected",
    "rules and events not checked",
    "worker status unavailable",
];
/// What is right with a part, which stands beside a problem and hides it.
const COUNTED: [&str; 13] = [
    "{{ready}} ready",
    "{{connected}}/{{total}} connected",
    "{{active}}/{{total}} active",
    "{{disabled}} disabled",
    "{{outside}} outside this project",
    "installed | enabled | recap enabled",
    "installed | enabled | recap disabled",
    "enabled | {{rules}} rules | {{events}} configured events",
    "disabled | {{rules}} rules | {{events}} configured events",
    "nothing to migrate",
    "complete | 1 session log",
    "complete | {{logs}} session logs",
    "database status unavailable",
];

/// What the check has found, problems first. `called`: a provider's name by its id.
pub fn read(report: &Value, called: &dyn Fn(&str) -> Option<String>) -> Vec<Finding> {
    let rows = report["checks"].as_array().into_iter().flatten();
    let mut findings: Vec<_> = rows.filter(|row| row["id"] != VERSION).filter_map(|row| finding(row, called)).collect();
    findings.sort_by_key(|finding| finding.level);
    findings
}

fn finding(row: &Value, called: &dyn Fn(&str) -> Option<String>) -> Option<Finding> {
    let id = row["id"].as_str().filter(|id| !id.is_empty())?;
    let level = Level::read(row["level"].as_str().unwrap_or_default());
    let part = PARTS.iter().find(|(part, ..)| *part == id);
    let label = part.map_or_else(|| row["label"].as_str().unwrap_or(id), |(_, label, _)| label);
    let mut says: Vec<Said> = row["phrases"].as_array().into_iter().flatten().filter_map(Said::read).collect();
    let answers = !says.iter().any(|said| NO_ANSWER.contains(&said.clause().as_str()));
    for words in [&NOISE[..], if level.is_problem() { &COUNTED[..] } else { &[] }] {
        // Something is said in any case.
        if says.iter().any(|said| !words.contains(&said.clause().as_str())) {
            says.retain(|said| !words.contains(&said.clause().as_str()));
        }
    }
    for said in &mut says {
        if let Some((_, plain)) = PLAIN.iter().find(|(core, _)| *core == said.clause()) {
            said.key = (*plain).to_owned();
        }
        for (name, value) in &mut said.args {
            if name == "route"
                && let Some(name) = called(value)
            {
                *value = name;
            }
        }
    }
    let fix = &row["fix"];
    let hint = Said::read(&fix["hintPhrase"]).or_else(|| fix["command"].as_str().map(Said::plain));
    let advice = match hint {
        Some(hint) => match ADVICE.iter().find(|(core, _)| *core == hint.clause()) {
            Some((_, own)) => own.map(Said::plain),
            // The name of a command of the terminal is no advice here.
            None => Some(hint).filter(|hint| !hint.key.starts_with('/')),
        },
        None => (level.is_problem() && !answers).then(|| Said::plain(RESTART)),
    };
    let way = part.and_then(|(.., page)| *page).filter(|_| level.is_problem()).map(Way::Page);
    Some(Finding { id: id.to_owned(), level, label: label.to_owned(), says, advice, way })
}

/// The way to the provider as one of the parts: most of what does not work does not work because of it.
pub fn of_network(outcome: Option<&Outcome>, choice: &str) -> Finding {
    let (id, label) = ("network".to_owned(), NETWORK.to_owned());
    let Some(outcome) = outcome else {
        return Finding { id, level: Level::Unknown, label, says: vec![Said::plain("status unavailable")], advice: None, way: None };
    };
    let values = [("host", &outcome.host), ("proxy", &outcome.proxy), ("variable", &outcome.variable), ("code", &outcome.code)];
    let args: Vec<_> = values.into_iter().map(|(name, value)| (name.to_owned(), value.clone())).chain([("choice".to_owned(), choice.to_owned())]).collect();
    let said = |key: &str| Said { key: key.to_owned(), args: args.clone() };
    let level = if outcome.good { Level::Fine } else { Level::Fails };
    let way = (!outcome.good).then_some(Way::Proxy);
    Finding { id, level, label, says: vec![said(outcome.says)], advice: outcome.advice.map(said), way }
}

impl Finding {
    /// What it says, fact by fact.
    pub fn facts(&self, strings: &Strings) -> Vec<String> {
        self.says.iter().flat_map(|said| said.facts(strings)).collect()
    }

    pub fn to_do(&self, strings: &Strings) -> Option<String> {
        self.advice.as_ref().map(|advice| listed(strings, advice.facts(strings)))
    }

    /// In one line of a text that somebody else reads.
    fn line(&self, strings: &Strings, hidden: &Hidden) -> String {
        let mut own = self.clone();
        for (name, value) in own.says.iter_mut().chain(&mut own.advice).flat_map(|said| &mut said.args) {
            *value = hidden.value(name, value);
        }
        let mut line = format!("- {}: {}", strings.t(&self.label), listed(strings, own.facts(strings)));
        if let Some(to_do) = own.to_do(strings) {
            line.push_str(&format!("\n  {to_do}"));
        }
        hidden.text(&line)
    }
}

/// How many findings are of a level that `counts`.
pub fn number(findings: &[Finding], counts: impl Fn(Level) -> bool) -> usize {
    findings.iter().filter(|finding| counts(finding.level)).count()
}

/// The words for how many there are.
pub fn counted(strings: &Strings, key: &str, number: usize) -> String {
    strings.t_with(key, &[("number", Arg::Str(&number.to_string()))])
}

/// All of it as a text for whoever helps. `about`: the version, the system and the time, a line for each.
pub fn as_text(strings: &Strings, findings: &[Finding], about: &[String], hidden: &Hidden) -> String {
    let mut text = about.join("\n");
    let mut group = |title: &str, belongs: &dyn Fn(Level) -> bool| {
        text.push_str(&format!("\n\n{}", counted(strings, title, number(findings, belongs))));
        for finding in findings.iter().filter(|finding| belongs(finding.level)) {
            text.push('\n');
            text.push_str(&finding.line(strings, hidden));
        }
    };
    group(PROBLEMS, &Level::is_problem);
    for (level, title) in COUNTS {
        if number(findings, |it| it == level) > 0 {
            group(title, &|it| it == level);
        }
    }
    text.push('\n');
    text
}

#[allow(clippy::disallowed_methods, reason = "a test may wait")]
#[cfg(test)]
mod tests {
    use coy_i18n::Locale;
    use serde_json::json;

    use super::*;
    use crate::network::outcome;
    use crate::strings::tests::untranslated;

    fn row(id: &str, level: &str, phrases: Value, fix: Value) -> Value {
        let phrases: Vec<_> = phrases.as_array().unwrap().iter().map(|it| json!({ "text": it[0], "args": it.get(1).cloned().unwrap_or(json!({})) })).collect();
        json!({ "id": id, "label": id, "level": level, "phrases": phrases, "fix": fix })
    }

    fn read(rows: Vec<Value>) -> Vec<Finding> {
        super::read(&json!({ "checks": rows }), &|id| (id == "anthropic-oauth").then(|| "Claude".to_owned()))
    }

    /// As the core answered on a computer without a network and without a sign-in, in part.
    fn report() -> Vec<Finding> {
        let route = json!({ "route": "anthropic-oauth" });
        read(vec![
            row("mixdog", "warn", json!([["v{{current}} · update check skipped (release listing unreachable)", { "current": "1.5.9" }]]), Value::Null),
            row("node", "notChecked", json!([["status unavailable"]]), Value::Null),
            row(
                "providers",
                "fail",
                json!([["route {{route}} is disabled", route], ["{{ready}} ready", { "ready": "1" }], ["default route (no session)"]]),
                json!({ "command": "/providers" }),
            ),
            row("tidy", "notApplicable", json!([["not installed"]]), Value::Null),
            row("git", "ok", json!([["installed · enabled"]]), Value::Null),
            row(
                "skills",
                "ok",
                json!([["{{active}}/{{total}} active", { "active": "13", "total": "17" }], ["{{disabled}} disabled", { "disabled": "4" }]]),
                Value::Null,
            ),
            row(
                "hooks",
                "warn",
                json!([
                    ["enabled · {{rules}} rules · {{events}} configured events", { "rules": "1", "events": "1" }],
                    ["partly loaded: {{path}} ({{error}})", { "path": "/home/kim/work/secret/.claude/settings.json", "error": "kim@example.com · x" }],
                ]),
                json!({ "hint": "", "hintPhrase": { "text": "fix the file, then run /doctor again", "args": {} } }),
            ),
            row("data", "ok", json!([["writable · {{path}}", { "path": "/home/kim/.coy/data" }]]), Value::Null),
        ])
    }

    #[test]
    fn problems_come_first_and_what_is_fine_last() {
        let found = report();
        let order: Vec<_> = found.iter().map(|it| (it.id.as_str(), it.level)).collect();
        let (fails, warns, unknown, unused, fine) = (Level::Fails, Level::Warns, Level::Unknown, Level::Unused, Level::Fine);
        assert_eq!(
            order,
            [("providers", fails), ("hooks", warns), ("node", unknown), ("tidy", unused), ("git", fine), ("skills", fine), ("data", fine)],
            "in the order of the core within each, and without the version, which the page tells itself"
        );
        assert_eq!((number(&found, Level::is_problem), number(&found, |it| it == Level::Fine)), (2, 3));
        assert_eq!(read(vec![row("x", "worse", json!([["new words"]]), Value::Null)])[0].level, Level::Warns, "an unknown level is no good news");
    }

    #[test]
    fn a_problem_says_what_is_wrong_and_what_to_do() {
        let en = Strings::new(Locale::En);
        let found = report();
        let said = |at: usize| (found[at].facts(&en), found[at].to_do(&en));
        assert_eq!(said(0), (vec!["Claude is not connected.".to_owned()], Some(CONNECT.to_owned())));
        assert_eq!(found[0].way, Some(Way::Page(Category::Providers)));
        assert_eq!(said(1).1.as_deref(), Some(AGAIN));
        assert_eq!(said(1).0, ["partly loaded: /home/kim/work/secret/.claude/settings.json (kim@example.com · x)"], "a value is not taken apart");
        assert_eq!(found[5].facts(&en), ["13/17 active", "4 disabled"]);
        assert_eq!((&found[4].facts(&en)[..], found[4].way), (&["installed".to_owned(), "enabled".to_owned()][..], None));
        let silent = read(vec![row("memory", "warn", json!([["no response within {{seconds}}s", { "seconds": "8" }]]), Value::Null)]);
        assert_eq!(silent[0].to_do(&en).as_deref(), Some(RESTART));
        let only = read(vec![row("providers", "warn", json!([["{{ready}} ready", { "ready": "0" }]]), Value::Null)]);
        assert_eq!(only[0].facts(&en), ["0 ready"], "a problem never stands without a word");
    }

    #[test]
    fn the_way_to_the_provider_is_one_of_them() {
        let route = json!({ "proxy": null });
        let of = |answer: Value| of_network(Some(&outcome(&answer)), "x");
        let gone = of(json!({ "ok": false, "origin": "https://api.openai.com", "code": "ENOTFOUND", "route": route }));
        assert_eq!((gone.level, gone.way), (Level::Fails, Some(Way::Proxy)));
        assert_eq!(gone.facts(&Strings::new(Locale::En)), ["api.openai.com cannot be reached."]);
        let there = of(json!({ "ok": true, "origin": "https://api.openai.com", "status": 401, "route": route }));
        assert_eq!((there.level, there.way, there.advice), (Level::Fine, None, None));
        assert_eq!(of_network(None, "x").level, Level::Unknown);
    }

    #[test]
    fn what_is_copied_names_no_person_and_no_folder_of_theirs() {
        let hidden = Hidden::of(Some("/home/kim".into()), Some("/home/kim/.coy".into()));
        let mut found = report();
        found[1].says[0].args.push(("account".into(), "kim@company.com".into()));
        let text = as_text(&Strings::new(Locale::En), &found, &["Coy 0.5.0".to_owned(), "linux".to_owned()], &hidden);
        assert_eq!(
            text,
            "Coy 0.5.0\nlinux\n\nProblems: 2\n- Providers: Claude is not connected.\n  Connect the provider, or choose another model for new conversations.\n\
             - Hooks: partly loaded: …/.claude/settings.json (… · x)\n  Correct the file, then check again.\n\nFine: 3\n- Git: installed, enabled\n\
             - Skills: 13/17 active, 4 disabled\n- Data folder: writable, ~/.coy/data\n\nNot in use: 1\n- Tidy: not installed\n\n\
             Not checked: 1\n- Node.js: status unavailable\n"
        );
    }

    /// The clauses are the core's, and change there without a word to the desktop.
    #[test]
    fn the_core_still_says_what_has_a_sentence_here() {
        let source = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../core/crates/mixdog-core-domains/src/domains/diagnostics.rs");
        // An archive of the desktop alone is without the core's sources.
        let Ok(source) = std::fs::read_to_string(source) else { return };
        let known = PLAIN.iter().map(|(core, _)| *core).chain(ADVICE.iter().map(|(core, _)| *core)).chain(NOISE).chain(COUNTED).chain(NO_ANSWER);
        let gone: Vec<_> = known.filter(|words| !source.contains(&format!("\"{}\"", words.replace(" | ", WIRE)))).collect();
        assert!(gone.is_empty(), "{gone:?}");
        let listed = source.split("static CHECKS").nth(1).unwrap().split("];").next().unwrap();
        let parts: Vec<_> = listed.split("check(\"").skip(1).map(|rest| rest.split('"').next().unwrap()).collect();
        assert_eq!(parts, [VERSION].into_iter().chain(PARTS.iter().map(|(id, ..)| *id)).collect::<Vec<_>>());
    }

    #[test]
    fn its_words_are_in_the_catalogs() {
        // These are called by their names in every language.
        let named = ["Node.js", "MCP", "Git", "Office", "Tidy", "Skills", "Plugins", "Hooks", "Browser Use", "Computer Use", "Local Provider", "Logs"];
        let labels = PARTS.iter().map(|(_, label, _)| *label).filter(|label| !named.contains(label)).chain([NETWORK, PROBLEMS]);
        let sentences = PLAIN.iter().map(|(_, own)| *own).chain(ADVICE.iter().filter_map(|(_, own)| *own));
        let words = labels.chain(COUNTS.iter().map(|(_, words)| *words)).chain(sentences).chain(NO_ANSWER);
        assert_eq!(untranslated(words), [] as [String; 0]);
    }
}
