# Data behind the screen reuse survey

The tables that `../2026-12-20-screen-reuse.md` counts from, as produced on 2026-12-20 from commit `6a784b8c` (the last
commit with Mixdog's Electron renderer, `apps/desktop/src/renderer/`). The scripts that wrote them read that tree and are
not kept; the method is in sections 3.2 and 4 of the survey.

| File        | Columns (tab-separated)                                                         |
| ----------- | ------------------------------------------------------------------------------- |
| `keys.tsv`  | key (as a JSON string), class, areas (`;`-separated; `OUTSIDE:` = not renderer) |
| `files.tsv` | renderer file (relative to `renderer/`), area, class, lines, web libraries      |
| `areas.tsv` | area, class, files, lines, code lines, CSS lines, web libraries (files using)   |

`keys.tsv` has one row per base key of the catalogs (7,708: plural suffixes stripped). Its classes add up to the survey's
totals: `v1` 5,237, `v1+shared-with-deferred` 150, `v1+shared-with-drop` 85, `v1+shared-with-deferred+drop` 44 and
`infra-only` 28 are the 5,544 keys used by v1 areas; `deferred` 410, `drop` 306 and `mixed:deferred+drop` 3 serve only
deferred or deleted features; `outside-renderer-only` 386; `unattributed` 1,059 (803 of them occur nowhere in the
sources). The catalogs themselves are in `native/desktop/assets/i18n/`.
