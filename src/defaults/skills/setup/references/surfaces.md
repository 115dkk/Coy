# Where the settings are

Read this only when the user asks where a setting lives, must enter a secret,
or requests a setting with no mutation action.

The names below are the English ones. The app shows them in the language of the
system, so prefer `open` to spelling out a path: its answer names the page as
the user sees it (`page`). Where you name a place without opening it, use the
user's language and say what the page is for.

## `open` targets

| Target          | Destination                                                      |
| --------------- | ---------------------------------------------------------------- |
| `settings`      | Settings, as it was left                                         |
| `profile`       | Settings → General: about you, network, conversations, folders   |
| `providers`     | Settings → Providers: sign-ins, API keys, custom providers       |
| `localmodels`   | Settings → Local models: installing, finding and deleting them   |
| `usage`         | Settings → Usage: plans, limits, credits, continue after a limit |
| `instructions`  | Settings → Instructions: base texts, and those for each model    |
| `memory`        | Settings → Memory: what every conversation knows from the start  |
| `automode`      | Settings → Auto mode                                             |
| `commandrules`  | Settings → Command permissions                                   |
| `ultracode`     | Settings → Ultracode                                             |
| `phone`         | Settings → Phone: pairing and paired phones                      |
| `mcp`           | Settings → MCP                                                   |
| `agents`        | Settings → Agents: models, plugins, who goes on when stopped     |
| `skills`        | Settings → Skills and plugins                                    |
| `plugins`       | Settings → Skills and plugins                                    |
| `notifications` | Settings → Notifications                                         |
| `theme`         | Settings → Appearance: theme, fonts and sizes                    |
| `storage`       | Settings → Storage: what Coy's data takes, and deleting it       |
| `update`        | Settings → About: version, updates, folders, a check, licenses   |
| `automations`   | Automations: schedules and webhooks                              |
| `dictation`     | Settings → General: speaking into the message field, its model   |
| `import`        | Bringing conversations over from Claude Code, Codex or Cowork    |
| `model`         | The model picker beside the message field                        |
| `context`       | The context of the conversation, and compacting it               |

The app that shows the conversation opens the page and returns `opened:true`.
With `opened:false` nothing was opened: say where the page is instead. A page
that is not on this list does not exist; do not send the user to one.

## Map of the desktop

- General
  - About you: how the user is addressed, development experience, response
    language (`set_profile`).
  - Keep system awake while working; Window and tray: what closing the last
    window does, and starting in the tray at sign-in.
  - Network: how AI services are reached, and a check of the connection
    (`set_network_proxy`; the check is in the UI only).
  - The shell that runs commands, on Windows (`set_system_shell`). Automatic is
    Coy's own bash. A change counts for new conversations.
  - Terminal: whether the command `coy` works in a terminal. In the UI only.
  - Dictation: whether the microphone stands in the message field, which model
    writes down what is said, and removing it (UI only); names and terms that are
    often misheard (`set_dictation_vocabulary`).
  - Conversation: the message list beside the chat, and importing conversations
    from Claude Code, Codex and (on Windows) Cowork. Page tab: websites in page
    tabs, the Gecko engine, cookies and site data. In the UI only.
  - Prompt cache (`set_prompt_cache`), Context size, Compaction
    (`set_compaction`).
  - Sessions: archiving idle ones and deleting archived ones
    (`set_desktop_settings`). Task folders: deleting those no longer needed
    (`set_worktree_settings`).
- Providers: subscription sign-ins, API keys, custom providers and their
  models. Secrets are entered here and nowhere else.
- Local models: the graphics cards and memory of this computer, the llama.cpp
  that runs the models, installing and deleting them (`install_local_model`),
  finding one on Hugging Face, and how long an unused one stays in memory
  (`set_local_idle_ttl`).
- Usage: plan limits, credits, tokens and cost, and "Continue when the limit
  resets" (`set_quota_auto_resume`).
- Instructions
  - Global instructions: the texts every model gets, which can be edited,
    turned off and reset, the output style (`set_output_style`) among them; the
    user's own texts and skills for every model; which instruction files are
    read (`set_instruction_files`).
  - Model instructions: a text of the user's own, a skill or plugins for one
    model or a family of models, and which global instructions they get.
- Memory: the entries of Core Memory for all projects and for each one, which
  the user can add, change, move and delete; memory on or off
  (`set_memory_enabled`), the background cycles (`set_recap_enabled`).
- Auto mode (`set_auto_mode`) and Command permissions (`set_command_rules`).
- Ultracode: its limits, guide and directives.
- Phone: letting phones connect, pairing over the network or a USB cable, and
  the paired phones. In the UI only.
- MCP: servers, their sign-ins, and which agents have them.
- Agents: the Lead's plugins, built-in agents, sub-agents with their models
  and fallback models, and "When a safeguard stops an answer"
  (`set_when_stopped`).
- Skills and plugins: the user's skills, built-in ones, marketplaces, plugins
  and which agents have them.
- Notifications: what to notify, quiet hours, taskbar flash, a test
  notification.
- Appearance: theme (System, Dark, Light), interface and code font, sizes
  (`set_appearance`).
- Storage: the size of each kind of data, and deleting it by choice. In the UI
  only.
- About: updates, the installed folder and the folder of conversations and
  settings, "Check for problems", licenses.

Beside the conversation: files, changes, pull requests, a terminal and page
tabs. In the message field: model, effort, the context, attachments and `/`
commands. A paired phone has pages of its own for most settings of this
computer; signing in and entering secrets stay here.

## What has no page

These work and are changed with `setup` alone. Say so when the user looks for
them: the Web Search model, workflow packs and delegation mode, built-in
features (Git, Office, Browser, Computer, voice, Visualize, Media generation),
favorite and hidden models, the Projects a skill or plugin is limited to, hook
rules, cache warming, worktree defaults other than the cleanup, developer
options, bots and their check-ins.

## Desktop-backed settings

`set_desktop_settings` and `set_appearance` run in the desktop app that shows
this conversation; the receipt says `scope:desktop-host`. Without one they
fail, and nothing is changed.

## What only the user does

- Signing in, entering API keys and other secrets, custom providers.
- The sign-in of an MCP server: the page MCP leads through it.
- Pairing a phone, and answering what the operating system asks.
- Turning on the developer option "Allow all actions".
- Widening what an agent may do: an action permission `allow`, a connector
  switched back on.
- Deleting data on the page Storage, installing an update, restarting.

Use `open` where a target exists, then let the user act.
