// Run from native/desktop: node crates/coy-i18n/tools/plural-golden.mjs
import { mkdirSync, writeFileSync } from 'node:fs';

const tags = ['en', 'ko', 'ja', 'zh-CN', 'zh-TW', 'es', 'fr', 'de', 'it', 'pt-BR', 'ru', 'vi'];
if (Intl.PluralRules.supportedLocalesOf(tags).length !== tags.length) throw new Error('Use Node with full ICU data');

// One character per integer. Keep the full category list as well: Russian
// needs `other` in its catalog even though no integer selects that category.
const codes = { zero: '0', one: '1', two: '2', few: 'f', many: 'm', other: '*' };
const golden = {};
for (const tag of tags) {
  const rules = new Intl.PluralRules(tag);
  const samples = (start, step, length) => Array.from({ length }, (_, i) => codes[rules.select(start + i * step)]).join('');
  golden[tag] = {
    categories: rules.resolvedOptions().pluralCategories.sort(),
    units: samples(0, 1, 2001),
    ten_thousands: samples(10_000, 10_000, 1000),
  };
}
const dir = new URL('../tests/golden/', import.meta.url);
mkdirSync(dir, { recursive: true });
writeFileSync(new URL('plurals.json', dir), `${JSON.stringify(golden, null, 2)}\n`);
console.log(`Wrote ${tags.length} locales × 3001 counts to tests/golden/plurals.json`);
