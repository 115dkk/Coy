---
status: accepted (2026-12-20)
---

# Users add prompt text per model family and per model

Before the harness work goes further, the owner requires (2026-12-20) that users can add their own prompt text at two scales: per model family (Claude, GPT, Gemini and so on) and per model (Opus, Sonnet, or one version). Today the only per-model hook is `rules/routes/*.md` in the install tree: it ships empty, can only add text, matches `providers:` and `models:` frontmatter (`mixdog-core/src/run_host/rules.rs`), and no user can reach it. Coy also reads **prompt layers** from the data directory, `<data>/prompt-layers/*.md`, with the same frontmatter plus a `families:` key. Matching layers are appended to the base rules (BP1) after the shipped route rules: family layers first, then model layers, so the more specific text comes last.

## Rules

- A **model family** is the vendor line of the model id (`claude-*`, `gpt-*` and the o-series, `gemini-*`, `grok-*`, `deepseek-*`, and so on), read from a data-driven prefix table. It does not depend on the provider route (`anthropic-oauth`, `openai`, a custom route).
- `models:` takes the existing glob patterns: `claude-opus-*` for a line, `claude-opus-5-5` for one version.
- BP1 is composed again when the model changes in the middle of a conversation; a new cache chain starts at that point anyway. This also fixes upstream's stale edit rule after a GPT↔Claude switch.
- A key takes a one-line list (`[claude, gpt]` or `claude, gpt`) or a YAML block list. A key that is present but lists nothing matches no model, and a layer whose frontmatter never closes is skipped, so a mistake in a layer never spreads it to every model.
- Layers only add text. Removal markers belong to the harness profile work of ADR 0006. Layers never change approvals, sandboxing or budgets.
- The context inspection view should list the layers that applied to a request. That is deferred: the view splits BP1 at level-one headings and knows no files, so until it does, a layer that starts with a `# ` heading shows as its own entry.
- Layers are plain files; a settings screen may edit them, and never becomes the only way to.

## Amended during implementation (2026-12-20)

- The folder is `<data>/prompt-layers`, not `<data>/prompts`: the scheduler already keeps its prompt files in `<data>/prompts` (`<name>.md`, no frontmatter), and reading them as layers would have put every schedule prompt into every conversation.
- The switch rebuild finds BP1 by the previous route's shipped rules, alone or followed by layers, so a layer edited since the prompt was composed does not stop it. It leaves out what the composition leaves out (denied tools, and `worktree` in a readonly thread). A thread composed with denials the route change cannot see keeps its BP1 until the next full rebuild.
- Layer files are read only when they are regular files; a link or a named pipe in the folder is passed over.

## Amended after merging Mixdog 1.5.8 (2026-12-21)

Upstream's 1.5.8 added a harness configuration with three neighbours of the prompt layers. Coy keeps all of them, and keeps the layers:

- **Rule overrides and custom system rules** (`<data>/rules/`): a user's copy of a shipped rule file is read in its place, and rules the user adds join the shared rules. They change the shipped part of BP1; the layers still follow it, family layers then model layers.
- **Model rules** (`rules/models/*.md`, the user's in `<data>/rules/models/`): text matched by provider, model, response language and role, sent as a tail reminder near the end of the conversation, not in BP1. A layer is the place for standing instructions that should sit in the cached prefix; a model rule is the place for a short reminder the model should read last. Model rules have no `families:` key; a family is written there as a model pattern (`claude-*`).
- The switch rebuild finds the previous BP1 by its shipped part with the user's overrides applied, so an override does not hide the block either.

Removal of shipped text, which this ADR left to ADR 0006, now exists as a rule override; ADR 0006's profiles remain the place for a model-wide choice of prompt slices.

## Amended with the settings page (2026-12-22)

- The desktop edits the layers under Settings, Model instructions. The core lists, saves, deletes and matches them (`instructions/listPromptLayers`, `savePromptLayer`, `deletePromptLayer`, `matchPromptLayer`), so the program that composes the prompt is also the one that reads the keys; the page never parses a file.
- A new key, `enabled: false`, switches a layer off without losing its text. A present key with any other value than `true` is off too, as mistakes fail closed.
- The page writes the four known keys anew and keeps every other line of the frontmatter. A save names the revision it read, so a file that was changed elsewhere is not overwritten.
- The name a person gives a layer is its file name, in any script. It still decides the order within a group.

## Amended with the tab for the base instructions (2026-12-25)

The working rules that Coy ships looked hard-coded to the owner. The page is called Instructions now and has two tabs: Base instructions, with the shipped rules, and Model instructions, with the layers.

- The first tab shows the shared rules, `lead/LEAD.md` and `agent/AGENT.md`, each under a title for people; a changed one is a rule override and one of the person's own a custom system rule, both of which the core had since Mixdog 1.5.8. The texts of single agents stay on the page Agents. `90-bot-mode.md` and Mixy's text are left out, since Coy shows no bots, and so is the model rule for Opus 5.5.
- `lead/identity.md`, and the line that Anthropic's server demands from its sign-in, are shown and cannot be changed there.
- Unlike a layer, a changed rule does not reach an open conversation with a change of its model: the switch rebuild finds BP1 by the shipped part as it reads now, and does not recognize one that was composed before the change. That conversation then also keeps the layers and the edit rule of its previous model until its prompt is rebuilt, for example after a compaction.
- The core keeps no trace of the shipped text that an override was made from, so the page cannot say that an update brought another one. It would need the digest of that text beside the override.
