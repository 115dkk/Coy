<!-- Research note for docs/adr/0001, produced by a research agent on 2026-12-20. Claims carry sources and dates; UNVERIFIED marks what no primary source confirmed. Load-bearing claims were re-checked in docs/research/2026-12-20-stack-design-notes.md. -->

# Native GUI toolkits for the Electron → native rewrite (Windows + Linux desktop, plus Android phone)

Researched 2026-12-20. Versions and dates are crates.io `created_at` unless stated [1]. "main/master" means unreleased code. **UNVERIFIED** (or `?` in the table) means no primary source confirmed it. The product repo is Apache-2.0 (`/home/user/mixdog/LICENSE`), which matters for any GPL widget.

## 0. Cross-cutting findings

1. **winit's Linux IME is a shared weak spot.** Slint (winit backend), iced, egui, Xilem, Freya and Blitz all inherit it. egui #7975 (2026-03-13): on X11 + fcitx5 the preedit never reaches the widget, so uncommitted Hangul is lost when focus moves; Wayland + IBus works. A harness on egui 0.37 / winit 0.30.13 passed 17 of 20 Linux IME cases. The failures traced to egui-winit toggling the IME on each click, which makes winit 0.30 recreate the X11 input context, and to winit destroying the Wayland text-input object when the seat loses a capability. winit #4839 (2026-11-16): IBus commit strings lost on X11 [23]. GPUI, Qt and GTK have their own platform layers. **No candidate, including the top three, has positive evidence of Hangul composition on Linux** (X11 + fcitx5/IBus and Wayland); make that the first spike.
2. **AccessKit** gives UIA (Windows) and AT-SPI (Linux) to Slint, egui, GPUI, Xilem, Freya and Blitz, but its adapters "don't yet support rich text or hypertext" [60], which matters for a Markdown transcript.
3. **Servo embedding is GL-based.** `RenderingContext` via surfman, with `WindowRenderingContext` (raw window handle), `OffscreenRenderingContext` and `SoftwareRenderingContext`. servo 0.9.0 (2026-12-10) is on crates.io [1][59]. Any toolkit that can import a GL/Vulkan/D3D texture, or host a child window, can embed it. The MPL-2.0 `grafting` crate (0.7.0, 2026-12-16) imports GL FBO / Vulkan / DX12 frames into wgpu. It ships Servo demos for egui, iced (DX12 only), Slint, Xilem (vendored `masonry_winit`), GPUI (a fork) and others, all checked on Windows on 2026-11-10/11 [20]. Watch for dependency clashes: Slint's own Servo example pins a Slint git revision because mozjs pins `icu_capi` 2.1.2 while parley 0.12 needs ICU4X 2.3 [8].

## 1. Candidates

Maintainers named below come from READMEs, licence headers or commit pages. Funding and team size were not researched for any candidate (UNVERIFIED).

**Slint**: 1.19.1 (2026-11-24) [1].

- _Licence._ GPL-3.0-only OR Royalty-free 2.0 OR commercial (the crate says Software-3.0; master `LICENSE.md` says 4.0) [1][3]. Royalty-free 2.0 grants use "as part of a Desktop, Mobile, or Web Application" (desktop = a general-purpose PC or notebook).
  - Attribution: show the `AboutSlint` widget in an About screen reachable from the top-level menu (else the splash screen), _or_ put the "Made with Slint" badge on a public page, preferably the download page.
  - Limits: no standalone redistribution and no embedded systems. It also "does not permit the distribution of Application that exposes the APIs, in part or in total, of the Software", which matters if plugins get Slint APIs [2].
  - GPLv3 route: your own files may stay Apache/MIT, but "the work as a whole must be licensed under the GPL" [3].
