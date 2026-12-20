---
status: accepted (2026-12-20)
---

# Auto mode: a separate judge applies rules the user writes, and its failures pass by default

Mixdog has no auto mode. Its tool policy runs `PreToolUse hook → human gate → approval → connector approval` (`mixdog-tools/src/policy/pipeline.rs`), and the human gate asks only for a bot's outbound actions (comment, review, message, email, publish, form, payment, delete, trash, browser submit, post and upload). An ordinary coding session's call passes unless a hook stops it. The owner asked (2026-12-20) for an auto mode in which a separate agent judges calls, starting as an empty system whose rules the user writes, and in which the user decides what happens when the judge fails.

## Rules

- **Judge:** a one-shot model call, apart from the conversation's model, that reads one tool call (name and arguments), the latest user messages, and the user's four rule lists. It answers `allow`, `soft_deny` or `hard_deny`, with the rule it applied and a reason.
- **Rule lists**, all empty when Coy is installed and all written by the user:
  - `environment`: facts about the user's machines, repositories and services that the judge should take as given.
  - `allow`: actions the judge may let through.
  - `soft_deny`: actions to block unless the user's own messages in this conversation clearly asked for them.
  - `hard_deny`: actions to block always, whatever the conversation says.
- A call that no rule covers is allowed, so auto mode with empty lists blocks nothing.
- **Where it runs:** after the `PreToolUse` hooks and before the human gate. A hook `deny` still denies, and the judge's `allow` stands in for the person's answer to an ask. Read-only calls and file edits inside the workspace (which Turn Undo can reverse) skip the judge. Shell commands, outbound actions, network writes, edits outside the workspace and MCP tools that declare side effects go to it.
- **A denied call** returns to the agent as a tool error carrying the rule and the reason, so the agent can change course or ask the user.
- **Judge failure:** a refusal (for example a security classification refused to a user outside a provider's cyber verification program), a timeout, a network error, a spent quota or an answer that does not parse. The user's setting `onJudgeFailure` decides it: `allow` (the default) lets the call through, `block` denies it. Either way the transcript shows a notice naming the cause.
- **Judge settings** are the user's: provider, model and reasoning effort (owner's requirement, 2026-12-20), plus a timeout. Approvals, sandboxing and budgets outside this layer stay as they are, and the deterministic layers (hooks, the shell's pre-spawn verdict, connector approvals) run whether or not the judge answers.

## Consequences

- Each judged call costs one extra model request and its latency; read-only calls and in-workspace edits skip it for that reason.
- With `onJudgeFailure: allow`, the `hard_deny` rules are not enforced while the judge is down. That is the owner's choice of default.
- Lean harness profiles (ADR 0006) send most work through the shell, so the judge is where their approval coverage comes from.
