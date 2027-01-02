# Coy

Coy is an open-source tool for using AI, built on Mixdog (forked at 1.5.7, upstream merged through 1.5.8) that goes its own way: a native desktop GUI with a non-WebKit/Blink browser engine, remote control without developer-operated servers, and instructions and tools chosen per model. Decisions are recorded in [docs/adr/](docs/adr/).

## Language

### Processes and clients

**Core**:
The headless daemon `coyd` that owns sessions, agents, tools, memory and storage. Everything else is a client of it.
_Avoid_: backend, server, engine (engine means the browser engine)

**Client**:
Anything that talks protocol 2 to the core: the desktop GUI, the TUI and CLI, and the phone app.
_Avoid_: frontend, shell, renderer

**Host role**:
The core's requests to the machine it runs on (`host/*`: browser, computer, window, notification and the rest), served by the desktop GUI and the engine host.
_Avoid_: Electron main, native bridge

**Engine host**:
The `coy-engine` process that the core starts to render and drive web pages; it joins the core as a host-role client, with a token that lets it show pages and nothing else, and shares frames with the GUI.
_Avoid_: browser host, webview, Chromium

**Engine adapter**:
One engine behind the engine host's seam: Servo (primary), Firefox over WebDriver BiDi (fallback), or a test fake.
_Avoid_: backend, driver

**Engine supervisor**:
The core module that starts `coy-engine` when a desktop wants a page, one for the pages of this computer and one for the web (ADR 0030). It starts each again after a crash and ends it when no desktop has a page of it.
_Avoid_: launcher, watchdog

**Page agent**:
The script every engine adapter injects into pages to build snapshots and refs and to run ref calls, so both engines answer the Browser Use brain alike.
_Avoid_: content script, helper script

**Browser pane**:
The desktop element that shows one engine view and forwards the person's input and IME to it.
_Avoid_: webview, browser window

**Frame channel**:
The shared memory between `coy-engine` and the desktop for one view: frames one way; pointer, keys, IME and the size the other. The desktop learns its name from the Page link.
_Avoid_: texture share, video stream

**Page link**:
The loopback connection between `coy-engine` and the desktop for one view, beside its Frame channel: addresses, title, dialogs and clipboard text as messages, and the bell that says the Frame channel holds input. Its address and one-time token are what the core's answer to `browser/surface/attach` carries.
_Avoid_: socket, control channel

**Shared tab**:
A tab that a person has handed to one session, of one origin, until either side ends it: in Coy's page view (ADR 0055) or in their own Chrome, Edge or Firefox (ADR 0056).
_Avoid_: takeover, remote control

**Add-on**:
Coy's browser extension. It offers a tab as a shared tab, and closes the window (Chrome, Edge) or the tab (Firefox) that Coy has opened. In Firefox it opens that tab as well, once the person has agreed in Coy (ADR 0061). `coy` carries its messages to the core.
_Avoid_: plugin (that is a Claude Code plugin)

**Allowed site**:
An origin that Coy may open by itself in the person's own browser: in Chrome or Edge because they have ticked it when they shared a tab of it, in Firefox because they have always allowed it when Coy asked. The settings list them.
_Avoid_: whitelist, trusted site

### Harness

**Harness profile**:
The set of model-facing decisions fixed before a task: prompt slices, eager tool surface, timeout policy, context policy and tail reminders. One is resolved per provider and model.
_Avoid_: prompt preset, persona, system prompt (the prompt is only one part)

**guided**:
The harness profile that reproduces today's behaviour; the default for any model the tier table does not list.

**lean**:
The harness profile with one eager shell tool, model-chosen timeouts, self-managed context and a meter; given only to models that win with it on Terminal-Bench.

**Tier table**:
The shipped mapping from model to harness profile, set by measurement and overridable per model by the user.

