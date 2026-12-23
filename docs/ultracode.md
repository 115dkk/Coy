# Ultracode

With ultracode the model you talk to writes a script, and Coy runs it. The script starts sub-agents, waits for them, compares what they found and starts others. Only what the script returns goes back into the conversation.

It suits work that is too large for one conversation or that gains from several independent views: a review of many files with a second agent that tries to refute each finding, the same change in fifty places, research from several sides. The order of the work is code, so the model cannot forget a file or a check. **Every agent costs tokens**, so a script with a hundred agents costs about as much as a hundred tasks.

## Turning it on

- For one session: the switch beside the composer. A bot, a group room and a sub-agent do not have it.
- With a word: a message you type that contains the word `ultracode`, in any case, or `울트라코드` turns it on for that message and everything after it. In code (between backticks), in a path, the name of a file or an identifier (`docs/ultracode.md`, `my-ultracode`) it does not count. Coy looks for the word and does not read the sentence, so "don't use ultracode" turns it on too. It never turns off by itself.
- For every new task: the setting below. A task that a schedule or a tool starts does not take it.

While it is on, the model has the `ultracode` tool and a text about it. A session that never had it on has neither in its requests. If you turn it on in the middle of a conversation, the model is told so with the text and loads the tool itself. If you turn it off there, both can stay in the request until the conversation is next compacted or its cache has expired, because changing the start of a request would make the provider read all of it anew. The model is told that the tool is gone, and a call of it is refused with the reason.

## Settings

They are the top-level `ultracode` section of `mixdog-config.json`. These are the defaults:

```json
{
  "ultracode": {
    "newTasks": false,
    "word": true,
    "atOnce": 8,
    "agents": 1000,
    "guide": null,
    "directives": []
  }
}
```

- `newTasks` starts new tasks with ultracode on, and `word` lets the word turn it on.
- `atOnce` is how many agents of a run work at the same time, from 1 to 16. The others wait. `agents` is how many a run may ask for in all, from 1 to 1000.
- `guide` replaces the text that teaches a model to write scripts. Claude models know the technique and get one paragraph instead, whatever stands here.
- `directives` are texts of your own for the model that writes the scripts, never for its agents:

```json
{ "id": "d1", "text": "Have every finding checked by a second agent.", "enabled": true, "families": ["gpt"], "models": [] }
```

`families` and `models` choose the models a directive is for, as they do in [prompt layers](prompt-layers.md). With both empty it is for every model.

## A script

You do not have to write one, but you can read each. This one reviews files and has every list of problems checked:

```js
export const meta = {
  name: 'review-files',
  description: 'Review files and check every finding',
  phases: [{ title: 'Review' }, { title: 'Check' }],
}

const LIST = { type: 'object', required: ['problems'], properties: { problems: { type: 'array', items: { type: 'string' } } } }

const checked = await pipeline(
  args.files,
  (file) => agent(`List the bugs in ${file}.`, { label: file, phase: 'Review', schema: LIST }),
  (found, file) =>
    found &&
    agent(`Try to refute each of these about ${file} and return those that hold: ${JSON.stringify(found.problems)}`, {
      label: `check ${file}`,
      phase: 'Check',
      schema: LIST,
    })
)
log(`${checked.filter(Boolean).length} of ${args.files.length} files checked`)
return checked
```

A script has no files, no network and no clock. It reaches the world only through its agents, and what they do passes the same hooks, approvals and [auto mode](auto-mode.md) as the calls of other sub-agents. The guide with all functions is `native/core/crates/mixdog-protocol/src/ultracode/guide.md`.

Each script runs in a process of its own (`coyd ultracode-worker` in a process list), which gets nothing from Coy but the script and the answers of its agents. It may use 512 MiB of memory and compute for 60 seconds without asking for an agent. One call of a function may go round a loop a million times. Waiting for agents costs nothing and has no limit. A script that needs more, or that nests calls until the engine gives up, ends its own run with that reason and nothing else. What its agents had answered is kept.

## The agents

Each `agent()` is an ordinary sub-agent with a session of its own, which you can open and read. It works in the folder of the session, or in a git worktree of its own with `isolation: 'worktree'`. Such a worktree stays when it holds changes; the model can fold it in with the `agent` tool.

Without `agentType` a call gets a plain worker. It runs on the model you set for the agent `worker`, else on the model of the session, and it works although that agent is turned off in the settings. An `agentType` that is turned off or that you do not have is an error in the script, and so is a `model` that no provider has. A sub-agent cannot run scripts or start others.

## A run

A run goes on in the background. The model can do something else meanwhile, and gets the result as a message. If you stop the model's turn, the run goes on. It ends when you stop the run, when you undo the turn that started it, when you archive or delete the session, and when Coy ends.

- An agent that fails or is stopped gives the script `null`, and the run goes on. After three failures in a row for the same reason of the provider's account (a spent quota, a refused payment, a sign-in that does not hold) the run ends with that reason.
- A budget in output tokens can go with a run: tell the model how much it may spend. When it is spent, no more agents start.
- If Coy ended while a run was going, the run reads as stopped. The model is not told by itself; ask it to look at the run or to start it again. It is then told of worktrees that agents of the run left.
- A run you stopped, or whose turn you undid, reads as stopped, whatever its script had come to. A result it already had is kept.
- Clearing a conversation or going back to an earlier message leaves a run going, as it leaves other sub-agents going, and its result still arrives as a message.

Each run has a folder, `ultracode/<run id>/` in Coy's data folder, which only you can read:

| File            | What it holds                                              |
| --------------- | ---------------------------------------------------------- |
| `script.js`     | the script                                                 |
| `run.json`      | how the run stands: its phases, agents, log, times, budget |
| `journal.jsonl` | the answer of every agent, one line each                   |
| `result.json`   | the whole result, when it has one                          |

Values the session keeps secret, such as a password typed into a page, are replaced in all four.

From the journal a run can start again. The model gives the run's id and, if needed, a changed script. The answers of all calls before the first changed one are taken over, so only the rest costs tokens. The new run has them in its own journal, so the latest run is always the one to go on from, also when it failed at once.

Deleting a session deletes the folders of its runs, once none of them works any more. The newest 200 runs of a session are kept. A line of the log is kept up to 20,000 characters, and shown up to 2,000.
