---
status: accepted (2026-12-28)
---

# Agents browse in tabs of their own, and in a person's tab when that person shares it

The page tab was made for people. An agent cannot open a page, look at what it has built or read a site that only a browser can show. People complain that the built-in browser is signed in nowhere, and some hope that an agent could use what their own browser knows of them.

The runner that Coy took over from Mixdog (`mixdog-browser-engine`) knows how to do all this: it queues commands, holds back while the person types, asks before something is sent, and finds an element again after the page has changed. It speaks to a browser through one interface, `HostWire`, and since Electron went nobody has answered there.

## Decisions

1. **An agent has tabs of its own.** It opens them in the work pane, where the person sees what happens. They run in an engine process of their own with a profile of their own, apart from the person's pages in cookies, storage and cache. Pages of this computer are the exception: they stay with the engine for this computer, because the site an agent builds is the one the person looks at.
2. **The agents' profile knows only the sign-ins that the person gave it.** It begins with none. When a site asks for one, the agent hands the tab over and the person signs in there. From then on every agent on this computer can use that site, until the person removes it. Sign-ins from Firefox will go there too, site by site. Nothing is copied from the person's own tabs.
3. **A person's tab is the person's.** An agent sees neither that it is there nor what it shows. The person can share it with one conversation. The share holds for the origin that the tab showed at that moment (scheme, host and port), for that conversation and its agents, and for nothing that opens out of it. There an agent can do what a person does with the pointer and the keys. It cannot run a script of its own, close the tab, go back or forward in it or take it elsewhere, and it does not leave a page on which the person has typed something. What the page asks the person, only the person answers. What it asks while the agent acts, the agent may turn down, and the person decides whether it agrees. The person's keys go to the page that the person is in, and an agent that types in another tab stops for them. An answer that holds for longer than once holds for that share alone. A payment, a deletion and a question of the page are asked about each time, also in auto mode. An automation gets no tab of a person's. The core and the engine both check the origin, before each command, before its answer and after each page change. The share ends when the tab leaves the origin, is closed or changes its engine, when the conversation is archived, and at a press.
4. **The history is never given to an agent**, and neither are saved passwords or what stands in a password field or a field for a one-time code. These fields are black in a picture, and what was typed there is taken out of every answer, also after the page has removed the field. The agent's own script does not run on a page of the web that has such a field, nor in one where it has been filled in. A page where a script has run is loaded anew before it is handed to the person.
5. **What goes into a page has a name.** The runner sends scripts as text. Coy names each of them, and an engine carries them all in one file, `native/page-agent/page-agent.js`. Only `evaluate` takes the model's own text, and only in the agents' tabs. A browser extension may not run text that did not come with it, and it will use the same file.
6. **A tool offers what works.** An engine says which requests it answers, and `browser` lists the actions that need no others. Chrome's own protocol is not imitated. `browser_devtools` stays away until an engine can answer it.
7. **The core keeps the list of pages** and is the runner's only browser. It knows which engine has a page, whose it is and whom it is shared with, sends each request there, and refuses every other. An engine answers for a page only when the core has asked for it by name.
8. **What leaves a page of the web is asked about.** A form that is not plainly a search, a post, an upload, a button that does something for good and the agent's own script wait for the person, once or for the whole conversation. Nobody can tell what a script sends, a payment among it. So it has a card and an answer of its own, and none holds for longer than the conversation. In auto mode the judge that lets the call through answers for the person. A payment by a button or a form always waits for the person, and in auto mode a deletion does too. Where the settings allow all actions, only a payment is asked about. Pages of this computer are free.

## Considered

- **One profile for the person and the agents.** The least work, and what a person who complains asks for. But then an agent that reads a hostile page could go to the person's mail in the next step, and nothing would stand in between.
- **A tab of the agent that forgets everything.** Every task would begin at a sign-in.
- **A tool of Coy's own beside the runner.** Smaller at first. It would lack the runner's questions before a payment or a post, and there would be two of them to keep.

## Consequences

Coy asks before a deletion by a link in a shared tab, but not for an address given to `navigate` or for a site's keyboard shortcuts.

Since [ADR 0057](0057-sign-ins-come-over-from-firefox-by-site.md) the core also asks an engine for something that names no page: to take the sign-in of a site that the person has named, and to forget one. That changes decision 7. No agent can send it.

This changes ADR 0009 and ADR 0029, which close the engine's connection to everything but showing pages. It stays closed to what an engine could ask of the core. What the core may ask of an engine grows by the requests that the engine names.

An engine that a page has taken over sees all pages in its process. For the agents' engine these are the agents' pages and the sign-ins given to them.
