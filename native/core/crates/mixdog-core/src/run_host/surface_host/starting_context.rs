//! `thread/startingContext`: a Lead seed in the runtime's scope. Neither the header nor the
//! composer's file list is published. Only names from the loaders and whole token counts leave here.

use std::path::Path;

use mixdog_agent::compact::pressure::{PromptOrigins, TextCounter, starting_items, starting_shares};
use mixdog_agent::compact::tool_schema::RequestTools;
use mixdog_js::token_estimate::estimate_tokens;

use super::*;
use crate::run_host::context_world::{request_definitions, tool_annotations};
use crate::run_host::prompt_session::PromptParts;
use crate::run_host::session_tools::StartingServers;
use crate::run_host::tool_exposure::native_request_tools;

pub struct StartingContext {
    header: Header,
    origins: PromptParts,
    servers: StartingServers,
}

impl LeadSurfaceHost {
    pub(super) async fn preview_lead(
        &self,
        thread: &ThreadId,
        header: &Header,
        scope: &str,
        (provider, model): (String, String),
        project: Option<&str>,
    ) -> Result<(Header, PromptParts), String> {
        let SeededSurface { mut session, mut composed, .. } =
            self.seeded_surface(thread, header, Some(scope), (provider, model.clone()), Some(PreviewScope { project })).await?;
        let origins = std::mem::take(&mut composed.origins);
        land_prompt(&mut session, composed, &model)?;
        let Value::Object(mut seeded) = session else { return Err("the previewed session is not an object".into()) };
        seeded.shift_remove("messages");
        Ok((seeded, origins))
    }

    pub async fn starting_context(&self, cwd: &Path, provider: &str, model: &str, ultracode: bool) -> Result<StartingContext, String> {
        let s = &self.sources;
        let scope = s.scopes.start_runtime(&s.cwd).map_err(|error| format!("mcp scope of the runtime: {error}"))?;
        let mut header = preview_header("lead", (provider, model), self.mode, &scope, cwd)?;
        mixdog_core_session::session::session_options::write_header(&Default::default(), &mut header);
        if ultracode {
            header.insert(mixdog_store::agent_mode::ULTRACODE.into(), json!(true));
        }
        let (header, origins) = self.preview_lead(&ThreadId::from(PREVIEW_THREAD), &header, &scope, (provider.into(), model.into()), None).await?;
        let servers = s.mcp.starting_servers(&scope, cwd, &withheld(&header));
        Ok(StartingContext { header, origins, servers })
    }
}

#[derive(Default)]
struct Part {
    tokens: u64,
    items: BTreeMap<String, u64>,
}

impl Part {
    fn add(&mut self, name: &str, tokens: u64) {
        self.tokens += tokens;
        if !name.is_empty() {
            *self.items.entry(name.to_owned()).or_default() += tokens;
        }
    }

    fn row(self, key: &str, servers: &StartingServers) -> Value {
        let mut row = json!({"key":key, "tokens":self.tokens});
        if !self.items.is_empty() {
            let mut items: Vec<_> = self.items.into_iter().collect();
            items.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            row["items"] = Value::Array(
                items
                    .into_iter()
                    .map(|(name, tokens)| {
                        let mut item = json!({"name":name, "tokens":tokens});
                        if key == "mcp"
                            && let Some(plugin) = servers.plugins.get(&name)
                        {
                            item["plugin"] = json!(plugin);
                        }
                        item
                    })
                    .collect(),
            );
        }
        row
    }
}

/// The list of the tools that are loaded when they are needed, in the text from `from` on. It is written last, behind the skills:
/// what a skill says of itself is not taken for it.
fn roster(text: &str, from: usize) -> Option<std::ops::Range<usize>> {
    let close = "</available-deferred-tools>";
    let start = from + text.get(from..)?.rfind("<available-deferred-tools>")?;
    Some(start..start + text[start..].find(close)? + close.len())
}

