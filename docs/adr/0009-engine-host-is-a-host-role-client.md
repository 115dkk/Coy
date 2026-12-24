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
- Pointer and scroll coordinates on the Frame channel are logical pixels from the view's top-left corner, whatever the frame's device scale; the engine multiplies them by the scale `Resize` gave it. Spike S2 first sent frame pixels, and at 2x the producer drew the pointer at twice its offset (issue #7).
- The first slice opens tabs with the existing `browser/command` `tabOpen` action. Lane requests from the brain that the slice does not implement answer "not supported yet".

## Amended: the first slice (2026-12-24)

- The frame channel carries frames, input, IME and the size. Navigation, facts about the page, dialogs and the clipboard's text go over the Page link, a loopback TCP connection with a line of JSON per message (`coy-page-link`). Shared memory wakes nobody: the desktop rings on that link when it has put input into the channel, so that an engine at rest uses no processor time.
- The first slice opens a page with `browser/surface/attach` itself, not with `tabOpen`, and shows pages of this computer only. The engine claims that one method, tells the core with `host/browser/pages` how many pages it has open, and gets its endpoint, token, host id, profile folder and the core's version as a line on its standard input.
