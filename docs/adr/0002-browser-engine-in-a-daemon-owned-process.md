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
