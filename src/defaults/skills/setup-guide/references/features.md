# Feature installs and connectors

Read this before offering built-in features or explaining, recommending, or connecting
connectors. Visualize and Media generation are toggles and are handled in
`SKILL.md`.

## Installing built-in features

Use `install_builtin` with the name for git, memory, computer, browser, voice,
localProvider and tidy.

- Git installs system Git through the Desktop when this chat is open there.
- Computer Use and Browser Use need the Desktop, and the user approves OS
  permission dialogs.
- Local Provider only prepares the runtime; models belong to `local-provider`.
- Memory is install-only; its later on/off is `set_memory_enabled`.

## Connectors

Explain first, in a sentence or two: a connector links an outside service so
that Coy and its agents can read and act in it. Then suggest by what the user does, only these:

- Notion, Linear or Jira.

GitHub is not a connector; it is the signed-in GitHub CLI of Git & GitHub.

Gmail, Google Calendar and Google Drive cannot be connected yet.

`connect_connector` tells how one is connected. Follow its note, then confirm
with `status mcp`.
