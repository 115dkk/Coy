# Setup domain notes

## Models and workflow

- Take `effort`, `fast` and `modelParameters` from `list_models` with
  `catalog.model` (plus `provider` if several offer it), not from memory.
  Web Search needs native search (`catalog.webSearch`); `set_web_search_route`
  changes the model, not the tool switch.
- `set_route` sets Main for new sessions. A New task pick seeds an unset
  default but leaves an existing one alone. `route.account` pins a Main or
  agent model to one account. `set_model_preferences` changes `hidden` or
  `favorite`; `list_models` reports both but omits hidden custom models.
- `route.fallbacks` works on Main, agents, bots (including Mixy) and Web Search.
  A Lead or bot picking a model in the chain tries it first, then the rest in
  order. Unlisted picks and pinned workers do not inherit Main. Changes take
  effect at the next hop; `[]` stops further hops. `status model` and
  `status agents` show each session's position and failures. `next` is not an
  availability check. A recovered primary can return automatically.
- `reset_route_fallback` restarts the chain next turn. After a usage limit,
  `continue_in_model` switches models but the user resumes the turn;
  `schedule_quota_resume` resends it at reset. These are session actions, not
  saved defaults. Another session must be hosted by the app or daemon. A bot
  thread reaches only that bot's sessions.
- `set_workflow` reaches running conversations as a reminder next turn, not a
  prompt replacement. `set_orchestration_mode` sets the default delegation
  mode independently of the pack and roster.

## Definitions and instructions

- Read before editing. For part of a workflow or agent body, edit the user
  copy at `read_definition`'s `path`, keeping its front matter. Without a
  path use `save_definition`. Matching the shipped text removes the override
  so updates apply. Change display names, not workflow or agent ids.
- On creation, `definition.kind` defaults to bot in Mixy's chat and workflow
  agent elsewhere. `restore_definition` restores an archived bot or agent,
  not a live built-in's defaults. Reset built-ins in Agents.
- Rename a user skill with `originalName` and `name`; `definition.whenToUse`
  is its `when_to_use` line. Disable rather than delete. Built-in and plugin
  skills accept only `toolDependencies` edits (`null` restores the originals).
- Instructions has no `status` domain. Under the explicit-request rule, use
  `list_harness_texts`, `read_harness_text`, then `save_harness_text` with the
  `revision` as `expectedRevision`. Groups: `shared` (system prompt), `role`
  (including built-in agents and `mixy`), `outputStyle` (`common` is the
  shared format), `delegation`, `model`, `project`. `set_output_style` chooses
  a style, not its text. Switches, ordering, resets, adding or deleting user
  texts and prompt preview have no setup action.
- For Mixy use `read_definition` on agent `lead`, then `save_definition` with
  `body` or `persona`, one per call. Use `revision` or `personaRevision`
  respectively as `expectedRevision`. Mixy cannot be created, deleted or restored.

## Bots

- `set_agent_route` affects open chats next turn. A running turn keeps its
  model. Connector and built-in changes affect tool availability at once;
  the next turn names the changes, but cached descriptions can lag.
- Check-ins default off. `set_heartbeat_enabled` and `set_heartbeat_interval`
  take `agent` for one bot. Omitted or `lead` means Mixy; another bot must
  name itself. Count the interval (default 60 minutes) from the last check.
  Mixy wakes only for issues after 30 minutes without a sent turn or desktop
  keyboard, mouse or wheel input. `status features` shows Mixy's `heartbeat`
  and lists other enabled bots under `heartbeat.bots`. Both writes return
  `previous` for the changed setting.
- `set_reactions_enabled` controls emoji reactions (on by default);
  `status features` reports them. `set_bot_order` changes `botOrder` in
  `status agents`.
- A chain stops after three bot-to-bot handoffs by default. Ask the user before
  continuing. Neither `setup` nor a Coy settings page changes the limit.

## Providers and accounts

