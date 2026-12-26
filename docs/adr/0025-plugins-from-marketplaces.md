---
status: accepted (2026-12-23)
---

# Coy installs plugins from marketplaces and translates calls for Claude hooks

The owner publishes plugins for Claude Code. Two marketplaces put their plugin at the repository root. Another puts it under `plugins/gpt-harness`. Registering the repository as a plugin happened to work for the first two and presented an empty plugin for the third. Even a plugin Coy found could ask to check `Write|Edit` and never see a call: Coy calls its tools by other names, with other inputs.

## Decisions

1. **A marketplace and a plugin have separate records.** `plugins/marketplaces.json` holds the catalogs, their sources and update switches. A remote marketplace has a checkout under `plugins/marketplaces/`. A local one stays where the person keeps it. `plugins/registry.json` still names the roots that skills, hooks and MCP read. Additive fields describe where an installed copy came from and what changed. Existing registrations need no conversion.
2. **Only the selected directory becomes a managed plugin.** Read the [marketplace entry](https://code.claude.com/docs/en/plugins/marketplace-reference) separately from its neighbours. When it supplies the manifest, write `.claude-plugin/plugin.json` in the staged copy, never in the publisher's files. The [manifest reference](https://code.claude.com/docs/en/plugins/manifest-reference) makes this independent of `strict`. With a manifest present, `strict: false` forbids competing component declarations. The manifest's version takes precedence.
3. **Fetch before publishing.** Use a new, bounded Git checkout with no prompts, submodule fetches, repository hooks, file system monitor or checkout filters. Keep the person's system and global Git configuration for authentication, proxies, certificates and SSH. Allow the initial HTTP redirect so renamed repositories work. Do not execute a marketplace command or install dependencies. A writer lock distinguishes a busy updater from a failed fetch. The plugin mutation lock protects the final directory exchange and registry write. Keep the old directory until the write succeeds. Readers do not wait on a network operation to list the last catalog.
4. **Automatic updates require a choice.** The person opts in per marketplace or per standalone Git plugin. The daemon uses its existing idle schedule. A timestamp in the data directory limits checks to one round a day, including failed rounds and restarts. Recheck idleness before publication. Compare version strings for inequality, not semantic ordering. Without a version, compare a Git tree ID for a managed subdirectory, otherwise a commit when known. Record failures and keep the installed copy. A new hook or MCP server does not stop an update. Its notice remains until acknowledged.
5. **Translate at the hook, not at the tool.** Only groups from a Claude manifest see the [Claude Code hook](https://code.claude.com/docs/en/hooks) name and input. Match and evaluate `if` on that same representation. Split a batch before matching, combine refusals and accept a rewrite only when it can be mapped back. The approval pipeline still judges the Coy call. A question has a separate hook entry point so it does not prompt for approval of a prompt or start running unrelated rules.
6. **Discovery is explicit and read-only.** The core reads Claude Code's two plugin indexes only on request. It does not adopt Claude Code's enabled state or use its cache as Coy's plugin registry.

7. **Commands use the skill catalog.** A [Claude command](https://code.claude.com/docs/en/plugins/components#commands) is a file-backed skill with a qualified name. Keep existing skill names and source keys so settings still apply. Render arguments at invocation, never execute embedded commands, and compare template revisions rather than the arguments when refreshing or compacting a conversation.
8. **Plugin agents are worker roles, not editable agents or bots.** Resolve names from enabled installations at delegation time. Only the worker receives the instructions. Persist the intersection of the parent's tools and the role's restrictions as the worker's schema allowlist, including across resume and route changes. A model alias can select a model only on the parent's Anthropic provider. Bound plugin additions to each model-facing list without truncating the settings catalog.

### Shared files and portable checkouts

Build the checkout index from `ls-tree`, omitting submodules and paths with unsafe or nonportable components. Check out all remaining files, not just today's catalog entries: a plugin can reference a sibling, and a later install must work from the saved checkout. Keep the tree IDs and path modes under `.git`. With `core.symlinks=false`, a tracked link is just text on every platform.

[Claude Code's cache](https://code.claude.com/docs/en/plugins/host-marketplace#share-files-within-a-marketplace-with-symlinks) preserves links inside a plugin and copies targets shared with other plugins. Coy copies both. Resolve relative targets against the Git listing, or inspect each component without following links in a local marketplace. Stay inside that repository or marketplace, never enter `.git`, and skip broken links, cycles and paths that cross more than eight links. A bad source folder prevents installing only its own entry. All copies count against the same limits. For an unversioned linked source or a plugin containing Git links, compare commits instead of subtree IDs so changes to shared files are visible.

## Considered

- **Run every plugin from the marketplace checkout.** A refresh would change running code even with updates off. Removing a catalog would also remove installed plugins. We accept a second copy of the selected folder instead.
- **Rename tools throughout the core.** That would change existing policy, recorded conversations and non-Claude hooks. A per-group translation lets two plugins observe the same call in different formats.
- **Write another transcript for Claude plugins.** A second conversation file would need its own retention, deletion and access rules. Keep the existing export and supply the current assistant text for Stop hooks that need the reply.

## Consequences

The name used for installation can differ from the name on the plugin's skills. Clients retain the marketplace ID and entry name for installation, and the registry ID for later actions. A local plugin installed through a marketplace is a snapshot, unlike a standalone local registration. A new managed installation announces the change without starting its MCP programs in the install call. Updates use the same reconciliation as a manual update.

Checking a source does not make its code trustworthy. Once enabled, hooks run with the person's permissions. Until [ADR 0039](0039-hooks-that-are-programs-cost-little-and-say-where-they-run.md) a script that reads only Claude Code's per-message transcript format could not read Coy's export. [Plugins in Coy](../plugins.md) describes these limits and how to update or disable a plugin.