- _Text and IME._ fontique + parley since 1.14.0 (2025-10-21); 1.19.0 fixed elide for RTL and mixed text [4]. Preedit support was added after Korean report #1706 (2022; the PR author tested Japanese and Korean on Windows and macOS) [5]. 1.18 added `input-method-hints` and fixed the IME position [4]. Slint's own Linux IME reports: preedit not cleared on Esc with fcitx5 (#1925) and an empty-preedit flood on KDE Wayland (#4184, apparently fixed by a commit that "Fixes #4184"); states UNVERIFIED [7].
- _a11y, embedding, tray._ AccessKit, with active fixes [4]. Embedding uses `unstable-wgpu-30` (`GraphicsAPI::WGPU30`, wgpu texture images, rendering notifier), `BorrowedOpenGLTextureBuilder` and native window handles [4]. The official Servo example (master) covers Windows (ANGLE→DX12), Linux (Vulkan) and Android, on servo 0.7.0 with FemtoVG-wgpu [8]. There is a `SystemTrayIcon` [4].
- _Dependency caveat._ crates.io Slint 1.19.1 depends on parley ^0.12 [1], the version the Servo example avoids because of the ICU4X clash [8]. Whether 1.19.1 resolves alongside servo 0.9.0 is UNVERIFIED.
- _Gaps and users._ No terminal or editor; community crates `slint-term` 0.1.0-alpha.3 and `slint_code_editor` 0.1.0 [10]. Used by LibrePCB 2.0.0 (2026-01-28) [9]. Made by SixtyFPS GmbH; a minor release every two to three months plus patch releases (1.15.0 2026-02-04 to 1.19.0 2026-11-16) [4].

**iced / libcosmic**: iced 0.14.0 (2025-12-07), MIT, no release since; master is active in Dec 2026, mostly by hecrj [1][12].

