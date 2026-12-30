//! Coy: a turn that another model finishes, because a safeguard of the provider stopped the session's own (ADR 0037).
//!
//! The person has picked who goes on: the fallback model of the agent, or one for all of Coy (`agent.whenStopped`,
//! `mixdog_ai::service::when_stopped`). The turn is lent and not given away: the
//! picked model has the turn's tools and the conversation, and with the turn's end the session is as it was before the loan. So nothing of the
//! conversation is changed for the other model: what the session's own model has written keeps its thinking, which the other one is not sent,
//! and nothing is compacted to fit a smaller window.
//!
//! - [`stop`]: which stops go to the picked model, and what a stop is called.
//! - [`tell`]: what the person is told.
//! - [`header`]: what the session's header holds while the turn is lent, and the way back.
//! - `run`: what the loop does.

pub mod header;
mod run;
pub mod stop;
pub mod tell;

pub(crate) use run::Ended;
pub(crate) use run::Lending;
pub(crate) use run::Lent;

pub use stop::Stop;
pub use tell::{Told, Why};

/// What the host does with a stopped answer ([`crate::env::RouteFallback::take_over`]).
pub enum TakeOver {
    /// The person has picked no model for it, or the session is on the picked one already.
    Nobody,
    /// The session is written onto the picked model for the rest of the turn.
    Goes(Box<crate::env::RouteSwitch>),
    /// The picked model cannot go on. The turn ends with both reasons.
    Cannot(Told),
}
