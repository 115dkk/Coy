---
status: accepted (2026-12-20)
---

# Users add prompt text per model family and per model

Before the harness work goes further, the owner requires (2026-12-20) that users can add their own prompt text at two scales: per model family (Claude, GPT, Gemini and so on) and per model (Opus, Sonnet, or one version). Today the only per-model hook is `rules/routes/*.md` in the install tree: it ships empty, can only add text, matches `providers:` and `models:` frontmatter (`mixdog-core/src/run_host/rules.rs`), and no user can reach it. Coy also reads **prompt layers** from the data directory, `<data>/prompts/*.md`, with the same frontmatter plus a `families:` key. Matching layers are appended to the base rules (BP1) after the shipped route rules: family layers first, then model layers, so the more specific text comes last.

## Rules

- A **model family** is the vendor line of the model id (`claude-*`, `gpt-*` and the o-series, `gemini-*`, `grok-*`, `deepseek-*`, and so on), read from a data-driven prefix table. It does not depend on the provider route (`anthropic-oauth`, `openai`, a custom route).
- `models:` takes the existing glob patterns: `claude-opus-*` for a line, `claude-opus-5-5` for one version.
- BP1 is composed again when the model changes in the middle of a conversation; a new cache chain starts at that point anyway. This also fixes upstream's stale edit rule after a GPT↔Claude switch.
- Layers only add text. Removal markers belong to the harness profile work of ADR 0006. Layers never change approvals, sandboxing or budgets.
- The context inspection view lists the layers that applied to a request.
- Until the desktop settings screen can edit them, layers are plain files.
