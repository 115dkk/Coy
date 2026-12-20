# Prompt layers

Prompt layers add your own text to the model's base rules, for a model family
(Claude, GPT, Gemini, ...) or for one model. They are plain Markdown files;
until the desktop settings screen can edit them, you manage them as files.
See [ADR 0011](adr/0011-user-prompt-layers-per-family-and-model.md).

## Where the files go

Put `.md` files in the `prompts` folder of the data directory:
`<data>/prompts/*.md`. Each `.md` file there is one layer; other files are
ignored.

Caution: schedules read their prompt files from the same folder
(`<name>.md`). Such a file has none of the keys below, so it is also read as a
layer for every model.

A conversation's prompt takes the layers when it is composed, and a switch to
another model swaps in the new model's layers. An edited layer reaches new
conversations; a conversation already open keeps the text it was composed
with until its prompt is rebuilt (after a compaction, for example), and after
such an edit a model switch may leave its layers as they were.

## Choosing the models

A layer can start with frontmatter that names the models it is for. There are
three keys. Write each as one line of comma-separated items, with or without
brackets:

- `families:` model families: `claude`, `gpt` (also the o-series and Codex),
  `gemini`, `gemma`, `grok`, `deepseek`, `qwen`, `glm`, `kimi`, `mistral`,
  `llama`. The family comes from the model id, whichever provider serves it.
- `models:` model ids, where `*` stands for any run of characters:
  `claude-opus-*` for a line, `claude-opus-5-5` for one version. A pattern
  matches the whole id or its last `/` segment; write `*claude-opus-*` to also
  match an id with a vendor prefix, such as `us.anthropic.claude-opus-5-5`.
- `providers:` provider ids, such as `anthropic` or `openai`.

A layer applies when every key it gives matches. A layer without these keys
applies to every model. A YAML list on the lines after a key is not read: the
key counts as empty, and the layer then applies to every model.

## Order

Layers come after the bundled rules, from the general to the specific:

1. layers that give neither `families` nor `models`;
2. layers that give `families` but not `models`;
3. layers that give `models`.

Within each group, layers keep file-name order, so a number in front of the
name (`10-`, `20-`) orders them.

## Examples

`<data>/prompts/20-claude.md`, for every Claude model:

```markdown
---
families: [claude]
---
Answer in short paragraphs, and name the file before showing code.
```

`<data>/prompts/30-opus.md`, for the Opus line only:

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

## Seeing them

The context view (`/context`) splits the base rules at level-one headings.
Start a layer with one (`# Claude notes`) to see it as its own entry there.
