# Context efficiency

Mixdog manages context throughout a task: which instructions are loaded, how
evidence is retrieved, how results are returned, and what is carried into the
next request or session.

Three effects are distinct: **smaller prompts**, **less repeated work**, and
**cheaper reuse of cached input**. A provider cache hit can reduce input cost
without reducing the number of tokens occupying the context window. The
nine layers below address different parts of that problem.

## 1. Lightweight system instructions

Shared and role-specific rules are refined to express operating requirements
without redundant guidance. Instructions direct the agent toward decisive
evidence, the appropriate dedicated tool, and independent actions in parallel,
rather than repeated exploration.

This layer addresses the size and clarity of the instructions themselves.
Section 7 covers which instructions are loaded and when.
There is no single fixed prompt size: workflow, profile, tools, and approved
memory change what a session needs.

Implementation: [prompt composition](../native/core/crates/mixdog-core-domains/src/domains/instructions.rs).

## 2. Purpose-built, bounded tools

File lookup, text search, structural navigation, reading and editing
have dedicated tools. The agent can request file paths or match locations
without full contents, read selected ranges, and batch independent inputs.
Result limits and pagination keep broad queries from flooding the context.

Session read caches reuse unchanged reads; scoped caches reuse eligible
search and graph queries. File-state checks and invalidation after writes
keep cached answers tied to the files they describe.
Execution caching saves repeated work, but does not necessarily shorten the
returned text. Tool-result reduction is covered separately in section 9.

Implementation: [read cache](../native/core/crates/mixdog-tools/src/fs/read_state.rs),
[scoped cache](../native/core/crates/mixdog-agent/src/cache_scope.rs).

Repeated-call references use these same cache checks and must identify a
result already delivered to the current loop. A matching call signature
alone is not evidence that its result is current. Read entries validate
file stat tuples; scoped entries retain path invalidation and a 30-second
TTL. Native search watcher events invalidate affected results across
sessions. If grep/glob reports `cacheSafe: false` (for example, an
unwatchable search scope), neither its local result cache nor the session
cache may retain that result, even when the scan is complete. Concurrent
subscribers inherit the same cache-safety outcome. The single-file grep
rescue also bypasses session caching because it establishes no watcher.

Scoped caching remains eventually consistent: an unreported external
change can remain invisible until an existing cache entry expires. The TTL
is a fallback bound, not an instantaneous filesystem snapshot. Retaining
watcher invalidation plus bounded expiry avoids recursively scanning the
whole tree on every cache lookup; merely shortening the TTL would still
leave a stale interval while adding repeated search work. Exact file
contents should be obtained through the stat-validated read path.

## 3. Built-in ast-grep and AST-based code graphs

The Rust-based `mixdog-graph` engine embeds tree-sitter and ast-grep. It
extracts code structure from parsed syntax, so the model does not need to
infer that structure from repeated file reads or keyword matches.

- Outlines show declaration kinds, exports, signatures, and nested members.
- Symbol queries locate declarations and identifier references; names found
  only in comments are not identifier references.
- Callers and callees use parsed call sites.
- Import relationships support dependency and change-impact navigation.
- The installable [Code Tidy](code-tidy.md) capability also uses the embedded
  engine for structural rule checks and supported rewrites.

The engine parses 31 languages and extracts symbols and imports for 24.
Parsing support does not imply identical extraction or call-resolution
coverage in every language. Structural analysis does not replace a
whole-program type checker or establish how code will behave at runtime.

Parsed graphs and call-site data are cached separately. Queries return the
requested outlines or relationships, not the full index, reducing both
repeated analysis and the amount of code the model needs to read.

Implementation: [native dependencies](../native/mixdog-graph/Cargo.toml),
[graph tool interface](../native/core/crates/mixdog-tools/src/code_graph/mod.rs).

## 4. Provider-aware prompt caching

Stable shared policy, profile and tool catalogs, workflow and role rules,
and approved memory are separated from changing session and project state.
Keeping stable material ahead of volatile content helps avoid invalidating
an otherwise reusable prompt prefix.

The runtime adapts to provider capabilities: explicit cache breakpoints,
stable prompt-cache keys, managed cache objects, or tracking cache usage
reported by providers that cache automatically. Availability, retention,
and cache hits depend on the provider.

Where supported, this can reduce repeated processing and input cost.
Cached tokens still count toward the model's context limit, and a cache hit
is not guaranteed on every request.

Implementation: [cache strategy](../native/core/crates/mixdog-core/src/run_host/session_cache_opts.rs),
[prompt layers](../native/core/crates/mixdog-core-domains/src/domains/instructions.rs).

