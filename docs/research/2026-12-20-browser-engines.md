<!-- Research note for docs/adr/0002, produced by a research agent on 2026-12-20. Claims carry sources and dates; UNVERIFIED marks what no primary source confirmed. Load-bearing claims were re-checked in docs/research/2026-12-20-stack-design-notes.md. -->

# Embeddable non-Blink/WebKit browser engines for a native Rust desktop app (Windows + Linux)

Research note, 2026-12-20. Tags like [S7] map to the source list (URL and date); "accessed" marks an undated page read on 2026-12-20. **UNVERIFIED** means no primary source confirmed it.

## Verdict

- **Servo is embeddable today** (`servo` 0.9.0, 2026-12-10). Its API covers JS evaluation, screenshots, input, navigation, popups, interception and an experimental AccessKit tree, but not downloads. It is pre-1.0 and breaks its API every month, and its compatibility is **not good enough for it to be the only engine** for logins and automation on arbitrary sites [S1][S3][S4][S7]. It suits the panel, and probably localhost previews once a spike confirms them.
- **No maintained desktop Gecko embedding for Windows was found.** The one active Linux embedding found, Sailfish's EmbedLite, targets Qt/aarch64 devices. The practical Gecko route is an external Firefox process driven over WebDriver BiDi; Firefox removed CDP in version 141 [G1][G2][G3][G5].
- **Logins are a policy problem, not only an engine problem.** Google may block sign-in from browsers "embedded in a different application" or "controlled through software automation" [G12]. Firefox reports `navigator.webdriver` whenever Marionette or its Remote Agent is running automation [G11]. The app's own OAuth should use the system browser with a loopback redirect, as RFC 8252 prescribes [G14].
- **Ladybird** has been in alpha since 2026-11-23, ships alpha builds only for Linux and macOS, and documents no embedding API [L1][L2].

## 1. Servo

### 1.1 Package, cadence, licence

- **Crate.** `servo` (there is no `libservo` on crates.io). 0.1.0 shipped on 2026-04-13 and 0.9.0 on 2026-12-10, under MPL-2.0 with `rust-version` 1.88.0; the 0.1.x LTS uses 1.86.0 [S1][S3]. Monthly GitHub tags began with v0.0.1 on 2025-10-20 [S2].
- **Versioning.** "each monthly release will have a breaking version number, while non-breaking version numbers may be used for LTS updates" [S4].
- **LTS.** A new branch "every 6 months", with "expected support duration … 9 months", "security fixes only" and no MSRV raises [S5]. The 0.1.x line reached 0.1.4 (2026-10-02). 0.6.0 (2026-09-25) is the next LTS base and moved SpiderMonkey from ESR 140 to 153 [S1][S6].
- **Stability.** Not 1.0; "we still haven't finished discussing what 1.0 means" [S3]. The book calls the API "still evolving" [S5].
- **Docs.** docs.rs builds fail for 0.5.0–0.9.0 (last good build 0.4.0) [S9]. doc.servo.org carries main-branch rustdoc. Only plain `pub` items are cited below, and each was also found in the v0.9.0 tag's source [S8][S10].

### 1.2 Embedding model and rendering

- **Core types** (in the 0.4.0 docs and on main) [S8][S9]: `ServoBuilder` → `Servo`, and `WebViewBuilder::new(&servo, Rc<dyn RenderingContext>)` → `WebView`. Callbacks arrive through `WebViewDelegate` and `ServoDelegate`. The event loop is driven by `EventLoopWaker` and `Servo::spin_event_loop()`.
- **Rendering.** OpenGL/GLES via surfman, behind the `RenderingContext` trait (`make_current`, `present`, `read_to_image`) [S8]. There are three implementations:
  - `WindowRenderingContext::new(display_handle, window_handle, size)` renders into a native window.
  - `OffscreenRenderingContext` comes from `offscreen_context`, and the host composites it via `render_to_parent_callback()`.
  - `SoftwareRenderingContext::new(size)` renders on the CPU.