- 0.14 added input methods (#2777), `table`, incremental Markdown and `shader::Pipeline` [11]. IME issue: the fcitx5 candidate window is misplaced (#3258, filed 2026-02-22, state UNVERIFIED) [13]. Text stack: cosmic-text 0.15 [11].
- No upstream a11y (#552, open since 2020) [14]. libcosmic turns `a11y` on through its vendored pop-os iced fork. It is git-only, and its README asks Windows/macOS developers to "submit fixes" [16].
- RTL: `Text` handles RTL, `text_input` does not (#1877, on the 0.15 milestone; fix PR #3294 open since 2026-03-27) [15].
- Embedding: the `shader` widget exposes the wgpu device. Servo via the third-party `iced_webview_v2` (CPU buffer) [19] or grafting (DX12 only) [20].
- Widgets: `iced_term` 0.8.0 (2026-03-27, alacritty_terminal); `text_editor` + highlighter; `iced-code-editor` 0.8.0 [1][11].
- Users: COSMIC Epoch 1 (2025-12-11) [17].

**egui/eframe**: 0.38.1 (2026-12-15), MIT/Apache [1].

- Text: own epaint layout; glyphs rasterised with skrifa + vello_cpu since 0.34 [21].
- AccessKit (the 0.35 inspection protocol reads the AccessKit tree). IME improved in 0.35.0 (2026-06-25) [21].
- **No bidi:** #1016 open since 2021; PR #8577 is still a draft with no maintainer review (last activity 2026-12-05) [22].
- Best embedding: 0.38.0 `EmbeddedView` (native view below or above the egui surface) [21], and servoshell itself is egui + egui_glow [24].
- Widgets: `egui_term` 0.1.0 (2025-04-24, stale) and `egui_code_editor` 0.5.1 [1]. Rerun drives recent work (egui_mcp, egui_webview live in rerun-io repos) [21].

**GPUI**: 0.3.0 (2026-12-09), now a standalone repo, Apache-2.0. "Pre-1.0 … releases can include breaking API changes"; MSRV is the latest stable [1][26].

- Platforms: Windows uses Win32 + Direct3D 11 + DirectWrite; Linux uses wgpu (Vulkan/GL) on Wayland and X11, with a cosmic-text text system (`CosmicTextSystem`) [27]. Zed has been stable on Windows since 2025-10-15 [35].
- a11y: AccessKit adapters for UIA and AT-SPI [27]; 0.3.0 depends on accesskit 0.24 [1].
- IME: Windows Korean fixes landed in Zed PR #41259 (2025) [30]. The Linux Wayland + IBus Hangul bug (#24247, filed Feb 2025 against v0.171.6) was closed as a duplicate of #39333, an Oct 2025 regression fixed by PR #39436 on 2025-10-03. Whether the original Feb 2025 bug is fixed is UNVERIFIED [31].
- RTL is weak: tracking issue gpui#262; the Windows base direction is always LTR; wrapped RTL paragraphs break on wgpu (#474) [34].
- Embedding: `surface()` is macOS/iOS only (CVPixelBuffer) [28]. On Windows/Linux, GPU-texture Servo embedding exists only in forks (tramuntana's vendored GPUI with a dma-buf primitive; grafting's "bite-gpui") [29][20].
- A child-window route exists. GPUI Kit's `gpui-webview` 1.0.0 (2026-12-14) wraps Wry, i.e. the system Blink/WebKit webview, which the product rejects; it depends on gtk/gdkx11/x11 [1]. Its example ran under XWayland but reported an error on native Wayland [67]. Servo through `WindowRenderingContext` in a child HWND/X11 window is therefore plausible on Windows/X11 but not on native Wayland (UNVERIFIED).
- GPUI Kit can also switch to Longbridge's `gpui-fast` backend (0.1.23, 2026-12-14), a GPUI variant with rendering/layout changes [1][33].
- Zed's terminal, editor and markdown crates are GPL-3.0-or-later [32].
- GPUI Kit (gpui-component 1.0.0, 2026-12-14, Apache-2.0): 75+ components, AccessKit, virtual lists, a Tree-sitter + LSP code editor, Markdown/HTML, docking and a read-only unified/split Diff viewer. No terminal component is listed, and its dependencies include no terminal emulator crate [1][33].
- Users: Zed, Longbridge Pro [26][33].

**Xilem/Masonry**: 0.5.0 (2026-12-03), Apache-2.0. The README says "experimental"; 0.5 is "a transitory release" with no light/dark system yet. Stack: winit, Vello, Parley, AccessKit [36]. No terminal or editor widget found (not searched in depth).

**Freya**: 0.5.4 (2026-11-22) and 0.6.0-alpha.5, MIT [1].

- Correction to the brief: 0.5.4 has **no Dioxus dependency** (it has its own core) [1].
- Skia text, AccessKit, `freya-terminal` (rio-vt + portable-pty), `freya-code-editor` (ropey + tree-sitter) and a Blitz HTML view [1][37].
- IME: preedit since 0.4, plus a Korean cursor fix (#2564) [38]. Mostly one maintainer [37].

**Dioxus Native / Blitz**: dioxus-native 0.8.0-alpha.4; blitz-dom 0.3.0-beta.8 (2026-12-17) [1]. "Beta"; Stylo + Taffy + Parley + AccessKit, with a wgpu-texture example [39].

**Makepad**: crates frozen at 1.0.0 (2025-05-13) [1]. The README now pitches an "AI-accelerated application and game development environment" [41]. No AccessKit in the workspace [41], and a11y issue #196 has been open since 2023-08-08 [42]. Linux IME is X11-only (PR #926, merged 2026-03-07) [42].

**Floem**: the last release is 0.2.0 (2024-11-14). Main (parley, accesskit 0.25, editor view) is active, but the visible commits are by one author [1][43]. Lapce v0.4.6 (2026-01-21) [44].

**cxx-qt + Qt 6**: cxx-qt 0.10.0 (2026-08-24), maintained by KDAB [45], supports Qt 5.15 and all of Qt 6, with CI on Linux, Windows and macOS. It binds QObject/QML, not QWidgets [1][45]. Qt 6.12 LTS shipped 2026-09-30 [46].

- _LGPLv3 duties, per Qt:_
  - Ship Qt's complete corresponding source (or a written offer), even if unmodified.
  - Link dynamically to keep the app proprietary.
  - Let users re-link and run a modified Qt (installation information).
  - Show a prominent notice plus the licence text.
  - Note that some modules are GPL-only and that app-store rules may conflict [47].
- _Capabilities._ qtbase contains a UIA backend and an AT-SPI adaptor [49]. IME is mature (the Korean MS-IME bug QTBUG-107650 is resolved) [50]. RTL mirroring is documented [51]. Text stack (HarfBuzz-based shaping) not re-checked here: UNVERIFIED. Linux IME (ibus/fcitx5 plugins) was not researched: UNVERIFIED. Embedding: `QNativeInterface::QSG{OpenGL,D3D11,D3D12,Vulkan}Texture::fromNative`, `QQuickRhiItem` (6.7; its `QQuickRhiItemRenderer` is a "Technology preview") and QML `WindowContainer` (6.8; the embedded window sits above sibling items, so overlays cannot cover it) [48].
- _Widgets._ QTermWidget is GPL-2.0-or-later. KTextEditor is LGPL-2.0-or-later [52] but QWidget-based (UNVERIFIED here). No Servo integration found.

**gtk4-rs + libadwaita**: gtk4 0.11.5 and libadwaita 0.9.2 [1]; GTK 4.24.2 (2026-11-23) [53].

- Windows a11y goes through the AccessKit backend (GTK 4.18). In Feb 2026 the maintainers were "somewhat worried about the state of AccessKit… haven't seen movement in the GTK implementation" [54].
- Windows IME is IMM32-based, with a Korean fix since 2018 [55]. `servo-gtk` exists (Servo in a subprocess) [56].
- Text stack (Pango) and VTE/GtkSourceView on Windows: UNVERIFIED.

**windows-rs + WinUI 3**: windows-reactor 0.101.0 (2026-11-30) is a "preview" declarative WinUI 3 layer on Windows App Runtime 2.6.4 [1][57]. Windows App SDK 2.0.1 reached GA on 2026-04-29, and later 2.x releases exist (windows-reactor targets runtime 2.6.4) [57][58]. It is Windows-only, so a second Linux UI would be mandatory.

## 2. Comparison table

G = Good, O = OK, W = Weak, M = Missing, U = Unknown; `?` = UNVERIFIED; [n] = source.

| Toolkit              | Windows    | Linux                 | Korean IME           | a11y (UIA/AT-SPI) | RTL     | Ext. texture embed | Terminal widget | Editor/diff widget | Licence risk | Maturity                       |
| -------------------- | ---------- | --------------------- | -------------------- | ----------------- | ------- | ------------------ | --------------- | ------------------ | ------------ | ------------------------------ |
| Slint                | G [4][9]   | G [4]                 | O? [5][7][23]        | G [4][60]         | O [4]   | O [4][8]           | W [10]          | W [10]             | O [2][3]     | G [1][9]                       |
| iced / libcosmic     | O [16]     | G [17]                | O [13][23]           | W [14][16]        | W [15]  | O [19][20]         | O [1]           | O [1][11]          | G [1]        | O [1][12]                      |
| egui/eframe          | G [21]     | O [23]                | O [21][23]           | G [21][60]        | M [22]  | G [21][24]         | W [1]           | O [1]              | G [1]        | G [21]                         |
| GPUI + GPUI Kit      | G [27][35] | G [27]                | O? [30][31]          | O [1][27]         | W [34]  | W [28][29][67]     | M [32][33]      | G [33]             | G [26]       | O [26]                         |
| Xilem/Masonry        | W [36]     | W [36]                | U                    | O [36]            | O? [36] | W [20]             | U               | U                  | G [1]        | W [36]                         |
| Freya                | O [37]     | O [37]                | O [38]               | O [1]             | U       | U                  | O [37]          | O [37]             | G [1]        | W [37]                         |
| Dioxus Native/Blitz  | W [39]     | W [39]                | U                    | O [39]            | O? [39] | O [39]             | U               | U                  | G [1]        | W [39]                         |
| Makepad              | O [41]     | W [42]                | W [42]               | M [41][42]        | U       | U                  | U               | O [1]              | G [1]        | W [1][41]                      |
| Floem                | O [43]     | O [43]                | U                    | W [43]            | U       | U                  | U               | O [43]             | G [1]        | W [43][44]                     |
| Qt 6 + cxx-qt        | G [46]     | G [46]                | G Win [50] / ? Linux | G [49]            | G [51]  | G [48]             | W [52]          | O [52]             | O [47]       | G Qt [46] / O cxx-qt 0.10 [45] |
| gtk4-rs              | W [54]     | G [53]                | O [55]               | W (Win) [54]      | G?      | O [56]             | W?              | O?                 | O?           | O [53][54]                     |
| windows-rs + WinUI 3 | G [57][58] | M (Windows-only) [57] | G?                   | G [57]            | G?      | O?                 | U               | W?                 | G?           | W [57]                         |

## 3. Ranked shortlist

**1. Slint.** It is the only Rust-first toolkit here that is 1.x and commercially maintained, and that ships all of the following [4][6][8]:

- AccessKit (UIA/AT-SPI) and parley bidi text;
- a tray icon;
- an official wgpu texture-import path, with a maintained Servo example for Windows and Linux;
- an Android backend that is being tested with Korean keyboards.

The biggest risk is Hangul on Linux through winit on X11 + fcitx5 [7][23]. The mitigation is to patch winit. Slint's Qt backend is not a clean way out: the Servo path needs `unstable-winit-030` + `unstable-wgpu-30` + FemtoVG-wgpu [8], and wgpu texture import under the Qt backend is UNVERIFIED. Next is the licence: attribution, plus the API-exposure clause if plugins define UI; the alternative is GPLv3 for the whole binary [2][3]. It also lacks terminal, editor and diff widgets.

**2. GPUI + GPUI Kit.** It is closest to the product's shape out of the box (all Apache-2.0) [33]:

- a code editor with Tree-sitter and LSP;
- a split/unified Diff viewer;
- Markdown, virtual lists and docking.

Zed proves it on Windows and Linux [35]. Its own platform layer sidesteps winit's IME bugs, and the Korean fixes landed in 2025 [30][31]. AccessKit has been in since 0.3.0 [1][27]. The biggest risk is that there is no external-texture element on Windows or Linux. Servo therefore needs either a maintained GPUI patch (D3D11 shared texture / dma-buf) [28][29], or a native child window, which works on Windows/X11 but not native Wayland per GPUI Kit's own webview [67]. It is also pre-1.0, RTL is weak [34], there is no Android target, and Zed's terminal is GPL, so the terminal must be written from scratch [32].

**3. Qt 6 (QML) via cxx-qt.** Every hard requirement is mature, except that Linux Hangul is unverified [48][49][50][51]:

- IME;
- UIA and AT-SPI;
- RTL mirroring;
- native texture adoption on D3D11/12, Vulkan and GL, plus foreign windows;
- Android.

It is the safety net if both Rust spikes fail. The biggest risk is that it breaks the Rust-first rule (a C++/QML + cxx-qt build). On top of that come the LGPLv3 duties [47], no permissively licensed terminal (QTermWidget is GPL), and no QML code editor (KTextEditor is QWidget-based) [52].

iced/libcosmic comes fourth: upstream lacks a11y and RTL text input, and libcosmic's a11y comes with a Linux-first fork.

## 4. What would have to be custom-built

- **Slint**
  - Terminal: alacritty_terminal grid → glyph atlas → `Image` or wgpu texture (slint-term and hyperpanes show the pattern) [10].
  - Code editor and side-by-side diff on parley/cosmic-text with tree-sitter [10].
  - Markdown → element tree (tables, code, math as images) in a variable-height `ListView` [4].
  - A Servo module adapted from `examples/servo`, unpinned and moved to servo 0.9.0 [8][20].
  - Linux IME hardening [23].
  - Notifications and global shortcuts via other crates (UNVERIFIED).
- **GPUI**
  - A clean-room terminal on alacritty_terminal [32].
  - An external-texture primitive for D3D11 and dma-buf/Vulkan [28][29], or a child-window Servo host (Windows/X11 only) [67].
  - RTL fixes and a paragraph-direction API (in progress upstream) [34].
  - Math rendering.
  - The whole Android app (see §5) [26].
- **Qt**
  - A QML terminal over a Rust VT core via cxx-qt (or accept GPL) [52].
  - A QML editor and diff view [52].
  - A Servo bridge through `QSG*Texture::fromNative` [48][59].
  - cxx-qt models for the virtualized transcript [45].
  - LGPL-compliant packaging [47].

## 5. Android addendum (Android 12+, arm64)

**(1) Native Android reach of the candidates**

- **Slint: good.**
  - Official android-activity backend since 1.5.0 (2024-03-14), and wgpu on Android since 1.14 [4].
  - In 1.19.0, input methods "treat text fields like native ones", with native selection handles and cursor moves [4].
  - Hangul evidence: #15368 (Samsung Keyboard, Korean) lost 2 of 24 newlines during composition; fixed on master by PR #15426 on 2026-12-18 [6].
- **Qt 6/QML: good.** Android is a first-class target [64]. Keyboard bugs do get fixed (QTBUG-110289, Gboard; reported Fixed in a search snippet, ticket not opened) [64]. No Hangul-specific report found (UNVERIFIED). Qt warns that app-store rules can conflict with the LGPL [47].
- **egui: weak.** Soft-keyboard entry is awkward enough that `egui_virtual_keyboard` exists as a workaround [25].
- **iced: weak.** The maintainer has "no plans to officially support mobile"; only community ports exist (iced_android 0.1.0, 2026-10-12) [18].
- **Makepad: weak.** Robrix's tracking issue #594 listed full Android IME support as a missing Makepad feature, with a fix "in progress" (current state UNVERIFIED) [42].
- **Dioxus mobile: excluded.** Its default renderer is the platform WebView (Blink); its WGPU/Skia renderers are "experimental" [40].
- **GPUI: none.** No Android target (iOS is experimental) [26].
- **Freya: experimental.** `freya-android` 0.6.0-alpha.5 [1].

**(2) Kotlin + Jetpack Compose over a Rust core (UniFFI)**

- UniFFI 0.33.0 (2026-11-25), MPL-2.0 [1]. Kotlin is a first-party target. The README calls it "ready for production use, but … a long way from a 1.0 release", and says it is used extensively in Firefox mobile [61].
- Rust `async fn` maps to a Kotlin `suspend fun` [61]. matrix-rust-sdk's FFI layer uses UniFFI for its Android bindings [62].
- Hangul: Compose text fields go through the Android IME like any native view. I found no Compose-specific Hangul bug, but Compose 1.7 had a Japanese-IME bug (issuetracker 373743376, seen only in a search snippet) [63], so keep a Hangul test.
- Video: Rust can write decoded VP8 frames straight into a `SurfaceView` through the NDK `ANativeWindow` API [65].
- Notifications with Allow/Deny actions are plain Kotlin.

**(3) One UI codebase for desktop and phone (top 3)**

- **Slint: yes.** The same `.slint` components and Rust core build for desktop and Android [4]. That saves a second UI language and gives one IME path to harden.
  - Costs: phone screens are separate layouts anyway. Notifications with actions and a foreground service for streaming need JNI glue (effort UNVERIFIED).
  - Video goes through `SharedPixelBuffer` / `Image::from_rgba8` per frame [66], or through wgpu textures [4]. The royalty-free attribution also applies to the APK [2].
- **GPUI: no.** You would ship a GPUI desktop app plus a Compose + UniFFI phone app, sharing only the Rust core. That is a second UI stack, but no fighting a toolkit without Android.
- **Qt/QML: yes, mature.** The cost is C++/QML + cxx-qt on Android too, plus LGPL re-link duties for Play distribution [47].

Suggestion: if Slint wins the desktop spike, prototype the phone in Slint and keep Compose + UniFFI as the fallback. If GPUI wins, plan Compose from day one.

## Sources (accessed 2026-12-20 unless a date is given)

1. crates.io API, `https://crates.io/api/v1/crates/<name>` (versions, dates, licences, dependencies), queried 2026-12-20.
2. Slint Royalty-free 2.0 (master): https://github.com/slint-ui/slint/blob/master/LICENSES/LicenseRef-Slint-Royalty-free-2.0.md
3. Slint LICENSE.md and FAQ.md (master): https://github.com/slint-ui/slint/blob/master/LICENSE.md · https://github.com/slint-ui/slint/blob/master/FAQ.md
4. Slint CHANGELOG, 1.5.0 (2024-03-14) to 1.19.1 (2026-11-24): https://github.com/slint-ui/slint/blob/master/CHANGELOG.md
5. Slint #1706 (2022-10-03): https://github.com/slint-ui/slint/issues/1706
6. Slint #15368 (opened 2026-12-05, closed 2026-12-18 by PR #15426): https://github.com/slint-ui/slint/issues/15368
7. Slint #8716 (2025-06-17; closed as a duplicate 2025-07-28, "the issue remains real"): https://github.com/slint-ui/slint/issues/8716 · #1925 (fcitx5, 2022-11-29): https://github.com/slint-ui/slint/issues/1925 · #4184 (KDE Wayland): https://github.com/slint-ui/slint/issues/4184
8. Slint Servo example (master): https://github.com/slint-ui/slint/tree/master/examples/servo
9. LibrePCB 2.0.0 (2026-01-28): https://librepcb.org/blog/2026-01-28_release_2.0.0/
10. slint-term 0.1.0-alpha.3 (2026-12-02): https://crates.io/crates/slint-term · slint_code_editor 0.1.0 (2026-11-26): https://crates.io/crates/slint_code_editor · hyperpanes: https://github.com/Eyalm321/hyperpanes
11. iced CHANGELOG, 0.14.0 (2025-12-07): https://github.com/iced-rs/iced/blob/master/CHANGELOG.md
12. iced commits (Dec 2026): https://github.com/iced-rs/iced/commits/master
13. iced PR #2777: https://github.com/iced-rs/iced/pull/2777 · #3258 (2026-02-22): https://github.com/iced-rs/iced/issues/3258
14. iced #552: https://github.com/iced-rs/iced/issues/552
15. iced #1877 (2023-05-27) and the 0.15 milestone (PR #3294, 2026-03-27): https://github.com/iced-rs/iced/issues/1877 · https://github.com/iced-rs/iced/milestone/26
16. libcosmic Cargo.toml and README (master): https://github.com/pop-os/libcosmic
17. COSMIC Epoch 1 / Pop!_OS 24.04 (2025-12-11): https://system76.com/blog/post/pop-os-letter-from-our-founder · https://www.theregister.com/2025/12/22/popos_2404_cosmic_epoch_1/
18. iced #302: https://github.com/iced-rs/iced/issues/302 · iced_android 0.1.0 (2026-10-12): https://github.com/Santuzius/iced_android/releases/tag/v0.1.0
19. iced_webview_v2: https://github.com/franzos/iced_webview_v2
20. wgpu-graft README, "Status (2026-12-15)": https://github.com/merely-made/wgpu-graft
21. egui CHANGELOG (0.35.0 2026-06-25; 0.38.x): https://github.com/emilk/egui/blob/main/CHANGELOG.md
22. egui #1016: https://github.com/emilk/egui/issues/1016 · PR #8577 (draft, 2026-09-17 to 2026-12-05): https://github.com/emilk/egui/pull/8577
23. egui #7975 (2026-03-13): https://github.com/emilk/egui/issues/7975 · craft-libs PR #212 (2026-10-21): https://github.com/storytold/craft-libs/pull/212 · winit #4839 (2026-11-16): https://github.com/rust-windowing/winit/issues/4839
24. servoshell Cargo.toml (main): https://github.com/servo/servo/blob/main/ports/servoshell/Cargo.toml
25. egui_virtual_keyboard: https://docs.rs/crate/egui_virtual_keyboard/0.1.1
26. GPUI README (main): https://github.com/zed-industries/gpui
27. GPUI docs (accessibility, Windows, Linux, release notes): https://gpui.rs/docs/app/accessibility/ · https://gpui.rs/docs/platforms/windows/ · https://gpui.rs/docs/platforms/linux/ · https://gpui.rs/docs/reference/release-notes/
28. GPUI surface.rs (main): https://github.com/zed-industries/gpui/blob/main/crates/gpui/src/elements/surface.rs
29. tramuntana: https://github.com/Syrakon/tramuntana
30. Zed PR #41259 (2025-10-27): https://github.com/zed-industries/zed/pull/41259
31. Zed #24247 (closed 2025-10-03): https://github.com/zed-industries/zed/issues/24247 · #39333 (fixed by #39436, 2025-10-03): https://github.com/zed-industries/zed/issues/39333
32. Zed crate licences (main): https://github.com/zed-industries/zed/blob/main/crates/terminal/Cargo.toml (also terminal_view, editor, markdown)
33. GPUI Kit README (main): https://github.com/longbridge/gpui-kit · Diff docs: https://gpui-kit.com/component/diff/
34. GPUI RTL: https://github.com/zed-industries/gpui/issues/262 · https://github.com/zed-industries/gpui/issues/474 · https://github.com/zed-industries/zed/issues/31102
35. Zed for Windows (2025-10-15): https://zed.dev/blog/zed-for-windows-is-here
36. Xilem README (main): https://github.com/linebender/xilem · "Xilem 0.5.0 and Masonry 0.5.0" (2026-12-03): https://linebender.org/blog/xilem-masonry-050/
37. Freya README (main): https://github.com/freya-rs/freya
38. Freya releases (v0.6.0-alpha.3, 2026-11-29): https://github.com/freya-rs/freya/releases · PR #2564: https://github.com/freya-rs/freya/pull/2564
39. Blitz README (main): https://github.com/DioxusLabs/blitz
40. Dioxus README (main): https://github.com/DioxusLabs/dioxus
41. Makepad README and workspace Cargo.toml (main): https://github.com/makepad/makepad
42. Makepad #196 (2023-08-08): https://github.com/makepad/makepad/issues/196 · PR #926 (merged 2026-03-07): https://github.com/makepad/makepad/pull/926 · Robrix #594: https://github.com/project-robius/robrix/issues/594
43. Floem README, Cargo.toml and commits (2026-12-18/19): https://github.com/lapce/floem
44. Lapce releases (v0.4.6, 2026-01-21): https://github.com/lapce/lapce/releases
45. cxx-qt README (main): https://github.com/KDAB/cxx-qt
46. Qt 6.12 LTS (2026-09-30): https://www.qt.io/blog/qt-6.12-released · https://www.phoronix.com/news/Qt-6.12-LTS-Released
47. Qt, "Obligations of the GPL and LGPL": https://www.qt.io/development/open-source-lgpl-obligations
48. Qt 6.12 docs: https://doc.qt.io/qt-6/qquickrhiitem.html · https://doc.qt.io/qt-6/qml-qtquick-windowcontainer.html · https://doc.qt.io/qt-6/qnativeinterface-qsgd3d11texture.html
49. qtbase (dev): https://github.com/qt/qtbase/tree/dev/src/plugins/platforms/windows/uiautomation · https://github.com/qt/qtbase/blob/dev/src/gui/accessible/linux/atspiadaptor.cpp
50. QTBUG-107650 (resolved; Wayback snapshot 2024-02-06): https://bugreports.qt.io/browse/QTBUG-107650
51. Qt RTL user interfaces: https://doc.qt.io/qt-6/qtquick-positioning-righttoleft.html
52. QTermWidget (GPL-2.0-or-later): https://github.com/lxqt/qtermwidget · KTextEditor (LGPL-2.0-or-later): https://invent.kde.org/frameworks/ktexteditor
53. GTK 4.24.x tarballs (2026-09-11 to 2026-11-23): https://download.gnome.org/sources/gtk/4.24/
54. GTK hackfest (2026-02-06): https://blogs.gnome.org/gtk/2026/02/06/gtk-hackfest-2026-edition/ · "An accessibility update" (2025-05-12): https://blog.gtk.org/2025/05/12/an-accessibility-update/
55. GTK "Fix Korean input" (2018-10): https://mail.gnome.org/archives/commits-list/2018-October/msg03296.html
56. servo-gtk: https://github.com/nacho/servo-gtk
57. windows-reactor 0.101.0 docs (2026-11-30): https://docs.rs/windows-reactor/latest/windows_reactor/
58. Windows App SDK 2.0 release notes (2.0.1, 2026-04-29): https://learn.microsoft.com/en-us/windows/apps/windows-app-sdk/release-notes/windows-app-sdk-2-0
59. Servo embedding docs (0.9.0): https://doc.servo.org/servo/ · "March in Servo" (2026-04-30): https://servo.org/blog/2026/04/30/march-in-servo/
60. AccessKit README (main): https://github.com/AccessKit/accesskit
61. UniFFI README and async docs (main): https://github.com/mozilla/uniffi-rs · https://mozilla.github.io/uniffi-rs/latest/futures.html
62. matrix-sdk-ffi (main): https://github.com/matrix-org/matrix-rust-sdk/tree/main/bindings/matrix-sdk-ffi
63. Google Issue Tracker 373743376 (Compose 1.7 Japanese IME): https://issuetracker.google.com/issues/373743376
64. Qt for Android: https://doc.qt.io/qt-6/android.html · QTBUG-110289 (Fixed): https://bugreports.qt.io/browse/QTBUG-110289
65. Android NDK ANativeWindow: https://developer.android.com/ndk/reference/group/a-native-window
66. Slint `Image` (from_rgba8, SharedPixelBuffer): https://docs.rs/slint/latest/slint/struct.Image.html
67. GPUI Kit PR #3532, WebView in gpui-shell (2026-10-15; XWayland OK, native Wayland error): https://github.com/longbridge/gpui-kit/pull/3532
