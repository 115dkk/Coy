---
status: accepted (2026-12-21)
---

# The Mixdog import copies a quiet Mixdog folder into an empty Coy folder, with its own journal

ADR 0007 gives Coy its own data folder and promises a first-run import that copies an installed Mixdog's data and never modifies it, "through a new step in the existing mixdog-migrate framework". A survey of that framework and of the data folder (2026-12-21) found the framework built for the opposite job. It upgrades a folder in place and then disposes of its sources: verified sources are deleted, quarantined ones are moved, shared files are deleted and expired sessions are purged. It finishes once per data folder (`complete.json`), after which it plans nothing again. Its manifest schema is frozen, and it knows three roots, none of them another product's folder. A copy that must never touch its source would have to switch all of that off and change the frozen format. The import is therefore its own step.

## Decisions

1. **A program step, before the daemon serves.** `coyd import-mixdog` runs while it holds Coy's data-folder lock, so no Coy daemon runs during an import. Two modes:
   - `--check` reports whether an import is possible and why not;
   - the import itself prints progress, as JSON lines with `--json`.

   When Coy's folder is empty and a Mixdog folder exists, the desktop's first-run screen offers the import, and the terminal program names the command on its first start. The source defaults to `~/.mixdog` (`%USERPROFILE%\.mixdog`); `--from` names another. Coy still reads no `MIXDOG_` variable.
2. **Only into an empty Coy folder.** The import refuses a Coy folder that holds sessions or a config, which is a folder someone has used. It accepts two starting states, and the tests cover both:
   - a folder Coy never started;
   - one that a first start has filled with only what it creates by itself: lifecycle files, migration bookkeeping, installation ids, the init marker, an empty search index, and empty state and ledger databases.

   Publishing into the second replaces the state and ledger databases and removes Coy's search index, which rebuilds only when it is missing or of another schema, never because it is stale. It keeps Coy's own lifecycle files, installation ids, init marker and migration bookkeeping. Merging two histories is out of scope.
3. **Only from a quiet Mixdog.** The import refuses to run while Mixdog runs, and holds Mixdog's data-folder lock for the whole copy, so Mixdog cannot start during the import. The person is told so before it starts.
   - Mixdog's discovery record must name no live daemon (its pid and process start time).
   - Mixdog's `daemon-owner.lock` must be lockable. The import opens the existing file read-only, without creating it, and holding an advisory lock writes nothing.
   - Its memory cluster must have no live postmaster.
   - Its `sessions-rewrite/` must be empty: a rewrite Mixdog left half done is Mixdog's to finish, so the person starts and quits Mixdog once.
4. **A newer Mixdog is the normal case.** Upstream is active and Mixdog updates itself while Coy does not, so the import must expect data a later Mixdog wrote.
   - It refuses when this Coy cannot open the state database or the usage ledger (an `application_id` or `user_version` it does not know). It also refuses when the Mixdog folder lacks `migration/complete.json`, meaning its own upgrade is unfinished. `--check` says plainly when the cause is that Mixdog is newer.
   - It opens every staged session log with this build's reader before publishing. A session this Coy cannot read is left out and named in the report instead of failing the import, because the reader refuses kinds and fields it does not know.
   - It carries the memory cluster only when `pgdata/PG_VERSION` matches Coy's pinned Postgres runtime, and says so when it does not.
   - It reports config keys this Coy does not know rather than dropping them unseen.
   - The search index is not copied, so its version does not matter.
5. **An allowlist, not a blocklist.** The import copies the following:
   - the config, harness, rules, project notes, prompt layers and output styles;
   - sessions and blobs, byte for byte;
   - the state database and usage ledger, through SQLite's online backup;
   - agents, bots, workflows, schedules, webhooks, hooks, goals, human-gate grants, prompts, events, plugins, skills, `projects.json` and the desktop's SSH hosts and port forwards, with schedules, webhooks, bots and channels imported paused, so that the same automation never runs in both daemons;
   - the workspace of sessions without a project (`userdata/workspace/unclassified`);
   - tool results;
   - API keys, from the files and from the keychain (decision 7);
   - the memory cluster (`pgdata`), without `postmaster.pid`.

   It copies nothing else. In particular it leaves:
   - derived caches and downloaded runtimes, including the search index and the helpers upstream built;
   - lifecycle files, logs and crash records;
   - migration bookkeeping, quarantine, the init marker and user-data backups (which only Mixdog can restore);
   - real git worktrees and their registry (decision 8);
   - Mixdog's device identity (`remote/`, paired-PC credentials);
   - OAuth sign-ins (decision 7);
   - the transcripts memory reads from (`<home>/projects/*.jsonl`);
   - 1.4.5 leftovers;
   - temp files.
6. **Rewritten while copied.** Absolute paths that point into the Mixdog folder are rewritten to Coy's: the config's `desktop.unclassifiedWorkspaceRoot`, and the plugin registry's roots. The config loses the Auto reasoning effort keys (ADR 0012), and the update-check cache is not carried. Session logs are immutable and are copied unchanged: a path in their history that names Mixdog's folder stays as it was written.
7. **API keys yes, sign-ins no.** API keys move:
   - from the `mixdog` keychain service to `coy`, for the accounts the config and the change marker name;
   - with Windows DPAPI files and the Linux fallback files copied as bytes (DPAPI uses no entropy, so a copy decrypts for the same user).

   OAuth sign-ins do not move. That covers provider token files, MCP sign-ins and the homes of ACP agents. Two programs holding one refresh token sign each other out when either refreshes, so the person signs in to Coy again, once per account.
