# Patched upstream crates

Each folder is the crates.io release named below with a Coy change marked `// Coy:` in the source. `Cargo.toml` of the
desktop workspace applies them with `[patch.crates-io]`, and `native/core/vendor/audit-bases.lock` lists that release for the
dependency audit, which passes over a patched copy. Drop a copy (and both entries) once the upstream release that GPUI pins
carries the fix.

| Folder                  | Release                       | Licence    | Change                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| ----------------------- | ----------------------------- | ---------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `zed-xim-parser`        | `zed-xim-parser` 0.3.0        | MIT        | `ErrorCode::read` reads an error code the XIM protocol does not define as `BadSomething` instead of failing the read.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| `gpui`                  | `gpui` 0.3.0                  | Apache-2.0 | A line of Korean ends between words (see "Korean at the end of a line" below). A file dropped after a key press is taken (see "A drop after a key press" below). `App::prompt_for_paths_of` opens the file dialog with a choice of the kinds of files (see "Kinds of files" below). `Window::activate_window_by` brings a window to the front by the right that another start of the program was given (see "Coming to the front" below). `App::window_in_hand` tells which window is being updated or drawn, for what belongs to a window and is asked for without one.                                                                                                                                                                                                                                                                                             |
| `gpui_platform_linux`   | `gpui_platform_linux` 0.3.0   | Apache-2.0 | The X11 client sends no `SetIcValues` before the server has answered `CreateIc`, and it keeps its input method connection when the server answers a request with `XIM_ERROR`. A click that committed the preedit drops the input method's repeat of it, and a reset goes out at once (see "Clicking another field" below). The Wayland client recreates the keyboard, the text input and the pointer only when their seat capability appears or disappears, and it commits a syllable still composing to a window that loses keyboard focus (see "Wayland" below). Files that a file manager copied are on the clipboard as files, on X11 and on Wayland (see "Files copied in a file manager" below). The file dialog offers the kinds of files that it was given (see "Kinds of files" below). A window comes to the front by such a right, on X11 and on Wayland. |
| `gpui_platform_windows` | `gpui_platform_windows` 0.3.0 | Apache-2.0 | A fallback font family is looked for among the fonts the app loaded, then among the system's (see "Fonts the app loaded" below). Emphasis in a font without italics is slanted (see "Emphasis" below). The file dialog offers the kinds of files that it was given (see "Kinds of files" below). Copying opens the clipboard with a window of its own, and tries again while another program has it open (see "Copying on Windows" below).                                                                                                                                                                                                                                                                                                                                                                                                                           |
| `gpui_renderer_wgpu`    | `gpui_renderer_wgpu` 0.3.0    | Apache-2.0 | The text engine on Linux: emphasis in a font without italics is slanted (see "Emphasis" below).                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| `unicode-linebreak`     | `unicode-linebreak` 0.1.5     | Apache-2.0 | The same rule, for the paragraphs and editors that the Kit wraps itself (see "Korean at the end of a line" below).                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |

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

## Fonts the app loaded

`Font::fallbacks` names the families that stand in for the characters a font lacks. On Linux GPUI finds them among all the
fonts it knows. On Windows `generate_font_fallbacks` asks the system's font collection alone, so a family the app loaded with
`add_fonts` is passed over without a word, and Korean in a font without Korean comes from Malgun Gothic. A person who
picks such a font in Settings is promised the built-in one for the rest (docs/adr/0019). The change looks in the app's
collection first and hands DirectWrite the collection it found the family in. `crates/coy-desktop/tests/fonts.rs` measures it
in the system's own text engine.

## Korean at the end of a line

Unicode's line breaking algorithm treats a Korean syllable like a Chinese character: a line may end after any of them. It
leaves the other custom, ending a line at a space, to tailoring, and GPUI has no setting for it. A reply in Korean broke
inside its words (`멈추지 않` / `습니다`), which is hard to read. Both crates that decide where a line may end now look
Korean letters up as Latin ones, as `word-break: keep-all` does in CSS:

- `LineWrapper::break_indices` in `gpui`, which wraps plain text.
- `break_property` in `unicode-linebreak`, which the Kit asks about a paragraph with code or a link in it and about a line
  in an editor. With the first change alone the Kit moved the break back into the word.

A particle stays with the word it follows, a word longer than the line still breaks inside, and Chinese and Japanese break
as before. `a_line_of_korean_ends_between_words` and `the_kits_line_breaker_keeps_korean_words_whole` in
`crates/coy-desktop/tests/fonts.rs` hold the rule.

## A drop after a key press

GPUI counts nothing as hovered while the last input came from the keyboard, and a drag of files from another program did not
count as input at all. Whoever typed a prompt and then dropped a picture on it lost the picture without a word: the drop
found no element under the pointer. A file drag now counts as mouse input. Seen on X11 with a GTK drag source; the code is
the same for every platform.

## Files copied in a file manager

GPUI reads pictures and text off the Linux clipboard and nothing else. GNOME Files, Dolphin and Thunar put the files they copy
there as a list of `file://` addresses (`text/uri-list`, and `x-special/gnome-copied-files` with a `copy` or `cut` before it).
Pasted into the message field, such a file became its path as text, or nothing where no text stood beside the list. On Windows
GPUI answers `ClipboardEntry::ExternalPaths`, and now it does here: `copied_files` in `platform.rs` reads both lists, for X11 and
for Wayland, and they are asked for before pictures and text. The paths follow as text, a line each, for a field that takes
nothing else. A list without a file on this computer (a web address, the wastebasket) is passed over, and what stands beside it
is read as before.

## Copying on Windows

