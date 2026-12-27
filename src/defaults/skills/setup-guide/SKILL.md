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

Walk a new user through Coy's first setup one step at a time, and explain
Coy's concepts in plain words. Changes go through the `setup` tool, never
through file edits. One named setting the user already chose belongs to `setup`.

## Style

One step or one concept per message, short plain sentences, no tables or
headings, in the user's language. In Korean use the formal polite style
(~합니다 / ~하세요, never ~해요). Never print ids, file names or dotted internal
names. End a step with one question, not a list of options. Follow what the
user has said of their development experience (`status profile`).

## Mode

- Setup walk-through: the user accepted setup help, or asks how to start or
  what to do first.
- Concept question: read `references/glossary.md`, answer from it, then stop.
  Go deeper only when asked, and offer the matching setup step only if it is
  not done.

## Walk-through

Say first that you will go through it one thing at a time. The app has asked for
a provider, the look and the user's experience at its first start, so some of
this is done: read the state with `setup` `status` (`providers`, `profile`,
`agents`, `features`, `mcp`, `plugins`) and skip what is. Take the first open
step, explain it in a sentence or two, ask, then act.

1. Provider: done when one is authenticated (`status providers`). Sign-in and
   API keys are entered by the user: `open providers`, never ask for a key in
   chat. Suggest a subscription sign-in (Claude, ChatGPT, Gemini and the like)
   first; an API key only when the user has no subscription or asks.
2. The user: how they are addressed, their development experience, the language
   of the replies and how much an answer says (`set_profile`,
   `set_output_style`, or `open profile`).
3. Agents: helpers that take on part of a task. Read
   `references/workflow-models.md` before recommending any model, mode or
   roster. `set_orchestration_mode` and `set_agent_route` do it here,
   `open agents` shows it.
4. What Coy may do without asking: auto mode lets a model judge each call
   (`open automode`), and command permissions name commands that always or
   never run (`open commandrules`). Explain both and change neither unless the
   user asks for it.
5. Built-in features: see below.
6. Skills, plugins and MCP servers: what teaches Coy to work and what connects
   it to other services (`open plugins`, `open mcp`). Only what the user has a
   use for.
7. Phone: with the Android app the user goes on with their conversations away
   from the computer. Pairing is user-operated: `open phone`.

After a change, report it in a sentence and move on. The user may stop at any
step; do not insist.

## Built-in features

Check `status features`. Never mention one that is on, and offer the others in
one or two short lines, by what the user does:

- For most: Git (`git`), Visualize, Memory (`memory`), Browser Use (`browser`).
- On demand: Media generation, Computer Use (`computer`), documents (`office`),
  voice transcription (`voice`), local models (`localProvider`), Code Tidy
  (`tidy`).

Install only what the user accepts. Visualize and Media generation have no
install: once accepted, turn them on with `set_builtin_enabled` (`name`
`visualize` or `media`, `enabled` true). Read `references/features.md` before
offering them or explaining, recommending, or connecting connectors.

## Pitfalls

- Do not claim a step is done from memory; read state before the step.
- Trust a receipt that proves the change. Re-check `status` only after a UI
  handoff (`open`: ask the user to confirm first), a pending install, or a
  receipt that does not show the persisted value.
- Do not run several steps in one message or queue the next question early.
- Coy's pages are not those of Mixdog. The skill `setup` lists them; do not name
  one from memory.

## Resources

- `references/glossary.md`: read only for a concept question.
- `references/features.md`: read before offering built-in features or
  explaining, recommending, or connecting connectors.
- `references/workflow-models.md`: read before recommending models or a roster.