- `status providers` lists configured providers. `detail: true` adds all
  providers, key sources, expiry, account ids and switching policy.
  `forget_provider_auth` removes one OAuth account (`accountId` required when
  several exist) or an API key (no `accountId`).
- `set_provider_account`: `manual` stays on the selected account, `limit`
  switches at a limit, `headroom` starts each session with the most headroom.
  `order` needs every account id once. `useCredits` permits paid credits after
  plan limits; `usageCap` limits each window of one account.
- Turning `set_quota_auto_resume` off cancels automatic resumes, not those
  the user reserved. Check `quotaAutoResume` in `status providers`.
- Only the user adds, edits, tests or removes custom providers (`custom: true`)
  in Providers. They can skip model discovery (up to 60 seconds) and type ids.
- Local Provider has a Coy-managed endpoint. For hardware, models, downloads
  and recovery use `local-provider`; `status local-provider` shows installed
  models and progress, not the download catalog.
  `maintain_local_model` with `tune` measures for some minutes which settings run
  an installed model fastest here and keeps them.
- For `set_developer_option`, pass `riskAccepted: true` only after the user
  accepts the `warning` in `status developer`. Even then `allowAllActions`
  (Allow all actions) can only be turned off. Enabling is user-only, not
  available remotely or on a Coy page.

## Sessions, cache and memory

- Empty `experienceLevel` clears it. `set_ai_session_titles` affects future titles.
- Auto-clear: a provider window overrides the global one. `provider: "default"`
  covers providers without built-in windows. Never combine reset and duration;
  `resetProvider` needs a provider. `"unlimited"` without `provider` targets
  the current route's provider. It stops idle clearing, not compaction or the
  timed release of finished sub-agents. See `status autoclear` for defaults.
- `set_compaction`: switching between tokens and percent replaces the old
  budget. `summaryMode: "self"` uses the conversation model. `compaction.precompute`
  prepares a summary near the threshold, not while idle. True restores the
  default (on except for delegated agents). `previous` gives the old values.
  `status compaction` also reports AI titles, `promptCache` and `promptCacheWarming`.
- `set_prompt_cache` governs resting Lead sessions and chats. Bots, headless
  runs and heartbeats keep idle clearing. With `keep: false`, nothing happens
  before expiry: `share`, `before` and `whenStopped` do not count. `before`
  defaults to `refresh`; only then does `whenStopped` apply when renewal ends.
  `whenStopped` and `whenGone` default to `leave`. `compact` and `summarise`
  need Auto-compact. Check `beforeApplies`, `whenStoppedApplies` and
  `whenGoneApplies` in the answer.
- `set_cache_warming_enabled` warms only Anthropic caches and only when past
  return times justify it. Mention the extra usage charge.
- `set_memory_enabled` controls memory tools, background cycles and Core Memory
  injection. `set_recap_enabled` controls only the cycles.

## Auto mode and command permissions

- `read_rules` before `set_auto_mode` or `set_command_rules`: each list replaces
  the whole list. Compare counts with `before`. Changes apply next tool call.
- Auto mode: two stages put a quick `firstJudge` before `judge`. Set
  `onJudgeFailure` separately. Write one sentence per rule: `environment`
  gives context, `allow` permits, `softDeny` blocks unless the user asked,
  `hardDeny` always blocks.
- Command `allow` matches opening words. A `deny` entry matches program,
  subcommands and options in any order; `message` tells the agent why.
  One command per entry, no `&&` or `|`.
- `set_when_stopped` concerns a provider safeguard, not approval. An agent's
  fallbacks take precedence. `whenStopped.by` defaults to `provider`; `model`
  uses the chosen route and `nobody` stops. See `status model`.

## Built-ins, hooks and media

- Distinguish missing installation, disabled feature and inactive bridge in
  `status features`. Terminal follows its bridge, with no switch. Browser and
  Computer Use require a desktop handler. Coy's native settings host does not
  handle their install or toggle requests. `COY_FEATURE_*` overrides are
  diagnostics, not user settings.
