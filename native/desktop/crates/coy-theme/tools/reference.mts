// The TypeScript reference, run by golden.mjs through the repository's tsx (with shims/register.mjs for the two
// imports the kept sources lack): Mixdog's own theme code says what each preset paints in each mode, and how sample
// theme files read and resolve. Writes one JSON document to stdout.
import {
  type Appearance,
  parseThemeFile,
  type ParsedTheme,
  resolveTheme,
} from '../../../assets/theme/reference/theme-file.ts';
import { BUILTIN_THEME_ID, THEME_PRESETS } from '../../../assets/theme/reference/theme-presets.ts';
import { themeStyleText, themeTokens } from '../../../assets/theme/reference/theme-tokens.ts';

const MODES: readonly Appearance[] = ['dark', 'light'];

/** What a theme paints in one app mode, and what the guard changed. */
function resolved(theme: ParsedTheme, mode: Appearance) {
  const resolution = resolveTheme(theme, mode);
  return {
    mode: resolution.mode,
    style: themeStyleText(resolution),
    painted: themeTokens(resolution).map(({ token, value }) => [token, value]),
    adjustments: resolution.adjustments,
  };
}

const cases: Array<{ case: string; theme: string | null; modes: Record<string, ReturnType<typeof resolved> | null> }> =
  [{ case: BUILTIN_THEME_ID, theme: null, modes: { dark: null, light: null } }];
for (const preset of THEME_PRESETS) {
  const read = parseThemeFile(preset.source);
  if (!read.ok) throw new Error(`${preset.id} does not read: ${JSON.stringify(read.error)}`);
  cases.push({
    case: preset.id.slice('preset:'.length),
    theme: preset.id,
    modes: Object.fromEntries(MODES.map((mode) => [mode, resolved(read.theme, mode)])),
  });
}

const file = (body: Record<string, unknown>) => JSON.stringify(body);

/** Sample theme files: every problem the reader reports, its warnings, and themes that drive each branch of the guard
    (partial and translucent palettes, a single-appearance theme, washes thinned to their floor). */
