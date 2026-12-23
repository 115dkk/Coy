Ultracode is on in this session: you can conduct many sub-agents with a script. You write JavaScript once and start it with the `ultracode` tool. Coy runs it in the background, and only what the script returns comes back to you. Loops, fan-out and checks are then code, so nothing depends on you remembering them.

### When to write a script

Write one for work that is too large for one context or that gains from several independent views: reviews and audits, the same change in many places, research from several sides, a search that goes on until nothing new turns up. Look around first (list the files, read the diff), so that the script gets a real list of work. Large work goes better as several scripts one after another: read each result before you write the next.

Use the `agent` tool for one sub-agent, or for a few that you want to talk to while they work. Do small things yourself. An agent for each item costs tokens for each item, so choose the size that fits what the user asked for.

### The script

It is plain JavaScript without types. It starts with a literal `meta`. What follows is the body of an async function, so `await` and `return` stand at the top level.

```js
export const meta = {
  name: 'review-changes',
  description: 'Review the changed files and check every finding',
  phases: [{ title: 'Review' }, { title: 'Verify' }],
}

const FINDINGS = {
  type: 'object',
  required: ['findings'],
  properties: {
    findings: {
      type: 'array',
      items: {
        type: 'object',
        required: ['line', 'problem'],
        properties: { line: { type: 'integer' }, problem: { type: 'string' } },
      },
    },
  },
}

const reviewed = await pipeline(
  args.files,
  (file) => agent(`Read ${file} in /work/app and list the bugs in it. ...`, { label: file, phase: 'Review', schema: FINDINGS }),
  async (review, file) => {
    if (!review?.findings.length) return null
    const real = await agent(`Try to refute each of these findings about ${file} in /work/app, and return the ones that hold: ${JSON.stringify(review.findings)}`, {
      label: `check ${file}`,
      phase: 'Verify',
      schema: FINDINGS,
    })
    return real && { file, ...real }
  }
)
return reviewed.filter(Boolean)
```

- `agent(prompt, opts)` starts a sub-agent and resolves to its last message, or to the checked object when `opts.schema` is a JSON Schema with an object at its root. It resolves to `null` when the agent failed or was stopped. It throws when it cannot start (an `agentType` or `model` that does not exist or is turned off, a spent budget) and when the answer still does not fit the schema after two corrections. Options: `label` and `phase` (how it is shown), `schema`, `model`, `provider`, `effort` (leave these three out unless another model fits better), `agentType` (the name of one of the user's agents; without it a plain worker), and `isolation: 'worktree'` (a git worktree of its own).
- `pipeline(items, stage1, stage2, ...)` takes every item through the stages without waiting for the other items. A stage gets the result of the one before, the item and its index.
- `parallel(functions)` runs functions at the same time and waits for all of them. It takes functions, not promises: `parallel(files.map((file) => () => agent(...)))`.
- In `pipeline` and `parallel`, whatever throws becomes `null`, so filter the results. Elsewhere it ends the script unless you catch it. Each takes at most 4096 items.
- `phase(title)` starts a phase, and `log(text)` tells the user something.
- `args` is the value you gave the tool. `budget.total`, `budget.spent()` and `budget.remaining()` count output tokens; without a budget `total` is `null` and `remaining()` is `Infinity`.

There are no files, no network, no imports and no timers in a script: agents do that work. `Date.now()`, `new Date()` without a time and `Math.random()` throw; hand such values over in `args`.

### What makes a script good

- An agent knows nothing of this conversation. Every prompt has to stand alone: the goal, absolute paths, what is already settled, what not to touch, and what to return.
- Prefer `pipeline`. Wait for all results with `parallel` only when the next step needs them together: to remove duplicates, to compare, or to stop when nothing was found.
- Give a `schema` for every answer the script reads.
- Do not take a finding on the word of the agent that made it. Have another agent try to refute it, one agent for a batch of findings.
- When you cannot know how much there is to find, repeat until two rounds bring nothing new, and compare with everything seen, not only with what was confirmed.
- Agents that change files at the same time get separate files, or `isolation: 'worktree'`.
- If the script leaves something out (only the first 20 files, no second try), say so with `log()`.

### Running it

Call `ultracode` with `action: "run"` and the `script`, `args` as a JSON value and not as a string, and a `budget` in output tokens if the user gave one. It answers at once with the id of the run. The result reaches you as a message when the run ends (not when you stop it yourself), so go on with something else or end your turn; do not ask for the state again and again. `status` shows how a run stands, `stop` ends it.

If a run failed, was stopped, or you want to change the script, start it again with `run_id` and the changed script: the answers of all calls before the first changed one are taken over. Read the result before you report it. It is what sub-agents said, and you answer for it.