- Git, Office, Memory and Local Provider need preparation. Core activation
  does not install system Git, LibreOffice or the Gecko engine; Office prepares
  fonts. If Memory needs an embedding model, a failed download fails
  installation. Visualize (on by default) and Media generation are toggle-only.
- Voice needs no window. Enabling downloads missing components first, which
  can take minutes. Check `installing` before retrying. Disabling keeps them.
  `set_dictation_vocabulary` replaces the list without enabling voice. The
  receipt includes `previous`; `used` and `dropped` show what fits the hint.
  Desktop and phone use it next recording.
- `status hooks` shows before-tool argument edits only as `hasArgumentEdit`.
  Reread after deletion: indexes shift. Modify or rewrite needs exactly one of
  `patch` or `args`. Changes reach open sessions and sub-agents next tool call.
- `status media`: `pinned` beats `remembered` (last used). For `set_media_default`
  the tool schema accepts image or video. Pick a signed-in lane offering that
  kind and model (media tool's `list`); `accountId` selects an OAuth account.
  Agents cannot pin connector-credit lanes such as Dreamina. `lane: ""` restores Auto.

## Skills, plugins and MCP

- Read `status skills` before `set_disabled_skills`: `skills` replaces the list.
  A source key (`global:…`, `plugin:<id>:…`, `builtin:…`) lets the next source's
  skill of that name load. A bare name disables all sources. `userOnly` true
  hides it from the model; false overrides `disable-model-invocation`; null
  follows the file.
- User skills, MCP servers and plugins are machine-wide. Coy ignores project
  `.coy/skills`. `set_extension_scope` limits an item to project roots. Plugin
  switches, projects and agents apply to its skills and servers too.
- `set_plugin_agents`: `lead` means Lead, `null` everybody, `[]` nobody.
  `status plugins` shows `agents` and `agentsBy` (`coy`, `person` or null).
  Changes apply to new conversations and newly started agents. An explicit `/name`
  loads the skill regardless of agent assignment.
- Read the transport error before changing an MCP server. For slow servers
  raise `startupTimeoutSec` (default 30) or `toolTimeoutSec` (120) rather than
  reconnecting. A timed-out call is not replayed.
- Add with name and command or URL. Rename with `originalName` and `name`.
  Switching transport needs a complete replacement. A null environment or
  header value removes that key, even a stored credential. Reference secrets
  with `env_vars`, `bearer_token_env_var` or `env_http_headers`.
- HTTP/SSE awaiting OAuth can show enabled but disconnected with no error.
  `open mcp` for user sign-in; `reconnect_mcp` does not sign in.
- Plugin servers (`source: "plugin"` in `status mcp`) require both plugin and
  server enabled. Add, save and remove refuse them. `enable_plugin_mcp` turns
  all its servers back on and reconnects them, not the plugin itself. Check
  `declarationErrors` and `warnings`.
- For catalog services such as Notion, Linear or Stripe, `connect_connector`
  only gives directions. Follow its `note`: `open mcp` for user sign-in or key
  entry, then check `status mcp`. Keep app passwords and connection strings
  out of chat. Google Calendar and Drive are unavailable. GitHub uses the
  signed-in GitHub CLI, not a connector.
- Use MCP server names from `read_agent_settings`. A bot thread manages only
  its own bot. Setup can restrict an action to `ask` or `block` and switch an
  agent or project connector off. Only the person may grant `allow` or turn a
  connector back on. For one tool, widening with `set_agent_connector_tool`
  waits for an approval card on desktop or paired phone. Only a press counts,
  never chat. Ask each time; read `permission` and `note` for the actual choice.

## Desktop and notifications

- `set_desktop_settings` and `set_appearance` need the desktop hosting this
  conversation. Both return `scope: "desktop-host"` and `previous` for the
  named fields. One invalid value rejects the whole patch. Check `status desktop`
  or `status appearance`.
- Appearance affects this PC, not the phone. App language follows the system;
  `set_profile` changes replies. `theme: "white"` means Light. `uiFont` and
  `codeFont` need installed families; `""` and missing glyphs use built-in
  fonts. `uiSize` is a percentage; `codeLigatures` affects code only.
- `keepAwake` applies while working; `runInBackground` waits in the tray when
  the last window closes. Prefer reversible `sessionAutoArchiveDays` for a
  tidier list. Favorites, bots, running or open sessions, scheduled targets and
  unread sessions are never auto-archived. `sessionAutoDeleteDays` permanently
  deletes archived sessions. Enabling or shortening it requires approval on a
  card before any part is saved. `sessionAutoDeleteCheckpoints` (on by default)
  also cleans up their checkpoints.
- `status notifications` lists this PC and paired devices with `canNotify` and
  effective preferences. Pass the device id as `name` to `set_notification_preferences`.
  Patch `notifications`: scope, events, quiet hours (`HH:MM`) and `automaticRuns`
  (schedule and webhook results). `taskbarFlash` is for `pc` only;
  `holdWhileDesktopActive` skips alerts on a paired device while the desktop is
  active. The receipt gives `scope: "device"`, `previous`, saved `notifications`
  and a `note` if delivery is unavailable. Changes start with the next alert.
  Unpaired devices and those awaiting unpairing are refused.
- `set_auto_update` changes future checks (`status update`), not the installed app.

## Network and task folders

- `set_network_proxy`: manual routes all but `exceptions` through the proxy
  with no direct fallback. Defaults: `localhost, 127.0.0.1, ::1`. A name covers
  subdomains too; `*.domain` only subdomains. The URL is plain text and cannot
  contain credentials; use `HTTPS_PROXY` for authenticated proxies. `off`
  ignores system and environment proxies. In `system`, `NO_PROXY=*` forces
  direct and `ALL_PROXY` alone works. `status network-proxy` shows the effective
  route. New requests use it immediately; old connections finish but are not reused.
- `set_worktree_settings` controls new task defaults, branch prefix, size
  warnings (`sizeWarnBytes`, zero never asks) and cleanup. Zero disables
  `maxWorktrees` or `unusedDays`. Confirm before enabling or lowering either
  limit or setting `deleteBranch: true`. Over the count limit only idle folders
  without work and unused for a day go. Branches stay by default. Only merged
  branches Coy created can go. List protected commits with
  `git for-each-ref refs/coy/recovered/`; cleanup never removes them.

## Automations

- Inspect schedules or webhooks before editing. `save_automation` defaults to
  the caller's bot; `entry.owner` transfers ownership. Use `overwrite: true`
  to edit. Omitted attachments and secrets survive; setup never returns their
  contents. A lost webhook secret needs replacement, not retrieval.
- A new schedule needs instructions and one of `time`, `at` or `everyMinutes`.
  For intervals use `everyMinutes` with optional `firstAt`, not a `*/N` cron
  that resets at midnight. Missed runs give one on return. A webhook delivery
  during its run is skipped.
- Say what to check and report. Specify a format only if asked. Never require
  a “nothing new” line: a run with nothing to report stays silent.
- A run is an unattended turn in the owner's chat. It honors `block`, refuses
  payments and permanent deletes and may change only its own automations and
  route. In attended bot chats those actions always ask for one-time approval.
- For recurring work suited to a sub-agent, set `entry.executorAgentId`.
  It runs first on its own model; the owner relays only its final report.
  Exactly `ROUTINE_QUIET` wakes nobody. A removed or disabled executor fails
  the run. Leave simple routines to the owner (`null` or `""` clears).
- Saving or enabling can start the worker, not an unrelated task.
  `run_automation` runs a schedule now or replays the latest webhook payload.
