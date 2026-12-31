# Command permissions

Two lists decide about shell commands before anything else does: commands that **always run** and commands that **never run**. They hold in every mode, whether auto mode is on or off, for conversations, their agents, ultracode runs and automations. No model is asked, so they cost nothing and give the same answer each time. [ADR 0031](adr/0031-the-persons-command-lists-decide-first.md) has the decisions.

Write them in the app under **Settings → Command permissions** (`/permissions` in the message field). For each forbidden command the page shows the whole text that the agent will read, and a field there tells what the lists make of a line, without running it. The card of a blocked call names the rule and leads to it.

The lists are the top-level `commandRules` section of `mixdog-config.json`, which you can edit instead. Both start empty; the entries below are examples.

```json
{
  "commandRules": {
    "allow": ["npm test", "npm run test:*", "git status"],
    "deny": [
      {
        "command": "git push --force",
        "message": "Push without --force. If the branch has diverged, ask me."
      },
      { "command": "rm -rf" }
    ]
  }
}
```

- **Allowed**: neither an approval nor auto mode is asked. If several commands are put together, all of them have to be on the list.
- **Forbidden**: blocked without an approval and without auto mode. If one of several is on the list, none runs. The message is for the agent: a reason, or what to do instead. You may leave it out.

Forbidden wins over allowed. A rule that does not read is left out and logged, and switches no other rule off.

When you are asked about a command, the card can write the rule for you: "Always allow: cargo test" puts `cargo test` on the allowed list and runs the command. It is there when every command of the line can have such a rule. Programs that run others, delete, overwrite or send have none; for those you write the rule yourself.

**It is a guard against slips and not a fence.** A script file, a Makefile or `npm run` can run anything, and nobody sees it in the line. What must not be possible belongs behind the rights of the system.

## What a rule is

A rule is the words of one command, with quotes where a shell wants them. `*` stands for any characters within a word. A program is known by its name, with or without a folder and `.exe`. A rule cannot join commands with `&&` or `|`, redirect one, or begin with a variable or an option; such a rule counts for nothing.

The two lists read a rule differently, each toward the safe side.

| Rule                | On the allowed list it covers                  | On the forbidden list it covers                                                    |
| ------------------- | ---------------------------------------------- | ---------------------------------------------------------------------------------- |
| `cargo test`        | `cargo test -p coy`, not `cargo --locked test` | both, and `cargo +nightly test`                                                    |
| `git push --force`  | `git push --force origin main`                 | `git -C app push origin main --force`, `git push -f`, not `--force-with-lease`     |
| `git push --force*` | `git push --force-with-lease`                  | `--force`, `--force-with-lease` and `--force-if-includes`                          |
| `rm -rf`            | `rm -rf build`                                 | `rm -r -f`, `rm -fr`, `rm --recursive --force`, in PowerShell `ri -Recurse -Force` |
| `git push * main`   | `git push origin main`                         | `git push -u origin main`                                                          |
| `./scripts/*`       | `./scripts/check.sh`, no other folder          | a program of any name in `./scripts/`                                              |

- **Allowed**: the command begins with the rule's words. What follows may be anything: `find` also allows `find . -delete`, and `bash` allows `bash any-script.sh`. If a rule names a folder, only the program in that folder is meant.
- **Forbidden**: the program and its subcommands in this order, with options between them passed over, and the rule's options anywhere. Options count joined or apart. For `rm`, `git`, `npm` and a few others, short and long names are the same option. `git push main` does not cover `git push origin main`: write `git push * main`.

On Windows capital letters make no difference, and PowerShell's short names count as what they stand for: `rm`, `del` and `ri` are `Remove-Item`. One thing is stricter there: `git branch -d` on the allowed list does not allow `git branch -D`.

## Which commands count

Every command in the line:

- the ones joined by `&&`, `||`, `;`, `|`, `&` and new lines, in brackets, loops and functions
- the ones in `$( )`, backticks and `<( )`, also within double quotes and here-documents
- what `sudo`, `env`, `timeout`, `nice`, `nohup`, `time`, `xargs`, `find -exec`, `eval`, `bash -c`, `powershell -Command` and `cmd /c` run

A program that runs another one needs a rule as well on the allowed list. Either it has its own, or one rule names both: with `sudo` and `systemctl restart` on the list, or with `sudo systemctl restart`, the line `sudo systemctl restart nginx` runs. `cd app && npm test` needs `cd` on the list, too.

Text that is no command counts for nothing: `git commit -m "git push --force"` and a comment are free.

### What the allowed list never answers for

If a command cannot be taken apart for certain, the call goes the normal way, whatever is on the list:

- a quote, a bracket or the line itself has no end
- the program is named by a variable, a pattern or another command (`$CMD test`)
- the output goes into a file; `2>&1` and `/dev/null` are none
- variables are set, for the command or before it (`CI=1 npm test`, `env CI=1 npm test`)
- a loop, a condition, a function, arithmetic, or in PowerShell a script block or an expression
- it runs what comes in (`curl … | bash`), an encoded script, or a program like `strace` or `parallel` whose options Coy does not know

The forbidden list searches the same line as well as it can.

## What stays as it is

- A session that has no shell gets none from a rule.
- A `PreToolUse` hook that blocks still blocks. One that asks is answered by the allowed list. A forbidden command reaches no hook, and if a hook changes a call, the lists judge the new one.
- An agent whose permission for an action is "block" stays blocked, and a schedule still deletes nothing permanently.
- Coy refuses by itself what would wipe a disk or runs a script straight from the Internet, also when it is allowed here.
- On a bot's approval card the allowed list answers for you, also for an action whose permission cannot be remembered. `gh` on the list allows `gh repo delete`.

In a tab of the side terminal only the forbidden list counts, because the line goes to whatever runs in that tab. Hooks, MCP servers and other programs that Coy starts by itself are not looked at. If another agent program (ACP) asks Coy about a command, the lists answer as they do for Coy’s own shell; what such a program runs without asking they never see.

## What the agent reads

```text
Error: this command is forbidden by the user's command permissions and was not run.
Forbidden: git push --force origin main (rule: git push --force)
Message from the user: Push without --force. If the branch has diverged, ask me.
Do not run it in another form. Follow the user's message; if it leaves no way on, stop and say so.
```

Without a message the last line is: `Do not run it in another form or reach the same result another way. Go on with what does not need it, or stop and say so.`

## Who can change the lists

You, on the page or by asking an agent. The agent has `read_rules` and `set_command_rules` in its `setup` tool. It is told to change them only because you asked for it, and its answer counts the entries before and after. A run that nobody watches, a sub-agent and a bot of another kind are refused there. A repository or a plugin cannot bring a list along, and a paired phone cannot write one. The lists hold against slips, not against intent: an agent can also write the settings file like every other file that you can write.

If the settings file is damaged or gone, nothing is allowed by the list, and what was forbidden stays forbidden until Coy ends.
