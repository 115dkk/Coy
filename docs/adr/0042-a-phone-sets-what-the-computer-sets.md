---
status: accepted (2026-12-26). The owner asked for it; which pages come first is mine
---

# A phone sets what the computer sets

Upstream's core let a paired phone write a handful of keys and answered the rest with "use the desktop". So whoever was away from the computer and needed another rule for auto mode, another allowed command or another model for an agent could only ask an agent to edit Coy's own files, and then argue with the guard that watches such edits. The owner asked on 2026-12-26 for settings that are changed directly from the connected phone, for exactly that reason.

## Decisions

1. **The phone is the person.** It was paired at the computer, and its key never leaves it. What a person sets in the window on the computer they set from the phone too, without a second confirmation at the computer.
2. **One thing stays at the computer: who may come in** (`reach/*`, ADR 0023, ADR 0041). A phone that is lost is removed there, and it cannot let in another or open a further way. The app has no page for it.
3. **The pages are described once.** `coy-presentation` says for each page which groups and items it has, what holds now and which call a change makes. The phone draws the description with a few kinds of lines: a switch, one of several, a number, a time of day, a text, a list, a model, a further page, something to press. The desktop keeps its own pages and takes titles, defaults and bounds from the same tables. A setting that is added there appears on the phone without a new screen.
4. **A change names no more than what changes.** The sections of Coy's own take a merge patch (RFC 7396), so a phone of another version than the computer leaves alone what it does not know. The description that a phone goes on with is the one read after the change. What has changed at the computer since the phone read the page is not written over: a list keeps what came into it, and a text is refused and read again.
5. **Nobody types from afar what the computer knows.** Whoever holds the phone cannot look up which programs the computer has or where they are. Where a setting names such a thing, the core says what there is and the phone offers it (`installed` of the shell, 2026-12-29). A time of day is picked on the phone's clock.
6. **An older computer is not asked twice.** The calls are optional in the phone's contract. Where the core refuses them, the app says that Coy on the computer has to be updated.
7. **What needs the computer's own screen is left out for now:** signing in to a provider in the browser, and adding something from a folder that is picked in a dialog. So are the settings of the desktop's window, which the core does not know: its look, how messages are listed, and whether the computer stays awake while a session works. A folder can be found from the phone since [ADR 0059](0059-a-phone-finds-the-folder-of-a-task.md).
