# What `coy-gecko` and its scripts say to each other

`coy-gecko` (Rust) starts Gecko with the application in `app/`, whose scripts connect back to it (docs/adr/0040). Both sides are Coy's, but the scripts run
in Gecko's first process, which a page may have taken over. So the program believes nothing that it is told: every address, length, number and size is
checked before it is used. A bad field costs the message or its page, not the other pages.

## The connection

The program listens on `127.0.0.1` at a port that the system chooses, for this alone and for the proxy (below). Gecko gets two variables: `COY_GECKO_AT`
(`127.0.0.1:<port>`) and `COY_GECKO_KEY` (64 hex digits, new at every start). A connection whose first line is `COY <key>\n` is the one of the scripts;
there is one, and a second is refused. Any other first line is a request to the proxy.

From then on each side writes messages: one JSON object a line, UTF-8, no line longer than 1 MiB. `page` is the number of a page, which the program gives;
it never comes again within a run.

Broken JSON or UTF-8, a line over the limit or a page number never given ends the connection. A late message for a closed page is harmless. The program
rejects an overlong `open` without issuing a page number. It drops other overlong outgoing messages and writes the rest in order on a separate thread,
with a bounded queue and ten seconds per line.

When the connection ends, Gecko ends itself. The program tells its pages that it failed and exits. Only the core starts another program.

## The program says

On Linux, after `ready` and before opening a page, the program sends `fonts` with `directories`, the list of font folders for Gecko's content processes.
The parent already has read access through Coy's fence; Gecko's own broker needs the folders too. Its comma-separated list cannot represent a comma in a path.

| `type` | with | | :---------------------------------- | :------------------------------------------------------------------------------- | :--------------------------------------------------------------------------------------------------------- |
| `open` | `page`, `url`, `frames`, `width`, `height`, `scale` | Hidden. `frames` is the picture path. Size in device pixels. |
| `close` | `page` |
| `navigate` | `page`, `url` |
| `back`, `forward`, `reload`, `stop` | `page` |
| `resize` | `page`, `width`, `height`, `scale` |
| `zoom` | `page`, `percent` |
| `scrollTo` | `page`, `x`, `y` | Page CSS pixels as in `extent`. An `extent` follows in any case. |
| `visible`, `focus` | `page`, `on` | A hidden page paints nothing and is slowed down as Gecko does it with a tab in the background. |
| `pointer` | `page`, `kind` (`move`, `down`, `up`), `x`, `y`, `button`, `clicks`, `modifiers` | Logical pixels. DOM button number. An agent's have a `number`, to `handled`. |
| `wheel` | `page`, `x`, `y`, `dx`, `dy`, `modifiers` | Pixels; down and right are positive. |
| `key` | `page`, `down`, `key`, `text`, `modifiers` | `key` is the DOM's name. `text` is there when it types something. An agent's have a `number`, to `typed`. |
| `compose` | `page`, `text`, `selection` | What the input method composes now, `selection` as two offsets in UTF-16 units or null. |
| `commit` | `page`, `text` | It has composed this. An empty text drops what was composed. |
| `paste` | `page`, `text` | As a person's paste: the page gets a `paste` event and may take it over. |
| `answer` | `page`, `id`, `accept`, `text` | To `dialog`. |
| `choose` | `page`, `id`, `options` | To `choice`: these are chosen from now on, by their numbers without headings. |
| `picked` | `page`, `id`, `paths` | To `files`. |
| `edit` | `page`, `id`, `edit` (`cut`, `copy`, `selectAll`) | To `menu`. |
| `leave` | `page`, `id` | The person has left the question `id`, and nothing changes. |
| `seen` | `page`, `number` | The frame `number` has been taken. Until then the scripts paint no other. |
| `connect` | `id`, `url` | A connection as a page's load makes it, or a page's web socket, for the proof of ADR 0030. |
| `cookies` | `id`, `cookies`, `last` | Cookies of a site that the person takes over (docs/adr/0057), in several messages of one `id` when there are many. `last` is true in the last. See below. |
| `forget` | `id`, `site` | Cookies and storage of this site and of all below it go. |
| `end` | | Close all pages, write the profile and end. |

