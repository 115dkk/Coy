# Coy

Coy is an open-source coding agent built on Mixdog 1.5.7 that goes its own way: a native desktop GUI with a non-WebKit/Blink browser engine, remote control without developer-operated servers, and per-model harnesses. Decisions are recorded in [docs/adr/](docs/adr/).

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
The `coy-engine` process that the core starts to render and drive web pages; it serves the `host/browser/*` lane and shares frames with the GUI.
_Avoid_: browser host, webview, Chromium

**Engine adapter**:
One engine behind the engine host's seam: Servo (primary), Firefox over WebDriver BiDi (fallback), or a test fake.
_Avoid_: backend, driver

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

**Meter**:
The per-turn status the model sees under the lean profile: context size, tokens and cached share, cost and elapsed time.

### Remote

**Reach**:
How a phone gets to the PC without a developer server: the core's embedded listener plus one reach mode.

**Reach mode**:
One of `auto` (PCP, then UPnP IGD mappings), `forward` (a port the user forwarded) or `fixed` (a static or VPN address).
_Avoid_: tunnel, relay mode

**Address list**:
The PC-signed list of candidate addresses that reaches the phone only over pinned TLS; the phone dials all of them at once.
_Avoid_: route advertisement, endpoint list

**Pairing ceremony**:
The one-time enrollment of a phone: QR, a six-digit comparison code built by commit-then-reveal, and per-device keys.
_Avoid_: claim, login

**Association**:
The stored result of a pairing ceremony on each side: keys, address list and settings for one PC and one phone.

**Standalone relay**:
A relay the user runs themselves for networks where no reach mode works (CGNAT); it forwards ciphertext only.
_Avoid_: cloud relay, the relay (upstream's developer relay no longer exists)

### Identity

**Brand**:
The one module that holds every user-visible name: product name, binary names, data folder, environment prefix, keychain service, URL schemes and update source.

**Mixdog import**:
The first-run copy of a Mixdog data folder into Coy's; it never moves or modifies Mixdog's files.
_Avoid_: migration (that word means the core's on-disk format upgrades)

**Upstream**:
`tribgames/mixdog`, the project Coy started from; fixes are cherry-picked from it through the rename mapping.
