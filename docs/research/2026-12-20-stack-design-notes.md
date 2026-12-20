<!-- Research note for docs/adr/0001-0008, written during the 2026-12-20 stack design session. Working notes: facts carry their source or were measured in this repository at 663c36c1; decisions quote the owner. -->

# Coy stack design — working notes (2026-12-20)

User's three purposes (verbatim intent):

1. GUI native, Rust if possible, else combo. Embedded browser: Servo first, Gecko second. Deliberately oppose WebKit/Blink meta.
2. Remote control: stop talking to untrusted developer servers (relay; cost). Import UAC project conventions: user opens router port or auto connection. iPhone/macOS dropped indefinitely.
3. Per-model system prompts: investigate; build if missing. Strong models -> shorter prompts, weak -> longer.
   Plus rename Mixdog -> Coy (binaries, npm, ~/.mixdog, MIXDOG_ env).
   User asked for a Stack report (not Foundation) via /115dkk-skills:improve-codebase-architecture.

## Evidence for purpose 3: Freehand paper (arXiv 2612.02442v1, Microsoft, 2026-12-01)

- Source post: https://m.dcinside.com/board/ai_utilize/227408 (user supplied)
- Paper: https://arxiv.org/html/2612.02442v1 ; code: https://github.com/microsoft/FreeHand
- Harness presets = decisions fixed before the model sees the task: prescriptive prompts/reminders (strategy),
  tool suites + fixed timeouts (execution), threshold compaction (memory). "crutch for weaker, cage for frontier".
- Freehand: ~200-word descriptive prompt, single bash(command, timeout_s?) tool, transcript as editable file
  (native message format), per-turn meter (context size, tokens, cost, elapsed). Same prompt for all models.
- Static prefix: Codex ~15.1K tokens/23 entry points; Gemini CLI ~9.5K/16 tools; Claude Code ~8.5K/22 tools;
  DeepSeek Harness ~6.5K/34; OpenCode ~5.2K/10; Pi ~1.2K/4 tools.
- Frontier (GPT-6-astra, Claude Opus 5.5, Gemini 4 Carbon; 11 settings): +5.1 pp vs first-party, -49% cost
  ($3.73 vs $7.34), fastest. TB4: Astra 57.1 vs 54.6 (Codex); Opus 61.9 vs 54.9 (Claude Code); Carbon 57.1 vs 49.5.
- Lower-tier reverses: GPT-6 Sol Codex 34.9 vs Freehand 29.2 (-5.7); Claude Sonnet 5.5 Claude Code 41.6 vs 34.9 (-6.7);
  DeepSeek V4.1 Flash DeepSeek Harness 28.9 vs 23.8 (-5.1). Same DeepSeek Harness trails on frontier by ~5.8 pp.
- Ablations (Astra): removing self-managed context -> same accuracy, +19%/+7% cost. Restoring Codex prompt+tools ->
  -3.8 pp ALE, -2.5 pp TB4, +68%/+53% cost. mini-swe-agent (bash-only but fixed 30 s timeout + 6-step checklist)
  -3.5 pp at +35% cost. Fixed 30 s timeout: one TB4 run = 334 polling calls, >10x cost.
- Implication for Coy: per-model _harness profile_ (prompt + tool surface + timeout policy + memory policy +
  reminders), not just prompt text. Host keeps permissions/sandbox/budgets.

## UAC conventions (115dkk/Windows_UAC_Remote_Controller, GPL-2.0-or-later!)

- Platforms: Windows 11 x64 service + Android 12+ arm64 app. No iOS/macOS. UI: Tauri+WebView2 (not for Coy).
- Embedded opaque relay listener in the PC service: one dual-stack TCP 7443, fixed internal port; PC leg joins over
  loopback (no hairpin). Exact-program firewall rule, private profile only. Port-holder named on bind failure.
- External access modes, persisted as one canonical line (`v1 auto` | `v1 forward <port>` | `v1 fixed <ip:port>`):
  auto = PCP lease then UPnP IGD (WANIPConnection:2/1, WANPPPConnection:1), add 600 s mapping, renew, never overwrite
  others, collision -> other port 20000..=60999, cleanup only own entry; NAT-PMP unused.
  forward = user port-forward; public IPv4 via STUN (Google then Cloudflare), refresh 5 min, keep 15 min.
  fixed = typed global address. Random port button is presentation only. No DMZ advice.
- Routes reach phone only as signed, nonce-bound advertisements over pinned TLS (ALPN wuac-control/2); phone's
  routing book per association; phone dials candidates in parallel, keeps first pinned-TLS success (~1 s failover).
