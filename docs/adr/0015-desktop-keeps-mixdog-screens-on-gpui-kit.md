---
status: accepted (2026-12-20)
---

# The desktop keeps Mixdog's screens and rebuilds them on GPUI Kit

ADR 0001 moves the desktop to GPUI 0.3 and GPUI Kit 1.0, so none of Mixdog's renderer (about 410,000 lines of React, TypeScript and CSS) can cross. The open question was whether to redraw Mixdog's screens or to design new ones. A survey of the renderer and of the Kit's source (docs/research/2026-12-20-screen-reuse.md) found that the code costs the same either way, while Mixdog's design assets mostly carry over: about 5,500 live interface strings with their translations into eleven other languages, token values for 27 theme roles and 15 presets, 157 of its 167 Lucide icons under the same names, and its two bundled fonts. GPUI Kit has a counterpart for most v1 areas: a message scroller with measured rows and tail-follow, Markdown with streaming, a textarea with IME and inline tokens, a read-only diff viewer, a code editor, settings pages and a dock. Coy therefore keeps Mixdog's screens and rebuilds them.

## Decisions

1. **Same structure, same words.** The screens keep Mixdog's activity rail, side panels, tab strip, transcript, composer, panes and settings sections, and the same English interface text, so the translated catalogs carry over. Mixdog's CSS is a specification of sizes, spacing and states, not a picture to match pixel for pixel.
2. **The Kit's widget wins where it differs.** The Kit dock tree replaces Mixdog's own pane model, and the Kit diff viewer and code editor replace git-diff-view and Monaco. CSS-only effects (backdrop blur, masks, `:has()`, container queries) are dropped.
3. **Built new, in Rust:** the terminal (on `alacritty_terminal`), the tool cards, the `@` and `/` palette, the status island, the approval card and the multi-session state.
4. **Out of v1:** the phone and relay screens, skins and the desktop pet, and the Electron update banners are deleted; studio, bots and rooms, voice and the Computer Use screens are deferred. The rail's Agents destination is redesigned around sub-agents.
5. **Its own workspace.** The desktop lives in `native/desktop`, a Cargo workspace with its own lockfile and toolchain pin, and depends on core crates by path. GPUI 0.3 needs Rust 1.100 or later and does not compile on the core's 1.99.1, and its roughly 500 dependencies stay out of the core's workspace hack and crate selection. A path dependency does not bring the core's `[patch.crates-io]` along, so the desktop workspace repeats the entries for the vendored crates in its graph and pins their versions in its lockfile, as `native/mixdog-spawn` does. Measured with `mixdog-app-protocol` and `mixdog-app-server-client` next to GPUI Kit under Rust 1.100.1: without the patches `mixdog-js` fails to compile (the registry `icu_collator` lacks the vendored copy's raw UTF-16 comparison); with `icu_collator` and `regress` patched and `icu_collator` pinned to 2.4.0 the graph checks, adding about 70 packages, the core's workspace hack among them.
6. **A typed presentation model.** A crate without GPUI between `mixdog-session-view` (whose rows are `serde_json::Value`) and the views turns the core's state into typed rows, tool cards, approvals, diff file lists and session lanes. A toolkit fallback (ADR 0001) would keep it.
7. **Theme.** Mixdog's 27-role theme file stays the format a person edits (its schema, reader, token mapping, presets and token CSS are kept in `native/desktop/assets/theme`). A theme builder derives GPUI Kit's theme plus an app extension for the roles the Kit lacks, and computes Mixdog's `color-mix()` derivations and contrast guard in Rust. Mixdog's `accent` (the brand ink) maps to an app field, never to the Kit's `accent` (a hover wash).
8. **Strings.** The eleven catalogs (kept in `native/desktop/assets/i18n`) move into the desktop's own catalog layer, keyed by the English text, with i18next-style interpolation, CLDR plurals and the Korean particle rule. GPUI Kit's built-in strings have no Korean, German or Vietnamese; Coy adds them.
9. **Host roles after Electron.** The desktop claims the host capabilities that need a window or a person: `Windows`, `Notifications`, `Files`, `SystemProxy` and `Power`. The engine host claims `Browser`, `BrowserEngine` and `Visualize` (ADR 0009). `Computer` waits for its deferred screens, `ModelProxy` waits, and `Updater` has no claimant until Coy has an updater (ADR 0014).
10. **Node.** The desktop distribution carries the pinned Node runtime the sidecar needs, as the upstream server bundles did, because Electron's run-as-Node mode leaves with Electron.
11. **Order.** The first desktop programs are the spikes ADR 0001 is conditional on. S1 tests Hangul composition in a Kit textarea and in a plain GPUI field. S2 shows shared-memory frames as a GPUI image at 30 frames per second with input forwarded. The pre-release workflow builds them for Windows and Linux, so the owner can run them on real input methods and displays.

## Considered options

- **A new design:** rejected on cost. It adds design work and the re-translation of about 5,500 strings into eleven languages, for the same amount of code.
- **The desktop inside `native/core`:** rejected. GPUI needs a newer toolchain than the core, and its dependencies would grow the core's workspace hack, lockfile churn and full-gate builds.
- **A frontend Foundation report first:** not needed. The system-level design is in ADR 0001, 0002 and 0009 and the Foundation report, and the open risks (Hangul composition, engine frames) are answered by spikes, not by more design.

## Consequences

- GPUI and GPUI Kit are pre-1.0: `native/desktop` pins them exactly and upgrades them in batches.
- Syntax highlighting needs the Kit's `tree-sitter` feature. The Kit editor is a simple editor (its source says about 50,000 lines), so Monaco-only features such as call hierarchy, the code graph and breadcrumbs are deferred.
- The Kit textarea has no completion popup, so the `@` and `/` palette anchors itself to the caret through GPUI's input handler bounds.
- CI has a desktop lane (format, Clippy and tests on Linux and Windows, and the desktop crate notice), and `release.yml` builds the spikes on both systems, runs each once in smoke mode and packs them with their licence notices.

## Amended: the presentation model (2026-12-21)

Decision 6 started the presentation model from `mixdog-session-view`. ADR 0017 builds it on the client library instead, through a thread observer, because session-view projects and clones one whole JSON value per frame.

## Amended: Coy's own strings (2026-12-22)

`assets/i18n/locales` holds Mixdog's catalogs and follows upstream. The strings of the screens only Coy has are in `assets/i18n/coy`, in the same eleven languages, and a string that both have is Mixdog's. A test in `coy-i18n` reads the app's sources and fails on a string that a language lacks: 21 strings, most of the import's, had been shown in English until then.
