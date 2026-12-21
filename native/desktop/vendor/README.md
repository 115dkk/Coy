# Patched upstream crates

Each folder is the crates.io release named below with a Coy change marked `// Coy:` in the source. `Cargo.toml` of the
desktop workspace applies them with `[patch.crates-io]`. Drop a copy (and its patch entry) once the upstream release that
GPUI pins carries the fix.

| Folder                | Release                     | Licence    | Change                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| --------------------- | --------------------------- | ---------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `zed-xim-parser`      | `zed-xim-parser` 0.3.0      | MIT        | `ErrorCode::read` reads an error code the XIM protocol does not define as `BadSomething` instead of failing the read.                                                                                                                                                                                                                                                                                                                                                             |
| `gpui_platform_linux` | `gpui_platform_linux` 0.3.0 | Apache-2.0 | The X11 client sends no `SetIcValues` before the server has answered `CreateIc`, and it keeps its input method connection when the server answers a request with `XIM_ERROR`. A click that committed the preedit drops the input method's repeat of it, and a reset goes out at once (see "Clicking another field" below). The Wayland client recreates the keyboard, the text input and the pointer only when their seat capability appears or disappears (see "Wayland" below). |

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

## Clicking another field while composing

Issue #7, finding 1, rerun here under Xvfb with fcitx5 5.1.7 and IBus 1.5. GPUI keeps one input context per window, so
the input method does not see focus move between fields. On a click, GPUI resets the input context only while it holds a
preedit, and commits that preedit itself first.

| Input method              | Upstream GPUI (textarea / next field)               | With this patch       |
| ------------------------- | --------------------------------------------------- | --------------------- |
| fcitx5, On The Spot off   | 안녕하 / 세요: the syllable moves to the next field | unchanged, still open |
| fcitx5, On The Spot on    | 안녕하세 / 요                                       | unchanged             |
| IBus 1.5 with ibus-hangul | 안녕하세세 / 요: committed twice                    | 안녕하세 / 요         |

(Typed: 안녕하세 into the textarea, click the one-line field while 세 is composing, then 요 and a space.)

- **IBus.** ibus-hangul commits its preedit when the context is reset, after GPUI has committed it. The patch drops a
  commit equal to the text the click committed when it arrives within 500 ms and before any key press. The reset also
  goes out at once; before, it waited in the buffer for the next request.
- **Over-the-spot (fcitx5's default), still open.** The syllable lives only in fcitx5, so GPUI never sees a preedit and
  does not reset. Resetting on every click was tried and dropped. On fcitx5 5.1.7, a reset and an unset-then-set of the
  focus both clear the syllable instead of committing it, so every click while composing lost it. That included a click
  in the same field (upstream kept it: 세요 안녕하) and a click on a checkbox (upstream: 안녕하세요). The fix that
  remains is a D-Bus client for fcitx5 and IBus, which gives the client the preedit in every mode. Until then the spike
  readme tells over-the-spot users that the syllable moves.

## Wayland

Measured in a headless sway 1.9 with fcitx5 5.1.7 over input-method-v2 and text-input-v3: keys came from `wtype` and
clicks from a virtual pointer that stayed attached to the seat. GNOME with IBus and KDE with fcitx5 are still unmeasured.

| Case                                                              | Upstream GPUI                                                                       | With this patch       |
| ----------------------------------------------------------------- | ----------------------------------------------------------------------------------- | --------------------- |
| Composition in the Kit textarea                                   | inside the field, underlined, exact commits                                         | unchanged             |
| Click the one-line field while 세 is composing                    | 안녕하세 / 요                                                                       | unchanged             |
| Click the textarea while 녕 composes in the plain field           | 안녕 / 하                                                                           | unchanged             |
| A pointer appears, then disappears, while a syllable is composing | 안녕하dy dkssudgk: the syllable vanished and the input method stayed off afterwards | 안녕하세요 안녕하     |
| Keyboard focus moves to another window while 세 is composing      | 안녕하요 in the first window; 세 was committed in the window that took focus        | unchanged, still open |

- **A device comes or goes.** The seat repeats its whole capability set whenever a device is added or removed, for
  example a wireless mouse that sleeps and wakes on a PC without a touchpad. GPUI recreated the keyboard and the text
  input on every such event: it dropped the preedit without committing it, and the new text input stayed disabled until
  the window was focused again. The patch creates or releases the keyboard, the text input and the pointer only when
  their capability appears or disappears.
- **Another window takes focus, still open.** On keyboard leave GPUI deletes the marked text, and fcitx5's commit of the
  syllable reaches the window that took focus, because sway routes it to the text input that is active when it arrives.
  Committing the preedit locally on leave, as GTK and Qt do, would keep it in the first window, but under sway the other
  window would still get a copy. The fix is left for the composer, to be decided with GNOME and KDE measurements.

To check a new GPUI release without these copies: remove the `[patch.crates-io]` entries, build `coy-spike-ime`, run it
under X11 with `XMODIFIERS=@im=fcitx` and fcitx5 + fcitx5-hangul, switch to Hangul (Ctrl+Space) and type. The spike
prints GPUI's debug log to its terminal: a `->: SetIcValues` before `->: Open`, or a line with `XIMClientError` or
`Can't read xim message`, means the fix is still needed.
