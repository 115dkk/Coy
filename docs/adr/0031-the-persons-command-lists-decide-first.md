---
status: accepted (2026-12-25). The owner asked for the lists and settled what each of them does; the rules for matching are to be tried with real sessions
---

# The person's lists of commands decide before everything else

Auto mode (ADR 0013, ADR 0021) weighs a call against rules in prose. For some commands there is nothing to weigh. The owner asked on 2026-12-25 for two lists besides it: commands that always run, and commands that never run.

- **Allowed**: neither an approval nor auto mode is asked. If several commands are put together, all of them have to be on the list. Only the command is written.
- **Forbidden**: blocked without an approval and without auto mode. If one of several is on the list, none runs. The command is written with a message for the agent, a reason or what to do instead. The message goes out together with Coy's own words, and the person sees beforehand what the agent will read.

## Decisions

1. **The lists hold in every mode**, whether auto mode is on, off or unavailable, for the conversation, its agents, ultracode runs and automations. No model is asked, so they cost nothing and give the same answer each time.
2. **Forbidden wins.** The order for a shell call: the session's own tools (a session that may only read has no shell), forbidden, hooks, forbidden again if a hook has rewritten the call, allowed, then auto mode and the approvals as before. A hook that blocks still blocks. A hook that asks is answered by the list, because the list is the person's own word.
3. **Coy's own hard blocks stay.** What would wipe a disk or runs a script straight from the Internet is refused by the exec policy also when it is allowed here. The page says so.
4. **A rule is words, and the two lists read them differently**, each toward the safe side.
   - _Allowed_: the command begins with these words. `cargo test` covers `cargo test -p coy` and not `cargo build`.
   - _Forbidden_: the program and its subcommands in this order, with options between them skipped, and the rule's options anywhere, joined or apart. `git push --force` covers `git -C app push origin main --force`, and `rm -rf` covers `rm -r -f` and `rm -fr`.
   - In both, `*` stands for any characters within a word, and a program is known by its name with or without a folder and `.exe`. On Windows capital letters make no difference, and PowerShell's short names count as what they stand for.
5. **Every command in a line counts**: those joined by `&&`, `||`, `;`, `|`, `&` and new lines, those in `$( )`, backticks and `<( )`, what `bash -c`, `powershell -Command`, `cmd /c`, `xargs` and `find -exec` run, and what stands behind `sudo`, `env`, `timeout` and their like. For the allowed list such a carrier has to be covered as well, by a rule of its own or by one that names both (`sudo systemctl restart`).
6. **What cannot be taken apart is never allowed by the list.** An open quote, a program named by a variable, output into a file, variables set before the command: the call goes the normal way. For the forbidden list the same line is searched as well as it can be.
7. **It is a guard against slips and not a fence.** A script file, a Makefile or `npm run` can run anything, and nobody sees it in the line. The page says so in one sentence. What must not be possible belongs behind the rights of the system.
8. **One function makes the text** that the agent reads, in `mixdog-protocol`, and the page shows its result. So the preview is the message.

   ```text
   Error: this command is forbidden by the user's command permissions and was not run.
   Forbidden: git push --force origin main (rule: git push --force)
   Message from the user: Push without --force. If the branch has diverged, ask me.
   Do not run it in another form. Follow the user's message; if it leaves no way on, stop and say so.
   ```

   Without a message the last line reads: `Do not run it in another form or reach the same result another way. Go on with what does not need it, or stop and say so.`
9. **The lists are the person's settings and nothing else.** No repository and no plugin can bring one along or change one. An agent changes one when the person asks it to (amended on 2026-12-25, below).
10. **The verdict travels as data**, as auto mode's does: `toolMeta` has the code `command-rule` and the rule, and the desktop says it on the call's card in the person's language.

## Amended on 2026-12-25: an agent may write the settings that decide about it

The first version kept the agents from their own settings in two ways. Upstream's `setup` skill told them never to edit the configuration files, and Coy's file tools refused to write the settings file. The owner had asked their Coy to put 109 rules into auto mode. It declined, looked for the place where the ban was written, and asked them to type the rules in by hand. The owner's decision: the ban goes. The settings are theirs, and who writes them down for them is theirs to say.

- `setup` has `read_rules`, `set_auto_mode` and `set_command_rules`. A value that would count for nothing is refused with its place and the reason, and the answer counts what is in each list before and after.
- The file tools write the settings file as any other. What has no action is edited there, with a copy made first.
- What stays: the change is asked for in the conversation, and not by a page or a file that the agent reads. A run that nobody watches, a sub-agent and a room of bots are refused by `setup`, as for the prompts of every conversation. In a session that asks for approvals, this call is asked about like others, and with auto mode on its judge weighs it by the person's own rules.
- What it costs: with auto mode on and rules that allow it, a prompt injected by a page could have the agent loosen its own rules. The person who minds writes one rule against it.

## Later

- Lists for one project, kept in the person's settings under its folder.
- "Always allow this command" on an approval card writes the rule.
- Commands of other agent programs (ACP), which run their own shell and ask through Coy.
