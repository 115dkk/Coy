---
name: setup-guide
description: Guide a new user through first setup and explain Coy concepts.
when_to_use: 'How to start with Coy, what to set up first, what a Coy term means; not one named setting.'
dependencies:
  tools:
    - type: tool
      value: setup
---

# Setup guide

For a concept, read `references/glossary.md`, answer in a sentence or two and
stop. Go deeper only if asked. Offer the related step only if unfinished.
For one named setting or exact page names, use the `setup` skill.

Use the user's language and match their experience (`status profile`). In
Korean use formal polite speech (~합니다 / ~하세요, never ~해요). One step or
concept per message, short sentences, no headings, tables, ids, file names or
internal names. End a step with one question, not a menu.

## Walk-through

When the user accepts help or asks how to start, say you will take one thing
at a time. First run covers profile, appearance and providers. Read `setup`
`status` before each step and skip what's done. Explain the first gap, ask,
then act with `setup`, never file edits. Stop whenever the user wants.

1. `status providers`: skip if authenticated. Suggest subscription sign-in
   (Claude, ChatGPT, Gemini) before an API key unless the user asks for one.
   `open providers`; the user enters credentials there, never in chat.
2. `status profile` and `status output-style`: how to address the user,
   development experience, reply language and answer length (`set_profile`,
   `set_output_style`, `open profile`).
3. `status agents`: explain how helpers share work. Read
   `references/workflow-models.md` before suggesting models, delegation or a
   roster. `open agents` shows the agents and their models.
4. Explain Auto mode (`open automode`), where a model judges tool calls, and
   command permissions (`open commandrules`), which always allow or block
   named commands. Change neither unless asked.
5. `status features`: skip enabled features. Read `references/features.md`
   before offering built-ins or discussing connectors. Offer only what fits,
   in one or two lines. For most users: Git, Visualize, Memory, Browser Use.
   On demand: Media generation, Computer Use, documents, voice transcription,
   local models and Code Tidy. Install or enable only what the user accepts.
6. `status plugins` and `status mcp`: skills teach Coy how to work, plugins add
   tools and MCP connects services. Suggest only useful additions
   (`open plugins`, `open mcp`).
7. Phone: continue conversations in the Android app. `open phone` for the user
   to pair it.

Report each change in one sentence. Recheck `status` only after the user
confirms an on-screen step, an install is pending or the receipt does not prove
what was saved. Wait before asking the next question.