- LAN rediscovery by DNS-SD `_uacremote._tcp`, instance label = hash(PC identity); hints only, never routes.
- Pairing: QR on protected desktop + 6-digit SAS with commit-reveal (ADR 0053); Android Keystore attestation
  (TEE/StrongBox) checked against Google roots + revocation list; PC identity in TPM; mutually pinned TLS (rustls, p256).
- CGNAT/corporate: user self-hosts standalone opaque relay binary (relay can't decrypt; address carried in QR).
  Embedded relay accepts PC role only from loopback; eviction cooldown; abuse counters (ADR 0054).
- "The user's direction excludes account-backed cloud relays and their quota cost." (ADR 0038)
- Phone keeps one steady connection per association from a foreground service (no FCM/APNs push).
- Reusable crates (self-contained Rust): direct-network 4,952 lines (tokio, socket2, quick-xml), relay-service 5,617,
  secure-channel 2,483 (rustls ring, p256), framed-transport 4,319, windows-dns-sd 803, windows-port-owner 413.
- LICENCE: GPL-2.0-or-later; Coy is Apache-2.0 -> copying needs 115dkk to relicense those crates (dual-license) or reimplement.

## FreeHand repo (https://github.com/microsoft/FreeHand, MIT, Python `freehand-ai` on PyPI, 13.7k stars, Dec 2026)

- README: "Use it with a frontier model ... with weaker models, traditional harnesses still do better."
- Auto-compaction exists as an option, off by default; last-resort fallback summarizes only when context would not fit.
- Model sees ~0.35K tokens + one tool before the task; per-turn meter: context size, tokens (cached share), cost, elapsed.
- No sandbox/approval (Coy must keep its permission/sandbox layer: paper says host keeps permissions, sandboxing, budgets).
- Exposes ACP v1 (`freehand acp`). Desktop app (beta) is a Node/Electron-style app; Windows native "coming soon".

## Rename facts (measured 2026-12-20 in /home/user/coy)

- Data dir resolved in >=4 places: Node src/runtime/shared/plugin-paths.mjs + bin/runtime.mjs + user-data-guard.mjs,
  desktop apps/desktop/src/main/data-directory.ts, Rust mixdog-store/src/paths.rs (Node-exact port). 20 Rust files read MIXDOG_HOME.
- Keys: MIXDOG_HOME, MIXDOG_DATA_DIR, MIXDOG_CONFIG_DIR (legacy), MIXDOG_ROOT. Default ~/.mixdog/data.
- Project-local dirs inside user repos: .mixdog/{tidy.json, project.id, hooks.json, lsp.json, skills, secrets, data}.
- mixdog-migrate crate (14,109 lines): journaled durable migration framework -> host the ~/.mixdog -> ~/.coy step.
- Rust core is a Node-exact port with a "way back to Node" preserve contract (registry.rs) -> Node->Rust migration in flight.

## Draft domain language (CONTEXT.md candidates)

- Core (coyd): headless process owning sessions, agents, tools, memory. Every UI is a Client of the app protocol.
- Client: desktop GUI, TUI, CLI, phone. Avoid: frontend, shell.
- Harness profile: the model-facing decisions fixed before a task: prompt, tool surface, timeout policy, memory policy,
  reminders. Chosen per model. Tiers (draft): lean / guided / scaffolded. Avoid: prompt preset, persona.
- Meter: per-turn status the model sees (context size, tokens + cached share, cost, elapsed).
- Pairing ceremony, Association, Route advertisement, Routing book, Reach mode (auto|forward|fixed),
  Mapping obligation, Embedded relay, Standalone relay (user-hosted).
- Browser host: owns the embedded engine; Engine adapter: Servo (in-process) | Firefox via WebDriver BiDi (out-of-process).
- Brand seam: one source of truth for product name, binary names, data dir, env prefix, URLs.

## DECISION (user, 2026-12-20): UAC crates may be relicensed to Apache-2.0 for Coy only

- User quote: "UAC 크레이트는 Apache-2.0으로 재허가해도 됩니다. 어차피 115dkk는 저니까요! 단, 이 프로젝트에 한한 재허가입니다."
- Verified: full UAC history (710 commits); all 42 commits touching direct-network, relay-service, secure-channel,
  framed-transport, windows-dns-sd, windows-port-owner, service-protocol are by the single 115dkk identity.
  All 70 files carry only `SPDX-License-Identifier: GPL-2.0-or-later`; no third-party copyright/adapted-from lines.
- Caveat told to user: copies inside Coy are Apache-2.0 for every Coy recipient (cannot restrict further use);
  the UAC repo itself stays GPL-2.0-or-later.
- To record: ADR in Coy + NOTICE provenance line + per-file SPDX switched to Apache-2.0 with provenance comment.

## Remote survey results (agent, 2026-12-20)

- Relay = ONE developer VPS 192.255.139.161 (`192-255-139-161.sslip.io`, LA, ~1 vCPU/961 MB), Rust `mixdog-relay`
  (24,309 src + 16,729 test lines) replaced Node apps/relay (22,131 lines; still used in dev/tests). coturn on same box.
- Relay does: desktop leg (/desktop, TOFU secret) + phone legs (/ws), pairing (/pair-code 6-digit, /claim, /client/register,
  presence), TURN REST creds, Web Push (relay VAPID key), APNs/FCM (relay holds Apple .p8 + FCM service account),
  HOSTS THE PHONE UI (desktop React renderer at /d/<deviceId>/, per-version registry), /media lane (E2EE), webhook
  tunnel /hook (PLAINTEXT to relay), /feedback via SMTP.
- Security gaps: no out-of-band key fingerprint at pairing (relay could swap claim key); relay serves the JS holding keys;
  per-device keys off (DEVICE_KEYS=false) -> "which device is speaking is the relay's word".
- Mobile = Capacitor 7 shell (iOS+Android, io.mixdog.app): only pairing screen bundled; then WebView loads
  https://<relay>/d/<deviceId>/ (Blink on Android, WebKit on iOS). TS 13,994 (shell 2,134; phone client 3,772),
  Android Java 4,140, iOS Swift 1,332. ML Kit QR, saved PCs (16), APNs/FCM push w/ Allow/Deny actions, APK updater.
- E2EE: P-256 ECDH + HKDF-SHA-256 (pairing secret salt) -> AES-256-GCM, per direction/domain keys. Carrier-agnostic. KEEP.
- Transport stream core (RFC 9002 adaptation + resume): carrier-agnostic. KEEP.
- WebRTC in daemon (mixdog-remote 29,170 src lines): data channels, live view, VP8 via libvpx, TURN over TLS; signaling
  only via relay today; fallback direct -> TURN -> relay. Windows-only whole-screen control + secure desktop
  (native/mixdog-secure-desktop 12,898 lines).
- mixdogd listens ONLY on loopback ws://127.0.0.1:<port>/rpc (bearer token, Origin refused).
- No direct mode exists: no mDNS discovery, no UPnP/PCP, no IP:port. MIXDOG_RELAY_URL (default the VPS; 0/off disables).
- PC-signed legacy Web Push (mixdog-remote/src/push/legacy.rs) needs no relay.
- Delete list: apps/relay, mixdog-relay, coturn/deploy scripts/workflows (deploy.yml, recover-relay.yml), relay pairing/auth,
  relay-hosted phone UI, APNs/FCM with developer credentials, webhook tunnel, feedback mail, iOS app + TestFlight CI.
- UAC's own Android app = Tauri 2 mobile (WebView UI!) + 24.6k lines Kotlin (background service, notifications) + UniFFI
  to Rust. -> Coy takes UAC's network crates + UniFFI convention, NOT its WebView UI.

## Architecture/CI survey results (agent, 2026-12-20)

- Rust core = agent runtime since v1.5.0 (2026-11-28 "rebuilt the engine in Rust"). 97 members, 2.17M .rs lines (+175K vendored).
  Layers (inferred; SPEC/WORK-PACKAGES live in untracked /dev-local/): L0 rt/js/fsio/statefile/protocol...; L1 app-wire ->
  app-protocol (JSON-RPC over WebSocket, "protocol 2") + core-api traits; L2 store/ledger/migrate; L3 engines (ai, tools,
  agent run loop, mcp, services, workspace, scm, remote, browser-rules->policy->engine, office stack, ssh, connections, acp);
  L4 core-base -> core-{config,files,ports,rooms,goal,review,prompt,run,agents,domains} -> core-session -> core;
  L5 app-server (sees core only via core-api), app-server-transport (loopback WS), app-server-client, daemon -> cli = mixdogd;
  L6 TUI client: termtext/tui-style -> term/view-model/markdown-ansi -> tui-widgets -> session-view -> tui -> repl -> entry = `mixdog`.
- Node still REQUIRED at runtime: skill scripts, pptxgenjs office authoring, doctor probe, plugin root src/ (rules,
  output-styles, agents, defaults, workflows, orchestration), ONNX Runtime lib from npm onnxruntime-node. Desktop uses
  Electron runAsNode fuse as Node. SSH server bundles carry pinned Node.
- UI SIZE: apps/desktop/src/renderer ~420K non-test lines (TS 183K, TSX 162K, CSS 64K, ~1,650 files);
  Electron main ~144K (in-app browser WebContentsView over CDP = 47K). Desktop tests 545K lines.
- Biggest Rust: mixdog-ai 167K, mixdog-tools 135K, core-session 123K, services 114K, pdf 68K, core 64K.
- Distribution: everything on GitHub Releases of tribgames/mixdog (runtime archives, desktop installers, server bundles,
  runtime-v PG+pgvector, effort-judge model 153 MB, voice runtime, graph, mobile APK). npm `mixdog` = launcher only.
  Self-update polls registry.npmjs.org/mixdog/latest. `tribgames/mixdog` hardcoded in 39 non-test files.
- CI: 27 workflows, self-hosted runners of upstream (mixdog-a1, m4-gate/build/build2, pc2, pc-linux/2) -> Coy must use
  hosted runners or its own. Secrets compiled in: MIXDOG_GOOGLE_OAUTH_CLIENT_ID/_SECRET (upstream's Google OAuth client),
  Azure signing (tribgamessigning), Apple, Android keystore, Firebase.
- Env: ~587 MIXDOG_ names in production files, no central registry; 260 Rust env reads, 205 JS reads; >=5 env_flag helpers.
- Data locations: <D>=MIXDOG_DATA_DIR else (MIXDOG_HOME|~/.mixdog)/data; ~/.mixdog/backups; locks ~/.mixdog/locks or
  %LOCALAPPDATA%\mixdog\locks; discovery $TMPDIR/mixdog-<uid> (%TEMP%\mixdog) daemon.json; Electron profile
  <appData>/mixdog-desktop; dev ~/.mixdog-dev/<name>; project .mixdog/{hooks.json,lsp.json,project.id}; keychain service "mixdog".
  ~170 non-test files mention .mixdog. No code moves any of these; mixdog-migrate converts 1.4.5 data in place.
- Platform natives: secure-desktop (Windows), browser-import (Windows, GPL-3.0 Bitwarden-derived sidecar), mixdog-window
  (Windows N-API), main-native (N-API for Electron), gnome-extension (Linux), computer (all OS; macOS 2.6K lines).
- macOS/iOS footprint small: ios/ 24 files 2,197 lines; macOS computer-use 2,611 lines; CI macOS jobs.

## Prompt survey results (agent, 2026-12-20) -> purpose 3 answer: hooks exist, per-model prompts effectively impossible today

- All composition in Rust: one function compose_session_prompt (CR/mixdog-core/src/run_host/prompt_session.rs:484), takes
  provider+model; plan resolved in Plan::of (:150); every create/rebuild/fold via ComposedPrompt::rebuild (prompt_rebuild.rs:240).
- 4 system blocks: BP1 promptBase (src/rules/shared/*.md ~9.9 KB + route rules), BP2 promptStable (profile prefs, output
  style, skill list, deferred-tool manifest/tool-bridge, mcp-instructions), BP3 bp3CoreContext (workflow, role rules,
  orchestration, agent-mode, catalogs, identity, persona, instruction files, core memory), BP4 promptEnv (session, shell
  facts, language). Tools array separate; tail reminder appended per request.
- Per-model today: (a) edit dialect GPT->apply_patch else edit (tool_surface.rs:301-346, marker blocks in 40-editing.md);
  (b) rules/routes/*.md with providers:/models: frontmatter (rules.rs:239-267) WIRED BUT ZERO FILES SHIP, add-only,
  install-tree only; (c) tail_rules.rs compiled-in, one rule (opus-5-5 language); (d) provider tool exposure modes
  (native deferred / manifest / bridge); Grok flattened schemas.
- Dead knobs: ProfileSkip + skipAgentRules (never set), role_catalog ignores _provider, refresh_rule_variants has no caller.
- Bug (inferred): model switch mid-conversation does not re-render BP1 until a fold -> GPT<->Claude switch keeps old edit rule.
- No per-session or per-model user override. modelOverrides (custom providers only) cannot carry prompt keys.
- Sizes: eager tool schemas for Lead ~22 KB (compiled include_str!), BP1 ~9.9 KB, LEAD.md 3.7 KB; headless first request
  median 5.0K tokens (GPT-6.1 Sol, TB) vs Codex 14.3K. No lite/verbose mode, nothing keyed to model strength.
- Bypass prompts (not via composer): explorer, compaction summariser, titles, hosted web search, maintenance one-shots.
  Wire prefixes: anthropic-oauth "You are Claude Code..." first; OpenAI Codex route "You are a helpful assistant.";
  Antigravity ACP appends to its own base prompt.
- Sub-agents: own model per preset; prompt follows child model.
- Minimal change set: Plan::of profile resolution; rules.rs marker syntax both directions + data-dir routes + wire
  refresh_rule_variants on model switch; settings/notice include profile; config promptProfile in presets/exec/modelOverrides;
  catalog tier hint; data-driven tail_rules.

## Desktop/browser survey results (agent, 2026-12-20)

- apps/desktop/src: main 144,200 non-test (137,378 production), preload 940 (9 contextBridge bridges), renderer 418,637
  non-test (~412K production; 382K test lines in jsdom), shared 37,220. Desktop UI proper ~381K after removing 31.2K
  phone/remote client lines. Embeds Monaco, xterm.js, Tiptap, git-diff-view, react-data-grid, ECharts, Mermaid, KaTeX.
- Renderer features (rough lines): transcript 42.4K; shell/layout/panes 37.0K; settings 36.5K; sessions/sidebar 30.0K;
  infra 30.1K; SCM/diff/PR 29.9K; phone shim 28.3K; editor(Monaco)+explorer+doc preview 26.9K; studio (media gen) 22.8K;
  composer (+voice) 22.4K; agents/rooms 13.8K; markdown 13.1K; usage 12.8K; visualize 11.9K; browser pane 11.2K;
  skins/pet 8.6K; model routing 8.4K; routines 6.0K; terminal 5.2K; protocol bridge 4.6K; onboarding 3.8K; connectors 3.6K;
  remote screen 2.9K. Office has no UI beyond page previews (core exthost document/* via LibreOffice/MS Office).
- THE DESKTOP IS THE PROTOCOL'S HOST: 62 server requests, 56 are host/*: host/browser 33, host/computer 13, host/window 3,
  screen/visualize/systemProxy/notification/update/capture/files 1 each. Renderer API: 253 direct keys to core + 131 host
  keys over Electron IPC. Main holds its own core connection as the host role (main/protocol, main/host 8.3K).
- Protocol 2: JSON-RPC-shaped over loopback WS ws://127.0.0.1:<port>/rpc, Bearer discovery token; generated TS types
  (packages/protocol 23,711 lines, 594 client methods, 30 client + 117 server notifications). Rust client
  mixdog-app-server-client 4,835 (WS + in-process transports); TS client 18.6K. Shared 10 conformance scenarios.
- TWO CHROMIUMS: (1) Electron's own for browser pane/Browser Use/login popup/visualize: hidden offscreen BrowserWindow on
  persist:mixdog-browser 1280x900, frames painted to canvas (GPU shared textures on Windows), input via CDP Input.* ;
  (2) system Chrome/Edge headless launched by the core for web_fetch escalation + office HTML layout
  (mixdog-exthost/src/browser.rs 737 lines; mixdog-tools/src/web/render.rs, cdp.rs) with throwaway profiles, Fetch
  interception answered by core HTTP client.
- Browser Use: brain = Rust mixdog-browser-engine 33.7K (ledgers, queue, refs/snapshots, settling, approvals) driving pages
  via typed host/browser/* lane (41 wire names: 33 requests, 2 core->host and 6 host->core notifications; corrected 2026-12-20) served by Electron main/host/browser-engine. CDP crosses the seam via two
  allowlists: CDP_SEND_ALLOWED (16) and BROWSER_ENGINE_EVENT_METHODS (26). Electron main uses ~110 CDP methods in 14
  domains (Accessibility.getFullAXTree, DOMSnapshot.captureSnapshot, DOM incl setFileInputFiles, Runtime evaluate/
  callFunctionOn/addBinding/isolated worlds, Page screenshot/screencast/printToPDF/init scripts/dialogs/file chooser,
  Input mouse/key/touch/drag/insertText/IME, Network cookies/UA/headers/throttling, Fetch interception, Emulation, Target
  auto-attach, Log/Performance/Tracing, WebAuthn virtual authenticator). Tools: browser (27 actions), browser_devtools (6).
- Browser host in main: browser/ 41.4K + pane 11.2K = ~53K. Computer Use host in main 33.2K (backend mixdog-computer native).
  Visualize 23.7K (HTML/ECharts/Mermaid offscreen + iframes) -> needs a web engine whatever toolkit.
- Rust TUI: custom painter (no ratatui/crossterm), ~95K lines: tui 35.8K, tui-widgets 10.3K, view-model 14.5K,
  session-view 5.7K, markdown-ansi 6.3K, tui-style 3.3K, term 8.9K, termtext 7.2K, highlight 3.0K. Chat-centric (no editor,
  diff, terminal panes, browser). view-model + session-view reusable by a native GUI (rows untyped serde_json::Value;
  some ANSI emission).
- native: mixdog-window (Mica backdrop N-API, Win), main-native (N-API rules), gnome-extension (D-Bus window list on
  Wayland), mixdog-computer 41.1K, secure-desktop 12.9K.

## VERIFIED by me (2026-12-20)

- crates.io API: slint 1.19.1 (2026-11-24) lic "GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0";
  iced 0.14.0 (2025-12-07) MIT; egui/eframe 0.38.1 (2026-12-15) MIT/Apache; gpui 0.3.0 (2026-12-09) Apache-2.0;
  gpui-component 1.0.0 (2026-12-14) Apache-2.0 (now "GPUI Kit": 75+ components, code editor w/ tree-sitter+LSP @200K lines,
  dock layout, virtual lists, data tables, Markdown+HTML rendering, charts, AccessKit, headless UI tests; ships Longbridge Pro;
  macOS/Windows/Linux); xilem/masonry 0.5.0 (2026-12-03); freya 0.5.4; floem 0.2.0 (2024-11, stale); makepad-widgets 1.0.0
  (2025-05); cxx-qt 0.10.0 (2026-08-24) MIT/Apache; gtk4 0.11.5; servo 0.9.0 (2026-12-10) MPL-2.0, monthly releases since
  0.2.0 (2026-06-05), MSRV 1.88, docs.rs fails to build (docs at doc.servo.org); alacritty_terminal 0.26.0 Apache-2.0;
  iced_term 0.8.0; egui_term 0.1.0; uniffi 0.33.0 MPL-2.0; accesskit 0.25.2; parley 0.14.0; cosmic-text 0.19.0.
- Zed crates editor, terminal, terminal_view, ui, multi_buffer, git_ui = GPL-3.0-or-later (raw Cargo.toml) -> not reusable in Apache Coy.
- Servo embedding API (doc.servo.org main docs): Servo/ServoBuilder/ServoDelegate; WebView/WebViewBuilder/WebViewDelegate;
  RenderingContext: Offscreen/Software/Window; WebView methods load/reload/back/forward, notify_input_event (InputEvent incl.
  ImeEvent), notify_scroll_event, evaluate_javascript, take_screenshot, user_content_manager (user scripts), show_embedder_control,
  AccessKit tree (accesskit_tree_id, set_accessibility_active, ...), zoom, resize, hidpi, paint. Opts: storage_directory,
  cache_directory, certificate_path, multiprocess, sandbox. SiteDataManager: site_data, clear_site_data, clear_cookies,
  cookies_for_url(_async), set_cookie_for_url. Servo: execute_webdriver_command, set_preference, network_manager,
  site_data_manager, javascript_evaluator. Delegates: Permission, FilePicker, ContextMenu, PromptDialog, NavigationRequest,
  Notification, Clipboard, Geolocation, Gamepad, WakeLock. WebDriver types built in.

## Advisor guidance (2026-12-20) -> report plan

- Candidates differ on: GUI toolkit, engine placement+engine, phone UI, JS runtime. Shared section: remote, harness profiles, rename.
- State weights + v1 scope assumption in Criteria and again under "what would change the answer". No pause to ask.
- Score Servo/Gecko against the real seam (41 host/browser names, 2 CDP allowlists, 27+6 tool actions).
- Pane = offscreen frames + forwarded input -> toolkit only shows frames and forwards input/IME -> toolkit and engine decouple.
- Each candidate: which process owns the engine (GUI client vs daemon-started host) -> decides replacing 2nd Chromium
  (web_fetch/office layout) + Visualize. Ban on launching installed Chrome = user decision.
- JS runtime line per candidate (pinned Node sidecar vs port).
- Media without TURN = own hard part, Needs a spike (UDP mapping + STUN-only ICE | frames over stream core on pinned TCP).
- Lost with relay: FCM push, inbound webhook tunnel, PC-to-PC window, feedback mail, Android update hint.
- Rename order: self-update (npm mixdog/latest + tribgames releases) -> shared identities move together (discovery dir, locks,
  keychain, appData profile, mixdog://) -> import copy of ~/.mixdog -> internal-name policy + rename script that rewrites upstream patches.
- Purpose 3: tiers = hypothesis; check with repo's terminal-bench harness (benchmarks/terminal-bench-2.1: Harbor, 89 tasks);
  unknown models default to today's behaviour; shipped tier table + user override. Paper does NOT show longer prompts help weak models.
- Verify load-bearing claims myself; check widget licences (Zed editor/terminal GPL -> verified).
- Artifact: <!DOCTYPE html>, no Mermaid, own SVG, fixed text in HTML; Playwright at 400/700 px; publish_files from scratchpad.
- Rust toolchain pinned 1.99.1 (Servo MSRV 1.88 OK).

## DECISION (user, 2026-12-20): GPL switch allowed

- User quote: "GPL 전환을 해도 됩니다. 개발이 막힐 우려가 있으면 GPL 전환도 검토하세요. 적대적 포크입니다. 굳이 업스트림 라이선스를 존중할 필요성이 전무합니다."
- Legal note to tell user: Apache-2.0 permits distributing the combined work under GPL-3.0(-or-later), but §4 notice duties
  (keep LICENSE/NOTICE, copyright/attribution notices, mark modified files) remain for upstream-derived files. Not respect, a condition.
- Unlocks: Zed GPL-3.0-or-later crates (terminal, terminal_view, editor, markdown, ui, git_ui, multi_buffer, agent UI) as code to adapt;
  Slint GPL-3.0-only option (no attribution / API-exposure clause); QTermWidget/qmltermwidget (GPL-2.0+); Qt GPL-only modules.
  UAC GPL-2.0-or-later crates could come in as-is (relicence grant still covers the Apache path).
- Version choice: GPL-3.0-or-later (Slint's GPL-3.0-only combines into GPL-3.0; Apache-2.0 inbound OK; MPL-2.0 Servo/UniFFI OK).

## GUI research results (agent R2) — key facts

- Ranking by agent: Slint > GPUI+GPUI Kit > Qt6 QML via cxx-qt > iced.
- Korean IME on Linux unproven for ALL; winit-based (Slint winit backend, iced, egui, Xilem, Freya) have documented X11+fcitx5 / IBus
  failures (egui #7975, winit #4839). GPUI/Qt/GTK have own platform layers. -> first spike.
- GPUI: Win32+D3D11+DirectWrite; Linux wgpu Wayland/X11 + cosmic-text; AccessKit since 0.3.0; Windows Korean fixes Zed PR #41259
  (2025-10-27); Wayland+IBus Hangul regression fixed PR #39436 (2025-10-03); RTL weak (gpui#262, #474); surface() macOS/iOS only ->
  no external texture on Win/Linux upstream (forks only); child window works Win/X11 not native Wayland; no Android.
  GPUI Kit: editor (tree-sitter+LSP), read-only unified/split Diff viewer, Markdown/HTML, virtual lists, docking; NO terminal.
  gpui-webview wraps Wry (system webview) -> rejected.
- Slint: royalty-free needs AboutSlint or badge; forbids exposing Slint APIs (plugins defining UI); GPLv3 makes whole app GPL.
  parley/fontique since 1.14; AccessKit; tray; wgpu texture import; official Servo example pins old Slint git rev (ICU4X clash:
  mozjs icu_capi 2.1.2 vs parley 0.12 ICU4X 2.3) -> Slint 1.19.1 + servo 0.9.0 build UNVERIFIED. Android official since 1.5;
  Korean Samsung keyboard fix PR #15426 (2026-12-18, master). No terminal/editor/diff (slint-term alpha, slint_code_editor 0.1).
- Qt 6.12 LTS (2026-09-30) + cxx-qt 0.10 (KDAB): UIA/AT-SPI, Windows Korean IME bug QTBUG-107650 resolved, RTL mirroring,
  QSG*Texture::fromNative, WindowContainer; Android first-class. LGPL duties. QTermWidget GPL-2.0+, KTextEditor LGPL (QWidget).
- egui: NO bidi (#1016 open since 2021) -> fails Arabic; servoshell uses egui; EmbeddedView 0.38.
- iced: no release since 0.14.0 (2025-12-07); no upstream a11y (#552); text_input RTL missing; iced_term 0.8.
- grafting / wgpu-graft (MPL-2.0 0.7.0, 2026-12-16): imports GL FBO/Vulkan/DX12 frames into wgpu; Servo demos for egui, iced(DX12),
  Slint, Xilem, GPUI(fork) checked on Windows 2026-11.
- Android: Compose + UniFFI 0.33 (production per README, used in Firefox mobile; matrix-rust-sdk); Rust async -> Kotlin suspend;
  ANativeWindow for video frames.

## Browser engine research results (agent R1)

- Servo 0.9.0: API covers JS eval, screenshots, input (IME partial; ImeEvent::Commit new in 0.9.0), navigation, popups
  (request_create_new), interception (load_web_resource -> intercept, HTTP(S) only), FilePicker, DevTools (Firefox protocol),
  WebDriver classic (servo-webdriver-server 0.9.0; WPT classic 76.0%), no BiDi, AccessKit tree experimental (no ActionRequests),
  NO downloads (NLnet project started 2026-08). Cookies: cookie_jar.json written only on clean shutdown -> crash loses session
  cookie changes; localStorage SQLite per origin survives. Opts::config_dir (main renames storage_directory).
- Multiprocess default false; sandboxed multiprocess only Linux x86_64 + macOS; Windows content unsandboxed -> out-of-process host.
- WPT 67.7% (2026-12-19); Google Docs only with experimental features; Cloudflare challenge fails; third-party 50-site run (0.6.0):
  38 ok / 7 partial / 5 broke; github.com ok; YouTube no MSE; Discord issue open. Google/Microsoft/Discord sign-in untested.
- Windows: servoshell + Slint example use `no-wgl` -> mozangle (Mozilla fork of Google ANGLE; upstream on chromium.googlesource.com).
  Without ANGLE: WGL + CPU readback. Binaries: Win x64 99 MB zip, Linux x64 47 MB; no Windows arm64.
- LTS: branch every 6 months, 9 months support, security only; 0.6.0 = next LTS base (SpiderMonkey ESR 153).
- Embedders: servoshell (egui), Verso archived 2025-10-08, tauri-runtime-servo 0.1.0, iced_servo 0.1.0, Slint example, Servo Qt
  (KDAB), Servo GTK, servo-capi 0.9.0, grafting 0.7.0. Linux Foundation Europe; Igalia ~5 FTE; STF commission 2025-10-09.
- Gecko: no desktop embedding for Windows; Sailfish EmbedLite = Linux/Qt devices. External Firefox via WebDriver BiDi; CDP off in
  129, removed in 141 (2025-07-22). BiDi: create/navigate 101, script.evaluate 106, captureScreenshot 110, performActions 113,
  addIntercept 118, traverseHistory 122, cookies 124, setFiles 125, setDownloadBehavior 149, setClientWindowState 151;
  locateNodes accessibility locators 127; no full AX dump. Visible panel only as separate window. navigator.webdriver true under
  Remote Agent. Mozilla distribution policy: can't ship modified Firefox under the name -> rebrand or drive user's install.
- Google may block sign-in from embedded or automation-controlled browsers. App OAuth: RFC 8252 system browser + loopback.
- Ladybird alpha 2026-11-23, Linux/macOS only, no embedding API.

## REPORT STATE (2026-12-20)

- Artifact: https://claude.ai/artifact/NTTfgUJ2mNgmAwpNmkaoir (slug adc1af16-f8fb-4030-8866-91d59cde770b), version 1797729642-84f7 (v2).
- Source: /tmp/claude-0/s/078406685183/scratchpad/report/{head,part1..part5}.html -> index.html + graph.js; checks: render-check.cjs, graph-shots.cjs.
- Recommendation: A = Rust GPUI 0.3 + GPUI Kit 1.0 desktop, Servo 0.9 in daemon-owned coy-engine (CPU shared-memory frames),
  Firefox via WebDriver BiDi fallback, Kotlin Compose + UniFFI phone, Node sidecar. B = Slint (desktop+phone). C = Qt 6 QML + cxx-qt (fallback).
  Recommendation rests on v1 screen cost only; Korean IME (Linux unproven for all) decided by spike 1; frames by spike 2.
- Verified extra: Zed markdown, agent_ui, agent, markdown_preview = GPL-3.0-or-later; terminal_view depends on ~17 Zed crates.
  Turn Undo/Reapply uses worktree snapshots (turn-worktree-snapshots-v1), not typed edit tools (docs/file-recovery.md).
  Firefox on Windows uses ANGLE for WebGL (webgl.disable-angle; Bugzilla 1437559).
- Open owner decisions asked via AskUserQuestion: stack, GPL timing, ANGLE, OAuth browser. Defaults otherwise: remove system
  Chrome fallback, v1 scope as in report (~230-260K React-equivalent lines; Computer Use UI, bots/rooms, voice deferred), keep Node.
- After pick: ADRs (stack+rejected, UAC relicence grant, GPL permission/timing, engine host process), CONTEXT.md, commit research
  notes under docs/research/, PR on branch claude/gifted-heisenberg-ex5uyb in 115dkk/coy, Monitor CI.