**Model family**:
The vendor line of a model, read from its id (`claude-*`, `gpt-*`, `gemini-*`, and so on), independent of the provider route that serves it.
_Avoid_: provider (a provider is the route, such as `anthropic-oauth` or a custom endpoint)

**Prompt layer**:
Text a user adds for every model, one model family or one model pattern, read from `<data>/prompt-layers/` and appended to BP1 after the shipped rules. A skill can stand in its place, and it can hold plugins to its models (ADR 0046). On the desktop's settings page it is a "model instruction" (모델별 지침); Mixdog's app gave that name to a model rule, which Coy's screens call a "model rule" (모델 규칙).
_Avoid_: custom system prompt, persona

**Model rule**:
Text matched by provider, model, response language and role, shipped in `rules/models/` or written by the user in `<data>/rules/models/`, and sent again near the end of the conversation as a tail reminder (upstream's "model instructions", Mixdog 1.5.8). A prompt layer is fixed text in the cached system prompt; a model rule is repeated where the model reads last.
_Avoid_: prompt layer (a layer sits in BP1)

**Rule override**:
A user's copy of a shipped rule file under `<data>/rules/`, read in its place; a **custom system rule** is a rule the user adds there. Both come from Mixdog 1.5.8's harness configuration. On the desktop's settings page the shipped rules and both of these are "base instructions" (기본 지침).
_Avoid_: prompt layer (a layer adds text and never replaces a shipped rule)

**Meter**:
The per-turn status the model sees under the lean profile: context size, tokens and cached share, cost and elapsed time.

**Daybreak**:
OpenAI's access programs for security work, Blue and Red. A request on the ChatGPT sign-in names one; OpenAI's model list says, for the signed-in account, which models take which. Coy keeps the choice per model as the `daybreak` model parameter (`off`, `on` for Blue, `red`), and offers it only where the list has it. The list grants nothing: OpenAI decides on each request.
_Avoid_: cyber mode, security mode.

**Cyber Verification Program (CVP)**:
Anthropic's access program for security work, with the tiers Defense, Red Team and Specialized. It holds for the signed-in account by itself: no request names it, and there is nothing to switch. Claude's model list does not mention it; the core asks for it beside the list, at the address where Claude Code does, and shows the tier on each model that it covers, in Anthropic's words (`CVP: Defense Access`).
_Avoid_: cyber mode, a switch for CVP (Daybreak has one)

### Auto mode

**Auto mode**:
The mode in which a separate Judge decides the tool calls that would otherwise run unchecked or wait for a person, using only rules the user wrote.
_Avoid_: YOLO mode, autopilot

**Judge**:
The one-shot model call, with its own provider, model and effort, that reads one tool call, the user's latest messages and answers, and the rule lists, and answers allow, soft deny or hard deny.
_Avoid_: classifier, reviewer, effort judge (removed by ADR 0012)

**First judge**:
With two judges, the one that answers a single yes/no question about a call: a no lets it run, a yes hands it to the Judge, then called the second judge. It never answers an approval card.
_Avoid_: pre-filter, screener, gate

**Decision model**:
A model that answers a yes/no question with a probability and writes no text (Jev and its variants, OpenAI's Decisions API, Google's Gemini Decisions API). It can be the First judge and nothing else.
_Avoid_: classifier model, Jev (one of them)

**Rule lists**:
The user's four lists for the Judge: environment, allow, soft deny and hard deny. All start empty.

**Judge failure policy**:
The user's choice of what a call does when the Judge cannot answer (refusal, timeout, network error, spent quota, unparsable answer): pass, the default, or block.

### Command permissions

**Command permissions**:
The user's two lists of shell commands that decide before hooks, auto mode and approvals: the ones that always run and the ones that never run (ADR 0031).
_Avoid_: whitelist, blacklist, Rule lists (the Judge's)

**Command rule**:
One entry of them: the words of a single command, with `*` for any characters within a word. The two lists read it differently, each toward the safe side.

**Carrier**:
A program that runs another command, like `sudo`, `xargs` or `bash -c`. The allowed list wants a rule for it and for what it runs.

### The conversation

**Stretch**:
What an agent did between two things that somebody said: its calls, with the thoughts between them. From three calls on the desktop shows it as one line that opens (`coy_presentation::steps`).
_Avoid_: group, aggregate (the terminal's cards of several calls), run

**Steps**:
The list of at most twelve that an agent keeps of the request in hand (the core's `todo`), "단계" in Korean. People see from it how far the work is (ADR 0036, `coy_presentation::step_list`). A dropped step counts neither as done nor as left.
_Avoid_: to-dos, tasks ("작업" is a conversation), plan

**Clear**:
`/clear` takes everything that was said out of the model's context. The conversation stays as it is, with a line where that was (ADR 0060). A compaction leaves a summary in its place, and a new task leaves the conversation.
_Avoid_: reset, wipe, new conversation

### Automations and goals

**Automation**:
A task that begins by itself at a time, with a folder, a model and rights of its own (the core's schedule). All of its runs are turns of one session, which belongs to a bot that only this automation has (ADR 0034).
_Avoid_: routine, scheduled task, bot

**Goal**:
What has to be true at the end of a session's work, as the person wrote it. The agent goes on turn after turn until it is reached, it gives up, or the time is used up.
_Avoid_: task, objective

### Ultracode

**Ultracode**:
The technique in which the head writes a script once and the core runs it, so that loops, fan-out and checks are code. It is a switch of a session, and only a coding session's head has it.
_Avoid_: workflow (in Mixdog that word means the head's rules of work), swarm (an orchestration mode)

**Head**:
The model a person talks to in a coding session (Mixdog's Lead), in contrast to the sub-agents that work for it.
_Avoid_: main agent, orchestrator

**Run**:
One script at work, with its agents, its folder and its result. It is background work of the session that started it. A turn of a session is not a run in this sense, and neither is a run of an automation.
_Avoid_: job, workflow

**Journal**:
The agents' answers of a run in the order the script heard them. A run that starts again takes the answers of the calls that ask the same, up to the first that does not.
_Avoid_: cache, transcript

**Plain worker**:
The agent a script gets when it names none. It works although the user's agent `worker` is turned off.
_Avoid_: default agent

**Directive**:
A text of the person's for the head while ultracode is on, for every model or for chosen ones.
_Avoid_: rule (a rule list belongs to auto mode), prompt layer (a layer is always there)

### Plugins

**Allotment**:
Which agents have a plugin, with its skills and its servers: the head, sub-agents, or everybody where nothing is said (ADR 0035). Coy or the person decides it. It says what an agent is offered and gives no rights.
_Avoid_: scope (that is about projects), permission, assignment

### Remote

**Reach**:
How a phone gets to the PC without a developer server: a direct connection to the core's Remote gateway, first on the local network.

**Reach mode**:
One of `auto` (PCP, then UPnP IGD mappings), `forward` (a port the user forwarded) or `fixed` (a static or VPN address).
_Avoid_: tunnel, relay mode

**Address list**:
The candidate addresses the phone tries for a PC. The first list comes from the QR code. The PC's pinned key, not the address, identifies it.
_Avoid_: route advertisement, endpoint list

**Pairing ceremony**:
The one-time enrollment of a phone: QR, a six-digit comparison code built by commit-then-reveal, which the phone shows and the person types on the PC, and per-device keys. At a USB cable the digits are left out.
_Avoid_: claim, login

**Association**:
The stored result of pairing one PC and one phone. Each side remembers the other's public key. The association ID identifies the phone across connections.

**Standalone relay**:
A relay the user runs themselves for networks where no reach mode works (CGNAT); it forwards ciphertext only.
_Avoid_: cloud relay, the relay (upstream's developer relay no longer exists)

**Remote gateway**:
The core module that checks a phone's key and attaches its connection to the app server with the Relay origin and the association ID as principal. No relay server is involved.

**Phone contract**:
The number the phone names when opening a connection. It identifies the protocol surface the phone needs, independently of the version of either program.

**Phone core**:
The Rust library inside the Android app, bound with UniFFI, that dials the address list, checks the pinned TLS and runs the protocol client.
_Avoid_: mobile SDK, bridge

**Push keeper**:
The Android foreground service that holds one connection per association and turns approval requests into notifications.
_Avoid_: push service (there is no push server)

### Installing

**Home**:
The folder that an installed Coy lies in, with a folder for each version, `state.json` and the Starter (ADR 0028). A Coy that somebody unpacked by hand lies in none, and only tells of a new version. The person's data are not in it.
_Avoid_: data folder (`~/.coy`), install prefix

**Shared home**:
A home for all accounts of a computer, in `C:\Program Files\Coy` or `/opt/coy`. Only the setup changes it, with an administrator's rights. Each person has a Part of it, `%LOCALAPPDATA%\Coy` or `~/.local/state/coy`: how the version starts for them, whether they went back, and what their Coy has downloaded.
_Avoid_: system-wide install, machine install

**Starter**:
The one program that a shortcut names, called `Coy` where it lies. It starts the version that `state.json` names, or the one before when that one did not arrive twice in a row, and is gone.
_Avoid_: launcher (that is `mixdog-launch`, which starts the core), updater

**Setup**:
The one file that a person downloads (`coy-setup`). It installs Coy into the home, repairs it and removes it, and leaves a copy of itself in the home for that. Each version brings its own, which puts the next one into a shared home.
_Avoid_: installer (Windows Installer and the updates of the desktop are something else)

**Arrive**:
What a version does when its desktop has reached its core. A start that ends without it has failed, unless it handed over.

**Gate**:
What makes one start of Coy the desktop of its core and has every later one hand over to it and end (`coy-standby`, ADR 0033). It lies in the folder where the core says how it is reached, not in the Home, so an unpacked Coy has one as well.
_Avoid_: single instance, mutex

**Standby**:
What Coy is in while it runs without a window and is seen by its icon in the tray (ADR 0033). Its core works, and notifications, the phone and the automations go on.
_Avoid_: background mode, minimized

**Quit**:
To end all of Coy: the desktop, its core and the engines. To close the last window is one thing or the other, as the person has said.
_Avoid_: close (that is a window's)

**Proof**:
The file beside a release's archives (`coy-<version>.sigstore.json`) that shows that the release workflow on `main` made them. An installed Coy takes nothing without it.
_Avoid_: signature (nothing of Coy is signed), checksum

### Identity

**Brand**:
The one module that holds every user-visible name: product name, binary names, data folder, environment prefix, keychain service, URL schemes and update source. It is the crate `mixdog-brand` until the scripted rename (ADR 0007). The names in the code stay literal: the **brand mapping table** (`scripts/brand/identities.json`, applied by `scripts/brand/apply.mjs`) changes Mixdog's names to Coy's, and CI checks that none came back.

**Mixdog import**:
The first-run copy of a Mixdog data folder into Coy's; it never moves or modifies Mixdog's files. It copies only from a quiet Mixdog into an empty Coy folder, carries API keys but not sign-ins, and is the command `coyd import-mixdog` (ADR 0016).
_Avoid_: migration (that word means the core's on-disk format upgrades)

**Shipped tree**:
The files under `src/` the core reads at run time (rules, output styles, agents, built-in skills, workflows and the like). `coyd` embeds them and unpacks them once per build into its data folder, so it starts without a separate package or a JavaScript runtime (ADR 0018).
_Avoid_: package root (that is where a JavaScript runtime's manifest points), plugin root

**Upstream**:
`tribgames/mixdog`, the project Coy started from; fixes are cherry-picked from it through the rename mapping.
