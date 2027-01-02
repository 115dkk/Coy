# Where the settings are

Prefer `open`: its `page` gives the name in the system language. Otherwise use
these English names in the user's language and say what the page does. Do not
invent a page. `settings` opens Settings where the user left it.

## Settings pages by target

- `profile` → General:
  - About you: title, development experience and reply language (`set_profile`).
  - Keep the system awake while working; Window and tray: closing the last
    window and starting in the tray at sign-in.
  - Terminal: make `coy` available in a terminal. `import` from Claude Code,
    Codex or (Windows only) Cowork. Both in the app only.
  - Network: proxy for AI services (`set_network_proxy`), connection test in
    the app only.
- `providers` → Providers: subscription sign-ins, API keys, custom providers
  and their models. The user enters secrets here, not on the phone.
- `localmodels` → Local models: graphics cards, memory, llama.cpp, finding
  models on Hugging Face, installing and deleting models, idle time in memory
  (`set_local_idle_ttl`).
- `usage` → Usage: limits, credits, tokens, cost and Continue when the limit
  resets (`set_quota_auto_resume`).
- `contextsettings` → Context: context size, Compaction (`set_compaction`) and
  Prompt cache (`set_prompt_cache`).
- `instructions` → Instructions:
  - Global instructions: edit, disable or reset shared texts, choose output
    style (`set_output_style`), add personal texts and skills for all models,
    choose instruction files (`set_instruction_files`).
  - Model instructions: personal text, skill, plugins and which global
    instructions apply to a model or family.
- `memory` → Memory: add, edit, move or delete Core Memory entries across or
  within projects, switch memory or just its background cycles on or off.
- `automode` → Auto mode.
- `commandrules` → Commands: Windows shell (`set_system_shell`), where Automatic
  uses Coy's bash and a switch between Bash and PowerShell affects new sessions;
  allowed and forbidden commands (`set_command_rules`).
- `browser` → Browser: page tab with websites, Gecko, cookies and site data, what
  agents do there, sign-ins from Firefox; the user's own browsers. In the app only.
- `dictation` → Dictation: microphone in the message field, transcription model
  and its removal (app only), misheard terms (`set_dictation_vocabulary`).
- `ultracode` → Ultracode: limits, guide and directives.
- `phone` → Phone: allow connections, pair over the network or USB and manage
  paired phones. The user pairs here. A paired phone has its own pages for
  most settings of this computer.
- `mcp` → MCP: servers, user sign-in and which agents have them.
- `agents` → Agents: Lead plugins, built-ins, sub-agents, their models and
  fallbacks, and When a safeguard stops an answer (`set_when_stopped`).
- `skills` or `plugins` → Skills and plugins: user and built-in skills, with
  switches for Documents (Word, Excel, PowerPoint, PDF, Hangul; there too the
  Gecko engine to design new ones and LibreOffice to see their pages), Images
  and video, and code-tidy; marketplaces, plugins and agent assignments.
- `notifications` → Notifications: events, quiet hours, taskbar flash and a
  test notification.
- `theme` → Appearance: System, Dark or Light, conversation width, message list
  beside the chat, interface and code fonts and sizes.
- `storage` → Storage: space by data type and selective deletion by the user; idle
  session archiving and deletion of archived sessions (`set_desktop_settings`);
  Task folders and their cleanup (`set_worktree_settings`).
- `update` → About: version, updates, installation and data folders, Check for
  problems, licenses. The user installs updates and restarts.

## Outside Settings

- `automations` → Automations: schedules. Use `setup` for webhooks.
- `import` → Import conversations from other apps.
- `model` → Model picker; `context` → Context usage and compaction. The
  message field also has effort, attachments and `/` commands.
- Beside the conversation: files, changes, pull requests, terminal and page tabs.

## No dedicated page

Use `setup` for the Web Search model, workflow packs, delegation mode, built-ins
(Git, Office, Browser Use, Computer Use, voice, Visualize, Media generation),
favorite and hidden models, project limits on skills or plugins, hook rules,
cache warming, task folder defaults beyond cleanup, developer options, bots and
check-ins. A missing page does not grant permission for user-only changes.
