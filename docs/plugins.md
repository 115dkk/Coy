# Plugins in Coy

A marketplace lists plugins and tells Coy where to find each one. Adding the marketplace alone does not install its plugins. Installing a plugin enables it. Only install plugins you trust: their hooks can run commands with your permissions, read the conversation, change tool input or refuse a tool call. MCP servers can run programs or contact other computers.

## In the desktop app

Open Settings › Skills and plugins › Plugins.

- **Add** takes a GitHub `owner/repo`, a Git address or a folder, and finds out whether it is a plugin or a marketplace. A marketplace with several plugins opens with a search field, and each plugin has its own Install.
- **Update automatically** is a switch per marketplace, off at first. Coy then looks once a day, while no task runs. **Check for updates** looks now, and a plugin with a newer version gets a button Update.
- When an update brings a hook or an MCP server that was not there before, the plugin says so until you press OK or turn it off.
- If Claude Code on this computer has marketplaces or plugins that Coy does not, the page offers to bring them over. Claude Code stays as it is.
- A plugin's commands stand behind `/` in the message field, and its agents on the page Agents.
- Each plugin says which agents have it. **Change** on its page opens the ticks, one for all agents and one for each, and **Allot automatically** leaves the choice to a model. The page Agents has the same ticks at each agent, and at the head.
- **Allot to agents** asks once about all plugins and shows what would change and why. Nothing changes before you press Apply, and what you chose yourself stays. The question goes on while you are on another page.

The rest of this page has the rules, and the methods of the core for other clients.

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
- Commands: Markdown files under `commands/`, or the manifest's `commands` paths **instead**. A path can name a file or a directory. A command map can name a file with `source`; inline `content` is not loaded.
- Agents: Markdown files under `agents/`, or the individual files in the manifest's `agents` **instead**.
- Hooks: `hooks/hooks.json` and the Claude manifest's `hooks` declarations, either inline or in relative `./…json` files. [Hooks in Coy](hooks.md) is for people who write them.
- MCP servers: `.mcp.json` and the manifest's `mcpServers` object, file path or list. A new managed install does not start servers during the copy. Use `plugins/reloadPlugins` to connect them in existing sessions, or open a new session.

Coy does not register language servers from `lspServers`, output styles or themes.

### Use a command as a skill

In a plugin named `demo`, `commands/db/migrate.md` is `demo:db:migrate`. Each subfolder adds a colon-separated segment. An explicitly listed file takes its filename without `.md`; a `source` map entry takes its key. A command's frontmatter `name` does not rename it. A skill at `skills/x/SKILL.md` wins over `commands/x.md` in the same plugin.

Existing plugin skills keep their bare names and switches. For two skills with the same name, the first enabled, in-scope source with the required features wins: the person's folder, then plugins in registry order, then the built-ins. The other eligible rows are `hidden`. Switching off only the winning row lets the next one take its place.

Start a prompt with `/demo:db:migrate "feature one" main`, `$demo:db:migrate "feature one" main` or the usual `Skill: "demo:db:migrate"` header, a blank line and the arguments. The model can use `Skill` with `{"name":"demo:db:migrate","args":"\"feature one\" main"}`. A mention in the middle of prose selects a skill without taking the rest of the message as arguments.

