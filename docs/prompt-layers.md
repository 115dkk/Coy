# Prompt layers

Prompt layers add your own text to the model's base rules, for a model family
(Claude, GPT, Gemini, ...), for one model, or for every model. Write them in
the desktop app under Settings, Instructions: those for some models on the tab
Model instructions, those for every model on the tab Global instructions, where
the base rules themselves are as well (see [below](#the-global-instructions)).
They are plain Markdown files, so you can also edit them with any editor; the
page shows what the files say.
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

A layer can start with frontmatter that names the models it is for, with three
keys:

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
applies to every model, and stands among the global instructions. Mistakes fail closed: a key that is present but lists
nothing (`models: []`, or `families:` with no list under it) matches no model,
and a layer whose frontmatter has no closing `---` is skipped.

`enabled: false` switches a layer off and keeps its text; the switch on the
settings page writes it. Any other value than `true` counts as off.

## A skill in place of the text

`skill:` names a skill whose text the model gets in place of the layer's own:

```markdown
---
families: [claude]
skill: plugin:good-korean-claude:korean-style
---
```

The value is the key that the settings page writes (`plugin:<plugin id>:<name>`
for a skill of a plugin), or the bare name of a skill. The text is read when the
prompt is composed, so an update of the plugin reaches the next conversation.
The layer's own text stays in the file and is not sent. If the skill is not
there, the layer sends nothing, and the page says so.

## Plugins for some models only

`plugins:` holds plugins to the models of the layer:

```markdown
---
families: [claude]
plugins: [good-korean-claude]
---
```

A plugin that a layer names works with the models of that layer and with no
other: its skills, its MCP servers and its hooks. When several layers name it,
one that matches is enough. A plugin that no layer names works with every model.
While a layer is switched off, its plugins work with no model; delete the layer,
or take the plugin out of it, to have it with every model again.

The switch of the plugin, its project scope and the agents it is allotted to
hold as well. An agent goes by its own model. When the model of a conversation
changes, the plugins change with the next request; a changed layer counts from
the next conversation, or from the next change of the model. `/name` in the
message field loads a skill whatever the model is.
See [ADR 0046](adr/0046-instructions-of-a-model-can-be-a-skill-and-bring-plugins.md).

## Base instructions for some models only

`base-off:` leaves base instructions out for the models of the layer, and
`base-on:` gives them some that are switched off for all:

```markdown
---
families: [claude]
base-off: [outputStyle/chosen, shared/50-skills]
base-on: [layer/house-style]
---
```

On the page this is "Change base instructions" in the form of a model's
instructions. It keeps only what differs from the global switches, so everything
else follows a later change there.

What can be switched: the shared rules (`shared/<name>`, your own among them),
the rules for talking with you (`role/lead`) and for sub-agents (`role/agent`),
the output style (`outputStyle/chosen`), and a layer for every model
(`layer/<its name>`). Any other key counts for nothing, and a layer for every
model cannot switch anything itself.

When several layers apply, each changes what the ones before it left, in the
[order](#order) below, so the most specific one decides. A layer that is
switched off switches nothing. A layer may consist of switches alone.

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

Layers add text to the prompt and hold plugins to models. They never change
approvals, sandboxing or budgets, and switch no plugin on: a layer that asks for a tool the conversation may not use does not
give it that tool. Text inside a `<!-- tools: name -->` block is kept only
when the conversation may call that tool, as in the bundled rules.

Layers reach every conversation that carries the base rules: the Lead, agent
mode and workers with tools. A tool-free role, and a profile that skips the
agent rules, carry no base rules and so no layers.

## Seeing them

The context view (`/context`) splits the base rules at level-one headings.
Start a layer with one (`# Claude notes`) to see it as its own entry there.

## The global instructions

The tab Global instructions has what every model gets.

- Your own texts: the layers for every model, and rules of your own
  (`<data>/rules/shared/user-*.md`), which follow the shipped rules, before any
  layer.
- The output style: one text with four kinds of default. A text that you change
  is saved as `<data>/output-styles/own.md` and sent as it stands. Switched off,
  no style is sent.
- The rules that Coy ships in `src/rules`: the shared ones, those of the model
  you talk to and those of every sub-agent. A rule you change is saved as
  `<data>/rules/<folder>/<name>.md` and read in place of the shipped one;
  "Reset to defaults" deletes that copy.

What you switch off is kept in `<data>/harness.json`; the switch of a layer is
the `enabled:` key of its file.

A new conversation takes a change at once. A conversation already open keeps
its text until its prompt is rebuilt: after a compaction, or at the first
message after the provider's prompt cache has run out. A switch to another
model brings the shared rules and the layers of that model, with what they
switch on and off. The rules of a role wait for the rebuild. A changed output
style is told to the model with the next message.

"Show the whole prompt" gives the prompt that a new conversation starts with on
the default model, put together by the code that also composes the real one.
