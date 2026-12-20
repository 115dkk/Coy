---
status: accepted (2026-12-20)
---

# Coy switches to GPL-3.0-or-later in the commit that brings in Zed code

The owner allowed a switch to the GPL whenever the Apache-2.0 licence would block development (2026-12-20) and chose its timing: Coy stays Apache-2.0 until the first GPL-3.0-or-later file lands, and that commit relicenses the work as a whole to **GPL-3.0-or-later**. Nothing on the chosen stack needs the GPL (GPUI, GPUI Kit and `alacritty_terminal` are Apache-2.0); what the GPL buys is Zed's code to adapt: `terminal`, `terminal_view`, `markdown` and `agent_ui` are all GPL-3.0-or-later.

## Consequences

- Upstream files keep their Apache-2.0 notices: `LICENSE`, `NOTICE.md` and the marks on modified files stay. Apache-2.0 allows the combined work to be distributed under GPL-3.0, and those notices are a condition of that permission.
- GPL-3.0-or-later fits every licence on the stack: Apache-2.0 inbound, Slint's GPL-3.0-only if it is ever used, and MPL-2.0 for Servo and UniFFI.
- Once third-party GPL code is in, the switch cannot be undone.
- The Android app cannot bundle proprietary SDKs such as ML Kit; QR scanning moves to an open-source library such as ZXing.
- Every dependency is audited for GPL compatibility (for example with `cargo deny`) before the switching commit merges.
- Zed's crates depend on many internal Zed crates (`terminal_view` alone on about 17, including `editor`, `project`, `workspace`, `settings` and `theme`), so Coy adapts the code instead of depending on it. A spike counts the work before the first import.
