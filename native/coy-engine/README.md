# The engine host

`coy-engine` paints the web pages of Coy's desktop in a process of its own, which the core starts ([ADR 0002](../../docs/adr/0002-browser-engine-in-a-daemon-owned-process.md), [ADR 0009](../../docs/adr/0009-engine-host-is-a-host-role-client.md)). Servo has no sandbox, so the process has a fence of its own ([ADR 0029](../../docs/adr/0029-the-engine-can-do-no-more-than-show-pages.md)). The core can run it twice, for pages of this computer and for the web ([ADR 0030](../../docs/adr/0030-the-web-gets-an-engine-of-its-own.md)). The desktop asks for the web unless the person has their websites in their own browser (Settings, General).

- `crates/coy-engine-host` is all of it that is not Servo: the core's requests, the links to desktops, the pages and their frames, which addresses a page may go to, and the self test. It builds and is tested anywhere: `cargo test` in this folder.
- `crates/coy-engine-fence` takes from the process every right that showing pages does not need, and tries whether they are gone. It knows neither Servo nor the core.
- `crates/coy-engine-reach` knows which addresses are of the web. It has no dependency, and the desktop builds it too, through `coy-page-link`.
- `crates/coy-engine` is the program, with Servo behind the host's `Engine` and `Page`. `-p coy-engine` builds it.
- `vendor/servo-net` is Servo's own crate for the network with a few changes of Coy's ([vendor/README.md](vendor/README.md)): `cargo test -p servo-net` builds it without the rest of Servo.
- The host's example `stand-in` is a program that speaks like `coy-engine` and draws without Servo: `cargo build --example stand-in`, then `COY_ENGINE_BIN=<path>` for the core. Each of its pages has a field that takes keys, the input method and a paste, and a button for each thing a page can ask of a desktop: lists, files, a folder, links and a picture among them. `/redirect` leads to where the engine may not go, `/crash` dies, `/missing/<why>` is a page that could not be loaded, for one of the reasons of `coy-page-link` (`name`, `expired`), and `/wide` (or `/wide/dark`) is a page of 1,280 by 4,000, which no tab shows whole. It is either engine, as the core's start line says.

The desktop's side is `native/desktop/crates/coy-page-link` (messages) and `coy-frame-channel` (frames and input).

## How the core starts it

`coy-engine --serve` reads one JSON line from standard input: `endpoint` (`ws://127.0.0.1:<port>/rpc`), a one-use `token`, `hostId`,
`profile`, the core's `version` and `shows`. The last is `here` by default. The web profiles (`web`, `gecko`, `agent`, `agentGecko`) share
one address rule. The core may also name the Gecko program's folder. Each engine ends with its connection and reports its count with
`host/browser/pages`. The core checks the initialization and claim against its own list in `mixdog-app-server/src/server/engine.rs`.

`surface/attach` opens a person's page or gives a desktop a fresh link to an existing page. An ordinary page goes ten seconds after its desktop
leaves. Only an attach with `agent: true` opens a page for the other requests in `coy-engine-host/src/agent/mod.rs` (ADR 0055). It starts at
1280 by 800 without a listener. Its empty `address` and `token` are unusable: the core discards them. A later desktop asks by `pageId` and
gets a real link. When it leaves, the page keeps its last size and lives until `pages/close` or the end of the engine.

An engine of the web also takes two requests that name no page and are answered without one: `signIns/put` gives it cookies of a site, and
`signIns/forget` takes a site's cookies and storage away
([ADR 0057](../../docs/adr/0057-sign-ins-come-over-from-firefox-by-site.md)). Servo writes them to the disk at its end, and only if it ends
well, so the core goes by the exit code. The engine for this computer does not claim them.

The host checks expectations before acting. Each script answer, delayed input and wait gets a turn of the main loop. A picture uses the
painted viewport, not another reader of the desktop channel. The `agent` self-test guest checks the snapshot, fill, trusted click, choice,
page text and a pixel changed by the choice.

Before all of that it goes behind its fence, and says in one line of the core's log whether that worked. The engine of this computer goes on without one. The engine of the web does not: it says why and ends.

## What each of the two shows

| An address of                                                                                   | `here`            | `web`             |
| ----------------------------------------------------------------------------------------------- | ----------------- | ----------------- |
| this computer (`localhost`, names below `.localhost`, `127.0.0.0/8`, `[::1]`)                   | loads it          | tells the desktop |
| the web: `http` and `https` at a public name or a public address                                | tells the desktop | loads it          |
| neither: a device in the house, a name like `nas.local`, an address with a name before the host | tells the desktop | tells the desktop |
| no page at all: a file, a script, another program's scheme                                      | nothing           | nothing           |