8. **Sessions keep working where they can.** A session without a project runs in the unclassified workspace inside the data folder, so its folder lies inside Mixdog's. That workspace is copied, and each such session is moved to Coy's copy by appending a header change, as a project move does. Session logs themselves are never rewritten.

   Worktrees stay Mixdog's. A git worktree's metadata in the person's repository points at Mixdog's folder, so a copied worktree would be an orphan. A session whose folder is one of Mixdog's worktrees is imported read-only. Coy's own code and its file tools never write under the Mixdog folder and refuse a path there; a shell command a person or a model runs is outside what Coy can promise.
9. **Journaled and resumable.** The import plans the file list into `<Coy data>/import/mixdog/plan.json` and copies into `<Coy data>/import/mixdog/stage/`, journaling each file's state with a sync. A file larger than the journal's hashing threshold is checked by size and modification time instead of a hash. When everything is copied and checked, it moves the staged tree into place, journaling each move, and writes `done.json`.
   - An interrupted import resumes where the journal stopped. `--abandon` removes the stage, but only before the first move; after that the import can only be resumed.
   - Coy's daemon refuses to start while a plan exists without `done.json`.
   - A source file that changes during the copy stops the import, since Mixdog was meant to be quiet.
10. **Then Coy starts as usual.** Mixdog has already upgraded the copied stores to its own format, so nothing migrates. Coy opens them as its own and rebuilds the search index.
11. **Account references.** Routes, presets and agents can name a provider account the import did not carry, because sign-ins stay behind. The report lists them. A first use behaves as a route to a signed-out account, and the implementation checks whether a fresh sign-in binds the route again or needs the person to pick the account.
12. **Checked like the shared identities.** The proof is a run, as in ADR 0007's second step:

- **Fixture.** A Mixdog folder built with a stand-in for an installed Mixdog, a build from before the rename.
- **Source hashes.** The source tree is hashed, content and modification times, before the import, after it, after Coy's first start, after opening an imported worktree session and after one turn.
- **Trace.** The whole run is traced with `strace` to show no open for writing under the source.
- **Platform.** It runs on Linux only.

## Considered options

- **A new root in mixdog-migrate**, as ADR 0007 first said. Rejected: it changes the frozen manifest format, it needs every item to switch off disposal, and it needs a pass that can run after `complete.json` exists. The existing cross-root driver (`desktop_profile`) deletes its sources, which is exactly what this step must never do.
- **Run on the serving core**, as `migrate/profile/adopt` does. Rejected for the copy: a running core writes the folder being filled. The serving core can still report readiness through `coyd import-mixdog --check`.
- **Copy OAuth sign-ins and warn.** Rejected: signing Mixdog out is modifying it, whatever the files say.
- **Rewrite session histories.** Rejected: session logs are immutable by design (FORMAT.md §1).

## Consequences

- People sign in to their providers and MCP servers again after an import.
- Conversations that ran inside Mixdog's worktrees can be read in Coy but not continued.
- Imported schedules, webhooks, bots and channels wait paused until the person turns them on in Coy (and off in Mixdog).
- Transcripts that memory has not yet taken in are not carried (`<home>/projects/*.jsonl`); what memory already holds is.
- ADR 0007 decision 3 is amended: the import is this step, not a framework step.

## Amended: what else a Mixdog folder holds (2026-12-21)

Building the import (part 1) found stores in a Mixdog folder that decision 5 names in neither list. Each is decided here, so the allowlist stays a list of names and nothing is copied by default.

**Copied as well:**

- `.mcp.json`, the MCP servers the person configured, and `project-connectors.json`, which connectors each project uses. They are configuration, like the config. The MCP sign-ins they lead to stay behind as decision 7 says, so a server that needs one asks again.
- `session-hidden.json`, which sessions the person hid. Sessions are copied, and their visibility belongs to them.
- `tui-prompt-history/`, the terminal program's prompt history, so the up arrow still finds what the person typed.
- `core-memory.json`, the memory state kept beside the cluster. It is copied whether or not the cluster is (decision 4); without the cluster, memory starts from what this file holds.
- `routine-results.json` and `work-provenance.json`, the record of what automation ran and where work came from. Like session logs they are history: copied unchanged, with any path into the Mixdog folder left as written.
- `heartbeat.json` and `heartbeat/`, the bots' heartbeat state. Bots are imported paused (decision 5), so the state waits with them and nothing beats twice.

The rewrite of decision 6 applies to the configuration among these (`.mcp.json`, `project-connectors.json`): an absolute path into the Mixdog folder becomes the same path in Coy's, and the report names each one.

**Left behind as well:**

- `connector-accounts-by-conversation.json` and `connector-accounts-in-use.json`, which bind conversations to connector accounts. Those accounts are sign-ins, which stay behind (decision 7); the bindings would name accounts Coy does not have.
- `quota-resume.json` and `gateway-session-routes.json`, the state of work Mixdog has in flight. A quiet Mixdog (decision 3) has none worth carrying, and Coy builds its own as it works.
- `server-windows.json` and the other window and restore state of Mixdog's Electron desktop. Coy's desktop is a different program with its own state.

A store a later Mixdog adds is in neither list, so it is not copied. `--check` names every top-level entry of the Mixdog folder that is in neither list, so the next amendment starts from a report instead of a survey.
