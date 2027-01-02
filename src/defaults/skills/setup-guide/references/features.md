# Built-ins and connectors

- `set_builtin_enabled` turns on Visualize (`visualize`) or Media generation
  (`media`) without installation.
- `install_builtin`: `git`, `office`, `memory`, `voice`, `tidy`, `localProvider`.
  Do not promise system Git, LibreOffice or the Gecko engine. Toggle Memory
  later with `set_memory_enabled`. Local Provider prepares the runtime, not models
  (`local-provider`).
- Browser Use (`browser`) and Computer Use (`computer`): check `status features`
  for a live bridge. Coy's desktop cannot install them through `setup`. Leave
  OS prompts to the user.

A connector lets Coy and its agents read and act in another service. Explain
that first. Suggest Notion, Linear, Jira or Gmail according to the user's work.
Gmail needs a Google app password and 2-Step Verification. GitHub uses the
signed-in GitHub CLI, not a connector. Google Calendar and Drive are unavailable.

`connect_connector` gives directions, not a connection. Follow its `note`, let
the user sign in through `open mcp`, then confirm with `status mcp`.
