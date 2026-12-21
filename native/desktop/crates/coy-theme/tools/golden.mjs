#!/usr/bin/env node
// Writes the goldens the theme builder is checked against (tests/golden): what Chromium, Mixdog's renderer, computes
// for every token, with no theme and under each of the 15 presets, in both modes.
//
// 1. Mixdog's own TypeScript (native/desktop/assets/theme/reference, run by reference.mts through the repository's tsx)
//    resolves each preset for each mode and gives the declarations it paints.
// 2. Chromium loads the two token sheets and those declarations, with the root attributes Mixdog set
//    (data-mixdog-theme, and data-mixdog-user-theme while a theme is on).
// 3. Every custom property the root selectors declare (the token sheets' `:root` and light block, and the theme's
//    own) is read from the root. A custom property's computed value is text, so each is also applied to probe
//    elements and read back as Chromium computes it: `color` for a colour, `width` (`margin-left` when negative) for a
//    length, a registered <number> property for a number. A value counts as a colour or length only when it computes
//    the same under two font sizes, two inherited colours and two viewport sizes; otherwise (currentColor, em, vh) it
//    stays text, as does anything else.
// 4. Writes tests/golden/<case>-<mode>.json, plus presets.json (the presets as the reference exports them),
//    theme-files.json (how the reference reads and resolves sample theme files) and sources.json (a fingerprint of
//    each asset the goldens were written from, so a test fails once an upstream merge changes one until this runs
//    again and what changed is ported).
//
// Usage: node crates/coy-theme/tools/golden.mjs (from native/desktop; the output does not depend on where it runs).
import { spawnSync } from 'node:child_process';
import { readFileSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const TOOLS = dirname(fileURLToPath(import.meta.url));
const CRATE = resolve(TOOLS, '..');
const DESKTOP = resolve(CRATE, '..', '..');
const REPOSITORY = resolve(DESKTOP, '..', '..');
const THEME = join(DESKTOP, 'assets', 'theme');
const GOLDEN = join(CRATE, 'tests', 'golden');
const MODES = ['dark', 'light'];

// The root selectors that declare tokens: the token sheets' two, and the two a theme's declarations sit on
// (theme-tokens.ts; the second stepped aside under a skin, which Coy does not have).
const ROOT_SELECTORS = [
  ':root',
  ':root[data-mixdog-theme="light"]',
  ':root[data-mixdog-user-theme][data-mixdog-theme]',
  ':root[data-mixdog-user-theme][data-mixdog-theme]:not([data-mixdog-skin])',
];
// Two contexts a context-free value computes the same in.
const CONTEXTS = [
  { fontSize: '10px', color: 'rgb(1, 2, 3)' },
  { fontSize: '20px', color: 'rgb(4, 5, 6)' },
];
// Far apart, so a viewport length clamped by min() or max() (the side sheet's width) still moves between them.
const VIEWPORTS = [
  { width: 200, height: 150 },
  { width: 1700, height: 1300 },
];

// The assets the goldens depend on, under native/desktop/assets/theme.
const SOURCES = [
  'css/01-tokens.css',
  'css/ui-tokens.css',
  'reference/reading-surfaces.ts',
  'reference/skin-color.ts',
  'reference/theme-file.ts',
  'reference/theme-presets.ts',
  'reference/theme-tokens.ts',
  'schema/mixdog-theme/v1.json',
];

/** 64-bit FNV-1a of a file's bytes, as hex (the Rust test computes the same). */
function fingerprint(path) {
  let hash = 0xcbf29ce484222325n;
  for (const byte of readFileSync(path)) hash = ((hash ^ BigInt(byte)) * 0x100000001b3n) & 0xffffffffffffffffn;
  return hash.toString(16).padStart(16, '0');
}

function reference() {
  const tsx = pathToFileURL(createRequire(join(REPOSITORY, 'package.json')).resolve('tsx/esm')).href;
  const shims = pathToFileURL(join(TOOLS, 'shims', 'register.mjs')).href;
  const run = spawnSync(process.execPath, ['--import', tsx, '--import', shims, join(TOOLS, 'reference.mts')], {
    encoding: 'utf8',
    maxBuffer: 1 << 28,
  });
  if (run.status !== 0) throw new Error(`reference.mts failed (${run.status}):\n${run.stderr}`);
  return JSON.parse(run.stdout);
}

function pageHtml(mode, themeId, style) {
  const sheets = ['01-tokens.css', 'ui-tokens.css'].map((name) => readFileSync(join(THEME, 'css', name), 'utf8'));
  const attributes = [`data-mixdog-theme="${mode}"`, ...(themeId ? [`data-mixdog-user-theme="${themeId}"`] : [])];
  const styles = sheets.map((sheet) => `<style>${sheet}</style>`).join('');
  const theme = style ? `<style id="mixdog-user-theme">${style}</style>` : '';
  return `<!DOCTYPE html><html ${attributes.join(' ')}><head><meta charset="utf-8">${styles}${theme}</head><body></body></html>`;
}

/** In the page: every root token's computed text, how CSS would take it, and what probes compute from it. */
function collect({ selectors, contexts }) {
  // Two number probes with different initial values: a value they both compute to is a valid <number>.
  for (const [name, initialValue] of [
    ['--coy-number-a', '-1.5'],
    ['--coy-number-b', '-2.5'],
  ]) {
    try {
      CSS.registerProperty({ name, syntax: '<number>', inherits: false, initialValue });
    } catch {
      // Registered for this document already.
    }
  }
  const names = new Set();
  for (const sheet of document.styleSheets) {
    for (const rule of sheet.cssRules) {
      if (!(rule instanceof CSSStyleRule)) continue;
      if (!rule.selectorText.split(',').some((selector) => selectors.includes(selector.trim()))) continue;
      for (const property of rule.style) if (property.startsWith('--')) names.add(property);
    }
  }
  document.body.replaceChildren();
  const hosts = contexts.map(({ fontSize, color }) => {
    const host = document.createElement('div');
    Object.assign(host.style, { fontSize, color });
    document.body.append(host);
    return host;
  });
  const root = getComputedStyle(document.documentElement);
  const tokens = {};
  for (const name of [...names].sort()) {
    const css = root.getPropertyValue(name);
    const probes = hosts.map((host) => {
      const probe = document.createElement('div');
      probe.style.display = 'none';
      for (const property of ['color', 'width', 'margin-left', '--coy-number-a', '--coy-number-b']) {
        probe.style.setProperty(property, `var(${name})`);
      }
      host.append(probe);
      const computed = getComputedStyle(probe);
      return {
        color: computed.color,
        width: computed.width,
        margin: computed.marginLeft,
        a: computed.getPropertyValue('--coy-number-a'),
        b: computed.getPropertyValue('--coy-number-b'),
      };
    });
    tokens[name] = {
      css,
      color: CSS.supports('color', css),
      width: CSS.supports('width', css),
      margin: CSS.supports('margin-left', css),
      probes,
    };
  }
  return tokens;
}

const round = (value) => Math.round(value * 1e6) / 1e6 + 0;

/** A computed colour (rgb(), rgba() or color(srgb …)) as straight-alpha channels from 0 to 1. */
function channels(text) {
  const legacy = /^rgba?\(([^)]*)\)$/.exec(text);
  if (legacy) {
    const [r, g, b, a = 1] = legacy[1].split(',').map((part) => Number(part.trim()));
    return [r / 255, g / 255, b / 255, a].map(round);
  }
  const srgb = /^color\(srgb ([^/)]*)(?:\/([^)]*))?\)$/.exec(text);
  if (srgb) {
    const [r, g, b] = srgb[1].trim().split(/\s+/).map(Number);
    return [r, g, b, srgb[2] === undefined ? 1 : Number(srgb[2].trim())].map(round);
  }
  throw new Error(`unexpected computed colour ${text}`);
}

