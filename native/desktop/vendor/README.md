# Patched upstream crates

Each folder is the crates.io release named below with a Coy change marked `// Coy:` in the source. `Cargo.toml` of the
desktop workspace applies them with `[patch.crates-io]`. Drop a copy (and its patch entry) once the upstream release that
GPUI pins carries the fix.

| Folder                | Release                     | Licence    | Change                                                                                                                                                                        |
| --------------------- | --------------------------- | ---------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `zed-xim-parser`      | `zed-xim-parser` 0.3.0      | MIT        | `ErrorCode::read` reads an error code the XIM protocol does not define as `BadSomething` instead of failing the read.                                                         |
| `gpui_platform_linux` | `gpui_platform_linux` 0.3.0 | Apache-2.0 | The X11 client sends no `SetIcValues` before the server has answered `CreateIc`, and it keeps its input method connection when the server answers a request with `XIM_ERROR`. |

## Why

Spike S1 (docs/adr/0001) on X11 with fcitx5 5.1.7 (xcb-imdkit 1.0.6) and its Hangul engine. GPUI moves the input
method's spot with `SetIcValues` whenever a text field reports its bounds, and it sent the first one right after `Connect`,
before `Open`, naming input context 0. fcitx5 refused it with `XIM_ERROR`; the parser read the error code as 0, which the
protocol does not define, failed the read, and GPUI dropped the whole input method connection on that read error. No Korean
(or any composed text) reached a GPUI window for the rest of the session. fcitx5 took 270 ms to answer `Connect`, so the
spot update went out first; IBus finished the whole handshake in 3 ms, before the first spot update, and was not affected.

The `gpui_platform_linux` change removes the cause: no spot update until an input context exists. The other two changes
keep a refused request from costing the connection: the parser reads an unknown code, and the client logs the refusal and
carries on.

Measured in this setup with all three changes (the spike's own log and screenshots):

- IBus 1.5 with ibus-hangul: composition inside the field, underlined, and exact commits (precomposed syllables).
- fcitx5 with its default XIM setting: exact commits, but fcitx5 draws the composition in its own small window next to
  the field (over-the-spot), because its XIM frontend offers on-the-spot only when **Use On The Spot Style** is on.
- fcitx5 with `UseOnTheSpot=True` in `~/.config/fcitx5/conf/xim.conf` (Configure → Addons → X Input Method, then restart
  fcitx5): composition inside the field, underlined, and exact commits.

To check a new GPUI release without these copies: remove the `[patch.crates-io]` entries, build `coy-spike-ime`, run it
under X11 with `XMODIFIERS=@im=fcitx` and fcitx5 + fcitx5-hangul, switch to Hangul (Ctrl+Space) and type. The spike
prints GPUI's debug log to its terminal: a `->: SetIcValues` before `->: Open`, or a line with `XIMClientError` or
`Can't read xim message`, means the fix is still needed.