- **servoshell as reference.** It runs a winit window → `WindowRenderingContext` → `OffscreenRenderingContext` → egui_glow `PaintCallback` [S35].
- **wgpu hosts need interop.** Slint's example (servo 0.7.0, wgpu 30) shares frames on the GPU, with no CPU readback: D3D11 shared NT handles through ANGLE EGL on Windows, Vulkan `OPAQUE_FD` memory imported into GL on Linux. It falls back to `read_to_image` [S29]. The `grafting` crate (0.7.0, 2026-12-16) packages this [S28].
- **ANGLE on Windows.** The crate defaults to WGL, but the `no-wgl` feature pulls in `mozangle`, "Mozilla's fork of Google ANGLE". Both servoshell (on Windows) and Slint enable that feature [S36][S35][S29]. ANGLE is a graphics layer, not a web engine, but its upstream is hosted at chromium.googlesource.com. A strict no-ANGLE rule would remove the only sourced zero-copy Windows path, leaving WGL plus CPU readback.
- **Process model.** `Opts::multiprocess` defaults to `false` in v0.9.0 [S10], matching NLnet's 2024 "not enabled by default" [S41]. Sandboxed multiprocess exists only on Linux x86_64 and macOS; on Windows and Linux aarch64, content processes run **unsandboxed** [S12][S8].

### 1.3 Capabilities (main-branch rustdoc, all plain `pub`)

- **JavaScript evaluation.** `WebView::evaluate_javascript(script, FnOnce(Result<JSValue, JavaScriptEvaluationError>))`. User scripts and styles go through `UserContentManager::add_script` / `add_stylesheet` [S8].
- **Screenshots.** `WebView::take_screenshot(Option<WebViewRect>, cb)` returns an `RgbaImage` after loads, fonts and images settle [S8].
- **Input.** `WebView::notify_input_event(InputEvent)` covers keyboard, mouse, wheel, touch and IME, and results arrive through `notify_input_event_handled`. 0.9.0 added `ImeEvent::Commit` [S8][S6].
- **Navigation.** `load`, `load_request`, `reload`, `go_back` / `go_forward`, `can_go_back` and `clear_session_history`; the host can veto through `request_navigation` [S8].
- **Multiple webviews / windows.** Since 0.0.3–0.0.4 [S37][S38].
- **Popups.** `window.open` arrives as `WebViewDelegate::request_create_new(parent, CreateNewWebViewRequest)`, and the host builds the view with `request.builder(...)` [S8]. Whether OAuth popups using `window.opener` / `postMessage` work is **UNVERIFIED**.
- **Persistence (0.9.0, `Opts::config_dir`)** [S10]:
  - Cookies load from `cookie_jar.json` at startup. The only write found in `resource_thread.rs` is the clean-shutdown `Exit` handler, so **a crash loses that session's cookie changes**.
  - localStorage is SQLite per origin under `<config_dir>/webstorage/`.
  - Main renames the option to `storage_directory` [S11].
  - Cookie API: `SiteDataManager::cookies_for_url` / `set_cookie_for_url` / `clear_cookies` [S8].
  - The HTTP disk cache is still in progress [S7].
- **Downloads.** No API. The NLnet "File Downloads + Extended Navigation API" project started in 2026-08 [S17][S8].
- **File uploads.** The host receives `EmbedderControl::FilePicker` through `show_embedder_control` and shows the dialog [S8].
- **Request interception.** `WebViewDelegate::load_web_resource` → `WebResourceLoad::intercept(WebResourceResponse)`, HTTP(S) only [S8].
- **DevTools.** Servo speaks the Firefox DevTools protocol (`ServoDelegate::notify_devtools_server_started`). The book says "Inspector and Console are working" [S14], which may be stale: 2026 posts add Debugger features [S42].
- **WebDriver.** The classic server is published as the `servo-webdriver-server` 0.9.0 crate, and embedders forward commands via `Servo::execute_webdriver_command`. The book says servodriver is "not yet enabled by default" [S16][S15]. Its WPT `/webdriver/tests/classic/` score rose from 58.9% to 76.0% over the year to 2026-12-19 [S18]. No BiDi support was found (**UNVERIFIED**).
- **Accessibility.** `WebView::set_accessibility_active` returns an AccessKit `TreeId`, with updates through `notify_accessibility_tree_update`. It sits behind the `accessibility_enabled` preference, and "we don't yet support ActionRequests" [S13][S40].

### 1.4 Web compatibility

