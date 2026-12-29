# Page agent

`page-agent.js` is one expression. Evaluate it once in each new top document, as early as possible. Keep the result and the agent it makes private:

```js
const agent = make({ evaluate: false });
const answer = JSON.parse(agent(JSON.stringify({ do: 'snapshot', mode: 'full' })));
```

Calls are synchronous. Use `answer.ok` or handle `answer.no` and `answer.why`. `threw` can also carry `line` and `column`.
The host adds `facts`, wraps script results as `value`, enforces page access and deadlines, and owns all waits and trusted input.
Do not enable `evaluate` on shared pages or in an extension. The agent refuses it for populated sensitive fields and sensitive refs.
Servo installs the agent at the head element. In XHTML a script before the head can replace built-ins before installation and intercept calls.
A page can notice focus, input and changes to its document. In Servo it can also see the console wrappers and the fixed window property,
which stays inert after sharing ends; Gecko listens for console events without replacing the page's functions.
Pass `web: true` beside `evaluate` for the web. An empty credential field prevents evaluation while present. Once filled, it prevents both
`evaluate` and `settled` until the next load. A refusal after the script ran says its result was kept back.
Pass `noEditor: true` for an engine that cannot edit rich text (Servo): filling such an element then fails with a sentence for the model.
Capture listeners keep the last 16 sensitive values, not each prefix. They remember at least four characters, including joined single boxes.
Card security codes of three or four digits are redacted as whole words.
This is not a sandbox: page code can conceal fields, retain copies or transform data. Observers cannot see a secret state that ended before attachment.

- `snapshot` returns `snapshotId`, `documentId`, `revision`, `observation`, `warnings` and `payload`. Keep only the latest generation.
  `e1`, `e2`, etc. identify elements for this document. For the current runner expose `snapshotId + '-' + ref` and strip that prefix on the way back.
  Map `staleSnapshot` to -32013 and `gone` to a detached-ref error, not a closed tab.
- `revision` returns the number and observation without retiring refs. `quiet` returns `quietMs`, `mutations`, `loading`, `pendingFonts` and `pendingImages`.
  Compare samples across host render ticks. Inactivity alone cannot prove that a frame painted.
- `masks` returns `rects` in top viewport CSS pixels for filled sensitive fields and, on the web only, unreadable frames.
  Each has `kind` (`field` or `frame`) and a stable `key`. Cover both samples but count each key once inside the crop for `covered: {fields, frames}`.
- `approval-inspect` sets `isSearchForm` for plain GET searches, including Enter in the field. Treat a missing flag as false.
- `mint` returns `count`, `matches` and, for invalid CSS, `invalid`. Above `limit` there are no matches in the reply.
- `read` returns `{payload, truncated}` for `text`, `documents` or `frames`. `options.selector` selects rows instead of text. Offsets count UTF-16 units.
  Use `options.frame.frameId` or `run.frame.frameId` from `read` to target a document. Only same-origin documents and open shadow roots are readable.
- `call` needs `snapshotId` and `ref`. `call` and `run` take `name` and positional `args` and return the function result directly.
  Geometry uses current top-viewport CSS pixels. `ref-rect` brings the element into view, and `ref-point-probe` does so if it cannot be
  pressed where it is. Repeat both across frames for stability. A control refusal is `{error}` inside `ok`.
- `evaluate` takes `text` and optionally `ref` (`this` and `element`). It returns a bounded JSON value. A script that comes to a promise is answered with
  `{pending: id}`: ask `{do: 'settled', id}` until there is an `ok`, or an exception. It is told once, and is `gone` with its document.

## Runner calls

Paths are relative to `native/core/crates/mixdog-browser-engine/src`. Fixed calls never execute supplied code. Brackets show `args`.

| Site                                    | Source | Request and name                                                                          |
| --------------------------------------- | ------ | ----------------------------------------------------------------------------------------- |
| `actions/page.rs:237,264`               | model  | `evaluate` with ref, without ref                                                          |
| `actions/observe.rs:412`                | fixed  | `run visual-locator [query, maximum]`                                                     |
| `actions/pointer.rs:357,372,374`        | fixed  | `run scroll-text-match [wanted]`, `scroll-text-apply [token]`                             |
| `actions/pointer.rs:479,512`            | fixed  | `call scroll-within-ref [dx, dy]`, `run scroll-page [dx, dy]`                             |
| `actions/target.rs:335,349`             | fixed  | `revision`, `run page-geometry`                                                           |
| `actions/upload.rs:148`                 | fixed  | `call element-probe`                                                                      |
| `refs/access.rs:180,194,221,235`        | fixed  | `call` by name, `editability`, `connected-key`, `connected`                               |
| `refs/ref_actions.rs:70,75`             | fixed  | `call` for reads and edits below                                                          |
| `refs/text_entry.rs:60,72,87`           | fixed  | `call read-editor-text`, `fill-ref [text]`, `focus-ref`                                   |
| `refs/select.rs:120,125,143`            | fixed  | `call open-custom`, `pick-custom [wanted]`, `select-native [values]`                      |
| `refs/control_state.rs:139,151`         | fixed  | `call read-select-options`, `read-checked`                                                |
| `refs/points.rs:31,39,64`               | fixed  | `call ref-point-probe`, `ref-rect`, `snapshot` for coverage guidance                      |
| `refs/target_resolve.rs:389,431,478`    | fixed  | `run selector-query [snapshotId, selector, limit]`, `mint`, `snapshot`                    |
| `approval/inspect.rs:259,278`           | fixed  | `run approval-inspect ['__scan_sensitive__']`, `read frames`                              |
| `approval/inspect.rs:348,370`           | fixed  | `call node-identity`, `run approval-inspect [steps]`                                      |
| `approval/payment.rs:160,296,395`       | fixed  | `run payment-evidence [target, hosts?]`, `call payment-evidence [implicitSubmit, hosts?]` |
| `runner/runner/approval.rs:346,387,425` | fixed  | `call payment-evidence`, `approval-inspect`                                               |
| `runner/runner/page_commands.rs:505`    | fixed  | `snapshot` for reports                                                                    |
| `runner/runner/page_ctx.rs:76,139`      | fixed  | `snapshot` for recovery, `revision`                                                       |
| `actions/observe.rs:655`                | fixed  | `read text` for extraction                                                                |
| `settle/reply_wait.rs:144`              | fixed  | `read text` for paged text                                                                |
| `settle/settle.rs:287,364`              | fixed  | poll `quiet` for DOM quiet and render checkpoints                                         |

`run scroll-text` also accepts `[wanted]` for matching and `[null, token]` to scroll once.
Payment targets are `__page_card__`, `null` (Enter), `__focused_activate__`, `{x,y}` or `{selector,nth?,implicitSubmit?}`.
The built-in hosts and label patterns come from `assets/page/approval-rules.json`. The agent has no CDP sessions or browser accessibility tree.
The host must treat unreadable frames as unknown for approvals, never as evidence of absence.

Run `node --test native/page-agent/page-agent.test.mjs` with Node 22 or newer. Set `COY_CHROME` to override browser discovery.
