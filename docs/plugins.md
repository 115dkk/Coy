# Plugins in Coy

A marketplace lists plugins and tells Coy where to find each one. Adding the marketplace alone does not install its plugins. Installing a plugin enables it. Only install plugins you trust: their hooks can run commands with your permissions, read the conversation, change tool input or refuse a tool call. MCP servers can run programs or contact other computers.

This describes the core API. It does not require a particular desktop or phone interface.

## Add a plugin or browse a marketplace

Use `plugins/addPlugin` with a GitHub `owner/repo`, an HTTPS or SSH Git URL, or a local directory. Add `#branch` or `#tag` to a repository to select a revision. Use an absolute path or start a relative path with `./` to distinguish it from GitHub shorthand.

For example, this request adds a marketplace and installs its only plugin:

```json
{"id":1,"method":"plugins/addPlugin","params":{"opId":"add-writing-tools-1","source":"115dkk/good-korean-claude"}}
```

- `115dkk/agent-skills` installs `115dkk-skills` from the repository root.
- `115dkk/good-korean-claude` installs `good-korean-claude` from the repository root. The writing checks use Python 3. The translation check also needs the model service the plugin calls.
- `115dkk/gpt-harness` installs only `plugins/gpt-harness`. Its startup scripts can create command links and change Claude Code settings. Installing it does not supply a Claude CLI, a model subscription, or credentials.

When a marketplace lists several plugins, the answer says `selectPlugin`. If none can be installed, it says `noInstallablePlugins`. Read `marketplace.plugins` for the names and reasons. A repository that contains neither a marketplace nor a plugin is refused.

To browse first, use `plugins/addMarketplace` with `source` instead. `plugins/listMarketplaces` lists the saved catalogs without fetching. To install an entry, give `plugins/installMarketplacePlugin` the marketplace `id` as `marketplace` and the entry `name` as `plugin`. Each write needs its own `opId`. For example:

```json
{"id":2,"method":"plugins/installMarketplacePlugin","params":{"opId":"install-gpt-1","marketplace":"115dkk-gpt","plugin":"gpt-harness"}}
```

Coy reads `.claude-plugin/marketplace.json`. It accepts relative directories (including `./`), `github`, `url`, and `git-subdir` entries. A Git entry can specify `ref` and a full 40-character lowercase commit `sha`. The commit takes precedence. Other sources, including npm, archive and command, are listed but cannot be installed. Coy does not run package installers, repository hooks or checkout filters, or fetch submodules.

Git uses your system and global settings, including your credential helper, proxy and certificates. Sign in with Git first if the repository is private. Coy cannot prompt for a password or a key passphrase. SSH uses your configuration and requires an already trusted host. Coy disables agent and port forwarding.

Only the selected plugin folder is installed, without `.git`. A relative symbolic link can share a file or folder with another plugin in the same repository. Coy installs a copy of the target, not a link. It skips absolute links, links that leave the repository, broken links, cycles and chains longer than eight links. If the plugin's source folder itself cannot be resolved, the catalog gives a reason. Git paths with names Coy cannot safely copy across platforms are left out of the checkout.

The marketplace file and each plugin manifest are limited to 2 MiB. Git packs and expanded trees are each limited to 256 MiB. The installed copy, including the contents of links, is limited to 256 MiB and 50,000 entries. Coy reads a local marketplace where it is and copies from it under the same link rules, using the marketplace folder as the boundary. A standalone local plugin stays in its original directory; Coy does not copy it.

## What loads from a Claude plugin

For an enabled plugin, Coy reads:

- Skills: `SKILL.md` files under `skills/` and under directories named by the manifest's `skills` path or list.
- Hooks: `hooks/hooks.json` and the Claude manifest's `hooks` declarations, either inline or in relative `./…json` files.
- MCP servers: `.mcp.json` and the manifest's `mcpServers` object, file path or list. A new managed install does not start servers during the copy. Use `plugins/reloadPlugins` to connect them in existing sessions, or open a new session.

Coy does **not** register slash commands from `commands/`, subagents from `agents/`, language servers from `lspServers`, output styles or themes. Copying their files or listing them in the manifest does not activate them. A plugin that supplies only these components can install successfully without adding anything you can use.

## Check for updates

`plugins/refreshMarketplaces` checks all marketplaces, or just the one named by `marketplace`. A refresh alone does not replace installed plugins. `plugins/pluginsStatus` shows the installed `version`, `commit`, `marketplace` and `updateAvailable`. Use the installed plugin's `id`, not its display title, as `plugin` in `plugins/updatePlugin`.

A version in `plugin.json` takes precedence over one in the entry. Any different version counts, even a lower number. If there is no version, Coy compares Git revisions. It uses the subdirectory's tree ID when available, otherwise the repository commit. A linked source or a plugin containing Git links uses the commit because a shared file can change outside the subdirectory. Uncommitted changes in a local folder without a new version are not detected automatically. Update manually to copy them.

Automatic updates are off by default. Send `plugins/setAutoUpdate` with `enabled` and either a `marketplace` or the installed `plugin` ID for a standalone Git plugin. Coy checks while the core is idle, starting about two minutes after startup. It remembers the last check across restarts and waits at least a day between rounds. A turn that starts during a download can defer installation. A failed download or copy leaves the old plugin available. Look at `updateError` and try a manual update, or wait for the next round.

Updates refresh skills and MCP connections. The next matching call uses the new hooks. An update can add a hook or server **without asking first**. `added` lists entries such as `hook:Stop` and `mcp:search` until you send `plugins/acknowledgePluginUpdate` with the installed plugin ID. This clears the notice, not the hook or server. To stop using a plugin, send `plugins/setPluginEnabled` with `enabled: false` or use `plugins/removePlugin`.

`plugins/removeMarketplace` keeps installed plugins unless you set `removePlugins: true`. Add the same source again to resume updates for a retained plugin.

## See what Claude Code already has

Only `plugins/listClaudePlugins` reads `~/.claude/plugins/known_marketplaces.json` and `installed_plugins.json`. It lists possible sources, including local install paths when a marketplace source cannot be resolved. It does not copy settings, add anything, or change either file. A null source means there is no usable address in those records. Adding a source to Coy is a separate action. The hooks you subsequently enable are programs and may themselves change files outside Coy.

## What a Claude hook sees

For plugins with `.claude-plugin/plugin.json`, Coy matches and sends Claude tool names and inputs. For example, `shell` becomes `Bash`, `write` becomes `Write`, and `ask_user` becomes `AskUserQuestion`. An `edit` that creates or overwrites a file becomes `Write`. Each line edit becomes an `Edit` with the replacement in `new_string`; `old_string` is empty when the prior text is unavailable. A refusal of any part refuses the entire call. A rewrite Coy cannot apply without losing information is logged and ignored. Pre-tool context is delivered with the successful tool result. MCP names and tools without a counterpart keep their original form.

Command hooks receive JSON on standard input. `args` runs the program directly; without `args`, the command uses a shell. `timeout` is in seconds. `CLAUDE_PLUGIN_ROOT` points to the plugin, and `CLAUDE_PLUGIN_DATA` to its persistent directory under Coy's `plugins/data/`. `statusMessage` goes to the hook event log.

`transcript_path`, when available, points to Coy's session export. Its first JSON line is the session header. The second contains `t: "compacted"` and a `messages` array. It is **not** Claude Code's sequence of user and assistant records. Stop hooks can use `last_assistant_message` when the export contains the answer. The Korean reply check uses that field first. A script that only reads Claude Code transcript records will not work unchanged.