## 5. Structured compaction for continuing work

Compaction builds a handoff organized around the task: goals, constraints,
progress, decisions, next steps, and relevant files. It combines that
handoff with the latest user request and a bounded record of recent
execution, so the next request contains more than a free-form summary.

Summary generation uses a dedicated request with low reasoning effort and
fast mode requested where supported. Large histories can be processed in
batches sized to fit the summarizer's input budget. The resulting context
preserves protected instructions and pairs each retained tool call with its
result. Recently loaded skill instructions are retained in full when they
fit, or remain available to reload.

The latest request and complete handoff take priority over the reduction
target. If mandatory context cannot fit within the allowed budget,
compaction reports an error instead of silently cutting it. Summarization
still costs time and tokens; it does not preserve every detail of the
original conversation.

Implementation: [compaction runner](../native/core/crates/mixdog-agent/src/compact/compactor.rs),
[handoff structure](../native/core/crates/mixdog-agent/src/compact/summary.rs).

## 6. The prompt cache of a resting conversation

A long conversation is cheap while the provider still holds its prompt cache
and costs the full price once when it does not
([ADR 0026](adr/0026-the-prompt-cache-is-shown-kept-and-its-loss-used.md)).
This concerns the head of a session and plain chats; delegated agents, bots,
headless runs and heartbeats keep the older rules described below.

**Until when it lives** is worked out in one place, from what the provider's
usage proved or else from the lifetime the route declares, and says which of the
two it is: `live` with its end, `gone` with the reason, `unknown` where the
provider names no lifetime, `none` before the first request. Clients get it with
the context figures, the head in the answer of `session` `status`. It is never
put into a request: whatever changes from request to request destroys the entry
it would describe.

**Before the end** something is done when a chosen share of the lifetime is left
(`agent.promptCache.share`, 10 percent, 2 to 20). By default the last request is
repeated with one token of output, which changes nothing of the conversation.
That goes on while a turn waits for a tool, an approval or an answer, and ends
before the turn's next request leaves. It stops where it has cost what one loss
costs: 19 refreshes of an hour or 11 of five minutes at Anthropic's prices. A
conversation in the archive is not refreshed. Only
providers with such a request can be kept, which is Anthropic. Whoever sets
`before` to `summary` gets a summary written on the warm cache and held instead.
It takes the history's place only when somebody comes back after the end.

**When the entry is gone** before a turn begins (its lifetime ran out, or the
provider, model or account changed), sending everything again costs the full
price once whatever is done. `whenGone` says what happens. `leave`, the default, sends the
conversation as it is. `summarise` puts a summary in the history's place, from
20 000 tokens on. `headEdits` lets the head take out of its own
context what it no longer needs:

- It happens inside the turn, after the person's message is stored and shown and
  before its first request, for messages a person typed, from 20 000 tokens on
  and when at least a quarter of the conversation could go.
- The head does not read the conversation for it. It gets the waiting message,
  the last exchange and a list of the larger tool results, tool inputs and
  answers of its own, and may look at any of them, take it out, or leave a note
  in its place. These are requests of their own on its provider and model with
  low effort and no cache marker, at most six and a minute in all.
- What the person said, instructions, summaries, the last exchange, open calls
  and anything with a picture are never offered, nor is a part whose original is
  not in the stored history word for word.
- Without the head's explicit end nothing is taken out: a failed request, the
  limits and the person's Stop leave the conversation whole. That Stop ends the
  edit and not the message.
- Only what the model is sent changes. The transcript stays, a `contextEdit` row
  lists what went, `thread/contextEdit/undo` puts it back, and the head reads a
  part again with `session` `read-context`. A copy of the conversation starts
  with everything put back.

A context somebody just shaped (a compaction, a rewind, an edit undone) is left
as it is. After an edit was undone that holds for the next message, however late
it comes. A change of the tools or the instructions also ends an entry, but is
noticed only by the next answer.

**No summary without Auto-compact.** With `compaction.auto` off nothing puts a
summary in the place of a head's history by itself: not the limit, not a change
of the model, not an idle time, not the head's own `session` `compact`. The
button and `/compact` do, because a person asks.

The idle rule of `/autoclear` (`agent.autoClear`) decides for bots, headless runs
and heartbeats, and for a head only how long an entry counts as held on a route
that names no lifetime. It no longer puts a summary in the place of a head's
history after an idle hour. Whoever wants that chooses `whenGone: "summarise"`.

Actual lifetimes and savings depend on the provider and the workload. `/context`
shows the active context, `/compact` compacts by hand.

