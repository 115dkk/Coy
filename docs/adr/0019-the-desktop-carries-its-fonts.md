---
status: accepted (2026-12-22, the owner's choice of fonts)
---

# The desktop carries its fonts, and its code font holds its own Korean

Until 0.1.0-pre.4 the desktop drew its text in whatever the system calls its interface font. Korean then looked different on every computer, and on one without a Korean font it came from a Chinese one. Mixdog bundled Pretendard and JetBrains Mono, set body text at weight 400, and sent the Korean in code to Pretendard, whose letters are not of one width.

## Decisions

1. **Pretendard for the interface, body text at Medium (500).** The owner finds Regular too thin to read well. Every step of Mixdog's weight ramp stands one higher: body 500, labels 600, headings 700. Regular is not embedded, so nothing falls back to it.
2. **JetBrains Mono for code, with the Korean of Sarasa Mono K, never Pretendard's.** The two are one font file, Coy Mono, which `native/desktop/assets/fonts/build.py` makes. A Korean letter stands on exactly two cells, so a table or a comment in columns lines up.
3. **Sarasa Mono K alone is the other built-in code font.** It lines up as well and works as a code font. Its Latin letters are a sixth narrower, which makes them look small at 13 px, so it is a choice in Settings and not the default.
4. **A person may choose any installed font** for the interface and for code, both sizes, and whether `=>` becomes one sign. The characters a chosen font lacks come from the built-in one. A chosen font that is no longer installed gives way to the built-in one, and the choice is kept.
5. **Prose shows what was written.** Pretendard joins `->` and `=>` into arrows. An agent's text must not change on its way to the reader, so joined signs are off everywhere but in code.

## Considered options

- **JetBrains Mono with Sarasa Mono K as its fallback family:** rejected. GPUI 0.3 on Windows looks for a fallback family among the system's fonts alone, so Korean in code would have come from Malgun Gothic there, and only there. The Kit's code blocks and editors take one family name. A fallback also keeps its own width: a Korean letter would stand on 1.67 cells.
- **The variable fonts:** rejected. One file of Pretendard with every weight is larger than the three faces the app uses.
- **Every character of Sarasa Mono K:** rejected. Chinese characters are three quarters of its 14 MB a face; the system's fonts draw them, in the forms the reader's language expects.

## Consequences

- The program grows by 17 MB.
- Chinese characters and Japanese kanji still come from the system's fonts, in prose and in code.
- No built-in font has italics, and GPUI drew emphasis like the text around it. Two patched copies slant the upright letters, as browsers do: `gpui_renderer_wgpu` on Linux and `gpui_platform_windows` on Windows (`native/desktop/vendor/README.md`).
- The copy for Windows is also there for decision 4. The default fonts do not depend on that part.
- `crates/coy-desktop/tests/fonts.rs` measures the widths and the faces in the system's own text engine, on Linux and Windows, since a mistake here shows as another font and never as an error.
