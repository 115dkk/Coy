---
status: accepted (2026-12-20); the ANGLE question is open until spike 2
---

# The browser engine runs in `coy-engine`, a process the daemon starts

Upstream runs two Chromiums: Electron's own (browser pane, Browser Use, sign-in popup, Visualize) and a system Chrome or Edge launched headless by the core for `web_fetch` escalation and office HTML layout. Coy moves all of that into one separate process, **`coy-engine`**, which `coyd` starts on demand and which serves the existing `host/browser/*` lane. **Servo 0.9** is the primary engine adapter; the user's installed **Firefox driven over WebDriver BiDi** is the fallback adapter for sites Servo fails, downloads and work after a sign-in. The GUI only displays frames, received over shared memory as CPU bitmaps first, and forwards input and IME.

## Why a separate process owned by the daemon

- Toolkit and engine choices stop depending on each other: the pane was already offscreen frames plus forwarded input.
- Browser Use and `web_fetch` rendering keep working when no GUI is running (TUI, headless sessions).
- Servo and the GUI toolkit never share one Cargo resolve graph. Slint's own Servo example pins an old Slint revision because SpiderMonkey pins `icu_capi` 2.1.2 while parley 0.12 needs ICU4X 2.3. `coy-engine` therefore lives in its own workspace.
- Servo has no content sandbox on Windows; the process boundary is the isolation, to be narrowed later with a restricted token or AppContainer.

## Decisions taken with it

- The system Chrome/Edge headless fallback is removed.
- The CDP that leaks through the seam today (16 allowed send methods, 26 allowed events) is replaced by engine-neutral messages before the Servo adapter lands.
- Firefox is the user's installed build with a dedicated profile under Coy's data directory: Mozilla's distribution policy forbids shipping a modified build under the Firefox name.
- Servo releases monthly with breaking versions and an LTS every six months. Coy follows the monthly releases until the IME and persistence fixes it needs have landed, then moves to an LTS.
- **Open:** whether Servo may use ANGLE on Windows. The tested Windows path (servoshell, Slint's example) uses Mozilla's ANGLE copy (`mozangle`), whose upstream lives in the Chromium repository; Firefox also uses ANGLE for WebGL on Windows. Spike 2 measures ANGLE and WGL, and the owner decides with the results.

## Known gaps in Servo 0.9 (December 2026)

No downloads; cookies are written only on a clean shutdown; Cloudflare challenges, YouTube (no MSE) and Google Docs fail or need experimental features; Google may block sign-in in embedded or automated browsers. WPT pass rate rose from 36.0% (2025-01) to 67.7% (2026-12-19), so the share handed to the fallback should shrink.

Research: [docs/research/2026-12-20-browser-engines.md](../research/2026-12-20-browser-engines.md).

## Amended: until `coy-engine` lands (2026-12-21)

The system Chrome/Edge fallback is gone from the core (#20): it no longer searches for Chrome, Chromium or Edge or reads `PUPPETEER_EXECUTABLE_PATH`, and with no engine configured the render browser refuses every request at once with "Coy's browser engine is not available in this build yet" (`BROWSER_ENGINE_UNAVAILABLE` in `mixdog-core-api`). `web_fetch` answers a page its HTTP stage could not read with that stage's own error and code, noting that no browser rendering was tried. Office authoring from HTML (pptx, docx, xlsx and PDF printing) fails with a message saying the other Office actions still work. The render browser keeps its configured-command seam, which the tests drive with a fake DevTools browser; the `coy-engine` adapter replaces it, together with the CDP that leaks through the seam.

## Amended: what Servo makes of the web (2026-12-24)

The owner asked which sites work in the engine as Coy has it, before anything is given to a second engine. A trial build of the page tab (the feature `the-web`, never in a release) opened them, on Linux with software rendering, with Chromium on the same network as the measure.

| Site     | What came of it                                                                                                                                                                        |
| -------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Google   | The current start page and results, not a poorer one. The app list, the sign-in and the settings open. On the results the rail at the left lies over the text.                         |
| Naver    | Start page, search, news and a blog (frames) are right.                                                                                                                                |
| DCInside | List, post with its pictures, and back to the list are right.                                                                                                                          |
| Chosun   | Front page and an article are right. The engine took about 1.5 GB.                                                                                                                     |
| Steam    | Store, search and the age question are right. On the page of a game the pictures and videos at the top fail with "':dir(rtl)' is not a valid selector", which Servo 0.9 does not know. |
| Reddit   | Posts are right, icons are missing.                                                                                                                                                    |
| GitHub   | A sign-in with a made-up name is refused with "Incorrect username or password.", as it should be.                                                                                      |
| YouTube  | The page of a video is there, the video does not play: the engine is built without media. The search results stayed empty.                                                             |
| Namuwiki | Not reached. Cloudflare asked for a person, in Chromium too, since the network is a data centre's. Its check passes with Cloudflare's own test key, but is painted as a black shape.   |

Servo's defaults were enough for most of it. What it keeps off as experimental (container queries, IntersectionObserver, IndexedDB and others) repaired one part of Naver's start page.

What follows from it:

- **Rendering is not what keeps the web out of the page tab.** The process is not confined, and its token opens more of the core than it needs (ADR 0009). Both come first.
- **A second engine is for media and for sites that turn Servo away.** Until then "Open in the browser" does that.
- **Which second engine is open again.** The decision above was the person's own Firefox over WebDriver BiDi. The owner has also approved a modified Gecko that Coy ships, called "Gecko engine" and never "Firefox". The MPL allows it if the changed files are offered as source, and Mozilla's list of trademarks has Firefox and not Gecko; its guidelines ask for a plain statement that Coy is not associated with Mozilla. Against it stand the size of its build, and that Mozilla documents embedding for Android only. To be decided when the first site needs it.

## Amended: what Servo keeps switched off (2026-12-25)

The owner could not get past GitHub's second factor: the button for a passkey was off, and the menu beside it did not open. The page looked whole. Its scripts had all ended, because one of them takes `IntersectionObserver` for granted, which Servo has and keeps switched off. The trial above had not seen it, for GitHub's pages arrive with their words in them.

- **Six things are on now**, that one among them, and the rest of what the trial could switch on stays off. `native/coy-engine/README.md` says why for each.
- **With them GitHub's own code says that there are no passkeys here.** Servo has neither `PublicKeyCredential` nor `navigator.credentials`, so whoever asks hears a clean no. This was seen on a page made of GitHub's parts, and that menus open on a repository's own page. The page for the second factor needs a sign-in and was not seen, nor which other ways it offers.
- **What is known to be missing still:** nothing can be typed into an area that a page has made editable, which is what most editors on the web are, and a button that copies does nothing. Servo has a switch for each. The first spoils Korean, and the second lets a page read what was pasted into a frame of another site.
