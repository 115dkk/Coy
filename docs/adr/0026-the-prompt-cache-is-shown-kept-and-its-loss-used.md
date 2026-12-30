---
status: accepted (2026-12-23)
---

# The prompt cache of a conversation is shown, kept, and its loss is used

A long conversation is cheap while the provider still holds its prompt cache, and expensive once when it does not. The core knew all of this and told nobody. It could refresh an entry (Anthropic only, off, always 60 s before the end), could write a summary shortly before the end (off), and after an idle hour it replaced a head's history with a summary before the next turn. That last one was on, had no switch in Coy's desktop, and ran although the person had switched Auto-compact off. To compact is to forget, and the person decides about that.

The owner asked for three things: to know when the cache ends, to go on with it before it ends, and, when it is gone for whatever reason, to let the head edit its own context before it starts.

## Decisions

1. **One answer to "until when".** `CacheStatus` is worked out in one place from what the core has on record: the cache book and the last confirmed touch where the provider's usage proves an entry, else the lifetime the route declares. It says which of the two it is. The states are `live` (with the end), `gone` (since when, and why), `unknown` (the provider names no lifetime) and `none` (nothing was sent). It goes to clients with the context section and to the head in the answer of `session` `status`. It never goes into a request by itself: whatever changes from request to request destroys the entry it would describe.
2. **Before the end, refresh. A summary only for who asked for one.** When the chosen share of the lifetime is left (20 to 2 percent, 10 by default), one function decides from the time left, the size of the context and the settings, and nothing else:
   - **Refresh** repeats the last request with one token of output. Nothing of the conversation changes. This is the default.
   - **Summary** writes the summary on the warm cache and holds it. It takes the place of the history only when somebody comes back after the end; who comes back earlier has the whole conversation. It needs all of these: the person chose it, Auto-compact is on, the context is worth it, and the moment was met with time enough for a summary. When less than the chosen share is left already, there is no time for one, and the entry is refreshed.
   - The moment never lies later than the provider's latency and a margin before the end. Two percent of five minutes would be six seconds.
3. **Refreshing ends where it stops paying.** Without knowing when somebody returns, the best rule spends at most what one loss costs: a write less a read, divided by a read. At Anthropic's prices that is 19 refreshes of an hour, or 11 of five minutes. The account's quota gate still refuses first. The status says how many are left and why it stopped. Upstream's rule, which learns from past returns, stays for whoever has only its switch on.
4. **Waiting inside a turn counts as idle.** A command that runs for an hour, an approval and a question to the person send nothing, and the entry dies as it does overnight. The refresh goes on while no request is under way.
5. **When the entry is gone before a turn begins, sending everything again costs the full price, so an edit costs nothing extra.** What happens then is one choice: leave the context, summarise it, or let the head tidy it. The last is meant to be the default. Until the edit has been tried in earnest with a real account of each kind of provider, the context is left (amended 2026-12-24: a review before the first release found six faults, most of which could lose something for good; they are repaired, but only a stand-in has seen the edited requests). Either way the summary after an idle hour is gone from a head; whoever wants it back chooses to summarise. Gone means: the lifetime ran out, nothing proves an entry, or the provider, model, account, tools or instructions are others than the entry's. A miss that only the answer shows comes too late, since that request has written the new entry.
6. **The head tidies from a list.** Reading the whole context to decide would cost what is to be saved. The head gets the person's new message, the last exchange and an outline: what each tool result, tool input and earlier answer is, how long and how old. It can look at any of them, take it out, or put a note of its own in its place. The requests of this pass write no cache entry of the conversation.
7. **What it may touch.** Results and inputs of tools, and its own earlier prose. Never what the person said, the instructions, a summary, the goal, the last exchange, or a call that is open. The pair of a call and its result stays, so every provider takes the history. A result can hold words of a stranger who would like the head to forget something: the worst they can reach is an entry that can be brought back.
8. **Nothing is lost.** The transcript that the person sees does not change. What was taken out stays stored, the place it had names it, and the head can read it again. The conversation shows a row with what was taken out and how much it saved, with a button that puts it back.
9. **No summary without Auto-compact.** With Auto-compact off, no path summarises by itself: not at the limit, not on a change of the model, not after an idle time. The button and the command still do.
10. **A person stops it for one conversation.** Nothing more is spent on a refresh or a summary before the end.
    The entry lives on. Whoever takes up renewal again goes on from the last touch, with as many refreshes left as before.
    The stop lasts across a restart until the person writes again. A turn Coy starts does not count.
    An archived conversation rests too. Taking it back does not undo a stop.

All of it concerns the head of a session and plain chats. Delegated agents keep upstream's rules.

## Considered

- **Refresh for ever.** At a million tokens each refresh is a full cached read against the subscription. A person on holiday would pay for a conversation nobody continues.
- **Compact and send the small history at once,** so that an entry exists. It costs what the next message costs anyway, and it takes the whole conversation from somebody who returns a minute later.
- **Let the head edit in its first request,** with the whole context before it. It would know more, and pay the full price for reading what it throws away. It can look at whatever it is unsure of instead.
- **Anthropic's own context editing.** It clears old tool results by age, for one provider, and the head has no say.
- **Tell the head the time in every request.** See decision 1.

## Consequences

- The defaults spend a little without a prompt from the person: refreshes of a conversation that rests, at most the price of one loss. The switch stands beside the slider.
- The warmer, the book and the idle rule are upstream's. Coy's policy lives in files of its own and takes the place of single decisions there.
- Only providers with a refresh can be kept. For others the status says until when, and the screen says that Coy cannot prolong it.
- The screens say how often Coy has refreshed the cache of a conversation, on the desktop and on the phone. The core counts over the whole life of the conversation, beside the touches in `prompt-cache-touches.json`, and the count goes when the conversation is deleted. The rule of decision 3 keeps its own count, which begins again with each message.
