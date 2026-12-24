---
status: accepted (2026-12-20)
---

# The engine host joins the core as a host-role client, and desktop frames bypass the core

`coy-engine` (ADR 0002) connects to `coyd` over the loopback protocol-2 WebSocket like any other client, declares `capabilities.host` and claims the `Browser`, `BrowserEngine` and `Visualize` capabilities with `host/claim`. The brain's 41 `host/browser/*` requests, the person's `browser/command` actions, Visualize commands and the phone's `viewFrames` subscriptions therefore reach it through the core's existing host routing. Frames for the desktop do not pass through the core: the desktop asks for one view's Frame channel with a new request pair, `browser/surface/attach` (client to core, accepted only from local desktop windows) and `host/browser/surface/attach` (core to engine host), which returns a shared-memory channel address and a one-time token. After that, frames flow from the engine to the desktop, and input, IME, navigation and the engine's requests for popups, pickers and dialogs flow back on the same channel. Phones keep receiving encoded frames through the core.

## Why

- The claim table keeps one claim per connection and routes each capability to its latest claimant, so the engine and the desktop can serve different capabilities at once. `host/claim` is open to Local and Ssh connections that declared host capabilities, and is refused for windows (`mixdog-app-server/src/server.rs`, `outgoing.rs`). A test with two claimants is added with the first slice.
- `host/browser/surface` currently ends in `ui/openRequested`, which goes to every attached client (`mixdog-core-domains/src/domains/host.rs`), so it cannot carry the token.
- A frame at 2x scale is 18 MB of BGRA, and the Core client is text-only (it closes the connection on a binary frame).
- Pointer and IME updates would otherwise cross two sockets and the core's dispatcher. The core still learns that the person touched the page from the existing `host/browser/userInput` notification.

## Considered options

- **A private stdio channel from `coyd` to the engine**, like the exthost workers: it needs a second router for the same 41 request names.
- **Frames through the core:** rejected for frame size and the text-only client.
- **GPU texture sharing:** GPUI 0.3 has no external-texture element on Windows or Linux (forks only). If spike S2 fails, the escalation is a lower scale while scrolling, then a GPUI texture patch, then Slint (ADR 0001).

## Consequences

- The engine runs only on the PC that runs the local core and the desktop. SSH server cores have no engine: web_fetch rendering and office layout answer "unsupported" there.
- To the core the engine host is its own child and no desktop (`engine_process.rs`, `outgoing/engine_host.rs`). It is known by the `hostId` the core gave it, a page is asked of that claim alone, and its connection keeps no core running. While it lists only `host/browser/surface/attach`, it is to every question about a browser or a desktop as if it were not there. Whoever gives it more of the lane changes `only_shows_pages`.
- The engine gets the token every local client uses, since the core has no other. So an engine that is taken over by a page can do what the person's desktop can. The first slice shows pages of this computer only; before it shows the web, it needs a token that is good for its claim alone.
- Pointer and scroll coordinates on the Frame channel are logical pixels from the view's top-left corner, whatever the frame's device scale; the engine multiplies them by the scale `Resize` gave it. Spike S2 first sent frame pixels, and at 2x the producer drew the pointer at twice its offset (issue #7).
- The first slice opens tabs with the existing `browser/command` `tabOpen` action. Lane requests from the brain that the slice does not implement answer "not supported yet".

## Amended: the first slice (2026-12-24)

- **The tab opens pages of this computer only**: `localhost`, names below `.localhost`, `127.0.0.0/8`, `[::1]`. That is what a person building something with an agent looks at most, and Servo has no sandbox for content (ADR 0002) and fails on many sites. Another address goes to the person's own browser. The engine judges every top-level navigation itself, those of scripts included, before it is loaded, and the desktop judges the address field with the same function. A redirect is the one gap: Servo 0.9 names the address a redirect came from, not where it leads, so such a page is fetched and may run for a moment. The engine then never paints it or passes on what it says, goes back, and tells the desktop where it would have led. What such a page loads from elsewhere, such as fonts, is loaded. The limit falls when the engine's process is confined.
- **`browser/surface/attach` starts it all.** The first slice does not open tabs with `browser/command` `tabOpen`: that action belongs to the lane agents use, and its answers say nothing a window could draw. The desktop asks the core for a page by its address and gets a page id, the address of a link and a one-time token.
- **Beside the frames there is the Page link** (`coy-page-link`), one loopback connection per page with a line of JSON per message: navigation, title, history, cursor, the place of the caret, copied text, dialogs. The desktop also rings on it when it has put input into the channel, because shared memory wakes nobody and an engine at rest is to use no processor time. The frame channel holds records of fixed size for pointer and keys, which an address or a dialog's text does not fit, and through the core each of these would need a method of its own.
- **The core starts the engine on the first attach**, gives it its endpoint, a token, its host id, the profile's folder and the core's version as one line on its standard input, hears with `host/browser/pages` how many pages are open, and ends it twenty seconds after the last page is gone: a script that never ends goes on in Servo when its tab is closed, and stops only with the engine. After a crash, or when it does not answer for twenty seconds, the next attach starts it again. A build without the engine says so, and the desktop then offers no such tab.
- **The engine's program has two halves.** `coy-engine-host` speaks to the core and to desktops and knows no Servo, so it is built and tested anywhere, and a stand-in that draws without Servo takes the engine's place while the desktop is developed. `coy-engine` adds the Servo adapter, which only CI builds.
