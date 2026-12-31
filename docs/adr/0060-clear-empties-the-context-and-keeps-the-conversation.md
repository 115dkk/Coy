---
status: accepted (2026-12-31)
---

# `/clear` empties the context and keeps the conversation

The owner asked on 2026-12-31 for a `/clear` that takes everything out of the model's context without hiding the conversation from the person, as
the phone app of Claude Code shows it and its desktop app does not. Until then `/clear` was another name for a new task, and the core's `thread/clear`,
which no client of Coy calls, empties the transcript as well.

## Decisions

1. **The transcript stays, and one line divides it.** All that was said can be read, searched and copied as before. A line says where the context
   was cleared. The model gets nothing of what stands above it.
2. **The next prompt goes out as the first of a new conversation.** The system prompt is built anew, so a change of the instructions counts from
   there. The hooks learn of an end and of a new start, both with the source `clear` as in Claude Code, and what a `SessionStart` hook adds to a new
   conversation is added again.
3. **What belonged to the old context goes with it.** That is the to-do list, the goal, a wait for a limit, the permissions given for this
   conversation, the skills that were called, and what is remembered of files read and of the cache. The model, its effort, the folder, the worktree
   and the running shells and agents stay. When one of these ends, the new context gets its notice alone.
4. **It is named anew.** The next prompt names the conversation, unless a person had named it. A name that was still being made for the old context
   is refused when it comes.
5. **It is typed.** No button has it, and neither has the command palette. A line in the list of commands only writes it into the field, and sending it
   does it. It works on the desktop and on the phone alike.
6. **It is refused while the agent works, or messages wait for it.** A message that is sent while a clear is under way is held and
   goes into the new context.
7. **It can be reached from before.** Going back to a message above the line, or on from it in a new task, has the context that the message had.

## Considered

- **Changing `thread/clear`.** It is upstream's, and others than Coy's clients may call it for what it does. `thread/contextClear` stands beside it.
- **A compaction without a summary.** The row, the header and the cache would say that something was summed up, and automatic compaction would count it
  as its own.
- **A button with a question.** The owner decided against one: what reaches so far is asked for in words.

## Consequences

The goal and the wait for a limit have stores of their own. The journal names the ones that a clear retires, and the core finishes that when the
conversation is opened again after a crash. A client from before this decision passes over the line and shows the rest.
