//! The engine of ultracode (ADR 0022): the head writes a script once, and this crate runs it.
//!
//! A script is JavaScript with the functions Claude Code gives its workflows: `agent()`, `parallel()`, `pipeline()`,
//! `phase()`, `log()`, `args` and `budget`, after a literal `meta`. [`Script::read`] checks it without running it, and
//! [`run`] runs it. The crate decides the order of the calls, the limits, whether an answer fits its schema, and what the
//! journal says. Everything outside the script is a [`Host`]: it runs one agent when asked and hears the [`Event`]s.
//!
//! The JavaScript engine (Boa) lives on a thread of the run's own, because it cannot move between threads and a script may
//! compute for longer than a runtime worker may be held. The agents are futures of [`run`] itself, so dropping it (or
//! cancelling its token) drops every one of them, and the thread ends when it next looks.

mod depth;
mod engine;
mod host;
mod journal;
mod run;
mod schema;
mod script;
mod values;

pub use host::AgentAnswer;
pub use host::AgentCall;
pub use host::AgentFailure;
pub use host::Event;
pub use host::Host;
pub use journal::Entry;
pub use journal::FileJournal;
pub use journal::Journal;
pub use journal::Outcome;
pub use run::Limits;
pub use run::Run;
pub use run::RunError;
pub use run::run;
pub use script::Meta;
pub use script::Phase;
pub use script::Script;
pub use script::ScriptError;
