# Hooks in Coy

A hook is a program or a rule of yours that Coy consults at certain moments: before a tool runs, after it, when a turn ends. It can refuse, change what a tool is given, or tell the model something.

Coy goes by the [hooks of Claude Code](https://code.claude.com/docs/en/hooks). What is written for Claude Code runs here. This page has the fields and events that Coy knows, and the two places where it goes its own way: [`platforms`](#one-hook-for-several-systems) and what happens [when a hook fails](#when-a-hook-fails).

Hooks run with your permissions. Only use those you trust.

## Where hooks are read from

- `hooks.json` in Coy's data folder: your own, for all projects.
- `.coy/hooks.json` in a project. Coy asks once before it runs them.
- The `hooks/hooks.json` of a [plugin](plugins.md), and the `hooks` of its Claude manifest.

A change holds from the next call on.

The hooks of a plugin run for the agents that [have the plugin](plugins.md): for all of them until it is given to some. Whoever does not have it is not checked by them. Which agents have a plugin is settled when a conversation or an agent begins. The hooks in the two files of your own and of the project run for all agents.

`"disableAllHooks": true` at the top of a hooks file of your own switches all hooks off. A project can do so too once you have said yes to it. Before that nothing in its files counts, neither this switch nor its older `toolBefore` rules. A plugin cannot switch off your hooks. Where several `toolBefore` rules fit a call the first decides: yours come first, then those of plugins, then the project's.

```json
{
  "hooks": {
    "PreToolUse": [
      {
        "matcher": "write|edit",
        "hooks": [{ "type": "command", "command": "/home/me/bin/guard", "args": [], "onFailure": "block" }]
      }
    ]
  }
}
```

`matcher` is a list of names with `|` or `,` between them, or a regular expression. Without it the hook runs each time.

In your own files the tools have Coy's names: `shell`, `read`, `write`, `edit`, `grep`, `glob`. In a plugin with a Claude manifest they have Claude Code's: `Bash`, `Read`, `Write`, `Edit`, `Grep`, `Glob`. The input goes by the same names.

## Switching hooks off

Your own hooks and the hooks of installed plugins are on to begin with. Switch one off to keep the rest of the plugin, or switch them all off for a time. Switching them all back on leaves the individual switches as you set them. The change holds from the next event on, even in a conversation that is running. A hook that is off runs no program, asks no model and makes no entry in the log.

A repository can bring programs you did not choose. When a folder has hooks, Coy asks whether to run them. Until you say yes, none of them run. A no keeps them off without asking again. Forget the answer to be asked again. Your answer covers that folder and the copies Coy makes of it. A task in a worktree and an agent in an isolated copy read the files where they work. Each other folder needs its own answer, even a subfolder. A yes covers hooks added later too. They run and are marked new until you mark them seen. Marking hooks seen on the project page covers only those in the project's own folder.

Each switch has a name such as `plugin:guard/PreToolUse/78fcb405a6b1`. The first part is `own`, `env` (when `COY_HOOKS_FILE` names the only file), `plugin:` and the plugin id, or `project:` and the project path. Then come the event and twelve hex digits for the matcher, the type and what runs. The name includes `if`, `shell` and `platforms`. For an MCP tool it includes `input`. For a prompt it includes `model` and `continueOnBlock`. Coy reads these fields before choosing a program or filling in paths. An older `toolBefore` rule has `PreToolUse` and the digest of the rule without `enabled`. Two copies in one source share a switch. Moving a hook, changing its timeout or updating a plugin without changing the command keeps the name. A different command gets a new one.

Coy keeps your choices in `mixdog-config.json`. A name stays even when you remove its plugin. The agent's setup tool cannot change these settings.

```json
{
  "hooks": {
    "allOff": false,
    "off": { "plugin:guard/PreToolUse/78fcb405a6b1": true },
    "folders": { "/home/me/work": { "run": true, "known": [] } }
  }
}
```

The older way to say yes still works: list the folder in `trustedProjects` in a `config.json` or `settings.json` beside it, at the top or inside `hooks`. An explicit answer takes precedence. Forgetting it leaves the older list in effect.

### App Server v2

Clients on this computer, over SSH and on the phone use the same calls:

- `hooks/list { projectPath? }` returns `allOff`, `hooks`, `folder` and `problems`. Leave out the path for just the personal and plugin hooks. Each hook has a switch (`on`) and a separate reason it cannot run (`silent`, otherwise `null`). `agents: null` means everybody. `models` says that a model instruction names the plugin. The list shows no headers or environment values. An HTTP address leaves out login details, the query and the fragment.
- `hooks/folder { threadId }` returns just the conversation's `folder` and its `hooks`. The folder has `path`, `answer` (`none`, `yes` or `no`) and a count `hooks`. With no hooks the folder is `null`.
- `hooks/setSwitch { opId, name, on }`, `hooks/setAll { opId, on }`, `hooks/answerFolder { opId, path, run }` and `hooks/markSeen { opId, path }` return `{}`. Use the folder's absolute path. `run` is `true`, `false` or `null` to forget. A missing plugin or an empty folder can be set in advance.
- On `hooks/changed {}` read again. The app feed sends it at most once a second when the settings change or the bus reads a project's hooks file anew.

## A hook in Go

This one refuses to write to a `.env` file. It reads the call from standard input. To refuse, it ends with 2 and says why on standard error.

<!-- example: guard.go -->

```go
// A hook for PreToolUse: refuses to write to a .env file.
package main

import (
	"encoding/json"
	"fmt"
	"os"
	"path"
	"strings"
)

func main() {
	var call struct {
		Input struct {
			Path string `json:"file_path"`
		} `json:"tool_input"`
	}
	if err := json.NewDecoder(os.Stdin).Decode(&call); err != nil {
		fmt.Fprintln(os.Stderr, "the guard cannot read its input:", err)
		os.Exit(1)
	}
	if path.Base(strings.ReplaceAll(call.Input.Path, `\`, "/")) == ".env" {
		fmt.Fprintln(os.Stderr, "Secrets stand in .env. Ask the person to change it.")
		os.Exit(2)
	}
}
```

Build it with `go build -ldflags="-s -w" -o guard guard.go`.

The same in Rust:

<!-- example: guard.rs -->

```rust
//! A hook for PreToolUse: refuses to write to a .env file. Needs the crate serde_json.
use std::process::ExitCode;

fn main() -> ExitCode {
    let call: serde_json::Value = match serde_json::from_reader(std::io::stdin().lock()) {
        Ok(call) => call,
        Err(error) => {
            eprintln!("the guard cannot read its input: {error}");
            return ExitCode::from(1);
        }
    };
    let path = call["tool_input"]["file_path"].as_str().unwrap_or_default();
    if path.rsplit(['/', '\\']).next() == Some(".env") {
        eprintln!("Secrets stand in .env. Ask the person to change it.");
        return ExitCode::from(2);
    }
    ExitCode::SUCCESS
}
```

And in C:

<!-- example: guard.c -->

```c
/* A hook for PreToolUse: refuses to write to a .env file. Needs the library cJSON. */
#include <cjson/cJSON.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

/* The whole input, ended with a zero. */
static char *read_input(void) {
    size_t size = 0, room = 1 << 16;
    char *text = malloc(room);
    while (text) {
        size += fread(text + size, 1, room - size - 1, stdin);
        if (feof(stdin) || ferror(stdin)) {
            text[size] = 0;
            return text;
        }
        text = realloc(text, room *= 2);
    }
    return NULL;
}

int main(void) {
    char *input = read_input();
    cJSON *call = input ? cJSON_Parse(input) : NULL;
    if (!call) {
        fputs("the guard cannot read its input\n", stderr);
        return 1;
    }
    const char *path = cJSON_GetStringValue(cJSON_GetObjectItem(cJSON_GetObjectItem(call, "tool_input"), "file_path"));
    size_t length = path ? strlen(path) : 0;
    if (length >= 4 && !strcmp(path + length - 4, ".env") && (length == 4 || strchr("/\\", path[length - 5]))) {
        fputs("Secrets stand in .env. Ask the person to change it.\n", stderr);
        return 2;
    }
    return 0;
}
```

[docs/examples/hooks](examples/hooks) has these, and the same hook in C++, JavaScript, TypeScript and Python.

### What the language costs

A hook is started anew for each call. For a compiled program that is hardly to be measured. A script waits for its interpreter each time.

| Language                          | A call it ignores | A call it refuses |
| :-------------------------------- | ----------------: | ----------------: |
| C                                 |            1.2 ms |            1.3 ms |
| Go                                |            1.6 ms |            1.7 ms |
| Rust                              |            1.6 ms |            1.8 ms |
| C++                               |            2.2 ms |            2.5 ms |
| JavaScript or TypeScript with Bun |             22 ms |             22 ms |
| Python                            |             26 ms |             25 ms |
| JavaScript with Node              |             30 ms |             31 ms |
| TypeScript with Node              |             64 ms |             65 ms |

These are medians of one guard that does the same in each language, on a Linux machine with four processors, on 2026-12-25. They are the program alone. The start of a process in Coy comes to it, in our trials about 7 to 10 ms with a program in C.

## The fields of a handler

| Field                                                                   | For                    | What it does                                                                               |
| :---------------------------------------------------------------------- | :--------------------- | :----------------------------------------------------------------------------------------- |
| `type`                                                                  | all                    | `command`, `http`, `mcp_tool` or `prompt`. Coy does not run `agent` yet.                   |
| `if`                                                                    | all                    | Runs only for calls that fit, such as `edit(src/*)`. Tool events only.                     |
| `timeout`                                                               | all                    | Seconds. Without it 600; for `prompt` and `UserPromptSubmit` 30.                           |
| `onFailure`                                                             | all                    | `"block"` or `"continue"`. See [below](#when-a-hook-fails).                                |
| `statusMessage`                                                         | all, in Claude plugins | A line for the log of hook events.                                                         |
| `command`                                                               | `command`              | The program, or a line for the shell when there is no `args`.                              |
| `args`                                                                  | `command`              | The program's arguments. With it no shell runs. For a compiled program write `"args": []`. |
| `shell`                                                                 | `command`              | `bash` or `powershell`, for a `command` without `args`. See [below](#which-shell).         |
| `async`                                                                 | `command`              | `true`: Coy does not wait, and the answer does not count.                                  |
| `platforms`                                                             | `command`              | Which program is for which system. See [below](#one-hook-for-several-systems).             |
| `url`, `headers`, `allowedEnvVars`, `allowedHosts`, `allowPrivateHosts` | `http`                 | The input is sent there with POST, and the answer is read like what a program prints.      |
| `server`, `tool`, `input`                                               | `mcp_tool`             | A tool of an MCP server. See [below](#a-hook-that-stays-resident).                         |
| `prompt`                                                                | `prompt`               | The rule or condition. See [below](#a-hook-that-asks-a-model).                             |
| `model`                                                                 | `prompt`               | Which model to ask, if your provider has it.                                               |
| `continueOnBlock`                                                       | `prompt`               | `true` gives the reason back to the agent on a tool call. The default is `false`.          |

In `command` and `args`, `${CLAUDE_PROJECT_DIR}` is the project, `${CLAUDE_PLUGIN_ROOT}` the plugin and `${CLAUDE_PLUGIN_DATA}` a folder in which the plugin may write. A program finds them in its environment under the same names.

### Which shell

A `command` without `args` is a line for a shell. On Linux and macOS that is bash. On Windows it depends on where the hook comes from:

|                                 | Without `shell`                                  | `"bash"`   | `"powershell"`         |
| :------------------------------ | :----------------------------------------------- | :--------- | :--------------------- |
| A plugin with a Claude manifest | Coy's bash, or Windows PowerShell if unavailable | Coy's bash | Windows PowerShell 5.1 |
| All others                      | Windows PowerShell 5.1                           | Coy's bash | Windows PowerShell 5.1 |

Coy's bash is unabashed. It comes with the everyday tools (WinuxCmd), `awk` (GoAWK), `jq`, `perl`, `gzip`, `zip`, `unzip`, `bunzip2` and `iconv`. In a line for bash the placeholders above have `/` in place of `\`. `/tmp` is your temporary folder. A Windows program gets `/c/Users/me` and `/tmp/a` in the form that it can open, and any other argument as you typed it, `/api/v1` and `/F` too. Set `MSYS_NO_PATHCONV=1` to have every argument passed unchanged.

If Coy cannot prepare bash, a hook that names `"shell": "bash"` fails. The log of hook events says why.

## A hook that asks a model

```json
{
  "type": "prompt",
  "prompt": "Refuse a command that publishes a package. Here is the call: $ARGUMENTS",
  "continueOnBlock": true
}
```

Use this handler on `PreToolUse` with the matcher `shell`. Coy puts the event's JSON in place of each `$ARGUMENTS`. Without one it adds the JSON at the end. Write `\$` for a literal dollar sign (`\\$` in JSON).

Coy asks the first model that is ready:

1. `model` on the conversation's provider. `haiku`, `sonnet` and `opus` mean the newest of that family there.
2. The model you chose for the maintainer.
3. The conversation's model.

Each time the hook runs it costs one request at the least effort the model offers. It counts on the conversation. The provider gets the rule and the event, which may include commands and file contents. It gets no tools. Coy does not ask again if the request fails.

The answer is one JSON object. `{"ok":true}` changes nothing, including permissions. A no needs a `reason`.

- On `PreToolUse` a no refuses the call. On `PostToolUse` the tool has already run. Both end the turn and show the reason. With `continueOnBlock` the agent reads the reason and goes on instead.
- On `PostToolUseFailure` the agent reads the reason with the error and goes on.
- On `PostToolBatch` and `UserPromptSubmit` the turn ends.
- On `Stop` and `SubagentStop` a no sends the agent back to work. If the condition can never be met, the model can add `"impossible":true` to let the turn end.

## What a hook is told

It gets one JSON object on standard input. Every event has these fields:

| Field                       |                                                |
| :-------------------------- | :--------------------------------------------- |
| `session_id`                | The conversation.                              |
| `cwd`                       | The folder it works in.                        |
| `hook_event_name`           | The event.                                     |
| `transcript_path`           | [The conversation as a file](#the-transcript). |
| `permission_mode`, `effort` | As they are set.                               |
| `agent_type`                | The agent, when it happens inside of one.      |

A hook of a Claude plugin gets `agent_id` with `agent_type`, as in Claude Code.

| Event                           | When                              | Also has                                                      | `matcher` is about                       |
| :------------------------------ | :-------------------------------- | :------------------------------------------------------------ | :--------------------------------------- |
| `PreToolUse`                    | Before a tool runs.               | `tool_name`, `tool_input`, `tool_use_id`, `provider`, `model` | the tool                                 |
| `PostToolUse`                   | After it.                         | the same, `tool_response`                                     | the tool                                 |
| `PostToolUseFailure`            | After it failed.                  | `tool_response`; in Claude plugins `error`                    | the tool                                 |
| `PostToolBatch`                 | After all tools of one answer.    |                                                               |                                          |
| `UserPromptSubmit`              | Before the model reads a message. | `prompt`                                                      |                                          |
| `Stop`                          | When the model ends its turn.     | `stop_hook_active`                                            |                                          |
| `StopFailure`                   | When a turn ends with an error.   | `error_type`                                                  | the error                                |
| `SubagentStart`, `SubagentStop` | When an agent begins or ends.     | `agent_type`                                                  | the agent                                |
| `SessionStart`                  | When one starts, and on `/clear`. | `source`, `model`                                             | the source: `startup`, `resume`, `clear` |
| `SessionEnd`                    | When it closes, and on `/clear`.  | `reason`                                                      | the reason: `clear`, `exit`, `other`     |
| `PreCompact`, `PostCompact`     | Around a compaction.              | `trigger`                                                     | the trigger                              |
| `CwdChanged`                    | When the folder changes.          |                                                               |                                          |

Coy has no other events. Hooks for others stay in the file and never run.

### When a conversation starts

`SessionStart` has one of three sources:

- `startup`: a new conversation, before anything is done in it. That includes one that an agent begins with the session tool. When it gets a worktree, the hooks have run in the project before the worktree is made.
- `resume`: an earlier conversation goes on. The hooks run when its next turn begins, before `UserPromptSubmit`, and what they add comes with that prompt. Opening a conversation to read it runs none. A fork and an imported conversation go on in the same way.
- `clear`: `/clear` emptied the context.

A conversation that nobody has open and in which nothing works leaves memory after a while, often after a minute. That is a `SessionEnd` with `other`, and its next turn is a `resume`, as it is after a restart of Coy. What a hook adds then is left out when the model still has it word for word from an earlier start or prompt.

An agent has `SubagentStart` in place of it.

## What a hook answers

- **It ends with 0** and prints nothing: no objection.
- **It ends with 2:** the call is refused, and the model reads what stands on standard error. `UserPromptSubmit` refuses the message. `Stop` and `SubagentStop` send the model back to work.
- **It ends with 0 and prints a JSON object:** the object says it more exactly.

```json
{
  "hookSpecificOutput": {
    "hookEventName": "PreToolUse",
    "permissionDecision": "deny",
    "permissionDecisionReason": "Secrets stand in .env."
  }
}
```

`permissionDecision` is `allow`, `ask` or `deny`. `updatedInput` replaces the tool's input. `additionalContext` is read by the model. After a tool, `updatedToolOutput` replaces what it answered. For other events `{"decision": "block", "reason": "…"}` refuses, and `{"continue": false}` ends the turn.

Any other number is a [failure](#when-a-hook-fails).

### Several hooks

The hooks of one event run at the same time, twelve at most. Their answers are counted in the order in which they stand. The first refusal answers for all. The hooks before it have ended by then. Those after it that still run are ended, so a hook that writes a record belongs before one that may refuse.

Some calls are several in Claude Code's terms: a `read` of two files, an `edit` of three places. A hook of a Claude plugin is asked about each of them, and a refusal does not end the others. The model reads the reasons of all.

A program that several handlers name with the same arguments runs once for a call. If one of them says `"onFailure": "block"`, that holds. The same program named in two ways, such as by two spellings of its path, runs twice.

## When a hook fails

A hook fails when its program is not there, may not be executed, is for another system, takes too long or ends with a number other than 0 and 2. It fails as well when Coy cannot ask it: a model that is not ready, an event that cannot ask a model, an `agent` hook, a tool of a server that is not connected, a `type` that Coy does not know, or a handler without its `command` or `url`. A handler that has no `type` at all is left out.

A refusal to answer, a spent limit and a lost connection are failures. So is any answer to a `prompt` hook that is not a verdict. A guard of your own then refuses a tool call unless you wrote `"onFailure": "continue"`.

|                                                          | Without `onFailure`                   | `"continue"` | `"block"` |
| :------------------------------------------------------- | :------------------------------------ | :----------- | :-------- |
| A hook of a Claude Code or Codex plugin                  | goes on                               | goes on      | refuses   |
| Your own, a project's, and those of plugins made for Coy | refuses tool calls, goes on elsewhere | goes on      | refuses   |

`"block"` refuses wherever ending with 2 would refuse. `Stop` and `SubagentStop` are left out, for the model cannot repair a hook. With `"block"` it is a failure too when an answer begins with `{` and is not a whole JSON object.

Coy keeps 10 MiB of an answer. A longer one is no verdict, whatever it says: with `"block"` it is a failure.

Claude Code goes on for every hook without the word. A guard that has to hold everywhere says `"onFailure": "block"`.

Coy tells you once for each hook and conversation which program failed and why. Every failure is in the log of hook events.

## One hook for several systems

A compiled program runs on one system. `platforms` says which one is for which:

```json
{
  "type": "command",
  "command": "${CLAUDE_PLUGIN_ROOT}/bin/guard",
  "args": [],
  "platforms": {
    "linux-arm64": { "command": "${CLAUDE_PLUGIN_ROOT}/bin/guard-linux-arm64" },
    "macos": { "command": "${CLAUDE_PLUGIN_ROOT}/bin/guard-macos" },
    "windows-arm64": null
  }
}
```

- The keys are `windows`, `macos` and `linux`, alone or with `-x64` or `-arm64`.
- A value replaces `command`, `args` and `shell`. What it leaves out stays as in the handler.
- The most exact key counts, then the one of the system, then the handler itself.
- `null` says that there is nothing for this system. The hook is left out there. That is no failure, and the page of the plugins can name it.
- Codex's `commandWindows` is read as `platforms.windows.command`, where that is not there.

This key is Coy's proposal. Claude Code 2.1.356 takes a plugin with it, also with `claude plugin validate --strict`, and runs `command`. So keep `command` in the handler: Claude Code refuses a hook without it. The [schema for `settings.json`](https://json.schemastore.org/claude-code-settings.json) that editors use does not know the key and marks it there.

### Without `platforms`

On Windows `"command": "${CLAUDE_PLUGIN_ROOT}/bin/guard"` with `args` starts `bin/guard.exe`, also when a `bin/guard` for another system lies beside it. Claude Code 2.1.356 does so too. So one handler can serve all systems in both:

- `bin/guard.exe` is the program for Windows.
- `bin/guard` is a small script that picks the program for the others:

```sh
#!/bin/sh
exec "$0-$(uname -s)-$(uname -m)"
```

- `bin/guard-Linux-x86_64`, `bin/guard-Linux-aarch64` and `bin/guard-Darwin-arm64` are the programs. The script and the programs need the right to be executed.

The script costs a shell for each call, about three milliseconds.

## A hook that stays resident

Some hooks have much to load: a model, a large table, a connection. Make such a hook a tool of an MCP server. Coy starts the server once, and each call only asks it.

```json
{
  "type": "mcp_tool",
  "server": "guard",
  "tool": "check",
  "input": { "path": "${tool_input.file_path}" }
}
```

- The server has to be connected already. A hook does not start one.
- `${…}` in the texts of `input` is filled from [what the hook is told](#what-a-hook-is-told). Without `input` the tool gets all of it.
- The tool answers with one text: nothing, or the JSON object of [above](#what-a-hook-answers).
- A server of a plugin is called `plugin:<plugin>:<server>`, as in Claude Code. In a plugin's own hooks that is its own server. To reach the server of another plugin, write that plugin's whole id from Coy's list of plugins.

It saves the start of a process for each call. In a trial with a small guard Coy waited about 2 ms for the tool of such a server, written in Go, and about 10 ms for a program in C that it started.

## The transcript

`transcript_path` names a file with the conversation as the model has it, in the form of Claude Code's own transcripts: one JSON record a line, with `type` (`user`, `assistant`, `system`), `message`, `uuid`, `parentUuid` and `timestamp`. The tools have Claude Code's names. Scripts that read Claude Code's transcripts read this one.

- Coy adds to the file what is new before a hook runs. It writes the file anew after a compaction, a rewind and a start of the core.
- After a compaction the file begins with a `system` record `compact_boundary` and the summary.
- `usage`, `gitBranch` and `toolUseResult` are not there.
- `Stop` hooks of Claude plugins get the answer as `last_assistant_message` and need not read the file.

Until 0.4.0 the file had two lines: the session's header, and one record with all `messages`. A script of your own that reads those has to be changed.
