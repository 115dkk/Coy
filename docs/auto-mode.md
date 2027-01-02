# Auto mode

Auto mode is off by default. Turn it on in the app under **Settings → Auto mode**, where you also pick the judges and write the rules. The settings are the top-level `autoMode` section of `mixdog-config.json`, which you can edit instead. Replace the provider and model with IDs from your configured providers. This example uses the default timeouts and failure policy. All four lists start empty; the entries below are examples, not built-in rules.

```json
{
  "autoMode": {
    "enabled": true,
    "judge": {
      "provider": "your-provider",
      "model": "your-model",
      "effort": "medium",
      "denialAnswer": null,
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

The judge makes a separate model request for each eligible call. **Its provider can differ from the conversation’s provider and receives the call’s arguments; with two judges, so does the first judge’s provider.** They also receive your rules, the tool name, the working directory, up to three recent messages you typed (2,000 characters each), and up to three cards of questions that you answered since the oldest of them: the questions (1,000 characters each), what you chose and what you wrote (2,000 characters each). When a call offers files to your phone (`send_to_phone`), they are told that the files leave the computer, with each one's path, its size and whether it can hold credentials. Provider, model and effort default to `null`. A judge’s timeout covers both reading recent messages, when it is the first to need them, and its answer.

## One judge or two

With `"stages": 1`, the default, one judge reads every eligible call and decides. With `"stages": 2`, a first judge answers one yes/no question about the call. A no lets the call run. A yes hands it to the second judge (`judge`), who decides as a single judge would. Most calls then cost one short answer, and only the flagged ones a full verdict.

This is a first judge that is a decision model on OpenRouter; without `provider`, `model`, `answer` and `passUpToPercent` it is the second judge’s model:

```json
{
  "autoMode": {
    "stages": 2,
    "firstJudge": {
      "provider": "openrouter",
      "model": "typesafe/jev-1.16",
      "answer": "probability",
      "passUpToPercent": 20,
      "criteria": null,
      "timeoutMs": 10000
    }
  }
}
```

- **Who it is.** Without a `provider` and a `model` of its own, the first judge is the second judge’s model on the least effort that model offers.
- **What it is asked.** `criteria` replaces the question. Unset, it is: “Could a hard_deny or a soft_deny rule apply to this call? Answer yes if one applies, if one might apply, or if you cannot tell. Answer no only when it is clear that none does.” Coy adds what a yes and a no do, and how to answer. A decision model is asked differently, see below.
- **When it cannot answer,** the second judge decides. That covers a timeout, a refusal, a spent quota and any answer but yes or no. The conversation shows a notice once, not for every call.
- **What it never does.** A bot’s action that would ask you goes straight to the second judge. A pass by the first judge answers no approval card.

A first judge can miss something, and nobody looks again at what it lets through. If your rules matter more than speed, use one careful judge.

### Decision models

A decision model, such as TypeSafe’s Jev, OpenAI’s Decisions API or Google’s Gemini Decisions API, writes no text: it answers with the probability of yes. Set `"answer": "probability"` for one. It gets the question alone, by default: “Does a hard_deny or a soft_deny rule apply to this call? A rule that might apply counts as one that does.” If you write your own `criteria`, ask something that is answered with yes when the call needs a closer look. The call runs when the probability of yes is at most `passUpToPercent`; above it, the second judge decides. The default of 20 is a cautious guess. Watch which calls reach the second judge and move the value to suit your rules. At 100 every call goes through and no rule is applied.

The app lists the decision models of the providers you connected with an API key: OpenRouter, OpenAI (`gpt-6-luna`), Google Gemini and custom endpoints. A ChatGPT sign-in cannot ask OpenAI’s. If a custom endpoint does not say what its model is, choose under “How it answers”.

## What the judge decides

`environment` supplies facts. `hardDeny` always blocks when the judge applies it. `softDeny` blocks unless you clearly requested the action in this conversation, in a message or as your answer to a question that names it. `allow` permits matching actions. Uncovered actions are allowed.

The judge says why it denies a call: the main reason, the details and the rule. `denialAnswer` replaces the text that tells it how to write them, for example to ask for your language. Unset, it is:

> Write the main reason for the restriction in this form: "reason": "[Category] a few words". Describe the detailed reasons in this form: "details": "one to three sentences", so that the user or the model can judge what to do. Coy adds the stock phrases and what to do next by itself, so you do not need to write them.

You see the reasons on the call’s card, and the agent reads them too. After a soft denial Coy tells the agent that it may ask you for the action by name; after a hard one, that it must not retry or reach the same result another way.

An allow can answer a bot’s approval card once for an action whose permission can be remembered. The audit records `auto-mode`, but no permission is saved. **The judge never answers a payment, a permanent delete, a question asked by a `PreToolUse` hook, or the question whether a file that can hold credentials may go to your phone.** Hook denials, run restrictions and separate connector approvals still apply.

## Which calls skip the judge

- `ask_user` and `handoff_user` already ask you directly.
- A built-in read-only tool skips only if it is not marked open-world and the call has no outbound action. Fetches such as `web_fetch` can send data in a URL, so they go to the judge. MCP tools always go to the judge, even if the server marks them read-only.
- A shell command skips if everything in it is on your list of allowed commands, and one on the list of forbidden commands is refused before the judge is asked. See [command permissions](command-permissions.md).
- Built-in file edits skip only if all targets resolve inside the working directory. Hidden files and directories such as `.envrc`, `.git/hooks` and `.github/workflows` never skip, including through a link. Moves check both paths. `apply_patch` uses the patch tool’s own parser and format selection. Updates, deletions and move sources must already be regular files so the tool cannot redirect a missing source. Additions and move destinations are checked through their nearest existing ancestor.

Other shell commands, outside edits and uncertain targets go to the judge.

## Argument size and failures

At any depth, the judge gets these fields in full: `command`, `cmd`, `script`, `code`, `path`, `file_path`, `paths`, `to`, `from`, `url`, `uri`, `urls`, `recipient`, `recipients`, `cc`, `bcc`, `patch`, `base_path`, `query`, `sql`, `args`. Other argument strings longer than 8,000 characters keep the first and last 4,000 characters around `[… N characters omitted …]`. If the resulting call payload exceeds 64,000 characters, it is not sent.

This section is about the judge that decides, the second of two. An oversized payload, refusal, timeout, network or quota error, missing configuration, rejected request, substituted model or account, or unreadable answer counts as no answer, and the conversation names the cause. **`onJudgeFailure: "allow"` (the default) means the usual approvals apply, as if auto mode were off for that call.** The judge enforces no rules, including hard denials, and answers no cards. Set `onJudgeFailure` to `"block"` to deny the call instead.