const PX = /^-?\d*\.?\d+(e[+-]?\d+)?px$/;

/** A token's kind and value from what the two viewports measured. */
function classify(name, measured) {
  const [first, second] = measured;
  const { css } = first;
  const probes = [...first.probes, ...second.probes];
  const same = (read) => probes.every((probe) => read(probe) === read(probes[0]));
  if (first.color && same((probe) => probe.color)) return { css, kind: 'color', value: channels(probes[0].color) };
  const length = first.width ? 'width' : first.margin ? 'margin' : null;
  if (length && same((probe) => probe[length]) && PX.test(probes[0][length])) {
    return { css, kind: 'length', value: Number.parseFloat(probes[0][length]) };
  }
  if (probes[0].a !== '' && same((probe) => probe.a) && probes.every((probe) => probe.a === probe.b)) {
    const value = Number(probes[0].a);
    if (!Number.isFinite(value)) throw new Error(`${name}: the number probe read ${probes[0].a}`);
    return { css, kind: 'number', value };
  }
  if (first.css !== second.css) throw new Error(`${name} reads differently in two viewports`);
  return { css, kind: 'raw', value: css };
}

/** JSON with every array or object that fits on a line of 120 written on one. */
function compact(value, indent = '') {
  const inline = JSON.stringify(value);
  if (typeof value !== 'object' || value === null || indent.length + inline.length <= 120) return inline;
  const inner = `${indent}  `;
  const items = Array.isArray(value)
    ? value.map((item) => `${inner}${compact(item, inner)}`)
    : Object.entries(value).map(([key, item]) => `${inner}${JSON.stringify(key)}: ${compact(item, inner)}`);
  const [open, close] = Array.isArray(value) ? ['[', ']'] : ['{', '}'];
  return `${open}\n${items.join(',\n')}\n${indent}${close}`;
}