- In [Claude plugin skills and commands](https://code.claude.com/docs/en/skills#available-string-substitutions), `$ARGUMENTS` gets the whole string. `$0` and `$ARGUMENTS[0]` get `feature one`. With `arguments: [branch, base]` or `arguments: branch base`, `$branch` and `$base` get the two values. A missing index stays literal; a missing named value is empty. If no placeholder receives input, Coy appends `ARGUMENTS: …`. Escape a placeholder with a single backslash.
- `${CLAUDE_PLUGIN_ROOT}`, `${CLAUDE_PLUGIN_DATA}`, `${CLAUDE_SKILL_DIR}` and `${CLAUDE_SESSION_ID}` name the installation, the plugin's persistent data location, the Markdown file's folder and the current thread. Other skills retain Coy's existing substitutions.
- Coy leaves `@file` references, inline shell commands and fenced `!` blocks in the text. It **does not run** the commands. A note tells the model it can use its shell tool under the person's permissions.
- `disable-model-invocation` uses Coy's user-only gate. The model can reload the skill after the person invokes it in that conversation. `user-invocable: false` removes it from explicit selection. Known `allowed-tools` can request tool loading, never approval. Coy ignores the skill's `model` and does not interpret Claude permission patterns.

### Delegate to a plugin agent

`agents/review/check.md` becomes `demo:review:check`. Frontmatter `name` replaces the last segment. An explicitly listed file omits its parent folders. The head can use `agent` with `{"action":"spawn","agent":"demo:review:check","prompt":"Review the change"}`. A bare `check` works only when unambiguous; a local definition wins. The head sees the description, not the worker's instructions. Each plugin list in the prompt has a 16 KiB budget and the same short selection text as skills.

Coy intersects `tools` with the parent's tools and those of the plugin's own servers, removes `disallowedTools` and applies the worker's own restrictions. Unknown Claude tool names give no tools. On Anthropic routes `inherit` uses the parent's model, and `opus`, `sonnet`, `haiku` or `fable` can select a listed model on that provider. Otherwise Coy uses normal worker routing. Agent `skills`, `hooks`, `mcpServers` and `permissionMode` are ignored. Disabling or removing the plugin withdraws it from new selections and spawns, not from a worker already running.

### Show components in a client

- `plugins/pluginsStatus` adds optional `commandCount` and `agentCount` beside `skillCount`. They count files, not active rows: a shadowed command still counts. An older core can omit them.
- The same row has `hooksElsewhere` when hooks of the plugin name no program for this system ([`platforms`](hooks.md#one-hook-for-several-systems)): a list of `event`, `matcher` (`null` for none) and `systems`, the ones that have a program. These hooks do not run here, and that is no failure.
- A hook that cannot do its work is told once in the conversation, as a notice with the code `hook-failed`. Its `params` are `program`, `event`, `why` (`otherSystem`, `notExecutable`, `notFound`, `timedOut`, `ended`, `unreadable` or `failed`), `refused` (`yes` or `no`), and where they apply `plugin`, `system`, `seconds` and `number`. `detail` has the hook's own words.
- `skills/skillsStatus` includes commands with `source: "plugin"`, the registry ID in `owner.id`, `editable: false`, `argumentHint` and `userInvocable`. Use `name` for invocation and the full `key` for `skills/setSkillEnabled`. `skills/skillContent` accepts either and returns the unexpanded body.
- The `agents` section and setup's agent list include `id`, `description`, `plugin` (registry ID), `locked: true` and `editable: false`. The prefix of `id` is the plugin's name. `agent/getAgentDefinition` reads the instructions by that ID.

## Who has a plugin

Everybody has a plugin until something else is said. An allotment ([ADR 0035](adr/0035-each-agent-has-its-own-plugins.md)) names the agents that have it, with its skills, its MCP servers and its hooks: `lead` is the head and Mixy, the other IDs are those of the `agents` section. A bot has what it is named for and what `lead` has. A plugin's own agents always have it. Its hooks do not run for an agent that does not have it. Both have to agree, the allotment and the projects of `config/setExtensionScope`.

- The head's list of agents names after each one the plugins that it has and the head has not. When the head calls a skill of theirs, the answer names them.
- `/name`, `$name` or the `Skill:` header, typed by the person, loads the skill whoever has it. The tools of the plugin's servers and its hooks come with it, for the rest of the conversation. The hooks of a plugin that is kept for other models ([ADR 0046](adr/0046-instructions-of-a-model-can-be-a-skill-and-bring-plugins.md)) do not.
- With delegation off (Solo), or without an agent to give work to, the head has every plugin. A conversation that is switched to Solo gets them, and goes without them again when it is switched back.
- A change holds for new conversations and for agents started from then on. One that runs keeps its list of skills, its tools and its hooks, and so its prompt cache. When its agent was given the plugin meanwhile, the first skill of it that is loaded brings the rest along.

When a plugin is installed, Coy asks the model of the background work (Maintainer, else Main) who needs it, from the names and descriptions of its skills, its servers, the events of its hooks and the roles of the agents. It asks again when an update brings other skills, servers or hooks, or when an agent is added. It does not ask about a plugin that has only hooks: everybody has it until a person says otherwise. The installation does not wait for the answer. What a person has decided is never asked about, and neither is a plugin that was there before, until someone sends `plugins/allotAgents`. Whoever installs a plugin or adds an agent is answered by Maintainer's model or Main's, whether Maintainer is on or not. What an automatic update brings is asked about only while Maintainer is on, as with the titles of sessions; a new installation has it off, and the plugin then stays with those who had it. `plugins/allotAgents` is answered either way, and with `anew` it hands the named plugins back to Coy that a person had decided about.

For a client:

- `config/setExtensionAgents` takes `plugin` and `agents`: a list of IDs, `[]` for nobody, `null` for everybody. It answers like `plugins/pluginsStatus`.
- Each row of `plugins/pluginsStatus` has `agents` (`null`: everybody) and `agentsBy` (`coy`, `person` or `null`). `agentsAsking: true` is there while Coy asks, and `agentsError` with the reason when the last question failed; everybody, or whoever had it before, has it then.
- `plugins/allotAgents` takes `apply` and, for some plugins only, `plugins`. It waits for the model, up to three minutes. The answer has `applied` and a row for each plugin that is on and has skills or servers: `plugin`, `title`, `agents` and `agentsBy` as they are, `proposed` as they would be, `changes`, `why`, `kept` (a person decided it, and it stays) and `undecided` (the answer named nobody for it, and it stays). `apply: true` after `apply: false` takes over what was shown without another question, as long as the plugins and the agents are the same.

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

`send_to_phone` has no counterpart. A hook sees that call under its own name, and then a `Read` for each file with its whole path. A hook that refuses or asks about reading a file therefore does the same when an agent sends it to a phone. The `Read` is a check only, so no `PostToolUse` follows it. If a hook would rewrite it, the file is not sent.

Command hooks receive JSON on standard input. `args` runs the program directly; without `args`, the command uses a shell. `timeout` is in seconds. `CLAUDE_PLUGIN_ROOT` points to the plugin, and `CLAUDE_PLUGIN_DATA` to its persistent directory under Coy's `plugins/data/`. `statusMessage` goes to the hook event log. A hook that fails lets the call go on unless it says `"onFailure": "block"`, as in Claude Code. The hooks of one event run at the same time.

`transcript_path`, when available, points to Coy's copy of the conversation, one record a line as in Claude Code's own transcripts, and with its names for the tools. [What it leaves out](hooks.md#the-transcript) stands there. Stop hooks can use `last_assistant_message` and need not read the file.
