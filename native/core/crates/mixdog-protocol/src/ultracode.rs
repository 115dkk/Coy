//! Ultracode's own words (ADR 0022): what the core tells a model, and the agents of a script, where the person wrote nothing.
//! The Settings page shows the guide, so there is one copy of it.

/// The syntax of a script and when to write one, for the head of a session (`ultracode.guide`).
pub const GUIDE: &str = include_str!("ultracode/guide.md");

/// What a Claude model gets in the guide's place, because it knows the technique.
pub const CLAUDE_NOTE: &str = "Ultracode is on in this session: the `ultracode` tool runs the scripts you know as workflows (`action: \"run\"` with \
`script`, `args` and `budget`), and the result reaches you as a message when the run ends. What differs: there is no `workflow()`, `agentType` takes only \
the names of the user's own agents, and `effort` takes the levels the model has.";

/// The last paragraph of the prompt of every agent a script starts.
pub const AGENT_NOTE: &str = "Your last message goes to a script as data, not to a person. Put the whole answer in it and nothing else: no greeting, no \
status lines, no account of what you did unless that was asked for.";
