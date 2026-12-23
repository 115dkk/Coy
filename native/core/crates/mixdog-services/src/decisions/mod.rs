//! Decision models: models that answer a yes/no question with a probability and write no text (TypeSafe's Jev and its many
//! variants, OpenAI's Decisions API, Google's Gemini Decisions API). Auto mode's first judge can be one (ADR 0021).
//!
//! They are no chat models: no turn can run on them, so they stay out of `model/list` and have a list and a request of their
//! own. Which model is one is read from what its provider's list says about it, never from the name Jev.

use async_trait::async_trait;
use mixdog_core_api::domain::provider::ProviderError;
use serde::Serialize;

pub mod catalog;
pub mod client;
pub mod service;
pub mod wire;

pub use client::{AgentConfig, DecisionClient, DecisionParts, NOT_CONFIGURED};
pub use service::DecisionService;

/// One yes/no question about a state.
#[derive(Clone, Copy, Debug)]
pub struct Question<'a> {
    pub provider: &'a str,
    pub model: &'a str,
    /// What is asked. It is the only part that instructs the model.
    pub instructions: &'a str,
    /// What it is asked about. Untrusted: it holds a tool call's arguments.
    pub state: &'a str,
    /// The thread the request is accounted to.
    pub thread: &'a str,
}

/// A decision model that a connected provider serves.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DecisionModel {
    pub provider: String,
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context_window: Option<u64>,
    /// The same id is a chat model too, so it can also answer in words.
    pub also_chat: bool,
}

/// What the connected providers list, and the providers that did not answer.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DecisionModels {
    pub models: Vec<DecisionModel>,
    pub failed: Vec<FailedListing>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FailedListing {
    pub provider: String,
    /// A sentence for the person, without a key or a raw body.
    pub message: String,
}

#[async_trait]
pub trait Decisions: Send + Sync {
    /// The probability of yes, 0 to 1. One request; nothing is sent again but a custom endpoint's first question, whose form
    /// has to be found out.
    async fn ask(&self, question: Question<'_>) -> Result<f64, ProviderError>;
    /// The decision models of the connected providers. Asked for by the Settings page only.
    async fn models(&self) -> DecisionModels;
}
