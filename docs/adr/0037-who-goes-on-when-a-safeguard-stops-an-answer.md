---
status: accepted (2026-12-25), decision 6 changed (2026-12-30)
---

# Who goes on when a safeguard stops an answer is the person's choice

Every request to the newest Claude models asks Anthropic for `"fallbacks": "default"`: when a safeguard stops the answer, Anthropic lets another Claude model go on. Until 0.3.0 this happened without a word, and nothing in Coy could switch it off. The owner, on 2026-12-25, has it switched off elsewhere and wants to choose here as well: another Claude model as Anthropic picks it, a model of the person's own choice from any provider, or none.

## Decided

1. **One choice for all of Coy:** the provider's pick (as before, and what holds without a choice), a model that the person picks, or nobody. It is kept in the agent config as `whenStopped`. A value that does not read is as none, and the page can say so.
2. **With the second and the third no request asks for the provider's fallback,** whatever it is for. One place builds the body of every request to Claude, and it asks there. A request that another core makes for this one carries the choice with it.
3. **The picked model gets stops about a topic:** cybersecurity, biology, breaking of encryption, frontier AI development, one that Coy does not know, and one of Claude's safeguards without a name; from OpenAI the policies that name a topic. Such safeguards err on the side of stopping, and work that is meant well is stopped with the rest. **It does not get stops about the request itself** (harm, the model's own thinking, recitation). These end the turn and say why, whatever is chosen: sending them on would only ask somebody else for the same. Google's reasons name no topic, and a refusal that another provider's model writes itself is its answer, so both stay as well.
4. **The picked model has safeguards of its own,** and they hold. If it is stopped as well, or is not there, the turn ends and says both. Nobody is asked after it.
5. **For this turn alone.** It finishes the turn with the turn's tools, and the next prompt goes to the session's own model. A session that would stay with the other model would have changed its model without being asked.
6. **An agent goes on with its own fallback model,** whatever the choice for all of Coy is, nobody included. An agent without one goes by that choice. If the fallback cannot go on, the choice for all of Coy is next. This too is for the turn alone, and for stops about a topic alone (3).
7. **What it costs is said where it is chosen:** the other model has read nothing of the conversation, so all of it is read anew, once for each such turn.

## As the code taught it

- **A turn is lent, and the way back is written down with the loan.** The tools, the prompt and the wire of a turn come from the session's header, so the picked model is written there as in every hop. Going back by a second hop would compose the prompt and the tools anew and ask a provider for it. The header keeps the old value of each thing that the hop changed instead (`lentTurn`), and the session puts them back by itself: when the turn ends, however it ends, and when it is opened after the core has died in between. Agents that are started meanwhile, and copies of the conversation, are made from the session's own model. The composer shows it, and an effort that the person sets meanwhile is for it, from the next turn on.
- **The conversation is not changed for the guest.** A hop for a model that is not available takes the thinking out of the history for good, and a smaller window has it compacted. For one turn that would cost the session's own model its cache and its memory. So the thinking stays and is left out of what the picked model is sent, and nothing is compacted. A conversation that fills more than 90 percent of the picked model's window does not go to it, and one that outgrows it on the way ends the turn.
- **A failure of the picked model is not the session's.** Its quota or its sign-in would otherwise become the reason why the session waits or moves. The turn ends as the first stop has ended it, and one line says why the other did not go on.
- **A program with models of its own (ACP) cannot be picked.** It keeps its own conversation and starts a turn, and cannot take one over in the middle. The choice is refused with this reason. For the same reason the choice does not hold for a session that runs in such a program.

- **Calls that had come whole before the stop run,** as those of a stream that broke off do, and the picked model reads what they say. At first a stopped answer with calls in it went to nobody, although a model was picked. Each call is judged by the same permissions as ever. Where nobody goes on, no further call of an answer that failed is started. One that began while the answer was still coming may have run.
- **An agent with a fallback model asks Anthropic for no pick,** or its own model would be left inside the request, and Coy would hear nothing of it. The fallback itself, if it is a Claude model, asks again as the choice for all of Coy says. So does a request that only keeps a prompt cache, when it is made anew from the stored session after a restart: its answer is thrown away.
- **The agent counts, and not how it was started.** The lead can name the model in its call. Such work has no order of models to go through, for it was asked of that one. A stop is no reason for the person's fallback not to count.

## Changed on 2026-12-30

Decision 6 was: agents go by the choice for all of Coy, and the second model of an agent is for a model that is not available, which is another question. The owner had given the reviewer a fallback on an account that its provider has verified for security work. The reviewer's own model took a review for an attack, and the review ended there. Nobody who writes a fallback model below an agent means "but not if a safeguard errs", and the page did not say so. The reason against one list for two questions still holds for a conversation: there the person is present, and has a choice made for this.

## Considered

- _A choice for each provider._ Only Anthropic has a fallback of its own today. One choice is easier to know by heart, and the page says what it means for the others.
- _The chain of models that a session has for one that is not available._ It would make one list answer two questions: who is as good, and who may do what the first one would not. (For an agent's own fallback this was decided otherwise on 2026-12-30.)
- _Trying the same model again with other words._ The core does that once already, and goes on doing it where nobody else is picked.
