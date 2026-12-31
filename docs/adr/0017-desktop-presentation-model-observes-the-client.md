---
status: accepted (2026-12-21)
---

# The desktop's presentation model observes the client's thread feeds

ADR 0015 decision 6 puts a typed presentation model without GPUI between the core's state and the views, starting from `mixdog-session-view`. That crate turned out to be a poor base: it projects one whole `serde_json::Value` per frame and clones it on every publish. It binds one thread at a time and ignores reasoning, status and window changes. Its review actions route to methods that do not exist. The client library it sits on (`mixdog-app-server-client`) is the better base. It already holds many subscriptions at once, restores them after a reconnect, folds each thread's feed in order, and hands out typed server requests. Its fold store, though, returns a thread as a clone of its whole JSON state, which the desktop would pay for on every streamed delta of a long conversation.

## Decisions

1. **A thread observer in the client library.** The client that `connect` returns gains `set_thread_observer`, which a caller uses before it resumes any thread. The engine calls the observer on the fold path, in feed order, right after it folds a thread's snapshot or notification (`fold_thread_notification`):
   - `snapshot(thread_id, feed, params)` on every first subscription and every restore after a reconnect or a gap; the observer starts that thread over;
   - `notification(thread_id, feed, notification)` for each later notification, with text blob stubs already resolved;
   - `dropped(thread_id)` when the thread is unsubscribed or its subscription is lost.

   A notification that arrives before its thread's snapshot is not passed on, as the fold drops it. The observer must not block: it records and returns.
2. **The presentation model is the crate `coy-presentation`** in the desktop workspace, without GPUI, so a toolkit fallback (ADR 0001) keeps it. It implements the observer. The desktop passes the client a minimal reducer, so no thread's JSON is folded twice. The model keeps the following, all typed:
   - **Rows:** per thread, rows keyed by item id (from `mixdog-protocol`'s `ThreadItem`), so a streamed delta updates one row in place and the list never clones the transcript. Streaming deltas are hints and `item/completed` is authoritative, as the protocol says. The core sends the last rows of a conversation. The model reads those before them a page at a time (`thread/items/list`) when a view asks, and keeps them in front of the others, also over a new connection as long as the two meet.
   - **Tool cards:** derived with `mixdog-view-model`'s `derive_tool_card_model`.
   - **Approvals:** from the client's server requests (`ClientEvent::ServerRequest` and `pending_server_requests`), answered through `respond`.
   - **Session lanes:** the GUI's registry of open threads, with their waiting states from the thread summaries and pending requests, kept current from the app feed's thread events.
   - **Diff file lists:** read through `review/diff/get`, never through session-view's broken routes.
3. **Changes, not snapshots, reach the views.** After each step the model sends a change set naming the thread and the rows inserted, updated or removed, and the lanes and approvals that changed. The GPUI side receives change sets on its foreground executor and updates its entities. The views read row data the model shares by reference.
4. **Threads.** The client runs on a tokio runtime on its own thread. The observer runs on the client's fold path. The views run on GPUI's foreground executor. A bounded channel joins the model to the GPUI side; if the GPUI side falls behind, it reads the model's current state instead of every change set.
5. **Starting and finding the daemon** go through `mixdog-launch`'s ensure-core path and the discovery folder, with Coy's names (ADR 0007).
6. **Auto-mode verdicts need a core change.** Today a denial reaches clients only as error text and a judge failure as a warning notice. The approval card and the transcript need a structured verdict on tool items: the rule, the decision, the reason and a judge failure's cause. That change is the core's, and the model reads it when it exists.

## Considered options

- **Build on `mixdog-session-view`:** rejected for the reasons above. The terminal program keeps it.
- **Re-derive typed rows from the fold store after each change:** rejected for the cost of cloning a long thread's JSON on every streamed delta.
- **Side effects inside a `ThreadReducer`:** rejected. The reducer is a pure fold by contract, and its methods do not receive the thread id.

## Consequences

- `mixdog-app-server-client` gains a public trait and a method on its client; no other caller changes.
- The presentation model's tests run on the desktop's CI lane, against the client library's mock connector.

## Amended: a core of another version (2026-12-22)

A core accepts clients of its own version only, and every release is another version (ADR 0014), so an updated desktop can meet a core that an older program started and still uses. The desktop says so in plain words with both versions, and leaves the choice to the person. "Stop and connect" asks that core to finish: `/mgmt/stop` with `whenIdle` cancels nothing and takes nothing new, the banner counts what still runs, and the desktop starts its own core once the old process is gone. "Cancel" takes the stop back (`/mgmt/cancelDrain`). The desktop never stops a core by itself, because someone may be working in it.

## Amended: auto mode's verdict (2026-12-22)

The core change of decision 6 exists (ADR 0021): the result of a call that auto mode denied carries the decision, the rule, the reasons or the judge failure's cause as `toolMeta.verdict`, and the presentation model's tool row has it. An approval card never shows one, because a denied call asks nobody.
