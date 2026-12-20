# Assets carried over from Mixdog's desktop

ADR 0015 keeps Mixdog's screens, words and theme and rebuilds them on GPUI Kit. These files are what crosses from
Mixdog's Electron renderer, unchanged, so the removal of `apps/desktop` does not take them along. Merges of
upstream Mixdog keep them current (they are at Mixdog 1.5.8). Nothing here is built
yet: the desktop's catalog layer (decision 8) reads the catalogs, and its theme builder (decision 7) is ported from the
reference sources and checked against the presets.

| Here                                  | Was (in `apps/desktop/src/`)                      | What it is                                                                                                                                   |
| ------------------------------------- | ------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------- |
| `i18n/locales/*.json`                 | `renderer/locales/*.json`                         | The eleven interface catalogs (de, es, fr, it, ja, ko, pt-BR, ru, vi, zh-CN, zh-TW), keyed by the English text; there is no English catalog. |
| `i18n/ui-plurals.json`                | `renderer/ui-plurals.json`                        | The English singulars of the plural keys, expanded to `_one`/`_other` at start.                                                              |
| `i18n/reference/i18n.ts`              | `renderer/i18n.ts`                                | How Mixdog looked strings up: interpolation, plural expansion and the disambiguated keys (`'Effort: High'` shows `'High'`).                  |
| `i18n/reference/ko-particle.ts`       | `shared/ko-particle.ts`                           | The Korean particle rule for a name the text cannot know in advance (`{{name}}을(를)`).                                                      |
| `theme/schema/mixdog-theme/v1.json`   | `renderer/appearance/schema/mixdog-theme/v1.json` | The JSON schema of the theme file a person edits: 27 roles, each one colour or a dark and a light colour.                                    |
| `theme/reference/theme-file.ts`       | `renderer/appearance/theme-file.ts`               | Reading and checking a theme file, and the contrast guard on the inks.                                                                       |
| `theme/reference/theme-tokens.ts`     | `renderer/appearance/theme-tokens.ts`             | How each role lands on the interface tokens, with the `color-mix()` derivations.                                                             |
| `theme/reference/theme-presets.ts`    | `renderer/appearance/theme-presets.ts`            | The 15 presets: five of Mixdog's own and ten community palettes (their notices are in `NOTICE.md`, "Colour theme presets").                  |
| `theme/reference/reading-surfaces.ts` | `renderer/appearance/reading-surfaces.ts`         | The reading surfaces, washes and inks the contrast guard measures.                                                                           |
| `theme/reference/skin-color.ts`       | `renderer/skin-color.ts`                          | Colour arithmetic: blending, contrast ratio, fitting an ink to a contrast target.                                                            |
| `theme/css/01-tokens.css`             | `renderer/desktop/01-tokens.css`                  | The desktop's semantic tokens: the colours the roles feed, the type ramp, line heights, shadows, easing and the font stacks.                 |
| `theme/css/ui-tokens.css`             | `renderer/ui/tokens.css`                          | The component scale over them: spacing, radii, control and icon sizes.                                                                       |

The rest of the renderer is in the history: `git show 6a784b8c:apps/desktop/<path>` (the commit before the removal),
including the Seti file-type icon font and the Simple Icons brand marks that the screen survey
(`docs/research/2026-12-20-screen-reuse.md`) lists as further assets. The two bundled fonts, Pretendard Variable and
JetBrains Mono, came from npm packages and are fetched from their own releases when the desktop embeds them.
