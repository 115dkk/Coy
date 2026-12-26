---
status: accepted (2026-12-25)
---

# Hooks that are programs cost little, and say where they run

The owner, on 2026-12-25, asked whether Coy can use a hook written in Go, Rust, C or C++ and not only a script. If there is a standard, Coy goes by it. Where there is none, Coy proposes one.

There is a standard: the [hooks of Claude Code](https://code.claude.com/docs/en/hooks), which [Codex](https://learn.chatgpt.com/docs/hooks) shares in most points. `command` with `args` starts a program without a shell, and a program written in C did its work in Coy on the first try. It took 1.1 ms by itself and about 100 ms in Coy, and more with every message of the conversation. A program that could not start refused every tool call, whatever it was for. And neither Claude Code nor Codex can say which program is for which system.

## Decided

1. **A hook costs what is new, not what is there.** The file that `transcript_path` names is written as Claude Code writes its own transcript, one record a line, with Claude Code's names for the tools. Coy adds to it what the conversation has gained since the last hook. It writes the file anew only when what stands there no longer holds: after a compaction, a rewind, a deleted or changed message, and once after a start. When no handler is going to run, nothing is read and nothing is written.
2. **`onFailure` is read,** `"block"` or `"continue"`, as Claude Code has it. Without it, a hook that came with a Claude Code or Codex plugin goes on, as both document. **A hook of the person's own, of a project or of a plugin made for Coy refuses, as it always has,** because somebody may rely on it. Any other word in `onFailure` refuses too: a guard with a typing mistake must not stand open.
3. **A failure is told once for each hook and conversation,** in words that name the program and what is wrong with it: not for this system, may not be executed, not found, took too long, ended with a number.
4. **Hooks of one event run at the same time and are counted in the order in which they stand.** A refusal answers for all. The hooks that stand before it have ended by then, as before; those after it that still run are ended.
5. **`platforms` says which program is for which system.** This is Coy's proposal, for `command` handlers. The keys are `windows`, `macos` and `linux`, alone or with `-x64` or `-arm64`. Each value replaces `command`, `args` and `shell`. The most exact key wins, then the system's, then the handler itself. `null` means that there is nothing for this system. Codex's `commandWindows` is read as `platforms.windows.command`. A handler with nothing for this system is left out, and that is no failure.
6. **A hook that stays resident is a tool of an MCP server.** Both standards have the type `mcp_tool`, so Coy adds no protocol of its own.

## Considered

- _A protocol for resident hooks._ It would save the start of a process, about a millisecond for a compiled program, and no other program would know it.
- _To refuse no longer in Coy's own `hooks.json` either._ It would be the same everywhere. But a guard that somebody trusts would then be open from one update to the next, without a word.
- _To let the refusal that comes first in time answer._ It is quicker by a little. Two hooks that both refuse would give another reason each time, and a hook that writes a record would sometimes be ended before it has written it.
- _To look for a program beside the named one, by the name of the system._ One would have to know the rule to understand the plugin. A key can be read.
