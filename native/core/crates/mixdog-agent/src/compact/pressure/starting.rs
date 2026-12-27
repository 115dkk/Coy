//! The first request has no transcript. Count the same sections as `fixed_parts`, but let the
//! composer, not the headings in a person's files, say where each section belongs.

use mixdog_core_api::domain::provider::{ContentPart, Message};
use mixdog_js::token_estimate::estimate_tokens;
use mixdog_protocol::ProviderId;

use super::composition::tool_shares;
use super::inspection::{TextCounter, context_shares, prompt_sections};
use crate::compact::estimate::{MediaMeter, MessageMeter, PartMeter};
use crate::compact::tool_schema::{RequestTools, ToolAnnotations};

/// The non-base slices in one composed message, in byte order. They never enter the session record.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PromptOrigins(pub Vec<(&'static str, std::ops::Range<usize>)>);

struct TextOnly;
impl MediaMeter for TextOnly {
    fn part(&self, _: &ContentPart) -> PartMeter {
        unreachable!("all four system blocks are text")
    }
}

/// One price per section and per individual eager tool. Split a block's estimate only once, as the gauge does.
pub fn starting_shares(
    provider: &str,
    messages: &[Message],
    origins: &[&PromptOrigins],
    tools: &RequestTools<'_>,
    annotations: &dyn Fn(&str) -> ToolAnnotations,
    counter: Option<&TextCounter<'_>>,
) -> Vec<(&'static str, String, u64)> {
    let meter = MessageMeter { media: &TextOnly, replay_owner: &ProviderId::from(provider) };
    let mut shares = Vec::new();
    for (message, origins) in messages.iter().zip(origins) {
        let mixdog_core_api::domain::provider::Content::Text(body) = &message.content else { continue };
        let text: &str = body;
        // Keep the rule before the following heading on the preceding section. Only BP1's
        // shipped rules use the live gauge's classification (notably its Skills rule).
        let mut sections = Vec::new();
        let mut add = |key: &'static str, slice: &str| {
            if slice.is_empty() {
                return;
            }
            for section in prompt_sections(slice) {
                let category = if key == "rules" {
                    match super::composition::prompt_category(&section.text) {
                        "system" => "rules",
                        category => category,
                    }
                } else {
                    key
                };
                sections.push((category, section.text));
            }
        };
        let mut from = 0;
        for (key, range) in &origins.0 {
            let Some(before) = text.get(from..range.start) else { continue };
            let Some(after) = text.get(range.end..) else { continue };
            add("base", before);
            let rule = "\n\n---\n\n";
            let end = if after.starts_with(rule) { range.end + rule.len() } else { range.end };
            add(key, &text[range.start..end]);
            from = end;
        }
        add("base", &text[from..]);
        // A layer need not start with a heading. The gauge then counts it together with the
        // preceding rule. Keep that price and divide only its system share between BP1's sources.
        if let [("rules", prefix), ("model", _)] = origins.0.as_slice() {
            let shipped = prompt_sections(&text[prefix.clone()]);
            sections = prompt_sections(text)
                .into_iter()
                .enumerate()
                .map(|(i, section)| {
                    let category = match shipped.get(i).map(|s| super::composition::prompt_category(&s.text)) {
                        Some("system") | None => "rules",
                        Some(category) => category,
                    };
                    (category, section.text)
                })
                .collect();
        }
        let weights: Vec<_> = sections.iter().map(|(_, text)| estimate_tokens(text) as f64).collect();
        let prices = context_shares(&weights, meter.wire_message(message) as f64);
        for ((key, text), estimate) in sections.into_iter().zip(prices) {
            let tokens = counter.and_then(|c| (c.count)(&text)).unwrap_or(estimate as u64);
            shares.push((key, String::new(), tokens));
        }
    }
    for (category, name, _, tokens) in tool_shares(tools, annotations) {
        shares.push((category, name.to_owned(), tokens as u64));
    }
    shares
}

/// Divide an already measured part among the files that supplied it.
pub fn starting_items(weights: &[f64], tokens: u64) -> Vec<u64> {
    context_shares(weights, tokens as f64).into_iter().map(|n| n as u64).collect()
}
