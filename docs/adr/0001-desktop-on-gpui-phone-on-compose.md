---
status: accepted (2026-12-20), conditional on spikes 1 and 2 below
---

# The desktop GUI is built on GPUI, the phone app on Jetpack Compose

Coy replaces the Electron desktop (about 381K non-test lines of React renderer plus 144K lines of Electron main) with a native Rust GUI on **GPUI 0.3 + GPUI Kit 1.0**, and replaces the Capacitor phone shell, whose UI was the desktop renderer served by the upstream relay, with a **Kotlin + Jetpack Compose** Android app over a Rust core bound with **UniFFI**. GPUI won on the decisive criterion, the cost of the v1 screens: GPUI Kit already ships virtual lists with variable heights, Markdown, a tree-sitter and LSP code editor, a diff viewer and docking (all Apache-2.0), and Zed, the same genre of product, runs on GPUI on Windows and Linux. The owner's rule "Rust if possible, another language only if Rust is impossible" puts the Qt fallback behind the Rust options.

## Conditions

- **Spike 1, Hangul composition:** a GPUI text field must compose Korean correctly with the Windows MS IME, Wayland + IBus, Wayland + fcitx5 and X11 + fcitx5. Windows has evidence (Zed PR #41259); Linux has none for any candidate. Run the same test on Slint for comparison.
- **Spike 2, engine frames:** shared-memory frames from `coy-engine` (ADR 0002) must update a GPUI image at 30 frames per second with input and IME forwarded. GPUI has no external-texture element on Windows or Linux (`surface()` is macOS only).
- If spike 1 fails on GPUI and cannot be fixed, move to Qt 6 QML via cxx-qt (Slint carries the same winit IME risk). If spike 2 fails and a texture element cannot be added, move to Slint.

## Considered options

- **Slint 1.19 (desktop and phone):** one UI language for both and an official Servo example, but the terminal, diff, editor and Markdown transcript would all be built from scratch, and its winit backend carries the open Linux IME problems (winit #4839).
- **Qt 6.12 QML via cxx-qt 0.10:** the most mature text, IME, accessibility and RTL, and Android in the same QML, but the screens move to C++ and QML.
- **egui:** no bidirectional text (#1016, open since 2021), so Arabic cannot ship.
- **iced / libcosmic:** no release since 0.14.0 (2025-12-07), no upstream accessibility, no RTL in text input.
- **Electron, Tauri/wry, CEF, WebView2, WebKitGTK, GPUI Kit's `gpui-webview`:** WebKit/Blink-derived, banned by the owner.
- Xilem/Masonry, Freya, Dioxus Native/Blitz, Floem, Makepad, gtk4-rs, WinUI 3, Flutter, Compose Multiplatform desktop and Avalonia were rejected for immaturity, stalled releases, Windows-only scope or for not being Rust.

## Consequences

- Two UI stacks: GPUI on the desktop, Compose on the phone. They share only the Rust core (Reach client, secure channel, stream core, screen receiver).
- GPUI is pre-1.0; versions are pinned and upgraded in batches.
- Arabic (RTL) UI is deferred past v1 on this stack.
- Tray, notifications, global shortcuts and click-through overlays (Computer Use) were not checked on GPUI and must be confirmed before those features move over.
- The Node sidecar (skill scripts, pptx authoring, doctor) stays for now.

Research: [docs/research/2026-12-20-gui-toolkits.md](../research/2026-12-20-gui-toolkits.md), [docs/research/2026-12-20-stack-design-notes.md](../research/2026-12-20-stack-design-notes.md).