- **WPT.** The denominator is fixed at 64,872 tests. Some suites jump from 0% (newly enabled or newly implemented), so not every gain is a fix. Score: 22.8% (2023-04-01) → 36.0% (2025-01-01) → 45.3% (2025-12-01) → 65.0% (2026-12-03, a main commit labelled 0.9.0) → 67.7% (2026-12-19; 93.7% of subtests) [S18].
- **0.9.0.** Google Docs loads only with experimental features enabled. Cloudflare's challenge appears, but "verification doesn't pass yet" [S7].
- **Third-party 50-site first-screen run** (Servo 0.6.0, 2026-10-20, logged out) [S19]:
  - 38 sites worked, 7 were partial, 5 broke.
  - github.com worked; google.com showed its consent page; YouTube showed only a frame; microsoft.com was blank; PayPal panicked.
- **YouTube / Discord.** YouTube lacks Media Source Extensions [S20]; Discord issue #20815 is still open [S21].
- **Google, Microsoft and Discord sign-in.** No test found: **Unknown**.

### 1.5 Platforms, build, size

- **Binaries (v0.9.0).** Windows x86_64 (99 MB zip), Linux x86_64 (47.3 MB) and Linux aarch64 (46.5 MB, shipped since 0.5.0). No Windows arm64 binary [S22][S39].
- **Build.**
  - Building uses `uv` and `mach`. Plain `cargo` also works, but part of `mach`'s environment must be reproduced; media needs `media-gstreamer` [S23].
  - mozjs (ESR 153) can link a prebuilt SpiderMonkey archive; the README implies this is the default and falls back to a source build [S24].
  - Windows needs VS 2022 v143, Windows SDK ≥10.0.19041 and a 64-bit libclang, with 8.3 filenames enabled [S23]. The 0.6 LTS needs clang ≥19 [S5].
- **Size.** Extracted Linux servoshell is about 129 MB (third-party figure) [S20]. The size added to our app and build times are **UNVERIFIED**.

### 1.6 Embedders and integrations

- **servoshell (egui)** is the reference integration; no separate egui crate was found (searched) [S25].
- **Verso** was archived on 2025-10-08 [S26]. tauri-runtime-verso has no releases and depends on Verso, so whether it is usable is **UNVERIFIED** [S27].
- **Experimental integrations** [S28][S30][S29][S25]:
  - `tauri-runtime-servo` 0.1.0 (2026-08-24).
  - The wry `servo-wry-demo` branch.
  - `iced_servo` 0.1.0 (2026-04-18), pinned to servo `=0.1.0`.
  - Slint's example, whose README says "not ready for production use".
  - Servo Qt (KDAB) and Servo GTK.
- **Others.** Blitz reuses Stylo but does not embed Servo [S25]. The official C API is `servo-capi` 0.9.0 [S28].

### 1.7 Health

- **Governance.** A Linux Foundation Europe project with a funding process run by the TSC [S31].
- **Igalia.** "around five engineers working full-time" in 2023–2024 [S33]. A Sovereign Tech Fund commission (2025-10-09) covers accessibility, the WebView API and maintenance [S34].
- **Activity.** 3,183 PRs from 146 contributors in 2025 [S32]; 67 contributors to 0.9.0 and 7,854 USD/month in donations [S7]; a record 588 commits in October 2026 [S40].

## 2. Gecko

### 2.1 GeckoView

The docs cover "How to use GeckoView in your Android app" through Gradle/Maven and document no desktop target [G1]. It is Android-only in practice; no explicit "Android-only" sentence was found.

### 2.2 Desktop embedding routes

- **Sailfish OS.** `gecko-embedlite` is the "Sailfish OS integration of Mozilla Gecko ESR, providing the embedded browser runtime used by QtMozEmbed" [G2][G3].
  - The browser's ESR 115→153 port merged into `next` on 2026-10-01 [G2]; the 153.6.0 update (aarch64 builds) merged on 2026-11-02 [G3].
  - It is a Linux/Qt/RPM stack for Sailfish devices; no Windows build is documented.
- **Others.** No Mozilla plan for desktop embedding found, and no Gecko-embedding crate on crates.io (searched 2026-12-20). That none exists is **UNVERIFIED**.

### 2.3 External Firefox driven over WebDriver BiDi

- **CDP.** Off by default in Firefox 129 (2024-08-06), removed in 141 (2025-07-22) [G4][G5][G6].
- **Commands, with the Firefox version that added each** (MDN compat data and release notes) [G20][G7][G8]:

  | Command                              | Firefox                                                     |
  | ------------------------------------ | ----------------------------------------------------------- |
  | `browsingContext.create`, `navigate` | 101                                                         |
  | `script.evaluate`                    | 106                                                         |
  | `captureScreenshot`                  | 110                                                         |
  | `input.performActions`               | 113                                                         |
  | `network.addIntercept`               | 118                                                         |
  | `traverseHistory`                    | 122                                                         |
  | `storage.getCookies`, `setCookie`    | 124                                                         |
  | `input.setFiles`                     | 125                                                         |
  | `browser.setDownloadBehavior`        | 149                                                         |
  | `browser.setClientWindowState`       | 151 (on Wayland, repositioning works only in headless mode) |