## The scripts say

| `type`      | with                                                                    |                                                                                                                              |
| :---------- | :---------------------------------------------------------------------- | :--------------------------------------------------------------------------------------------------------------------------- |
| `ready`     | `gecko`                                                                 | First of all: the version of Gecko.                                                                                          |
| `facts`     | `page`, `url`, `title`, `loading`, `back`, `forward`, `icon`, `missing` | All fields on each change. See below.                                                                                        |
| `frame`     | `page`, `number`, `width`, `height`, `x`, `y`, `w`, `h`                 | The picture has been written, and this part of it is new.                                                                    |
| `cursor`    | `page`, `kind`                                                          | The CSS name.                                                                                                                |
| `caret`     | `page`, `x`, `y`, `width`, `height`                                     | Logical pixels of the view, or no numbers when the page takes no text.                                                       |
| `extent`    | `page` and the fields of `Extent`                                       |                                                                                                                              |
| `opens`     | `page`, `url`                                                           | The page wants a window of its own.                                                                                          |
| `leads`     | `page`, `url`                                                           | The page itself (no frame in it) begins to load this address: a link, a redirect, a script or a form. See "Which addresses". |
| `handled`   | `page`, `number`                                                        | The page has handled this event of the agent's pointer, and all before it.                                                   |
| `typed`     | `page`, `number`                                                        | The page has handled this key of the agent's, and all before it.                                                             |
| `copied`    | `page`, `text`                                                          | Text copied in the focused page during a gesture or by a copy or cut command.                                                |
| `dialog`    | `page`, `id`, `kind` (`alert`, `confirm`, `prompt`), `message`, `value` | The script of the page waits.                                                                                                |
| `choice`    | `page`, `id`, `x`, `y`, `width`, `height`, `multiple`, `rows`           | As `Choice`.                                                                                                                 |
| `files`     | `page`, `id`, `multiple`, `folder`, `kinds`                             | As `Files`.                                                                                                                  |
| `menu`      | `page`, `id`, `x`, `y`, `link`, `picture`, `writes`, `edits`            | As `Menu`.                                                                                                                   |
| `gone`      | `page`, `id`                                                            | Nobody waits for the answer any more.                                                                                        |
| `failed`    | `page`, `why`                                                           | The process, a command or the picture of the page failed. Reload or navigate to try again.                                   |
| `closed`    | `page`                                                                  | The scripts have released the frame file after `close`.                                                                      |
| `connected` | `id`, `ok`                                                              | To `connect`.                                                                                                                |
| `done`      | `id`, `count`                                                           | To `cookies` and `forget`.                                                                                                   |

`id` is a number that the scripts give, new for each question of a run. Beyond 64 open questions on one page the program answers `leave`.

In `facts`, `missing` is `{at, why}` as in `coy-page-link` when a page did not load. `icon` is null or a `data:image/png;base64,…` image no larger than 32
by 32 pixels. The page loads at most 512 KiB with its own principal and image policy. Decoding an SVG needs no second image load in the page.

Each page can have 32 unanswered `opens`. The scripts keep the requesting principal for each address in order, until Gecko loads it, the requesting
page closes or one minute passes. A full page cannot use the share of another page.

A new key or press checks for text already copied by the previous gesture before watching for another copy. Focus and gesture checks still apply.

`scale` counts device pixels per logical pixel. `modifiers` adds 1 for Control, 2 for Alt, 4 for Shift and 8 for Meta.

Window coordinates are logical pixels. Each page has its own screen scale. The chrome window counts device pixels; the browser zoom includes the screen
scale. The headless screen is 3840 by 2400 device pixels. Gecko rounds the result to whole layout units per device pixel. The `percent` of `extent` is
computed from the full zoom at measurement time divided by the screen scale, not from a later zoom command.

