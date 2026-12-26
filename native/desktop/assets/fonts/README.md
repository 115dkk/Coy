# The desktop's fonts

`crates/coy-desktop/src/fonts.rs` embeds these files, so the app looks the same on every computer. Why these, and why the
code font is one family of two, is in [ADR 0019](../../../../docs/adr/0019-the-desktop-carries-its-fonts.md). All of them are
under the SIL Open Font License 1.1 (`LICENSES/desktop-fonts-OFL-1.1.txt`).
On Linux the browser engines have Pretendard Medium and Bold beside them as files, for Korean pages on a system without a
Korean font (`.github/actions/build-engine`).

| File                | Family          | From                                                                                                                |
| ------------------- | --------------- | ------------------------------------------------------------------------------------------------------------------- |
| `Pretendard-*.otf`  | `Pretendard`    | npm `pretendard` 1.3.9, `dist/public/static`, unmodified: its name is reserved, so a changed file could not keep it |
| `CoyMono-*.ttf`     | `Coy Mono`      | `build.py`: JetBrains Mono 2.304 with the Korean of Sarasa Mono K 1.0.44                                            |
| `SarasaMonoK-*.ttf` | `Sarasa Mono K` | `build.py`: Sarasa Mono K 1.0.44 without Chinese characters                                                         |

## Building the code fonts again

`build.py` refuses a source whose SHA-256 it does not know, and gives the same bytes for the same sources. It needs:

- JetBrains Mono: the folder `fonts/ttf` of <https://github.com/JetBrains/JetBrainsMono> at the tag `v2.304`. (On the
  default branch the file for Bold says weight 558.)
- Sarasa Mono K: `SarasaMonoK-TTF-Unhinted-1.0.44.7z` of <https://github.com/be5invis/Sarasa-Gothic>, unpacked. SHA-256
  `37a09fc1b99e365a8db3119d80de55f9989d0ac44c014248c9a248a56e0a8b12`, the same in the release's list on both mirrors
  that its README names.

```sh
python3 -m venv /tmp/fonts && /tmp/fonts/bin/pip install fonttools==4.69.1
/tmp/fonts/bin/python build.py --jetbrains <JetBrainsMono>/fonts/ttf --sarasa <unpacked folder>
```
