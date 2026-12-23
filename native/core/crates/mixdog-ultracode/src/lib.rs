//! The engine of ultracode (ADR 0022): the head writes a script once, and this crate runs it.
//!
//! A script is JavaScript with the functions Claude Code gives its workflows: `agent()`, `parallel()`, `pipeline()`,
//! `phase()`, `log()`, `args` and `budget`, after a literal `meta`. [`Script::read`] checks it without running it, and
//! [`run`] runs it. The crate decides the order of the calls, the limits, whether an answer fits its schema, and what the
//! journal says. Everything outside the script is a [`Host`]: it runs one agent when asked and hears the [`Event`]s.
//!
//! The script has a process of its own, from being checked to its end ([`Engine`], [`serve_stdio`]): the JavaScript engine (Boa)
//! has much native code that a script can send into an endless computation, out of its stack or through all memory, and that must
//! never be more than the end of one run. On the core's side is everything that decides: which agent works, the budget, the
//! limits, the journal. The agents are futures of [`run`] itself, so dropping it (or cancelling its token) drops every one of
//! them, and ends the process.

mod child;
mod depth;
mod engine;
mod host;
mod journal;
mod run;
mod schema;
mod script;
mod values;
mod watch;
mod wire;
mod worker;

pub use child::Engine;
pub use host::AgentAnswer;
pub use host::AgentCall;
pub use host::AgentFailure;
pub use host::Event;
pub use host::Host;
pub use journal::Entry;
pub use journal::FileJournal;
pub use journal::Journal;
pub use journal::Outcome;
pub use mixdog_spawn::owned::OwnedCommand;
pub use run::Limits;
pub use run::Run;
pub use run::RunError;
pub use run::run;
pub use script::Meta;
pub use script::Phase;
pub use script::Script;
pub use script::ScriptError;
pub use worker::serve_stdio;
