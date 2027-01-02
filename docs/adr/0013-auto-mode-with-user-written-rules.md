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
- **Where it runs:** after the `PreToolUse` hooks and before the human gate. A hook `deny` still denies. The judge's `allow` stands in for the person's answer only where the "Allow all actions" option could: never for a payment or a permanent delete, and never for a question a hook asked. Built-in read-only tools that cannot reach the network, and file edits inside the workspace (which Turn Undo can reverse), skip the judge. Shell commands, outbound actions, open-world reads, MCP tools (their annotations are the server's word), edits outside the workspace and edits to hidden paths (`.git/`, `.mixdog/`, dotfiles other tools run) go to it.
- **A denied call** returns to the agent as a tool error carrying the rule and the reason, so the agent can change course or ask the user.
- **Judge failure:** a refusal (for example a security classification refused to a user outside a provider's cyber verification program), a timeout, a network error, a spent quota or an answer that does not parse. The user's setting `onJudgeFailure` decides it: `allow` (the default) lets the call go on as if auto mode were off for it, so the judge blocks nothing and the usual approvals still ask; `block` denies it. Either way the transcript names the cause: in a notice, or in the blocked call itself.
- **Judge settings** are the user's: provider, model and reasoning effort (owner's requirement, 2026-12-20), plus a timeout. Approvals, sandboxing and budgets outside this layer stay as they are, and the deterministic layers (hooks, the shell's pre-spawn verdict, connector approvals) run whether or not the judge answers.

## Consequences

- Each judged call costs one extra model request and its latency; read-only calls and in-workspace edits skip it for that reason.
- With `onJudgeFailure: allow`, the `hard_deny` rules are not enforced while the judge is down. That is the owner's choice of default.
- Lean harness profiles (ADR 0006) send most work through the shell, so the judge is where their approval coverage comes from.

## Amended after the security review (2026-12-20)

The first implementation let a failure under `allow` answer the human gate as an `allow` does, which would have run a bot's payment or permanent delete with nobody asked whenever the judge timed out, and arguments can force a failure. A failure now never answers a question, and an `allow` answers only the questions "Allow all actions" may skip. The same review moved the skips onto firmer ground: an MCP tool's read-only annotation is the server's claim, a read-only fetch can carry data out in a URL, a patch is judged by the targets the patch tool itself parses, and an edit to a hidden path can make another tool run something later.

## Amended: an answer on a card is the user's word (2027-01-02)

After a soft denial Coy tells the agent that it may ask the user. The agent did so with `ask_user`, the user chose "Delete the draft", and the judge denied the same call again: it read what the user had typed, and an answer on a card is the result of a tool. The user had to type what they had just approved.

- The judges now get up to three answered cards beside the three latest messages, as far back as the oldest of those messages, and in the order of the conversation. An agent of another provider can go on while its card is open. Its answer then stands where the card was asked, before a message that was sent meanwhile. To sort by time was tried and dropped: a message has the time of the device that sent it, and a slow clock on a phone would put a later "wait" before an earlier "delete".
- A choice says something about its question only. The judge gets the question with the label and the description of what was chosen, since a label alone ("Yes", "Option A") may say nothing, and is told that the agent wrote them. Whether an answer covers the call stays the judge's decision.
- A message typed while a card is open answers the card. It is the user's message like any other, and the judge gets it beside all the questions of the card: a "yes" without its question would fit any call.
- `ask_user` stores the questions and answers as data with its result, and the judges read nothing else. The text of a result would not do: the question stands in it beside the answer, and any command can print such a text. No other tool, no MCP server and no hook sets that data.
- The judge must not read more than the user could. `ask_user` refuses control characters, characters that are not seen and options of more than one line, all of which a card can show otherwise than they are. A question that is cut for the judge says so. One gap is left: a narrow terminal cuts the description of an option, and the judge gets all of it.
- The agent writes the questions, so they must not make the judge fail, which by default lets a call through. Where a call and the cards are too long together, the oldest cards are left out, and the judge is told that they are missing: an answer may have been a no.
- A card that the user closed says nothing. So does what `handoff_user` returns, since a finished step is no permission.

## Extended (2026-12-22)

ADR 0021 adds the choice of two judges, decision models as the first of them, and what a denial says.