const SAMPLES: Array<[string, string]> = [
  ['json', '{'],
  ['json-empty', ''],
  ['shape-array', '[]'],
  ['shape-string', '"theme"'],
  ['shape-null', 'null'],
  ['version-2', file({ $schema: 'https://example.com/mixdog-theme/v2.json', name: 'a' })],
  ['version-number', file({ $schema: 3, name: 'a' })],
  ['version-null', '{"$schema": null, "name": "a"}'],
  ['version-array', file({ $schema: ['a', 1, null, [2, 3]], name: 'a' })],
  ['version-object', file({ $schema: {}, name: 'a' })],
  ['version-big', '{"$schema": 1e21, "name": "a"}'],
  ['version-leading-zero', file({ $schema: 'mixdog-theme/v01', name: 'a' })],
  ['version-trailing-space', file({ $schema: 'mixdog-theme/v1.json ', name: 'a' })],
  ['version-bare', file({ $schema: 'mixdog-theme/v1', name: 'a' })],
  ['name-missing', '{}'],
  ['name-empty', file({ name: '' })],
  ['name-blank', file({ name: ' \t\u3000 ' })],
  ['name-number', file({ name: 5 })],
  ['name-64', file({ name: 'n'.repeat(64) })],
  ['name-65', file({ name: 'n'.repeat(65) })],
  ['name-emoji', file({ name: '😀'.repeat(33) })],
  ['name-bom', file({ name: '\uFEFFBom\uFEFF' })],
  ['appearance-dim', file({ name: 'a', appearance: 'dim' })],
  ['appearance-null', '{"name": "a", "appearance": null}'],
  ['section-defs', file({ name: 'a', defs: [] })],
  ['section-roles', file({ name: 'a', roles: 'x' })],
  ['section-defs-zero', file({ name: 'a', defs: 0 })],
  ['section-null', '{"name": "a", "defs": null, "roles": null}'],
  ['color-role', file({ name: 'a', roles: { text: '#ggg' } })],
  ['color-number', file({ name: 'a', roles: { text: 12 } })],
  ['color-array', file({ name: 'a', roles: { text: ['#fff'] } })],
  ['color-side', file({ name: 'a', roles: { text: { dark: '#12345' } } })],
  ['color-def', file({ name: 'a', defs: { a: 'b', b: '#zzz' } })],
  ['color-space-in-name', file({ name: 'a', roles: { text: 'a b' } })],
  ['reference-role', file({ name: 'a', roles: { text: 'missing' } })],
  ['reference-def-key', file({ name: 'a', defs: { '9x': '#fff' } })],
  ['cycle-three', file({ name: 'a', defs: { a: 'b', b: 'c', c: 'a' } })],
  ['cycle-self', file({ name: 'a', defs: { a: 'a' } })],
  ['cycle-from-role', file({ name: 'a', defs: { x: 'y', y: 'x' }, roles: { text: 'x' } })],
  ['pair-empty', file({ name: 'a', roles: { text: {} } })],
  ['pair-unknown-side', file({ name: 'a', roles: { text: { dim: '#fff' } } })],
  [
    'warnings',
    '{"name": "a", "extra": 1, "roles": {"glow": "#fff", "text": {"dark": "#fff", "dim": "#000"}}, "2": 0, "1": 0}',
  ],
  [
    'reads',
    file({
      $schema:
        'https://raw.githubusercontent.com/tribgames/mixdog/main/apps/desktop/src/renderer/appearance/schema/mixdog-theme/v1.json',
      name: '  Sea  ',
      defs: { ink: '#ABC', base: 'ink', glass: '#11223380', solid: '#112233FF', 'a.b-c_d': ' #FfF ' },
      roles: {
        text: 'base',
        background: { dark: 'glass', light: 'a.b-c_d' },
        border: 'solid',
        accent: { light: '#0a5fd1' },
      },
    }),
  ],
  ['guard-accent-only', file({ name: 'Accent', roles: { accent: '#888888' } })],
  [
    'guard-translucent-inks',
    file({ name: 'Glass', roles: { text: '#ffffff99', 'text-muted': '#ffffff66', accent: '#5bb0ffcc' } }),
  ],
  [
    'guard-single-light',
    file({
      name: 'Day',
      appearance: 'light',
      roles: { accent: '#ffcc00', background: '#ffffff', 'reply-bold': '#dddddd' },
    }),
  ],
  [
    'guard-siblings',
    file({ name: 'Kin', roles: { accent: '#ff00ff', text: '#cccccc', 'border-strong': '#ffffff40' } }),
  ],
  [
    'guard-grey',
    file({
      name: 'Grey',
      roles: {
        background: '#808080',
        text: '#7f7f7f',
        'text-muted': '#7a7a7a',
        danger: '#ff0000',
        warning: '#ffff00',
        success: '#00ff00',
      },
    }),
  ],
  [
    'guard-black',
    file({
      name: 'Black',
      roles: { background: '#000000', surface: '#000000', danger: '#330000', success: '#003300' },
    }),
  ],
  [
    'guard-white',
    file({
      name: 'White',
      roles: { background: '#ffffff', 'surface-raised': '#ffffff', warning: '#ffee88', danger: '#ffaaaa' },
    }),
  ],
  ['guard-translucent-background', file({ name: 'Veil', roles: { background: '#00000080', surface: '#20202080' } })],
];

const themeFiles = SAMPLES.map(([label, source]) => {
  const read = parseThemeFile(source);
  if (!read.ok) return { label, source, error: read.error };
  return {
    label,
    source,
    theme: { name: read.theme.name, appearance: read.theme.appearance ?? null, roles: read.theme.roles },
    warnings: read.warnings,
    resolved: Object.fromEntries(MODES.map((mode) => [mode, resolved(read.theme, mode)])),
  };
});

process.stdout.write(
  JSON.stringify({
    presets: THEME_PRESETS.map(({ id, name, source }) => ({ id, name, source })),
    cases,
    themeFiles,
  })
);
