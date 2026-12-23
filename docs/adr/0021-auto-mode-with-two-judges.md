---
status: accepted (2026-12-22)
---

# Auto mode can judge in two stages, and decision models can take the first

ADR 0013 gave auto mode one judge: a chat model that weighs every eligible call against the person's rules and answers with a verdict and a reason. It is one full request for each call, and most calls are plain. The owner asked (2026-12-22) for the method Claude Code uses, as a choice: a quick first judge that lets the plain calls through, and a second that decides on what the first one flags. Anthropic reports for its own rules that a first stage told to err toward blocking flags 8.5 % of ordinary calls, and that the second brings that down to 0.4 %.

The owner's other requirements:

- The first judge's question has a simple default and is the person's to change. Its model is the second judge's until another is chosen.
- Decision models, which answer only with a probability, can be the first judge, and the person chooses up to which probability a call passes. TypeSafe's Jev started them, but its variants, OpenAI and Google have their own, so they must not be recognised by the name Jev.
- An ordinary model can be the first judge as well.
- How the judge that decides words a denial is the person's to write too, with a default. The judge gives the main reason and the details in a set syntax, so that the person or the model can judge what to do. Stock phrases and what to do next are Coy's part.

## Decisions

1. **The stages are the policy pipeline's, not the judge's.** `ToolPolicy::auto_approval` asks the first judge a yes/no question. A no lets the call run. A yes hands it to the judge of ADR 0013, whose verdict stands as before. With `stages: 1`, the default, nothing changes.
2. **Nothing passes because the first judge failed.** A timeout, a refusal, a spent quota or an answer that is neither yes nor no goes to the second judge. `onJudgeFailure` is about the second judge only. Each judge has its own time limit (10 s and 20 s), so a slow first one does not use up the second one's. The transcript says once that the first judge does not answer, and again only when the reason changes.
3. **A call that would ask a person skips the first judge.** ADR 0013 lets an `allow` answer some approval cards in the person's place. Only the judge that weighs the rules one by one does that.
4. **Both judges read the same prompt up to the last question,** so the second request finds the first in the provider's prompt cache when the model is the same. The first judge runs on the least effort its model offers unless the person chose one.
5. **The person's texts fill slots.** What a yes does, and the form of the verdict, come after them and cannot be edited: an answer that cannot be read is no verdict, and with the default failure policy that would switch auto mode off without a sign. A decision model is asked the bare question, with a default of its own: it has no form of an answer to be told, and what a yes leads to is no part of how likely one is. The page explains the field by how the judge answers. An unset text is the core's own (`mixdog-protocol::auto_mode`), is shown on the page, and is never stored, so that a better default reaches everyone who did not write their own.
6. **A denial is a denial however it is worded.** The verdict's fields are `rule`, `reason` (the main reason, in a few words with its category) and `details`. A denial that lacks them, or that breaks its own JSON with a stray quote, still blocks. A broken `allow` does not pass.
7. **Coy writes the rest of a denial.** The agent reads the reason, the details and the rule, then what follows from the kind: after a soft denial it may ask the person by naming the action; after a hard one it must neither retry nor reach the same result another way.
8. **The verdict travels as data** (ADR 0017, decision 6): `toolMeta` of the denied call's result has the code `auto-mode` and the verdict, it is stored with the result, and the desktop shows it on the call's card in the person's language.
9. **Decision models have a client of their own** (`mixdog-services::decisions`). They serve no chat, so they stay out of `model/list` and of every place a model is chosen for a task. `autoMode/models` lists them when the page asks.
   - _What is one_ is read from the provider's own list: OpenRouter marks them (`output_modalities: ["decisions"]`, 56 models of 22 makers on 2026-12-22), Google names them by method or id. OpenAI marks nothing and documents one model, `gpt-6-luna`, which is a chat model too. For an endpoint that says nothing, the id is a hint, and the page lets the person say how a model answers.
   - _How it is asked_ differs in three ways: a map of `noul` questions about a `state` (TypeSafe, OpenRouter), a list of `predicate` questions about an `input` (OpenAI), a map of `noul` questions about an `input` (Google). One reader takes every answer. For a custom endpoint the form is found out with the first question and remembered.
   - The rules and the question go into the instructions, the call into the state: a counterfeit rule inside an argument is data there. (Datadog showed in 2026 that such text in the state can still sway Jev. That is one more reason why a first judge's pass answers no card.)
10. **The default pass probability is 20 %.** It is a cautious guess, not a measurement: every vendor says to set the threshold from one's own labelled calls, and Codex uses 50 % for its guardian. A probability outside 0 to 1 passes nothing.

## Consequences

- With two judges a flagged call costs two requests and their latency. A plain call costs one short one, which with a decision model is a fraction of a cent for thousands.
- A first judge can miss. What it passes is not looked at again, so two stages with a weak first judge protect less than one careful judge. The page says what each judge does, and the choice is the person's.
- Another provider may receive the calls' arguments: the first judge's. The page and `docs/auto-mode.md` say so.
- The ChatGPT sign-in cannot ask OpenAI's decision model (its backend answers 404, and Codex itself uses an API key), so that one needs an OpenAI API key.
- None of the three wires was tried against a real provider before the release: there was no key. They follow the vendors' documentation of 2026-12-22.
