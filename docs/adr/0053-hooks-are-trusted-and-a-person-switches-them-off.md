---
status: accepted (2026-12-28)
---

# Hooks are trusted and a person switches them off

A person installs a plugin for its skills and its tools. One of its hooks may cost a model request on every call, or refuse work the person wants done. Until now the choice was to do without the whole plugin or to edit a file that its next update replaces. A folder had the opposite problem. Its hooks never ran unless somebody wrote the path in a list by hand.

## Decisions

1. **A hook is on to begin with.** This holds for a person's own files and for installed plugins. A plugin's hooks still go with its agents and models (ADR 0035 and ADR 0046). Switching a hook on does not switch its plugin on.
2. **A repository is somebody else's programs.** Coy asks once for the folder. Until the person says yes nothing in its hooks files decides anything, not even a rule that allows a call or a switch that turns other hooks off. A no holds too. Waiting for an answer is not an error.
3. **An answer covers one folder and the copies Coy makes of it.** A task in a worktree and an agent in an isolated copy read the hooks where they work. The answer for the source folder counts there. Every other folder needs its own answer, even a subfolder of the original or of a copy.
4. **A switch belongs to a name, not a file position.** The name includes the source, event and a short digest of the declaration. The digest covers the matcher, type, `if`, `shell`, `platforms` and what runs. It includes the input to an MCP tool and the model and `continueOnBlock` for a prompt. Coy takes it before filling in paths or choosing a program for this computer. For an older `toolBefore` rule it covers the rule except for `enabled`. A switch stays when a plugin goes away.
5. **The agent's setup tool cannot change the switches.** Coy keeps them in their own section of `mixdog-config.json`. The next event reads the change, even in a conversation already running. A hook that is off takes no other hook's place when two would run the same program.

## Considered

- **A yes for each hook.** Installing one plugin could ask the same question a dozen times. The person has already chosen the plugin.
- **Trusting the hooks of a clone.** Reading a stranger's source would be enough to start a program with the reader's permissions.
- **A fingerprint of the script's contents.** Each repair of the script would turn a hook back on. A line for a shell need not even name a file, and the file may call others.

## Consequences

A yes covers what a later pull brings. Coy remembers the names the person saw and marks the others as new, but does not wait before running them. A different command has a different name. New contents at the same command do not. The list is a way to choose what runs, not a check of the programs themselves.

An older Coy passes over the section (ADR 0032). It still goes by `trustedProjects` for a folder and does not know which individual hooks the person switched off.
