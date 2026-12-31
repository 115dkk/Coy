---
status: accepted (2026-12-27). It extends ADR 0011 and ADR 0035
---

# The instructions of a model can be a skill, and bring plugins

The owner keeps instructions for how Claude writes Korean as a plugin: a skill with the rules, and hooks that send an answer back which breaks them. They are of no use to a model of another vendor, which has mistakes of its own and a plugin of its own. A plugin could be meant for a folder (its project scope) or for an agent (ADR 0035), not for a model. And a prompt layer (ADR 0011), the place for what is meant for a model, could hold only a text typed there: the skill had to be copied into it, and the copy grew old.

## Decisions

1. **A layer names a skill in place of its text.** The key `skill:` holds the name of a skill. The text of that skill, as it reads when the prompt is composed, stands where the layer's own text would. The layer's own text stays in the file and is not sent, so that one can go back to it. A skill that is not there sends nothing, and the page says so: a text that somebody has replaced does not come back by itself.
2. **A layer brings plugins.** The key `plugins:` lists them by their ids. A plugin that a layer names is there for the models of that layer and for no other. When several layers name it, one that matches is enough. A plugin that no layer names is there for every model, as before.
3. **A layer that is switched off brings nothing, and its plugins are nowhere.** They were tied to it, and switching off the instructions for Claude must not hand what belongs to them to every model. Deleting the layer, or taking the plugin out of it, sets the plugin free. A layer for every model can name plugins as well, and they rest while it is off. Since 2026-12-31 the page offers that no more (the switch of the plugin does the same) and shows those that such a layer names already.
4. **All of a plugin follows the model: its skills, its servers and its hooks.** With the agents it is the same since 2026-12-28 (ADR 0035). One thing differs: `/name` brings the hooks of a plugin that other agents have, and not those of a plugin of other models, for the hook that judges how Claude writes has nothing to judge in another model. The page names the hooks where it asks.
5. **Every condition has to agree:** the switch of the plugin, the folder, the agent and the model. A layer gives no rights and switches nothing on.
6. **The model that counts is the one that answers.** An agent goes by its own model, not by that of the conductor. When the model of a conversation changes, by the person's choice, by a fallback or because another one takes over, the next request has the plugins of the new one. What came and what went is told at the end of the conversation, the way a changed folder is, so that the part before it can stay in the prompt cache of its model.
7. **What the person types works for every model.** `/name` loads the skill, whichever model answers, as with the agents.

## Considered

- **A list of models on the page of each plugin.** The instructions for a model would then stand in two places, and the scope of a layer (families, models, providers, patterns) would have to be written a second time for each plugin. The page of the plugin shows which layers name it, and leads there.
- **A copy of the skill in the layer.** It is what people did, and it grows old with the first update of the plugin.
- **Switching a plugin on by a layer.** Then the switch on the page Plugins would no longer say what is on.

## Consequences

- An older Coy keeps both keys and passes over them: it sends the layer's own text, and every model has the plugin.
- A core that knows the keys keeps them when a program that does not know them saves the layer, since a key that is not sent is left as it is.
- A tool that the conversation has called removed is told as added when its model comes back, also where the new prompt lists it. Without that the last word on it would be the wrong one.
- A hook on `Stop` speaks to the conversation of a person alone, as in Claude Code. The report of an agent is a matter for `SubagentStop`.
- A skill can be long. It stands in the cached part of the prompt, and is paid for once in a conversation and again when the model changes.
