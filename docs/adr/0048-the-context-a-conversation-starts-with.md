---
status: accepted (2026-12-27)
---

# A new conversation says what it would start with

Every request carries the instructions, the lists of skills and agents, the memory and the definitions of the tools, before a word of the conversation. How much that is depends on the folder, the model, the plugins and the MCP servers, and until now it was seen only after the first answer, when a person could change it for the next conversation alone. The owner wants to see it before, so that something can be done about it.

## Decisions

1. **The core composes the first request and measures it** (`thread/startingContext`), by the code that starts a conversation, for the folder and the model that are chosen. There is no second reckoning of what a conversation contains, which would go wrong with the next change of the first. The estimate is the one that the running conversation shows, so both figures agree.
2. **It has no effect.** Nothing is stored or sent, no hook runs, and no server is started for it. What a hook adds at the start of a conversation is therefore not in the figure, and a server that is still connecting is named instead of being guessed.
3. **It answers with sizes and names, and not with texts.** Whoever may not read the instructions learns nothing from it, and a phone gets a short answer.
4. **It is divided by what a person can change:** Coy's own instructions, those of the model, the instruction files of the folder and of the person, those of the project, the lists of agents and skills, the memory, the built-in tools and the MCP servers. Files and servers have a line each, because one of them is usually the reason. A part leads to the page or the file where it can be made smaller.
5. **It stands where the use of the context stands later,** beside the field for the message. The colour warns from a quarter of the window on.

## Consequences

- The figure follows a change of the folder or the model, and it is asked for again when its popover opens and when the person comes back from the settings.
- A tool that is loaded when it is needed costs a line of the prompt, and a server one line for all of its tools. The line is counted for the tool or the server, so that a server that costs little is still seen.
- The gauge of a running conversation divides the prompt by its headings, as Mixdog's does. It counts those lines as instructions, and the guidance for providers without deferred tools as skills. Both have the same sum, and a part can differ by these.
- The first real figure is larger by the message, by what hooks add, and by the difference between the estimate and the provider's own count.
