---
status: accepted (2026-12-22)
---

# Ultracode: the head writes a script, and the core conducts sub-agents by it

Coy inherits good sub-agents from Mixdog: the head calls the `agent` tool, each child works in a session of its own, and its answer comes back. The head is the conductor, turn by turn, and every answer passes through its context. The owner asked (2026-12-22) for ultracode beside that: the technique of Claude Code, where the head writes a script once and the program runs it. Loops, fan-out, stages and checks are code, so they do not depend on the head remembering them, and only the script's result returns to the head.

The owner's requirements:

- It is a feature of its own, not a change to the sub-agents.
- Models other than Claude do not know the technique. While ultracode is used, the system prompt gets a guide to the syntax and the person's directives, in the cached part. The guide goes to every model but Claude. A directive goes to all models or to chosen ones. The person can write both.
- All of it is for the head only. Sub-agents, ultracode's own included, cannot hand work on, and their prompts carry none of these texts.

## Decisions

1. **The tool is `ultracode`, for the head alone.** It joins `AGENT_DENIED_TOOLS`, which is enforced when tools are listed and when they are called; `agent` is there already, so a script's agents can delegate in neither way. It is not called a workflow: in Mixdog that word means the head's rules of work.
2. **Scripts are JavaScript with the functions Claude Code has:** `agent()`, `parallel()`, `pipeline()`, `phase()`, `log()`, `args`, `budget` and a literal `meta`. Claude then needs no guide, scripts written for one work in the other, and every coding model knows the language. What Coy does not have (nested workflows) says so.
3. **Boa runs them, inside the core.** The core had no JavaScript engine and ships no Node. Boa is Rust, needs no C compiler and gives a script nothing it is not handed: no files, no network, no modules, no timers. A script reaches the world only through its agents, whose calls pass the usual hooks, auto mode and approvals. `Date.now()`, `new Date()` without an argument and `Math.random()` throw, because a run that resumes must decide as it did before. Loops, recursion and the size of values are bounded.
4. **A run is background work.** The call returns the run's id at once. Phases, agents and log lines are events the desktop shows, the person can stop a run, and its end reaches the head as other background work does. Each run keeps its script and a journal of the agents' answers in the data folder; a run that starts again from them takes the answers of the calls that are the same up to the first that is not, and asks anew from there.
5. **`agent()` starts an ordinary sub-agent** with its own session, model, effort and, if asked, worktree. A `schema` makes the answer data: the agent is told to end with one JSON value, the core checks it against the schema, and tells the agent what was wrong for a bounded number of times. An agent that fails or is stopped answers `null`, so a script keeps what the others found.
6. **It is on when the person says so.** A switch beside the composer turns it on for a session, the word "ultracode" (or "울트라코드") in a message does the same, and a setting makes it the default for new tasks. While it is off, neither the tool nor the texts are in the request.
7. **The texts sit in the head's block of the system prompt,** beside the orchestration mode, in the part providers cache. When ultracode is turned on in the middle of a conversation, the head is told once with a reminder that carries the same texts, and the prompt takes them in at the next cold point, as every other changed setting.
8. **Bounds:** a run has 8 agents at work at once and at most 1,000 in all. The settings can lower both, and raise the first to 16. `budget` reads the tokens the run spent and a limit the head or the person gave; past the limit `agent()` throws.

## Considered

- **QuickJS** (`rquickjs`): faster and smaller, but C code in the core on three platforms. A script waits for models almost all of its time.
- **Node or Bun as a child process:** needs a runtime the release does not have, and a sandbox we would have to build.
- **A format of our own (JSON or YAML steps):** no model knows it, and loops until a condition holds are what the technique is for.
- **Letting sub-agents run scripts:** refused by the owner. One conductor keeps the cost and the prompt small.
