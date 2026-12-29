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
- To the core the engine host is its own child and no desktop (`engine_process.rs`, `outgoing/engine_host.rs`). It is known by the `hostId` the core gave it, a page is asked of that claim alone, and its connection keeps no core running. While it lists only `host/browser/surface/attach`, it is to every question about a browser or a desktop as if it were not there. Whoever gives it more of the lane changes `only_shows_pages` and the list in `mixdog-app-server/src/server/engine.rs`.
- The engine gets a token of its own for each start, good for one connection that can claim and show pages and nothing else (ADR 0029, since 2026-12-24). Before that it had the token every local client uses, and an engine that a page had taken over could do what the person's desktop can. The claim that lists only `host/browser/surface/attach` is refused to every other connection.
- Pointer and scroll coordinates on the Frame channel are logical pixels from the view's top-left corner, whatever the frame's device scale; the engine multiplies them by the scale `Resize` gave it. Spike S2 first sent frame pixels, and at 2x the producer drew the pointer at twice its offset (issue #7).
- The first slice opens tabs with the existing `browser/command` `tabOpen` action. Lane requests from the brain that the slice does not implement answer "not supported yet".

## Amended: the first slice (2026-12-24)

- **The tab opens pages of this computer only**: `localhost`, names below `.localhost`, `127.0.0.0/8`, `[::1]`. That is what a person building something with an agent looks at most, and Servo has no sandbox for content (ADR 0002) and fails on many sites. Another address goes to the person's own browser. The engine judges every top-level navigation itself, those of scripts included, before it is loaded, and the desktop judges the address field with the same function. A redirect was the one gap, because Servo 0.9 names the address that it came from and not where it leads. Coy's copy of `servo-net` names the other one (ADR 0030), so a redirect is judged as well before anything is asked of the server that it leads to. Should a page be elsewhere all the same, the engine never paints it or passes on what it says, goes back, and tells the desktop where it was. What such a page loads from elsewhere, such as fonts, is loaded. The limit falls when the engine's process is confined.
- **`browser/surface/attach` starts it all.** The first slice does not open tabs with `browser/command` `tabOpen`: that action belongs to the lane agents use, and its answers say nothing a window could draw. The desktop asks the core for a page by its address and gets a page id, the address of a link and a one-time token.
- **Beside the frames there is the Page link** (`coy-page-link`), one loopback connection per page with a line of JSON per message: navigation, title, history, cursor, the place of the caret, copied text, dialogs. The desktop also rings on it when it has put input into the channel, because shared memory wakes nobody and an engine at rest is to use no processor time. The frame channel holds records of fixed size for pointer and keys, which an address or a dialog's text does not fit, and through the core each of these would need a method of its own.
- **The core starts the engine on the first attach**, gives it its endpoint, a token, its host id, the profile's folder, the core's version and which of the two engines it is (ADR 0030) as one line on its standard input, hears with `host/browser/pages` how many pages are open, and ends it twenty seconds after the last page is gone: a script that never ends goes on in Servo when its tab is closed, and stops only with the engine. After a crash, or when it does not answer for twenty seconds, the next attach starts it again. A build without the engine says so, and the desktop then offers no such tab.
- **The engine's program has two halves.** `coy-engine-host` speaks to the core and to desktops and knows no Servo, so it is built and tested anywhere, and a stand-in that draws without Servo takes the engine's place while the desktop is developed. `coy-engine` adds the Servo adapter, which only CI builds.
- **What a page asks its browser for, the desktop shows**: the list of a `<select>`, the system's dialog for the files of an `<input type=file>`, and the menu of the right button where the page has none of its own. Each is asked once over the Page link and answered once, and leaving it is an answer, so a page always hears that it goes on. The desktop opens one only for a person who has just done something in the page and looks at it. The menu is the desktop's: the engine says what lies under the pointer, and only what reads or changes the page's text goes back to it. The engine still never reads the clipboard. Two things in Servo 0.9 shape this. It takes a list back when the field gets or loses the keys, and what is chosen after that counts for nothing. So the desktop tells the page that it has the keys before it hands on the press that gave it them, and leaves it the keys while a list or a menu is open. And a script in every page gives the field the keys before the press that opens the list, or the first press on each field would do nothing.

## Amended: scrolling and the size of a page (2026-12-25)

The owner opened a site that is wider than the tab, and nothing told of its right half. The wheel went there with Shift held, but nobody knew.

- **The desktop draws the bars, and the engine tells what they need** (`Extent`: how large the page is, what of it is seen, and at which size). Servo 0.9 says none of it, and has only a call that scrolls whatever lies under a point. So the engine asks the page by a script: after a frame, never twice at once, and not at all while the page rests. The other way was a script in every page that tells by itself. It has no event for content that grows to the side, and no way to the program but the log.
- **The bars lie over the page and take no room from it.** A page that had to give up some would lay itself out anew, and one whose height comes from its width would do that without an end. What lies below a bar shines through.
- **A place is asked for with `ScrollTo` and always answered**, so that a thumb can stay under the pointer until the page is there.
- **The size of a page is the engine's, in percent** (`Zoom`): the page lays itself out for it, and its letters stay sharp. Each site keeps its size in its tab, and the desktop tells the engine when the tab comes to another site. Ctrl with plus, minus and 0 is for that size while a page or its bar has the keys, and for Coy's own text everywhere else. "Fit to width" sets the size at which a page is as wide as its tab, and not below 50 %.
- **A list or a frame within a page has no bar.** It scrolls with the wheel.

## Amended: pages of agents (2026-12-28)

An engine may now list more in its claim than `host/browser/surface/attach`: what it can do in a page that belongs to an agent ([ADR 0055](0055-agents-browse-in-tabs-of-their-own.md)). The core sends it those requests and no others, and only about pages that it opened for an agent. To an engine that lists the attach alone nothing has changed, and none of them is a browser to the rest of the core: between the brain and the engines stands the daemon's `AgentPages`, which knows whose a page is.