A cookie of `cookies` has `host` (with a dot in front if it counts for all below the host), `path`, `name`, `value`, `expires` in milliseconds, `secure`,
`httpOnly` and `sameSite` (`none`, `lax`, `strict`, or null where the site has not said it). The scripts answer the last message with `done`, whose
`count` says how many of all the cookies of this `id` Gecko has now. To `forget` they answer once Gecko has done it. A null in place of the count says
that it did not. Neither side shows what a cookie holds, in no log and no error, and a build that traces the connection leaves these messages out.

## Frames

In a fresh folder for each start, the program makes a file for each page before it says `open`, `max(width) * max(height) * 4` bytes long, and never makes
it shorter. The scripts map it into memory and write BGRA into it, rows of `width * 4` bytes without a gap, the whole view as it is. They write only what
has changed, say `frame`, and touch nothing until `seen` comes. After `open`, `resize` and `visible` the first frame is whole.

If opening, mapping or drawing the picture fails, the page is dead. The next `reload` or `navigate` opens the file again and retries with the latest
size. Frame numbers keep increasing across retries.

Paint notifications (those of other sites' frames too), compositor activity and input wake capture for a visible page. A quarter of a second after
the last of them the whole view is read once more, for a change that came while it was being read. Each damage rectangle describes pixels already written to the file;
intermediate pictures may be coalesced while the view changes or the reader holds a frame. Once the view settles and the reader acknowledges frames,
the file converges to the whole composited view, including video and other sites. Unchanged pixels alone produce no message. Capture stops when hidden.

## The proxy

All that Gecko asks of the network goes to the same port as `CONNECT host:port` or as a request with a whole address (`GET http://…`). The program looks
the name up, asks `coy_engine_reach::lets_through` for each address that it led to, and connects only to one that is let through. Gecko itself looks up no
name and connects to nothing else: `network.proxy.type` 1, no exceptions, `allow_hijacking_localhost` on, no failover without a proxy,
`network.dns.disabled` where that does no harm, no HTTP/3, no WebRTC, no DNS over HTTPS, no prediction, no captive portal, no telemetry, no updates of
anything.

A refusal carries `Coy-Why`, one of `home`, `name`, `refused`, `silent`, `noWay`. The program keeps the reason by host and port so that it knows why a
page is `missing` without asking the scripts.

The status is 403 except for a `CONNECT` to an address that belongs elsewhere, which gets 421. Both kinds of refusal for addresses that belong elsewhere
carry `Coy-Elsewhere: 1`. The scripts see that header for HTTP and the proxy error for 421 for HTTPS. They leave the previous page in place even if the
refusal comes before `stop`.

Both directions share the time of the last byte. A tunnel uses TCP keep-alive and waits an hour, a plain request five minutes. Only a tunnel half closes
its upload. After Gecko ends the upload the tunnel has at most one minute left, even if the server keeps sending. The relay waits for sockets to be
ready in either direction rather than retrying a timed-out transfer. The proxy tries the same allowed addresses again with what remains of the connection
deadline.

If the core goes by a proxy (`HTTPS_PROXY`, `HTTP_PROXY`), the program goes by it as well.

## Which addresses

Where a page itself goes, the scripts say with `leads` and go on. The program judges with `Tell::may_load`. An address that is not of the web gets nowhere
in any case, because the proxy refuses it. So for such a one the program tells the desktop, sends `stop`, and says nothing of a page that is missing. The
scripts keep the page that is there, however Gecko says that the load has ended: it calls the empty answer of the proxy an error now and then. A
scheme that Gecko would hand to another program (`mailto:`, `vscode:`) is handed to nobody: the scripts tell it with `leads` as well, and the desktop asks
the person. `file:`, `chrome:`, `resource:`, `moz-extension:` and `about:` but for `about:blank` are not loaded for a page at all. Nor does `leads`
tell of an `about:` address: it is Gecko's own page for one that failed, and `missing` says what failed.

## Layout (ADR 0067)

`--layout <Gecko folder>` has its own throwaway profile under `--user-data-dir`, or in the system's temporary folder. It uses the same `Gecko` fence,
application, proxy port and `COY` handshake as pages. Only this start sets `COY_GECKO_LAYOUT=1`. It enables printing and uses `CoyLayout` in place of the
page actor. The core holds the program's input pipe open. A helper owns the temporary folder and removes it when its pipe closes, even if the program
is killed. On Linux the helper has a process group of its own, as does the guard of the Gecko processes.

After `ready` the program says `DevTools listening on ws://127.0.0.1:<port>/<key>` on standard error. Both the port and the 64 hex digits are new,
not those of the scripts. Only that path upgrades. A WebSocket owns its contexts, targets, flat sessions and print streams. A target's name also names
its session and main frame. A dropped connection disposes its contexts just as an explicit disposal does.

These are all the calls, with the fields of `mixdog-office-author`. Other methods get error `-32601`.

- `Target.createBrowserContext`, `Target.disposeBrowserContext`, `Target.createTarget` (about:blank), `Target.attachToTarget`, `Target.closeTarget`.
- `Page.enable`, `Page.setLifecycleEventsEnabled`, `Page.getFrameTree`, `Page.navigate`, `Page.captureScreenshot` (PNG), `Page.printToPDF` (stream).
- `Emulation.setDeviceMetricsOverride`, `Emulation.setTouchEmulationEnabled` (off), `Emulation.setEmulatedMedia`,
  `Emulation.setDefaultBackgroundColorOverride` (transparent or reset).
- `Runtime.evaluate` (by value, awaiting promises), `IO.read`, `IO.close`.

`Page.navigate` waits for the top load and reapplies the medium. It reports `DOMContentLoaded` and `load` together, with the frame and a fresh loader.
The `document.open/write/close` expression of `Page.set_content` gets a `load` after writing. These are not timings of intermediate states.

On the scripts' line `create` carries a `target`, `container` (a fresh numeric userContextId) and `key`, `close` a `target`, `dispose` a `container`.
Disposal closes the remaining windows and clears that origin attribute's cookies and storage. Navigation, metrics, media, evaluation, capture and print
use their method names as `type`, with `target` and the needed parameters. Each command has its own `id`; `layout` with the same `id` answers it,
with an `error` on failure. Calls of different connections need not finish in order.

The 1 MiB limit still holds. The program creates empty files with random names in the frame folder, keeps their handles and gives the scripts paths:

- `input` for every expression, including the HTML of `document.write`, is UTF-8. Evaluation's `output` is the UTF-8 JSON result or exception.
- A picture's `output` starts with width and height as two native 32-bit unsigned integers. Straight RGBA follows, row by row, with no gaps.
  The browser is transparent. The device ratio is an override, not window zoom. `drawSnapshot` takes the scale and, for large pictures, horizontal
  strips. Rust checks the size and length and encodes the PNG. The limit is 16384 on either side and 100 million pixels in all.
- A print's `output` receives Gecko's PDF stream directly. The scripts supply a hidden browser for the static clone. No printer or file picker is used.
  `IO.read` takes up to 512 KiB at a time and returns base64. `IO.close`, closing the target or disposing the context releases the file.

Gecko need not truncate any file. Rust removes the others after each call, including on errors. A result never names a file for Rust to open.

The proxy in this mode has no route to the web. The parent adds `X-Coy-Document` with the container key to requests for `http://document.coy/` alone.
Only a GET with that key can name the registered HTML or a picture, font or text stylesheet, at most 64 MiB. No tunnels, upgrades or ranges.
`file:///` becomes `http://document.coy/` before navigation and in resource references in HTML and CSS. The proxy decodes a path only when opening it.
The reverse substitution in evaluation results keeps escapes intact. Thus the core can read the original pictures and refuses relative links as file links.
