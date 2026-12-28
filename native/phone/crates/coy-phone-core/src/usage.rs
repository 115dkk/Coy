//! What a conversation uses: how full its context is and how large that can be, and what is left at the provider that it runs on. The
//! desktop's popover of the context says the same from the same model (`coy_presentation::limits`).

use std::time::{Instant, SystemTime, UNIX_EPOCH};

use coy_presentation::cache::PromptCacheSettings;
use coy_presentation::limits::{self, Amount, Holds, Limits, NEARLY_USED_UP, Span};
use coy_presentation::models::ModelChoice;
use coy_presentation::{ContextUse, Route};
use mixdog_app_server_client::Json;

/// How full the context of a conversation is, and the sizes that it can have.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Context {
    pub used: ContextUse,
    /// From the smallest. Empty until they were read ([`crate::Connection::read_sizes`]), and where there is nothing to choose.
    pub sizes: Vec<ContextSize>,
    /// The size from the next message on, where that is another one.
    pub next: Option<i64>,
    /// A larger context uses up more of a plan. Else it costs more.
    pub is_by_plan: bool,
    /// Whether the core puts a summary in the place of a conversation that has no room. `None` until it was read.
    pub compacts: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContextSize {
    pub tokens: i64,
    /// The model has it by itself.
    pub is_default: bool,
    /// The next message goes with it.
    pub is_chosen: bool,
    /// The conversation has no room in it.
    pub is_tight: bool,
}

/// What a person who goes on with this conversation can still use. There is none for a model that runs on the computer, nor where the
/// provider tells nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    /// Those that a message to the model counts for.
    pub limits: Vec<PlanLimit>,
    pub amounts: Vec<PlanAmount>,
    /// When the provider said so (epoch ms).
    pub updated_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanLimit {
    /// How long it runs, in milliseconds. `None` where the provider has a word of its own for that, which is `label`.
    pub span: Option<u64>,
    pub label: String,
    /// The models it is for; none for all of them.
    pub models: Vec<String>,
    /// In percent.
    pub left: i64,
    pub is_nearly_used_up: bool,
    /// When it starts anew (epoch ms).
    pub resets_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanAmount {
    pub kind: AmountKind,
    /// `None`: there is no end to it.
    pub left: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AmountKind {
    /// What somebody has paid in.
    Balance,
    /// What a plan still has in money.
    Remaining,
    Credits,
}

/// What the core has said of the providers and their models.
#[derive(Default)]
pub(crate) struct Known {
    limits: Vec<Limits>,
    /// When it was last asked for them.
    asked: Option<Instant>,
    models: Vec<ModelChoice>,
    compacts: Option<bool>,
    pub cache_settings: Option<PromptCacheSettings>,
    /// A late answer must not undo a write or a read on a new connection.
    pub cache_read: u64,
}

/// Epoch ms.
pub(crate) fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| i64::try_from(since.as_millis()).unwrap_or(i64::MAX))
}

impl Known {
    /// Takes over what the core has put together of the limits, unless it is no such thing.
    pub fn settle(&mut self, dashboard: &Json) {
        if dashboard["rows"].is_array() {
            self.limits = Limits::settle(&self.limits, dashboard);
        }
    }

    fn of(&self, provider: &str) -> Option<&Limits> {
        self.limits.iter().find(|limits| limits.id == provider)
    }

    /// Whether the core is to be asked now for what is left at `provider`, which counts as done.
    pub fn asks(&mut self, provider: &str) -> bool {
        let told = self.of(provider).and_then(|limits| limits.updated_at);
        let is_due = limits::is_due(told, self.asked.map(|at| at.elapsed()), now());
        if is_due {
            self.asked = Some(Instant::now());
        }
        is_due
    }

    /// The core is asked for them, however new they are.
    pub fn is_asked(&mut self) {
        self.asked = Some(Instant::now());
    }

    /// No answer came, and whoever looks next may ask again.
    pub fn is_unanswered(&mut self) {
        self.asked = None;
    }

    /// What each provider has said last.
    pub fn limits(&self) -> &[Limits] {
        &self.limits
    }

    /// Empty until they were read.
    pub fn models(&self) -> &[ModelChoice] {
        &self.models
    }

    pub fn read_models(&mut self, models: Vec<ModelChoice>) {
        self.models = models;
    }

    pub fn read_compaction(&mut self, settings: Option<&Json>) {
        self.compacts = settings.filter(|settings| settings.is_object()).map(|settings| settings["auto"] != false);
    }

    /// `chosen`: the size that the core goes on with.
    pub fn context(&self, route: Option<&Route>, used: ContextUse, chosen: Option<i64>) -> Context {
        let (provider, model) = route.map_or((None, None), |route| (route.provider.as_deref(), route.model.as_deref()));
        let known = self.models.iter().find(|known| Some(known.provider.as_str()) == provider && Some(known.id.as_str()) == model);
        let default = known.and_then(|known| known.window).map(|(default, _)| default);
        let size = |tokens: i64| {
            let is_chosen = chosen.or(default) == Some(tokens);
            ContextSize { tokens, is_default: default == Some(tokens), is_chosen, is_tight: !is_chosen && used.exceeds(tokens) }
        };
        let sizes: Vec<_> = known.map(|known| known.sizes(chosen)).unwrap_or_default().into_iter().map(size).collect();
        // An agent of its own settles the size by itself, and then none is offered.
        let next = chosen.filter(|chosen| !sizes.is_empty() && *chosen != used.size);
        Context { used, sizes, next, is_by_plan: provider.is_some_and(limits::has_plan), compacts: self.compacts }
    }

    pub fn plan(&self, route: &Route) -> Option<Plan> {
        let limits = self.of(route.provider.as_deref()?)?;
        let left = limits.left(route.model.as_deref().unwrap_or_default());
        let limit = |(limit, left): &(&limits::Limit, i64)| {
            let (span, label) = match limit.span() {
                Span::Time(ms) => (Some(ms), String::new()),
                Span::Named(name) => (None, name.to_owned()),
            };
            let models = limit.named().map(str::to_owned).collect();
            PlanLimit { span, label, models, left: *left, is_nearly_used_up: *left <= NEARLY_USED_UP, resets_at: limit.resets_at }
        };
        let amount = |amount: Amount| {
            let (kind, holds, currency) = match amount {
                Amount::Balance(usd) => (AmountKind::Balance, Holds::Money(usd), None),
                Amount::Remaining(usd) => (AmountKind::Remaining, Holds::Money(usd), None),
                Amount::Credits(holds) => (AmountKind::Credits, holds, left.currency),
            };
            PlanAmount { kind, left: holds.amount(currency) }
        };
        let plan = || Plan {
            limits: left.limits.iter().map(limit).collect(),
            amounts: left.amounts(&limits.id).into_iter().map(amount).collect(),
            updated_at: limits.updated_at,
        };
        (!left.is_empty()).then(plan)
    }
}