impl StartingContext {
    /// Runs on the bulk CPU lane. Count with the local vocabulary directly, not the live gauge's
    /// asynchronous cache: there is no session to notify when a count finishes.
    pub fn measure(self, window: Option<u64>) -> Value {
        let Self { header, mut origins, servers } = self;
        let provider = clean(header.get("provider"));
        let model = clean(header.get("model"));
        let vocabulary = mixdog_ai::tokenizer::vocabulary(&provider, &model);
        let count = |text: &str| vocabulary.map(|v| mixdog_ai::tokenizer::count(v, text));
        let price = |text: &str| count(text).unwrap_or_else(|| estimate_tokens(text)) as f64;
        let blocks = SystemBlocks::from_header(&header);
        let base = blocks.base.as_deref().unwrap_or_default();
        let mut rules = PromptOrigins::default();
        let before_layers = origins.layers.first().map_or(base.len(), |layer| layer.span.start).min(base.len());
        if before_layers > 0 {
            rules.0.push(("rules", 0..before_layers));
        }
        if before_layers < base.len() {
            rules.0.push(("model", before_layers..base.len()));
        }
        let stable = blocks.stable.as_deref().unwrap_or_default();
        let listed = roster(stable, origins.stable.0.last().map_or(0, |(_, range)| range.end));
        if let Some(range) = &listed {
            origins.stable.0.push(("listed", range.clone()));
        }
        let env = PromptOrigins::default();
        let sources: Vec<_> = [(&blocks.base, &rules), (&blocks.stable, &origins.stable), (&blocks.core, &origins.core), (&blocks.env, &env)]
            .into_iter()
            .filter_map(|(block, source)| block.is_some().then_some(source))
            .collect();
        let docs = header.get("tools").and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
        let defined = request_definitions(&header, docs, &[], &provider);
        let native = native_request_tools(&Value::Object(header.clone()));
        let annotations = tool_annotations(docs);
        let tools = RequestTools { native: &native, defined: &defined };
        let shares = starting_shares(
            &provider,
            &blocks.messages(),
            &sources,
            &tools,
            &|name| annotations.get(name).cloned().unwrap_or_default(),
            Some(&TextCounter { count: &count }),
        );
        let mut parts = BTreeMap::<_, Part>::new();
        for (key, name, tokens) in shares {
            let item = match key {
                "tools" => &name,
                "mcp" => docs
                    .iter()
                    .find(|doc| doc["name"] == name)
                    .and_then(|doc| doc["mcpServerName"].as_str())
                    .or_else(|| name.strip_prefix("mcp__")?.split_once("__").map(|(server, _)| server))
                    .unwrap_or(&name),
                _ => "",
            };
            parts.entry(key).or_default().add(item, tokens);
        }
        // One line for each built-in tool, and one for each server, whatever it holds.
        if let (Some(range), Some(part)) = (listed, parts.remove("listed")) {
            let lines: Vec<_> = stable[range].lines().filter_map(|line| line.strip_prefix("- ")).collect();
            let weights: Vec<_> = lines.iter().map(|line| price(line).max(1.0)).collect();
            for (line, tokens) in lines.iter().zip(starting_items(&weights, part.tokens)) {
                let name = line.split_once(": ").map_or(*line, |(name, _)| name);
                match name.strip_prefix("mcp__") {
                    Some(server) => parts.entry("mcp").or_default().add(server, tokens),
                    None => parts.entry("tools").or_default().add(name, tokens),
                }
            }
        }
        let rules = parts.remove("rules").unwrap_or_default().tokens + parts.remove("model").unwrap_or_default().tokens;
        let weights: Vec<_> = std::iter::once(price(base.get(..before_layers).unwrap_or_default()))
            .chain(origins.layers.iter().map(|layer| price(base.get(layer.span.clone()).unwrap_or_default()).max(1.0)))
            .collect();
        let split = starting_items(&weights, rules);
        parts.entry("base").or_default().add("", split[0]);
        for (layer, tokens) in origins.layers.into_iter().zip(&split[1..]) {
            match layer.model_file {
                Some(name) => parts.entry("model").or_default().add(&name, *tokens),
                None => parts.entry("base").or_default().add("", *tokens),
            }
        }
        if let Some(files) = parts.get_mut("files") {
            let mut text = header["promptSettings"]["texts"]["instructionFiles"].as_str().unwrap_or_default();
            let mut weights = Vec::new();
            for (_, len) in origins.files.iter().rev() {
                let start = text.len().saturating_sub(*len);
                weights.push(price(text.get(start..).unwrap_or_default()).max(1.0));
                text = text.get(..start).unwrap_or_default().trim_end();
            }
            weights.reverse();
            for ((name, _), tokens) in origins.files.into_iter().zip(starting_items(&weights, files.tokens)) {
                files.items.insert(name, tokens);
            }
        }
        let mut total = 0;
        let rows: Vec<_> = ["base", "model", "files", "project", "agents", "skills", "memory", "tools", "mcp"]
            .into_iter()
            .filter_map(|key| {
                let part = parts.remove(key).filter(|part| part.tokens > 0)?;
                total += part.tokens;
                Some(part.row(key, &servers))
            })
            .collect();
        json!({"tokens":total,"window":window,"parts":rows,"waiting":servers.waiting})
    }
}