- **Accessibility.** `locateNodes` accepts accessibility locators (role/name) since Firefox 127 [G20]. No command for dumping the full tree was found [G9].
- **Persistence.** Pass `-profile /path`; geckodriver otherwise uses a temporary profile [G10].
- **Visible panel.**
  - A separate top-level window, positioned through `setClientWindowState` [G8].
  - Cross-process reparenting is "technically legal" on Windows but fragile [G17]; impossible on Wayland (inference).
  - `startScreencast` writes to a file and cannot feed a live panel [G19].
- **Automation flag.** `navigator.webdriver` is true under Marionette or Remote Agent automation [G11], which Google may block [G12][G13].
- **Redistribution.** The code is MPL-2.0, but Mozilla's distribution policy [G15][G16] allows only:
  - unaltered copies ("You may not add to, remove, or change any part of the software"; the examples include default settings);
  - free of charge;
  - of the latest stable version.
  - It also states that "you may not distribute a modified form of Firefox and continue to call it Firefox".
  - So either rebrand a bundled build or drive the user's installed Firefox.

## 3. Ladybird

The first alpha shipped on 2026-11-23 for macOS and Linux; "Windows support [is] planned for a later stage" [L1]. The README lists Windows only "with WSL2". It calls the browser "truly independent", built on LibWeb and LibJS, under BSD-2-Clause [L2]. No embedding API is documented [L1][L2]. It is not usable for a native Windows panel.

## 4. Capability matrix

The columns are Servo 0.9.0, an external Firefox driven over WebDriver BiDi, and the Ladybird alpha. A ¹ marks Firefox's own built-in behaviour, which is not separately sourced here. Firefox version numbers come from MDN compat data [G20].

| Capability                                          | Servo 0.9.0                                                               | External Firefox (BiDi)                                     | Ladybird alpha                         |
| --------------------------------------------------- | ------------------------------------------------------------------------- | ----------------------------------------------------------- | -------------------------------------- |
| Rendered inside the native GUI                      | Supported: GL `RenderingContext` [S8][S35]                                | Missing: separate window only [G8][G17]                     | Missing: no API [L1][L2]               |
| JavaScript evaluation                               | Supported: `evaluate_javascript` [S8]                                     | Supported: `script.evaluate`, Firefox 106 [G20]             | Unknown                                |
| Screenshots                                         | Supported: `take_screenshot` [S8]                                         | Supported: `captureScreenshot`, Firefox 110 [G20]           | Unknown                                |
| Synthetic mouse, keyboard, IME                      | Supported; IME partial [S8][S6]                                           | Supported: `performActions`, Firefox 113 [G20]; IME Unknown | Unknown                                |
| Navigation and history                              | Supported [S8]                                                            | Supported: `navigate`, `traverseHistory` [G20]              | Unknown                                |
| Multiple tabs / webviews                            | Supported [S37][S38]                                                      | Supported: `browsingContext.create` [G20]                   | Unknown                                |
| `window.open` popups                                | Supported, built by the host [S8]; OAuth flows Unknown                    | Supported¹                                                  | Unknown                                |
| Cookies and localStorage persisting across restarts | Partial: cookies saved only on clean exit [S10]                           | Supported: `-profile` [G10]                                 | Unknown                                |
| Downloads                                           | Missing [S17]                                                             | Supported: `setDownloadBehavior`, Firefox 149 [G20]         | Unknown                                |
| File uploads                                        | Supported: `FilePicker` [S8]                                              | Supported: `input.setFiles`, Firefox 125 [G20]              | Unknown                                |
| Request interception                                | Supported: `WebResourceLoad::intercept` [S8]                              | Supported: `network.addIntercept`, Firefox 118 [G20]        | Unknown                                |
| DevTools                                            | Partial: Inspector and Console [S14]                                      | Supported¹                                                  | Unknown                                |
| WebDriver                                           | Partial: classic, 76% on WPT; BiDi not found (UNVERIFIED) [S15][S16][S18] | Supported: BiDi [G6]                                        | Unknown                                |
| Accessibility tree                                  | Partial: AccessKit, experimental [S13]                                    | Partial: accessibility locators only [G20]                  | Unknown                                |
| Google sign-in                                      | Unknown; policy blocks embedded browsers [G12]                            | Partial / at risk: automation flag [G11][G12]               | Unknown                                |
| Cloudflare challenge, YouTube                       | Missing / Partial [S7][S19][S20]                                          | Supported¹ (Cloudflare under automation UNVERIFIED)         | Unknown                                |
| Windows x64 / Linux x64 / Linux arm64               | Supported / Supported / Supported [S22]                                   | UNVERIFIED here                                             | Missing / Supported / Unknown [L1][L2] |
| Local dev-server previews (HMR, WebSocket, ESM)     | Unknown: needs a spike                                                    | Supported¹                                                  | Unknown                                |