/** One golden file's text: one line per painted declaration, adjustment and token. */
function caseText(golden) {
  const list = (items, indent) => items.map((item, at) => `${indent}${item}${at + 1 < items.length ? ',' : ''}`);
  const tokens = Object.entries(golden.tokens).map(
    ([name, token]) => `${JSON.stringify(name)}: ${JSON.stringify(token)}`
  );
  return [
    '{',
    `  "case": ${JSON.stringify(golden.case)},`,
    `  "mode": ${JSON.stringify(golden.mode)},`,
    `  "theme": ${JSON.stringify(golden.theme)},`,
    '  "painted": [',
    ...list(
      golden.painted.map((pair) => JSON.stringify(pair)),
      '    '
    ),
    '  ],',
    '  "adjustments": [',
    ...list(
      golden.adjustments.map((adjustment) => JSON.stringify(adjustment)),
      '    '
    ),
    '  ],',
    `  "unset": ${JSON.stringify(golden.unset)},`,
    '  "tokens": {',
    ...list(tokens, '    '),
    '  }',
    '}',
    '',
  ].join('\n');
}

async function main() {
  const { presets, cases, themeFiles } = reference();
  const { chromium } = createRequire(import.meta.url)('playwright');
  const browser = await chromium.launch();
  try {
    const page = await browser.newPage();
    for (const testCase of cases) {
      for (const mode of MODES) {
        const resolved = testCase.modes[mode];
        // A preset follows the app's mode; a single-appearance theme would bring its own.
        const appearance = resolved?.mode ?? mode;
        await page.setViewportSize(VIEWPORTS[0]);
        await page.setContent(pageHtml(appearance, testCase.theme, resolved?.style ?? ''));
        const measured = [];
        for (const viewport of VIEWPORTS) {
          await page.setViewportSize(viewport);
          measured.push(await page.evaluate(collect, { selectors: ROOT_SELECTORS, contexts: CONTEXTS }));
        }
        const tokens = {};
        const unset = [];
        for (const name of Object.keys(measured[0])) {
          if (measured[0][name].css === '') unset.push(name);
          else
            tokens[name] = classify(
              name,
              measured.map((reading) => reading[name])
            );
        }
        for (const [token] of resolved?.painted ?? []) {
          if (!(token in tokens) && !unset.includes(token))
            throw new Error(`${testCase.case}: ${token} is painted but not read`);
        }
        const golden = {
          case: testCase.case,
          mode,
          theme: testCase.theme,
          painted: resolved?.painted ?? [],
          adjustments: resolved?.adjustments ?? [],
          unset,
          tokens,
        };
        writeFileSync(join(GOLDEN, `${testCase.case}-${mode}.json`), caseText(golden));
        console.log(`${testCase.case}-${mode}: ${Object.keys(tokens).length} tokens`);
      }
    }
  } finally {
    await browser.close();
  }
  writeFileSync(join(GOLDEN, 'presets.json'), `${JSON.stringify(presets, null, 2)}\n`);
  const files = themeFiles.map((entry) => {
    if (!entry.resolved) return entry;
    const resolved = Object.fromEntries(
      Object.entries(entry.resolved).map(([mode, { mode: own, painted, adjustments }]) => [
        mode,
        { mode: own, painted, adjustments },
      ])
    );
    return { ...entry, resolved };
  });
  writeFileSync(join(GOLDEN, 'theme-files.json'), `${compact(files)}\n`);
  const sources = Object.fromEntries(SOURCES.map((source) => [source, fingerprint(join(THEME, source))]));
  writeFileSync(join(GOLDEN, 'sources.json'), `${JSON.stringify(sources, null, 2)}\n`);
  console.log(`presets.json: ${presets.length} presets; theme-files.json: ${files.length} files`);
}

await main();