GPUI opened the Windows clipboard without a window. `EmptyClipboard` then leaves it to nobody, and `SetClipboardData` may fail,
as Microsoft's documentation says: what was copied was lost together with what lay there before. A test of Coy's own that did the
same met it on 2026-12-25 (error 1418). Now the platform's own window opens it, and both reading and writing try for a tenth of a
second while another program has it open.

## Coming to the front

Whoever starts Coy a second time wants to see the one that runs (docs/adr/0033), and desktops let no program take the focus by itself. What
they gave the second start says that the person wants it: `XDG_ACTIVATION_TOKEN` on Wayland, and `DESKTOP_STARTUP_ID` on X11, which ends in
the time of the click. GPUI uses the first for its first window alone and does not know the second, so `Window::activate_window_by` takes
either for a window that is there. On Windows the second start hands its right over itself (`AllowSetForegroundWindow`).

Tried under a headless sway 1.9: the token of a start by sway reaches it, and one that nobody gave does nothing. So the desktop sends the
plain `activate_window` as well, since a program can have inherited an old token. Openbox brings the window to the front with an old time as
with a new one. KDE and GNOME, which do keep the focus from being taken, are unmeasured.

## Kinds of files

A page may ask for pictures alone (`<input type=file accept="image/*">`), and both file dialogs can offer a choice of kinds, but
`PathPromptOptions` has no field for it. `App::prompt_for_paths_of` takes the kinds beside the options: a name and the endings of
file names, where none means every file. Linux hands them to the portal, whose patterns tell capitals from small letters, so
each letter is there in both (`*.[pP][nN][gG]`). Windows hands them to `IFileDialog::SetFileTypes`. A platform without the
change opens the dialog as before.

## Emphasis

The built-in fonts have no italics. GPUI asks for a slanted face, gets the upright one and draws it as it is, so
`*emphasis*` in a reply looked like the text around it. Browsers slant the upright face in that case, and so do both
patches: on Linux (`gpui_renderer_wgpu`) a second font with the same face is drawn through a skew of 14 degrees, on
Windows (`gpui_platform_windows`) DirectWrite is asked for the face with `DWRITE_FONT_SIMULATIONS_OBLIQUE`. A font with
italics of its own keeps them. `emphasis_is_slanted` in the same test file measures it.

## Fonts that stand in

On Linux (`gpui_renderer_wgpu`) a font that stands in for signs that the chosen one lacks was asked for at the weight of the
chosen one. A family without a face of just that weight, as Pretendard with Medium for body text, was passed over for a font
of the system. It is asked for now by the weight that it was loaded with. `the_fonts` measures it on a computer that has Noto
Sans CJK.

## Wayland

Measured in two headless compositors over text-input-v3. One was sway 1.9 with fcitx5 5.1.7 over input-method-v2: keys
came from `wtype` and clicks from a virtual pointer that stayed attached to the seat. The other was GNOME Shell 46 with
IBus 1.5.29 and ibus-hangul (`--headless --virtual-monitor 1280x800 --no-x11`, hot corners off): keys and clicks came
through Mutter's RemoteDesktop interface. KDE with fcitx5 is still unmeasured.

| Case                                                                        | sway + fcitx5                                                                                                              | GNOME + IBus                                                          |
| --------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------- |
| Composition in the Kit textarea                                             | inside the field, underlined, exact commits                                                                                | the same                                                              |
| Click the one-line field while 세 is composing                              | 안녕하세 / 요                                                                                                              | 안녕하세 / 요                                                         |
| Click the textarea while 녕 composes in the plain field                     | 안녕 / 하                                                                                                                  | 안녕 / 하                                                             |
| A pointer appears, then disappears, while a syllable is composing           | upstream: 안녕하dy dkssudgk (the syllable vanished and the input method stayed off afterwards); patched: 안녕하세요 안녕하 | 안녕하세요 안녕하, upstream and patched                               |
| Another window takes keyboard focus while 세 is composing, then 요 is typed | upstream: 안녕하 / 세요 (the syllable moved); patched: 안녕하세 / 세요 (kept, and the other window gets a copy)            | upstream: 안녕하 / 요 (the syllable was lost); patched: 안녕하세 / 요 |

The first three rows are the same with and without the patches.

- **A device comes or goes.** The seat repeats its whole capability set whenever a device is added or removed, for
  example a wireless mouse that sleeps and wakes on a PC without a touchpad. GPUI recreated the keyboard and the text
  input on every such event: it dropped the preedit without committing it, and the new text input stayed disabled until
  the window was focused again. The patch creates or releases the keyboard, the text input and the pointer only when
  their capability appears or disappears. On GNOME the syllable survived even upstream when a second RemoteDesktop
  session's virtual pointer and keyboard came and went; whether Mutter repeats an unchanged capability set was not
  observed.
- **Another window takes focus.** On keyboard leave GPUI deleted the marked text. GNOME with IBus then commits the
  syllable to no window, so it was lost; sway routes fcitx5's commit to the text input that is active when it arrives,
  so it moved to the other window. The patch commits a syllable that is still composing to the window losing keyboard
  focus, as GTK and Qt do. GNOME is then right. Under sway the other window still receives fcitx5's commit and gets a
  copy, which no client can prevent.

To check a new GPUI release without these copies: remove the `[patch.crates-io]` entries, build `coy-spike-ime`, run it
under X11 with `XMODIFIERS=@im=fcitx` and fcitx5 + fcitx5-hangul, switch to Hangul (Ctrl+Space) and type. The spike
prints GPUI's debug log to its terminal: a `->: SetIcValues` before `->: Open`, or a line with `XIMClientError` or
`Can't read xim message`, means the fix is still needed.
