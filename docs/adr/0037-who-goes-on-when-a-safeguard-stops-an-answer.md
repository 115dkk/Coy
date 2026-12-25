---
status: accepted (2026-12-25)
---

# Who goes on when a safeguard stops an answer is the person's choice

Every request to the newest Claude models asks Anthropic for `"fallbacks": "default"`: when a safeguard stops the answer, Anthropic lets another Claude model go on. Until 0.3.0 this happened without a word, and nothing in Coy could switch it off. The owner, on 2026-12-25, has it switched off elsewhere and wants to choose here as well: another Claude model as Anthropic picks it, a model of the person's own choice from any provider, or none.

## Decided

1. **One choice for all of Coy:** the provider's pick (as before, and what holds without a choice), a model that the person picks, or nobody. It is kept in the agent config as `whenStopped`.
2. **With the second and the third no request asks for the provider's fallback,** whatever it is for.
3. **The picked model gets stops about a topic:** cybersecurity, biology, breaking of encryption, frontier AI development, one that Coy does not know, and one without a name; from OpenAI and Google the policies that name a topic. Such safeguards err on the side of stopping, and work that is meant well is stopped with the rest. **It does not get stops about the request itself** (harm, the model's own thinking, recitation). These end the turn and say why, whatever is chosen: sending them on would only ask somebody else for the same.
4. **The picked model has safeguards of its own,** and they hold. If it is stopped as well, or is not there, the turn ends and says both. Nobody is asked after it.
5. **For this turn alone.** It finishes the turn with the turn's tools, and the next prompt goes to the session's own model. A session that would stay with the other model would have changed its model without being asked.
6. **Agents go by the same choice.** The second model of an agent is for a model that is not available, which is another question.
7. **What it costs is said where it is chosen:** the other model has read nothing of the conversation, so all of it is read anew, once for each such turn.

## Considered

- _A choice for each provider._ Only Anthropic has a fallback of its own today. One choice is easier to know by heart, and the page says what it means for the others.
- _The chain of models that a session has for one that is not available._ It would make one list answer two questions: who is as good, and who may do what the first one would not.
- _Trying the same model again with other words._ The core does that once already, and goes on doing it where nobody else is picked.
