# Auto mode

Auto mode is off by default. To enable it, add a top-level `autoMode` section to `mixdog-config.json`. Replace the provider and model with IDs from your configured providers. This example uses the default timeout and failure policy. All four lists start empty; the entries below are examples, not built-in rules.

```json
{
  "autoMode": {
    "enabled": true,
    "judge": {
      "provider": "your-provider",
      "model": "your-model",
      "effort": "medium",
      "timeoutMs": 20000
    },
    "onJudgeFailure": "allow",
    "rules": {
      "environment": ["The staging server is shared with QA."],
      "allow": ["Run local build and test commands."],
      "softDeny": ["Post a public issue comment."],
      "hardDeny": ["Delete production data."]
    }
  }
}
```

The Judge makes one separate model request per eligible tool call. It receives the rules, tool name, arguments, working directory and up to three recent user messages (2,000 characters each). Long arguments are shortened. Provider, model and effort default to `null`.

`environment` supplies facts. `hardDeny` always blocks when the Judge applies it. `softDeny` blocks unless you clearly requested the action in this conversation. `allow` lets matching actions through. Uncovered actions are allowed. An allow answers a human-gate question once, without saving permission. Hook denials, run restrictions and connector approvals still apply.

`ask_user`, `handoff_user`, tools marked read-only, and file edits whose targets all resolve inside the working directory skip the Judge. Moves check both paths. Unresolved targets, outside edits and shell commands go to the Judge.

A refusal, timeout, network or quota error, unreadable answer, or missing Judge configuration produces a transcript notice. **The default `allow` lets the call proceed as if the Judge had allowed it: no human-gate question is asked, and a hard-deny rule that would have applied does not.** Set `onJudgeFailure` to `"block"` to deny calls when the Judge cannot answer.
