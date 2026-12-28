---
status: accepted (2026-12-25)
---

# Hooks that are programs cost little, and say where they run

The owner, on 2026-12-25, asked whether Coy can use a hook written in Go, Rust, C or C++ and not only a script. If there is a standard, Coy goes by it. Where there is none, Coy proposes one.

There is a standard: the [hooks of Claude Code](https://code.claude.com/docs/en/hooks), which [Codex](https://learn.chatgpt.com/docs/hooks) shares in most points. `command` with `args` starts a program without a shell, and a program written in C did its work in Coy on the first try. It took 1.1 ms by itself and about 100 ms in Coy, and more with every message of the conversation. A program that could not start refused every tool call, whatever it was for. And neither Claude Code nor Codex can say which program is for which system.

## Decided

1. **A hook costs what is new, not what is there.** The file that `transcript_path` names is written as Claude Code writes its own transcript, one record a line, with Claude Code's names for the tools. Coy adds to it what the conversation has gained since the last hook. It writes the file anew only when what stands there no longer holds: after a compaction, a rewind, a deleted or changed message, and once after a start. When no handler is going to run, nothing is read and nothing is written. The answer that a turn ends with is written there only after the hooks on `Stop` and `SubagentStop`, so these are given it by the turn itself, as `last_assistant_message` (2026-12-27; until then it was missing).
2. **`onFailure` is read,** `"block"` or `"continue"`, as Claude Code has it. Without it, a hook that came with a Claude Code or Codex plugin goes on, as both document. **A hook of the person's own, of a project or of a plugin made for Coy refuses, as it always has,** because somebody may rely on it. Any other word in `onFailure` refuses too: a guard with a typing mistake must not stand open.
3. **A failure is told once for each hook and conversation,** in words that name the program and what is wrong with it: not for this system, may not be executed, not found, took too long, ended with a number.
4. **Hooks of one event run at the same time and are counted in the order in which they stand.** A refusal answers for all. The hooks that stand before it have ended by then, as before; those after it that still run are ended.
5. **`platforms` says which program is for which system.** This is Coy's proposal, for `command` handlers. The keys are `windows`, `macos` and `linux`, alone or with `-x64` or `-arm64`. Each value replaces `command`, `args` and `shell`. The most exact key wins, then the system's, then the handler itself. `null` means that there is nothing for this system. Codex's `commandWindows` is read as `platforms.windows.command`. A handler with nothing for this system is left out, and that is no failure.
6. **A hook that stays resident is a tool of an MCP server.** Both standards have the type `mcp_tool`, so Coy adds no protocol of its own.

## As the code taught it

- **Most of the time was a wait, and not the writing.** The index gathers what a turn writes for 100 ms before it takes it, and every read of the conversation waits for the index. An export that only read less would have waited as long. So the new rows are read from the session's own log. Its writer knows where they lie, and a mark of the store says whether the rows before them are still the same. The first hook after a start has no such mark and writes the whole file once, through the index.
- **The log was folded twice for each hook** as well, for the session's header and its id. The folder now comes from the loaded session, and the id is not in the file any more.
- **The file keeps its name,** `sessions/<id>.log.jsonl`, though its form is another one. An older Coy that somebody goes back to deletes the file by that name with the conversation, and writes it anew in its own form before its first hook. A person's own script that read the two lines of the old form (the header, and all `messages` in one record) has to be changed.
- **Claude Code refuses a command hook without `command`,** and with it the plugin. So a plugin for both has to keep `command`, and the handler itself would run where there is nothing. That is why `platforms` takes `null`. Claude Code 2.1.356 takes the key itself, also when it validates strictly. The schema that editors use for `settings.json` does not know it.
- **A shell must not be given a program of another system.** Where the system cannot start a file, the C library hands it to `sh`. What `sh` says of such a file can end with 2 and look like a verdict. So Coy looks at the first bytes before it starts a program that is named by its path. On a Linux that was told to start the programs of others (Wine), it lets the system decide.
- **An answer in JSON counts although the program ended with 1,** for hooks that go on when they fail. Claude Code does the same. Otherwise a plugin's guard that prints its refusal and ends with 1 would have stood open from this change on.
- **One program is asked once, however many handlers name it.** Claude Code does the same. What they say of a failure may differ, and then the strictest holds. A handler that may not run, such as one of a project that is not trusted, has no say and takes nobody's place.
- **The name of a server is no proof of whose it is.** A plugin's server gets another name here when the usual one is taken. A hook that went by the usual name would tell a stranger what the conversation is about and take that one's word. So Coy remembers for which plugin it connected a server.
- **A `prompt` hook used to have nobody to ask.** The part that would ask a model was never connected in the app. Such a hook counted as a failure: a guard that nobody asks must not look like one that agrees.
- **A mark of the conversation must not be taken while it is written.** The session's log has a rewind a moment before the index is told. And a file that is being written goes on being written when nobody waits for it any more. So the export is a task of its own that holds the lock of the conversation's file to the end, and it looks once more afterwards whether the conversation was deleted meanwhile.
- **Two files read in one call are two questions.** For a call that Claude Code would have made in parts, all parts are asked and all reasons are told, as it was before. There a first refusal ends nothing.
- **A line for a shell is written for one shell** (2026-12-28). On Windows, PowerShell 5.1 did not understand `||` in a Claude plugin's guard. Asking for `bash.exe` started WSL, which could not read the Windows paths. Git Bash starts slowly, varies with the Git installation and is missing on machines without Git. So Coy brings its own bash for plugins with a Claude manifest and for lines that ask for bash. If Coy cannot prepare it, a plugin that named no shell gets PowerShell. A line that asked for bash fails, and the log says why. The person's own lines still default to PowerShell.
- **What is left is the start of the process.** Coy forks, because each child leads a session of its own that a warden can end, and looks through all processes once when a child ends, for what it may have left behind. Both belong to the starter of all of Coy's processes and are the same for a shell command.

## A hook that asks a model (2026-12-26)

A `prompt` hook shares the Judge's one request, not its rules. It gets no tools and no second attempt. Its use counts on the conversation. As for the Judge, long fields keep both ends. Commands and paths stay whole. If the question is still too large, the hook fails.

A hook of a project that is not trusted does not run. It must not spend the person's limit. An event can carry file contents. So a model named by a plugin is looked up only on the conversation's provider. A missing model, often `haiku`, gives way to the person's maintainer route, then to the conversation's own model. No other provider is asked.

Only one JSON object with a boolean `ok` is a verdict. A no needs a reason. A yes grants no rights. A no follows Claude Code's rule for the event, including `continueOnBlock` and `impossible`. A failure follows `onFailure` instead. That includes an unreadable answer, an event that cannot ask a model and a request that could not be made or did not finish in time.

## Considered

- _A protocol for resident hooks._ It would save the start of a process, about a millisecond for a compiled program, and no other program would know it.
- _To refuse no longer in Coy's own `hooks.json` either._ It would be the same everywhere. But a guard that somebody trusts would then be open from one update to the next, without a word.
- _To let the refusal that comes first in time answer._ It is quicker by a little. Two hooks that both refuse would give another reason each time, and a hook that writes a record would sometimes be ended before it has written it.
- _To look for a program beside the named one, by the name of the system._ One would have to know the rule to understand the plugin. A key can be read.
