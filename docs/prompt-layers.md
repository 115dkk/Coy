# Prompt layers

Prompt layers add your own text to the model's base rules, for a model family
(Claude, GPT, Gemini, ...) or for one model. Write them in the desktop app
under Settings, Instructions, on the tab Model instructions. They are plain
Markdown files, so you can also edit them with any editor; the page shows what
the files say. The base rules themselves are on the tab beside it (see
[below](#the-base-rules)).
See [ADR 0011](adr/0011-user-prompt-layers-per-family-and-model.md).

## Where the files go

Put `.md` files in the `prompt-layers` folder of the data directory:
`<data>/prompt-layers/*.md`. Each regular `.md` file there is one layer; other
files, links and subfolders are passed over. (Schedules use `<data>/prompts`;
files there are never layers.)

A conversation's prompt takes the layers when it is composed, and a switch to
another model swaps in the new model's layers as they read at that moment. An
edited layer reaches new conversations at once; a conversation already open
keeps the text it was composed with until its prompt is rebuilt (after a
compaction, for example) or its model changes.

## Choosing the models

A layer can start with frontmatter that names the models it is for. There are
three keys:

- `families:` model families: `claude`, `gpt` (also the o-series and Codex),
  `gemini`, `gemma`, `grok`, `deepseek`, `qwen`, `glm`, `kimi`, `mistral`,
  `llama`. The family comes from the model id, whichever provider serves it.
- `models:` model ids, where `*` stands for any run of characters:
  `claude-opus-*` for a line, `claude-opus-5-5` for one version. A pattern
  matches the whole id or its last `/` segment; write `*claude-opus-*` to also
  match an id with a vendor prefix, such as `us.anthropic.claude-opus-5-5`.
- `providers:` provider ids, such as `anthropic` or `openai`.

Write a key's items on its own line, with or without brackets
(`families: [claude, gpt]` or `families: claude, gpt`), or as a YAML list under
it:

```markdown
---
families:
  - claude
  - gpt
---
```

A layer applies when every key it gives matches. A layer without these keys
applies to every model. Mistakes fail closed: a key that is present but lists
nothing (`models: []`, or `families:` with no list under it) matches no model,
and a layer whose frontmatter has no closing `---` is skipped.

`enabled: false` switches a layer off and keeps its text; the switch on the
settings page writes it. Any other value than `true` counts as off.

## Order

Layers come after the bundled rules, from the general to the specific:

1. layers that give neither `families` nor `models`;
2. layers that give `families` but not `models`;
3. layers that give `models`.

Within each group, layers keep file-name order, so a number in front of the
name (`10-`, `20-`) orders them.

## Examples

`<data>/prompt-layers/20-claude.md`, for every Claude model:

```markdown
---
families: [claude]
---

Answer in short paragraphs, and name the file before showing code.
```

`<data>/prompt-layers/30-opus.md`, for the Opus line only:

```markdown
---
models: [claude-opus-*]
---

Before a large change, list the files you will touch.
```

## What layers do not do

Layers only add text to the prompt. They never change approvals, sandboxing
or budgets: a layer that asks for a tool the conversation may not use does not
give it that tool. Text inside a `<!-- tools: name -->` block is kept only
when the conversation may call that tool, as in the bundled rules.

Layers reach every conversation that carries the base rules: the Lead, agent
mode and workers with tools. A tool-free role, and a profile that skips the
agent rules, carry no base rules and so no layers.

## Seeing them

The context view (`/context`) splits the base rules at level-one headings.
Start a layer with one (`# Claude notes`) to see it as its own entry there.

## The base rules

The tab Base instructions lists the rules that Coy ships in `src/rules`: the
shared ones, those of the model you talk to and those of every sub-agent. A
rule you change is saved as `<data>/rules/<folder>/<name>.md` and read in place
of the shipped one; "Reset to defaults" deletes that copy. A rule of your own
is a `user-*.md` file in `<data>/rules/shared` and follows the shipped rules,
before any layer. What you switch off is kept in `<data>/harness.json`.

A new conversation takes a change at once. A conversation already open keeps
its text until its prompt is rebuilt: after a compaction, or at the first
message after the provider's prompt cache has run out. A switch to another
model does not bring a changed rule in, and in a conversation that was open
when the rule changed, the new model's layers wait for the rebuild too.

"Show the whole prompt" gives the prompt that a new conversation starts with on
the default model, put together by the code that also composes the real one.