`side` in `coy-page-link` says whose an address is, for the desktop as well.
An attach names the `engine` (the profile kind, `here` without it), and an engine refuses one that is meant for the other.

The table is about the page itself. What a page loads, such as pictures, frames and what its scripts ask for, the engine of this computer loads from everywhere. The engine of the web loads nothing from this computer or from the house: Servo asks `coy-engine-reach` for each address before it connects, for those that a name led to as well. Before it claims, the engine tries to reach servers of its own on this computer, and ends if one lets it in.

What a page of the web asks for and does not get, by Servo 0.9 as Coy builds it:

| It asks for                                                           | It gets                                                                                                                         |
| --------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------- |
| place, camera, microphone, notifications, Bluetooth, the clipboard    | nothing to ask with: Servo keeps these switched off. Where it does ask the program, no answer means no                          |
| game controllers, WebXR, WebGL, WebGPU                                | nothing: they are not built in                                                                                                  |
| a name and a password (HTTP's own)                                    | the server's page that refuses. Nobody is asked                                                                                 |
| a download                                                            | a line that says "Unknown content type", or the file as text or a picture. Nothing is kept, and Servo does not tell the program |
| to stand for a scheme such as `mailto:`                               | nothing: switched off, and no answer means no                                                                                   |
| the full screen                                                       | its own view, no more: the desktop is not told                                                                                  |
| to move or resize the window                                          | nothing                                                                                                                         |
| to go on in spite of a wrong certificate (the button on Servo's page) | the same page again. For this computer the button works                                                                         |

On Windows the engine of the web judges certificates by the authorities that Mozilla trusts, which Servo has with it, and not by the system's: the system fetches what a certificate names, from any address. One that a company or a virus scanner has put into the system counts for nothing there.

## The folders of an engine

They lie in Coy's data folder, those of the engine of this computer below `engine` and those of the web's below `engine/web`. The engine and the desktop each find them by themselves (`Folders` in `coy-page-link`). The desktop opens no path that the engine tells it. Neither engine can get into a folder of the other, and each tries it at every start.

| Folder    | The engine                                           | The desktop                                                                     |
| --------- | ---------------------------------------------------- | ------------------------------------------------------------------------------- |
| `profile` | does there what it likes; its caches are in it       | does not look into it                                                           |
| `frames`  | makes the frame channels, and makes none shorter[^1] | opens a plain file by the name that the engine gives a page                     |
| `picked`  | reads                                                | puts there what a person has picked for a page, and takes it away with the page |

[^1]: That would end the desktop, which has them in its memory. Linux keeps the engine from it from 6.2 on, and Windows always.

What an engine that was killed leaves in `frames`, the next one deletes. What a desktop leaves in `picked`, the next desktop deletes. The folder `not-for-the-engine` beside them holds a file that the engine tries to read at each start and must not be able to.

## What the fence leaves open

- The network: this computer, the home network and the internet, by TCP and UDP.
- On Linux, whether a file is there, how large it is and when it was changed, for whoever knows its name. No rule of the kernel covers that.
- On Linux, names that end in `.local` are not found, for they are asked of another program over a socket with a name. All others are: the C library asks the name server itself when it cannot reach `systemd-resolved` or `nscd`.

- On Windows, files that every user of the computer may read. On a second disk these are often all of them. On a stick with FAT or exFAT nobody has rights at all, so there is nothing to keep the engine from it.

On Windows the engine reads its program, the libraries beside it and the fonts that the person has installed for themselves alone by the name of the person's session at the computer. The fence puts an entry for that name into their rights and takes out its own of the session before. Nobody else who uses the computer gains anything by it, but the processes that other browsers fence in have that name too and could read those files.

To find out what a new Servo needs, put the fence around a build of it: `crates/coy-engine-fence/examples/around.rs`. To try the fence on a system, run the example `fenced`.

## What is switched on in Servo

Servo has some things that it keeps switched off, because they are not finished. A page that finds nothing often has another way, and one that finds half of a thing has none. So each was looked at by itself in December 2026: in the source, in an engine on Linux whose switches were set while it ran, and in Servo's own results of the web platform tests of 25 December.

On, for both engines (`switch_on` in `adapter.rs`; the self test's step `features` sees that they are there):

| Switch                 | Without it                                                                                                                                                                                                                  | What speaks against it                                                                                                                                                                          |
| ---------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `IntersectionObserver` | GitHub's scripts end with "IntersectionObserver is not defined". No menu of theirs opens, the list of files stays empty, and a sign-in with a passkey does not say that there are none here. Reddit's rows stay half empty. | In a frame of another site nothing is ever seen. 325 of 465 tests pass, and most of the rest are about SVG and about what lies over a thing.                                                    |
| `CompositionEvent`     | The events of the input method are sent, but React looks for the name and tells its pages of no composition. Whoever sends with Enter cannot tell a syllable that is still being composed.                                  | Only the name is new, so nothing.                                                                                                                                                               |
| `FontFace`             | `document.fonts` is there in any case, and `load` and `add` are not. Pages that ask for the first and use the others fail.                                                                                                  | `document.fonts.check` is missing still.                                                                                                                                                        |
| Variable fonts         | Every weight of such a font looks alike, so nothing is bold. Many Korean sites have Pretendard in one.                                                                                                                      | Seen on Linux and only read for Windows, where such a font fails if DirectWrite is older than `IDWriteFontFace5`. The self test says there how wide a light and a bold word are in Bahnschrift. |
| `aspect-ratio`         | A page that asks is told that it works, and a box that has only that has no height.                                                                                                                                         | 489 of 629 tests pass.                                                                                                                                                                          |
| `adoptedStyleSheets`   | `new CSSStyleSheet()` works in any case, and what a page adopts is passed over without a word.                                                                                                                              | Servo tests it with the switch off, so there are no numbers. Ten uses of it did what they should.                                                                                               |

Off:

| Switch                                                      | Why                                                                                                                                                                                                                                                                            |
| ----------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `navigator.clipboard`                                       | Writing works. Reading asks nobody, and is given what the person has just pasted: a page could take what was pasted into a frame of another site in it, such as the number of a card. Servo has no switch for the one without the other.                                       |
| `execCommand`                                               | Without it nothing can be typed into an area that a page has made editable, which is most editors but not `<textarea>`. With it letters arrive, and Korean is spoiled: a page gets `ㅎ하한` for `한`, and editors such as Lexical lose the word before. It cannot copy either. |
| Animations by script (`animate`)                            | An animation is said to be finished at once, and `onfinish` never comes. A page that waits for it stands still.                                                                                                                                                                |
| Container queries                                           | A page is told that they work, but what depends on the size of a container does not follow when that changes. 304 of 976 tests pass.                                                                                                                                           |
| Columns, writing modes, backdrop filters                    | 41 %, 59 % and 52 % of the tests pass. Without them a text is in one column or runs across, and can be read. A backdrop that is blurred costs much where a processor paints.                                                                                                   |
| `-webkit-text-fill-color`                                   | Pages make letters transparent with it, to show a picture through them. 3 of 10 tests pass.                                                                                                                                                                                    |
| `navigator.permissions`                                     | It says "prompt" for a camera that nobody will be asked for, and fails for the clipboard.                                                                                                                                                                                      |
| IndexedDB, `navigator.storage`, `cookieStore`               | IndexedDB stores and reads, and 74 % of its tests pass in a window. Where it is missing pages use something else, and one that waits for a transaction that does not end has nothing. To be tried once a site needs it.                                                        |
| `OffscreenCanvas`, the sanitizer, `visualViewport`, WebGL 2 | Pages have other ways where these are missing. Of the sanitizer a half is a danger, and WebGL is not built in.                                                                                                                                                                 |

## What Servo 0.9 cannot do

- It has no call to stop a load, so `stop` runs `window.stop()` in the page.
- It opens the list of a `<select>` for the mouse alone, and takes it back as soon as the field gets or loses the keys. A press gives a field the keys after it has opened the list, so the adapter puts a small script into every page that gives it the keys before. In a shadow root it opens no list at all.
- A field for files goes on to say "No file chosen" after the person has picked some, although the page has them. The same script sends the field an event that makes it look again.
- It paints no scroll bars, and its interface tells neither how large a page is nor where it is scrolled to. So the host has a script that the adapter runs in the page after a frame (`scroll.rs`), and the desktop draws the bars. A page that rests is asked nothing, and one that moves without an end about five times a second. An answer takes the page about 0.1 ms, measured in the engine with a page of 1,280 by 4,000. A list or a frame within a page scrolls with the wheel and has no bar.
- Colour pickers and tooltips have no message yet. A colour picker is answered as if the person had closed it.

## The build

The first build takes 4 to 5 GiB of disk and 10 to 20 minutes on a hosted runner of four cores. It includes WebRender; SpiderMonkey comes as a prebuilt archive. If that archive is unavailable, the build can fall back to source and needs far more.

## Results of the self test

Measured on 23 December 2026, on GitHub's runners without a graphics card.

|                               | Linux (llvmpipe)     | Windows (ANGLE on Direct3D 11, WARP) |
| ----------------------------- | -------------------- | ------------------------------------ |
| First build                   | 8 to 11 min, 3.7 GiB | 17 min, 5.0 GiB                      |
| Program                       | 148 MB               | 112 MB, and 7 MB of ANGLE            |
| First correct frame           | 1.1 s                | 0.8 s                                |
| Animation at 1280×900         | 123 frames/s         | 66 frames/s                          |
| Animation at 2560×1800        | 60 frames/s          | 68 frames/s                          |
| Processor time in 5 s of rest | 6 ms                 | under 16 ms, the clock's step        |
| Memory at most                | 427 MB               | 222 MB                               |

Every step passed on both: Hangul is drawn, and composed syllables arrive in a field and in a text area; keys, clicks and the wheel work; cookies and `localStorage` outlive a restart. What a page stored just before the engine was killed is lost.

On Windows the system's OpenGL gave no context without a graphics driver. The program therefore draws through ANGLE there, which uses Direct3D 11 and needs no graphics card. ANGLE's `libEGL.dll` and `libGLESv2.dll` have to lie beside the program.

## CI

A release and its rehearsal build the program for Linux and Windows and pack it with the desktop app (`release.yml`); the `servo-spike` workflow builds it alone, by hand. Both use `.github/actions/build-engine`, which stages the program with the libraries that lie beside it, unsets `DISPLAY` and `WAYLAND_DISPLAY`, and runs:

```text
coy-engine --self-test <evidence-folder>
```

The software context still needs a working GL implementation. Install a font with Hangul coverage such as Noto Sans CJK KR or Malgun Gothic. The test records GL strings and the presence of the two display variables, not their values.

The parent serves the embedded fixture on a fresh IPv4 loopback port. It starts the same executable in private `--guest` mode, sends input through `FrameReader`, and copies the newest available BGRA frame. Only the guest main thread owns Servo. A one-slot wake channel coalesces notifications. A `Ping` requests a timing sample and resets the counters; `u64::MAX` requests shutdown. These conventions are local to the test. Guest telemetry uses a pipe, not the pixel buffer.

## Evidence

`first.png` is the first correct frame, or the last available frame if the corner check times out. `result.json` contains a `steps` array, updated after each step. Each entry gives `name`, `needed`, `ok`, elapsed `ms` and `detail`. The program exits 1 for a failed required step or an evidence I/O error. The whole probe has eight minutes. The parent allows ten seconds for each clean shutdown before killing its child.

- Required: startup, the fence (each forbidden thing is tried in the guest, and none works), the reach of a page of the web (below), opaque corners in the right places, distinct Hangul cells and dark Latin text, what the adapter switches on in Servo, click and keyboard input, an empty field whose faint words are not painted as selected and that shows its cursor (`hint.png`), wheel movement in the DOM and pixels, the extent of the page (told, and gone to a place in it, down and across, by the wheel too, and laid out at 200 %), the profile sequence, and a sign-in (`signIn`: one guest takes a cookie without a page and ends, the next shows the page with it, a third forgets the site, and the fourth has neither the cookie nor what the page had stored). The profile check requires setting the fixture data and completing the restarts, not a particular persistence policy. The third guest is killed deliberately. The temporary profile is outside the evidence folder and removed at the end.
- Observations: Hangul composition in both controls, throughput, idle activity, resize and scale, and peak guest resident bytes. A missing measurement is not a zero rate. The animation runs for ten seconds at each size. Mean FPS counts reader arrivals; p5 uses the nearest rank of reciprocal interarrival times. Spin, paint, readback, swizzle into the mapping and reader copy are means per operation in milliseconds. Idle CPU is a process-time delta over the five-second sample, not wall time or a percentage. Memory is the largest reported guest high-water mark, not the sum across processes.

`reach` is the step for the web. A guest that shows the web gets a page that tries to reach a server on this computer in every way that a page has: as a picture, by `fetch`, in a frame and by a web socket, each by address and by name, by a name of the web that leads to this computer, by redirects, and at last with the page itself, by a link, by a redirect, and by that name, for which the guest has to say why there is no page. The server writes down who comes. Then two more guests get the same page while the first one stays: one that is the same but for the rule, with which every way has to arrive, and one of this computer, whose page has to get there itself. `holes` in its entry says what went wrong.

The page of the web has to be served by this computer too, since the test asks nobody on the internet. So that guest, and nothing else in the program, has a rule that lets `127.0.0.2` through, and a table of names for Servo (`HOST_FILE`) in which `self-test.example.com` is that address. The core cannot ask for this rule: the start line has no word for it.
