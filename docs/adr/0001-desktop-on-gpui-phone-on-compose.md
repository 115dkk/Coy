---
status: accepted (2026-12-20); confirmed by the owner (2026-12-21) after spikes 1 and 2, with the open items listed under "Outcome of the spikes"
---

# The desktop GUI is built on GPUI, the phone app on Jetpack Compose

Coy replaces the Electron desktop (about 381K non-test lines of React renderer plus 144K lines of Electron main) with a native Rust GUI on **GPUI 0.3 + GPUI Kit 1.0**, and replaces the Capacitor phone shell, whose UI was the desktop renderer served by the upstream relay, with a **Kotlin + Jetpack Compose** Android app over a Rust core bound with **UniFFI**. GPUI won on the decisive criterion, the cost of the v1 screens: GPUI Kit already ships virtual lists with variable heights, Markdown, a tree-sitter and LSP code editor, a diff viewer and docking (all Apache-2.0), and Zed, the same genre of product, runs on GPUI on Windows and Linux. The owner's rule "Rust if possible, another language only if Rust is impossible" puts the Qt fallback behind the Rust options.

## Conditions

- **Spike 1, Hangul composition:** a GPUI text field must compose Korean correctly with the Windows MS IME, Wayland + IBus, Wayland + fcitx5 and X11 + fcitx5. Windows has evidence (Zed PR #41259); Linux has none for any candidate. Run the same test on Slint for comparison.
- **Spike 2, engine frames:** shared-memory frames from `coy-engine` (ADR 0002) must update a GPUI image at 30 frames per second with input and IME forwarded. GPUI has no external-texture element on Windows or Linux (`surface()` is macOS only).
- If spike 1 fails on GPUI and cannot be fixed, move to Qt 6 QML via cxx-qt (Slint carries the same winit IME risk). If spike 2 fails and a texture element cannot be added, move to Slint.

## Outcome of the spikes (2026-12-21)

The spikes live in `native/desktop/crates/coy-spike-ime` and `coy-spike-frames`. The owner's reports are in issue #7, and the GPUI patches with their measurements are in `native/desktop/vendor/README.md`.

| Spike 1 setup                                          | Result                                                                                                                                                                                                                                                                                                     |
| ------------------------------------------------------ | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Windows 11, Microsoft IME                              | Passes: the composition shows inside the field, commits are exact, and a click commits the syllable to the field it was typed in.                                                                                                                                                                          |
| X11, fcitx5 5.1 with On The Spot on                    | Passes, after patches to GPUI's X11 client and XIM parser: GPUI dropped its input method connection when fcitx5 refused an early request.                                                                                                                                                                  |
| X11, fcitx5 5.1 as installed (over-the-spot)           | Commits are exact, but fcitx5 draws the syllable in its own window, and a click carries a composing syllable into the next field. **Open.**                                                                                                                                                                |
| X11, IBus 1.5 with ibus-hangul (not a named condition) | Passes, after a patch: a click committed the syllable twice.                                                                                                                                                                                                                                               |
| Wayland (sway 1.9), fcitx5 5.1                         | Passes, after two patches: a device appearing or disappearing dropped the syllable, and a window switch moved a composing syllable to the window that took focus. It now stays where it was typed, but that window still gets a copy, because sway routes fcitx5's commit there. **Open, on sway's side.** |
| Wayland (GNOME), IBus                                  | Passes, after the window-switch patch: a composing syllable was lost when another window took focus.                                                                                                                                                                                                       |

Spike 2 passes. On Windows with an RTX 2080 SUPER, frames of 1280 × 900 and 2560 × 1800 showed at 60 per second (5th percentile 59). Frame age stayed under 10.2 ms at the 95th percentile and the input round trip under 18.0 ms. Pointer moves and typed Hangul crossed the channel. The WSL runs drew with llvmpipe, so their rates do not count. The Slint comparison was not run: once GPUI passed, it had no decision left to inform.

The owner confirmed GPUI on 2026-12-21, with GNOME + IBus unmeasured and two findings open. GNOME + IBus was measured the same day in a headless GNOME Shell 46 and passes with the window-switch patch, which commits a composing syllable to the window losing keyboard focus, as GTK and Qt do. What stays open:

- **Over-the-spot on X11** belongs to the composer: it needs a D-Bus input method client, which gives the client the preedit in every mode.
- **Sway's copy** in the window that takes focus comes from the compositor's routing, which no client can prevent.
- **KDE** with fcitx5 is unmeasured. If it fails and the vendored client cannot be fixed, the fallback above applies.