### Recommendation and fallback design

1. **Servo alone cannot serve all four uses yet**: downloads, hard-site compatibility, cookie durability and login policy are the gaps.
2. **Primary engine: Servo**, behind a `BrowserEngine` trait so backends can be swapped. Use it for:
   - (a) the panel;
   - (d) localhost previews, once a spike with a Vite or Next dev server passes;
   - automation of simple or owned pages (`evaluate_javascript`, `take_screenshot`, `notify_input_event`, the AccessKit tree).

   Caveats:
   - Pinning to the 0.6 LTS (security fixes only) gives up `ImeEvent::Commit` and three months of compatibility work.
   - Persistence was checked only at 0.9.0.
   - Shut Servo down by dropping the last `Servo` handle [S37]; that this flushes cookies is inference.
   - Consider running Servo out of process, since Windows content is unsandboxed. Texture sharing across processes is **UNVERIFIED**.
3. **Fallback engine: external Firefox**, either the user's install or a rebranded build. Give it a dedicated persistent profile in the app's data directory, and drive it over WebDriver BiDi. Use it for:
   - sites Servo fails (Cloudflare, Media Source Extensions, heavy apps);
   - downloads;
   - robust automation.

   Add a per-site "open in Firefox" escape hatch to the panel.
4. **Logins.** Have the user sign in on that profile with Firefox started _without_ the Remote Agent, then relaunch it with automation for later tasks. This is inference: Google may still detect the session later (**UNVERIFIED**).
5. **The app's own OAuth** should use the system browser with a loopback redirect, as RFC 8252 prescribes [G14]. The default browser may be Chromium-based; we neither embed nor ship it, and whether that is acceptable is the coordinator's call. Alternatively, launch Firefox explicitly, without automation.
6. **Two cookie jars.** Servo's directory and the Firefox profile are separate. Bridging them (Firefox `storage.getCookies` into Servo `set_cookie_for_url`) is inference and **UNVERIFIED**, especially for partitioned cookies.

## Sources

Servo

