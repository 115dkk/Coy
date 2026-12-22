# Auto mode

Auto mode is off by default. Turn it on in the app under **Settings → Auto mode**, where you also pick the model that checks and write the rules. The settings are the top-level `autoMode` section of `mixdog-config.json`, which you can edit instead. Replace the provider and model with IDs from your configured providers. This example uses the default timeout and failure policy. All four lists start empty; the entries below are examples, not built-in rules.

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

The judge makes a separate model request for each eligible call. **Its provider can differ from the conversation’s provider and receives the call’s arguments.** It also receives your rules, the tool name, the working directory and up to three recent messages you typed (2,000 characters each). Provider, model and effort default to `null`. The timeout covers both reading recent messages and requesting a verdict.

## What the judge decides

`environment` supplies facts. `hardDeny` always blocks when the judge applies it. `softDeny` blocks unless you clearly requested the action in this conversation. `allow` permits matching actions. Uncovered actions are allowed.

An allow can answer a bot’s approval card once for an action whose permission can be remembered. The audit records `auto-mode`, but no permission is saved. **The judge never answers a payment, a permanent delete or a question asked by a `PreToolUse` hook.** Hook denials, run restrictions and separate connector approvals still apply.

## Which calls skip the judge

- `ask_user` and `handoff_user` already ask you directly.
- A built-in read-only tool skips only if it is not marked open-world and the call has no outbound action. Fetches such as `web_fetch` can send data in a URL, so they go to the judge. MCP tools always go to the judge, even if the server marks them read-only.
- Built-in file edits skip only if all targets resolve inside the working directory. Hidden files and directories such as `.envrc`, `.git/hooks` and `.github/workflows` never skip, including through a link. Moves check both paths. `apply_patch` uses the patch tool’s own parser and format selection. Updates, deletions and move sources must already be regular files so the tool cannot redirect a missing source. Additions and move destinations are checked through their nearest existing ancestor.

Shell commands, outside edits and uncertain targets go to the judge.

## Argument size and failures

At any depth, the judge gets these fields in full: `command`, `cmd`, `script`, `code`, `path`, `file_path`, `paths`, `to`, `from`, `url`, `uri`, `urls`, `recipient`, `recipients`, `cc`, `bcc`, `patch`, `base_path`, `query`, `sql`, `args`. Other argument strings longer than 8,000 characters keep the first and last 4,000 characters around `[… N characters omitted …]`. If the resulting call payload exceeds 64,000 characters, it is not sent.

An oversized payload, refusal, timeout, network or quota error, missing configuration, rejected request, substituted model or account, or unreadable answer produces a transcript notice. **`onJudgeFailure: "allow"` (the default) means the usual approvals apply, as if auto mode were off for that call.** The judge enforces no rules, including hard denials, and answers no cards. Set `onJudgeFailure` to `"block"` to deny the call instead.
