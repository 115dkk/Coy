---
status: accepted (2026-12-27). It departs from Mixdog's issue #544
---

# The effort that was chosen last is kept for each model

A choice in a conversation holds for that conversation, as Mixdog decided: the main model, its fast mode and its chain of other models stay as they are configured. For the effort this means work without end. Another model remembers the effort that was chosen for it, but the main model, the one that is used most, goes back to the configured effort with each new conversation. The owner sets it from High to Extra High every time.

## Decisions

1. **An effort that a person chooses for the main model is the main model's from then on.** The next conversation begins with it, and the settings show it. Only the effort: a fast mode costs more for each word, and the model itself is a choice of another kind.
2. **It is kept in the core, with the model.** The model of new conversations is stored in two places, as the lead's own and as the main one, and both answer with the effort that is kept for the model they name. A choice on the phone holds for the desktop too, and one in the settings counts like one in a conversation.
3. **Only a person's choice counts.** That is a change in a conversation, or a new conversation on another effort. What a client sends along with something else, as with the size of the context, is no choice, and neither is the effort of a schedule, of a script's session or of an agent.
4. **Another model comes with its own.** Whoever changes the model gets the effort that was last chosen for that one, and the effort in use only for a model that has none yet.

## Consequences

- What runs on the main model without an effort of its own follows the last choice as well.
- Two conversations with different efforts do not disturb each other: each keeps its own, and the later choice is what the next one begins with.
