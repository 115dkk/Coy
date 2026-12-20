---
status: accepted (2026-12-20); tier assignments are a hypothesis until measured
---

# Each model gets a harness profile, not just a different prompt

Upstream cannot vary the system prompt per model in practice: `compose_session_prompt` receives the provider and model, but the per-model rule files (`rules/routes/*.md`) ship empty, can only append text, are read only from the install tree, and no user setting reaches them; tool schemas (about 22 KB eager for the Lead) are compiled in. The Freehand paper (arXiv 2612.02442, 2026-12-01) found that removing a harness's presets (prescriptive prompt, dedicated tools, fixed timeouts, threshold compaction) raised frontier models by 5.1 points on average at 49% lower cost, while lower-tier models (GPT-6 Sol, Claude Sonnet 5.5, DeepSeek V4.1 Flash) lost 5.1 to 6.7 points on Terminal-Bench 4. Coy therefore resolves a **harness profile** per (provider, model) that decides the prompt slices, the eager tool surface, the timeout policy, the context policy and the tail reminders together.

## Rules

- Two profiles at first. **guided** is today's behaviour and the default for every model not in the tier table. **lean** keeps one eager shell tool with a model-chosen timeout, leaves sub-agents, the browser, MCP, memory and skills reachable on demand, lets the model manage its own context with a per-turn meter (context size, tokens and cached share, cost, elapsed time), and summarizes automatically only when the context would overflow.
- The tier table ships with Coy and is set by running the repository's Terminal-Bench 2.1 harness per (model, profile); users override it per model in config or `~/.coy/profiles/`.
- The paper does not show that longer prompts help weak models; a third, heavier profile is added only if measurements justify it.
- Approvals, sandboxing and budgets stay the same under every profile. Turn review and Undo keep working because they rely on worktree snapshots (`turn-worktree-snapshots-v1`), not on typed edit tools; whether approval policy applies to commands funnelled through the shell is checked during implementation.
- A model switch mid-conversation recomposes the rule block (it already starts a new cache chain). This also fixes upstream's stale edit rule after a GPT↔Claude switch.
- Terminal-Bench measures headless, single-agent use only; sub-agent work and interactive use are evaluated separately.

## Touch points

`Plan::of` and `compose_session_prompt` (`mixdog-core/src/run_host/prompt_session.rs`), `rules.rs` (markers that remove as well as add, rule files in the data directory, recomposition on model switch), prompt settings and change notices (`mixdog-core-prompt`), config normalizers (`presets.rs`, `exec/profile.rs`, custom `modelOverrides`), a tier hint in the model catalog, and data-driven `tail_rules.rs`.