Implementation: [the settings, the chooser and the status](../native/core/crates/mixdog-ai/src/cache_keep/mod.rs),
[the refreshes](../native/core/crates/mixdog-ai/src/warmer/keep.rs),
[what clients and the head are told](../native/core/crates/mixdog-core/src/run_host/cache_keeper.rs),
[the head's edit](../native/core/crates/mixdog-core/src/run_host/context_edit/mod.rs),
[Auto-compact off](../native/core/crates/mixdog-core-session/src/session/auto_compact.rs).

## 7. On-demand loading and layered prompt management

Available skills and deferred tools are listed in compact catalogs.
Full skill instructions and deferred tool schemas load when needed instead
of placing every optional capability into every initial request. Loaded
instructions can be reused rather than repeatedly inserted unchanged.

Prompt composition also separates shared policy, persistent settings and
catalogs, workflow and role instructions, approved memory, and changing
environment state. This controls what enters the prompt and how it is
arranged; section 1 addresses how concisely each instruction is written.

On-demand loading reduces initial overhead. Once a capability is used, its
loaded instructions, schemas, and results still occupy context.

Implementation: [deferred-tool catalogs](../native/core/crates/mixdog-core/src/run_host/deferred_manifest.rs),
[skill loading](../native/core/crates/mixdog-mcp/src/skill_catalog.rs),
[prompt composition](../native/core/crates/mixdog-core-domains/src/domains/instructions.rs).

## 8. Database-backed long-term memory

Conversation history is stored in a managed local PostgreSQL database rather
than inserted wholesale into each new prompt. The memory system uses pgvector
for semantic retrieval and PostgreSQL full-text indexes for lexical search.
`recall` retrieves relevant prior work. Maintenance summarizes and indexes
history and links duplicates or continuations without promoting generated
summaries into standing instructions.

Standing preferences and constraints are separate, user-curated `memory`
records. Only approved shared and current-project entries are injected as
core memory. The archive can grow without making every historical record a
per-request instruction.

This reduces context overhead rather than eliminating it: core memory and
retrieved history both consume tokens. See [Memory maintenance](memory-cycles.md)
for ownership and history-retention details. Headless `mixdogd exec` does not
load personal memory or prior sessions.

Implementation: [database setup](../native/core/crates/mixdog-services/src/memory/pg/db.rs),
[memory indexes](../native/core/crates/mixdog-services/src/memory/core/index.rs),
[session memory selection](../native/core/crates/mixdog-services/src/memory/core/context.rs).

## 9. Tool-result reduction, deduplication, and offloading

Tool output has its own reduction layer, separate from choosing the right
tool or compacting the conversation:

- **Repeated calls and bodies:** eligible repeated read-only calls can return
  a short reference instead of running again. During context reduction,
  sufficiently large identical result bodies can also be replaced with a
  reference to the first occurrence. Error results are excluded from this
  body-deduplication pass.
- **Large-output offloading:** eligible oversized text is saved to a
  session file. The prompt receives a short preview, the file path, output
  size and line count, and a content hash. The full saved text can be read when
  needed instead of occupying every subsequent request.
- **Per-tool and aggregate budgets:** limits account for tool type and the
  combined output of a batch. Structured results can offload large text
  parts while retaining image parts and the surrounding result structure.

Reduction has safeguards. Offloading replaces text only after the file is
saved and verified; otherwise the original text remains. Short error
messages stay in the prompt so the agent can act on them without another
read. File reads with their own output limits and loaded skill instructions
are exempt from offloading to avoid repeatedly saving and rereading the
same output.

Here, “compression” means less text in the active prompt, not a claim that
all results undergo lossless encoding or AI summarization. Tool-level output
limits may already have shortened a result; offloading preserves the text it
receives, not output omitted before it reaches this layer.

Implementation: [tool execution, reuse and body deduplication](../native/core/crates/mixdog-agent/src/batch.rs),
[output persistence and budgets](../native/core/crates/mixdog-agent/src/offload.rs).

## Reasoning effort

Coy uses the effort you choose for the route, including changes you make
mid-conversation. Tool results do not trigger a new effort decision. See
[ADR 0012: removal of Auto reasoning effort](adr/0012-no-auto-reasoning-effort.md).

## Reading the results

These layers work together; their individual savings are not additive
percentages. Effects vary with the model, provider, task, enabled features,
and amount of repeated or retrieved content. The
[README benchmarks](../README.md#benchmarks) measure complete harness runs
at pinned revisions, not a separate speed or savings guarantee for each
mechanism described here.