- S1 crates.io API, `servo` (versions, rust_version, licence); `libservo` returns "does not exist" — https://crates.io/api/v1/crates/servo (accessed 2026-12-20; 0.9.0 published 2026-12-10)
- S2 "Servo 0.0.1 Release" — https://servo.org/blog/2025/10/20/servo-0.0.1-release/ (2025-10-20)
- S3 "Servo is now available on crates.io" — https://servo.org/blog/2026/04/13/servo-0.1.0-release/ (2026-04-13)
- S4 "April in Servo" — https://servo.org/blog/2026/05/31/april-in-servo/ (2026-05-31)
- S5 Servo book, LTS release — https://book.servo.org/embedding/lts-release.html (accessed 2026-12-20)
- S6 GitHub releases (v0.9.0 11 Dec 2026; v0.6.0 LTS; v0.1.3) — https://github.com/servo/servo/releases (accessed 2026-12-20)
- S7 "Servo 0.9.0 (or November in Servo)" — https://servo.org/blog/2026/12/11/servo-0.9.0-release/ (2026-12-11)
- S8 Servo rustdoc, main branch (labelled 0.9.0) — https://doc.servo.org/servo/ (accessed 2026-12-20)
- S9 docs.rs servo 0.4.0 and the 0.9.0 build page — https://docs.rs/servo/0.4.0/servo/ , https://docs.rs/crate/servo/0.9.0/builds (accessed 2026-12-20)
- S10 Source at tag v0.9.0: `components/net/resource_thread.rs`, `components/storage/webstorage/mod.rs`, `components/config/opts.rs`, `components/servo/*.rs` — https://github.com/servo/servo/tree/v0.9.0 (tag v0.9.0, released 2026-12-11)
- S11 Source on main: `components/net/resource_thread.rs` — https://github.com/servo/servo/blob/main/components/net/resource_thread.rs (accessed 2026-12-20)
- S12 Source: `components/constellation/sandboxing.rs` (tag v0.9.0, released 2026-12-11; main accessed 2026-12-20) — https://github.com/servo/servo/blob/v0.9.0/components/constellation/sandboxing.rs
- S13 Servo book, accessibility for embedders — https://book.servo.org/design-documentation/accessibility/for-embedders.html (accessed 2026-12-20)
- S14 Servo book, DevTools — https://book.servo.org/contributing/devtools.html (accessed 2026-12-20)
- S15 Servo book, servodriver — https://book.servo.org/design-documentation/servodriver.html (accessed 2026-12-20)
- S16 crates.io `servo-webdriver-server` 0.9.0 — https://crates.io/crates/servo-webdriver-server (2026-12-10)
- S17 NLnet, Servo Navigation & Downloads — https://nlnet.nl/project/Servo-Navigation_Downloads/ (start 2026-08)
- S18 Servo WPT scores (data behind https://servo.org/wpt/) — https://wpt.servo.org/scores.json (last run 2026-12-19)
- S19 BrowseCraft Servo compatibility runs (third-party) — https://github.com/PierrunoYT/BrowseCraft/blob/main/docs/servo-compat.md (runs 2026-10-19/20)
- S20 FOSS Linux, "What Is Servo?" (third-party) — https://www.fosslinux.com/160711/what-is-servo-rust-browser-guide.htm (2026-09-01)
- S21 servo/servo#20815 — https://github.com/servo/servo/issues/20815 (open; last comment 2026-12-08)
- S22 v0.9.0 assets — https://github.com/servo/servo/releases/expanded_assets/v0.9.0 (assets 2026-12-03)
- S23 Servo book, Windows build and embedding overview — https://book.servo.org/building/windows.html , https://book.servo.org/embedding/overview.html (accessed 2026-12-20)
- S24 mozjs README — https://github.com/servo/mozjs (accessed 2026-12-20; mozjs_sys 153.9.0-0 on 2026-12-09)
- S25 Made with Servo — https://servo.org/made-with/ (accessed 2026-12-20)
- S26 Verso (archived 2025-10-08) — https://github.com/versotile-org/verso
- S27 tauri-runtime-verso — https://github.com/versotile-org/tauri-runtime-verso (accessed 2026-12-20)
- S28 crates.io reverse dependencies of `servo` (iced_servo 2026-04-18, tauri-runtime-servo 2026-08-24, servo-capi 2026-12-10, grafting 2026-12-16) — https://crates.io/api/v1/crates/servo/reverse_dependencies (accessed 2026-12-20)
- S29 Slint Servo example (Cargo.toml: servo 0.7.0; directx.rs, vulkan.rs) — https://github.com/slint-ui/slint/tree/master/examples/servo (accessed 2026-12-20)
- S30 wry `servo-wry-demo` — https://github.com/tauri-apps/wry/tree/servo-wry-demo (accessed 2026-12-20)
- S31 Servo sponsorship — https://servo.org/sponsorship/ (accessed 2026-12-20)
- S32 Igalia, "Servo 2025 Stats" — https://blogs.igalia.com/mrego/servo-2025-stats/ (2026-01-14)
- S33 Igalia, "Servo revival 2023-2024" — https://blogs.igalia.com/mrego/servo-revival-2023-2024/ (2024-11-15)
- S34 Igalia, "Igalia, Servo, and the Sovereign Tech Fund" — https://www.igalia.com/2025/10/09/Igalia,-Servo,-and-the-Sovereign-Tech-Fund.html (2025-10-09)
- S35 servoshell `desktop/gui.rs`, `headed_window.rs` and `Cargo.toml` (Windows: servo `no-wgl`) — https://github.com/servo/servo/tree/main/ports/servoshell (accessed 2026-12-20)
- S36 `mozangle` crate and the servo v0.9.0 `Cargo.toml` `no-wgl` feature — https://crates.io/crates/mozangle (0.7.1, 2026-09-18)
- S37 "December in Servo" — https://servo.org/blog/2026/01/23/december-in-servo/ (2026-01-23)
- S38 "November in Servo" — https://servo.org/blog/2025/12/15/november-in-servo/ (2025-12-15)
- S39 "July in Servo" — https://servo.org/blog/2026/08/31/july-in-servo/ (2026-08-31)
- S40 "October in Servo" — https://servo.org/blog/2026/11/25/october-in-servo/ (2026-11-25)
- S41 NLnet, Servo Multiprocess ("not enabled by default"; "Only Linux and macOS have full support") — https://nlnet.nl/project/Servo-Multiprocess/ (start 2024-06)
- S42 "June in Servo" (DevTools Debugger Scopes panel) — https://servo.org/blog/2026/07/31/june-in-servo/ (2026-07-31)

Gecko and Firefox

- G1 GeckoView quick start — https://source.firefox.dev/docs/mobile/android/geckoview/consumer/geckoview-quick-start.html (accessed 2026-12-20)
- G2 sailfish-browser PR #1143 (merged 2026-10-01) — https://github.com/sailfishos/sailfish-browser/pull/1143
- G3 gecko-embedlite README and PR #7 (merged 2026-11-02) — https://github.com/sailfishos/gecko-embedlite , https://github.com/sailfishos/gecko-embedlite/pull/7
- G4 MDN, Firefox 129 release notes (2024-08-06) — https://developer.mozilla.org/en-US/docs/Mozilla/Firefox/Releases/129
- G5 MDN, Firefox 141 release notes (2025-07-22) — https://developer.mozilla.org/en-US/docs/Mozilla/Firefox/Releases/141
- G6 "CDP Retirement in Firefox" — https://fxdx.dev/cdp-retirement-in-firefox/ (2025-06-02)
- G7 MDN, Firefox 124 release notes (2024-03-19) — https://developer.mozilla.org/en-US/docs/Mozilla/Firefox/Releases/124
- G8 MDN, Firefox 151 release notes (2026-05-19) — https://developer.mozilla.org/en-US/docs/Mozilla/Firefox/Releases/151
- G9 MDN WebDriver BiDi reference (modified 2026-03-12) and `locateNodes` page (modified 2026-10-19) — https://developer.mozilla.org/en-US/docs/Web/WebDriver/Reference/BiDi
- G10 MDN `firefoxOptions` (modified 2026-09-12) — https://developer.mozilla.org/en-US/docs/Web/WebDriver/Reference/Capabilities/firefoxOptions
- G11 Firefox source, `Navigator::Webdriver()` — https://github.com/mozilla-firefox/firefox/blob/main/dom/base/Navigator.cpp (accessed 2026-12-20)
- G12 Google Account Help, "Sign in with a supported browser" — https://support.google.com/accounts/answer/7675428 (accessed 2026-12-20)
- G13 Google Developers Blog, guidance on blocking less secure browsers — https://developers.googleblog.com/en/guidance-to-developers-affected-by-our-effort-to-block-less-secure-browsers-and-applications/ (2020-08-28)
- G14 RFC 8252, OAuth 2.0 for Native Apps, §7.3 and §8.12 — https://datatracker.ietf.org/doc/html/rfc8252 (October 2017)
- G15 Mozilla distribution policy — https://www.mozilla.org/en-US/foundation/trademarks/distribution-policy/ (accessed 2026-12-20)
- G16 Mozilla trademark policy — https://www.mozilla.org/en-US/foundation/trademarks/policy/ (accessed 2026-12-20)
- G17 Raymond Chen, cross-process parent/child windows — https://devblogs.microsoft.com/oldnewthing/20130412-00/?p=4683 (2013-04-12)
- G19 MDN `browsingContext.startScreencast` — https://developer.mozilla.org/en-US/docs/Web/WebDriver/Reference/BiDi/Modules/browsingContext/startScreencast (experimental; modified 2026-11-06)
- G20 MDN browser-compat-data, `webdriver/bidi/*.json` (Firefox `version_added`) — https://github.com/mdn/browser-compat-data/tree/main/webdriver/bidi (main, accessed 2026-12-20)

Ladybird

- L1 ladybird.org — https://ladybird.org/ (accessed 2026-12-20)
- L2 LadybirdBrowser/ladybird README (BSD-2-Clause; "Windows (with WSL2)") — https://github.com/LadybirdBrowser/ladybird (accessed 2026-12-20)
