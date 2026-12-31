import assert from 'node:assert/strict';
import { readdirSync, readFileSync } from 'node:fs';
import { join, sep } from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { collect, files, LANGUAGES, placeholders, renamed, resource } from './strings.mjs';

const written = files();
const strings = Object.entries(LANGUAGES).map(([language, { folder }]) => {
  const xml = written.get(
    [...written.keys()].find((path) =>
      path.includes(`/${folder}/strings.xml`.replaceAll('/', path.includes('\\') ? '\\' : '/'))
    )
  );
  const single = [...xml.matchAll(/<string name="(\w+)">(.*)<\/string>/g)].map(([, name, text]) => [name, [text]]);
  const plural = [...xml.matchAll(/<plurals name="(\w+)">([\s\S]*?)<\/plurals>/g)].map(([, name, items]) => [
    name,
    [...items.matchAll(/<item quantity="\w+">(.*)<\/item>/g)].map(([, text]) => text),
  ]);
  return [language, new Map([...single, ...plural])];
});
const english = strings.find(([language]) => language === 'en')[1];

test('what is in the app is what the script makes of its sources', () => {
  for (const [path, content] of written) {
    assert.ok(readFileSync(path, 'utf8') === content, `${path} is stale: run node scripts/phone/strings.mjs`);
  }
});

test('every language has every string, and gives it the same names', () => {
  const arguments_ = (text) => [...new Set(text.match(/%\d\$[ds]/g) ?? [])].sort().join(' ');
  for (const [language, texts] of strings) {
    assert.deepEqual([...texts.keys()].sort(), [...english.keys()].sort(), language);
    for (const [name, forms] of texts) {
      // English has a form for one thing that need not say how many.
      const meant = arguments_(english.get(name).at(-1));
      const said = language === 'en' ? [forms.at(-1)] : forms;
      for (const text of said) assert.equal(arguments_(text), meant, `${language}: ${name}: ${text}`);
      for (const text of forms)
        assert.ok(text.trim() && !text.includes('{{'), `${language}: ${name} is empty or has a name left`);
    }
  }
});

test('no language was left in English', () => {
  const own = Object.keys(
    JSON.parse(readFileSync(new URL('../../native/phone/android/words/en.json', import.meta.url), 'utf8'))
  );
  for (const [language, texts] of strings.filter(([language]) => language !== 'en')) {
    const same = own.filter((name) => texts.get(name).join() === english.get(name).join());
    // `Message`, `Photos`, `Documents` and `{{count}} questions` are French too.
    assert.ok(same.length <= 6, `${language}: ${same.join(', ')}`);
  }
});

test('no text begins with the context that its key has for whoever translates it', () => {
  assert.deepEqual(
    ['deny', 'todo_stopped'].map((name) => english.get(name)[0]),
    ['Deny', 'Stopped']
  );
});

test('the app calls a conversation by one word', () => {
  // What the core tells of its sessions stays in the desktop's words (`core_…`).
  const words = { en: /\bsessions?\b/i, de: /Sitzung/i, ko: /\uc138\uc158/, ja: /\u30bb\u30c3\u30b7\u30e7\u30f3/ };
  for (const [language, word] of Object.entries(words)) {
    const texts = strings.find(([other]) => other === language)[1];
    const said = [...texts].filter(
      ([name, forms]) => !name.startsWith('core_') && forms.some((text) => word.test(text))
    );
    assert.deepEqual(said, [], language);
  }
});

test('nobody is told to try again with a computer that is too old', () => {
  // Where trying again helps, the sentence for it is the last one: this one must not end like that.
  for (const [language, texts] of strings) {
    const [old, other] = ['file_too_old', 'file_protocol'].map((name) => [...texts.get(name)[0]].reverse());
    const alike = old.findIndex((letter, at) => letter !== other[at]);
    assert.ok(alike >= 0 && alike <= 5, `${language}: ${texts.get('file_too_old')}`);
  }
});

// Several facts in a line stand apart by space, by ink or by an icon (`ui/parts/Facts.kt`), not by middle dots: the owner's wish of
// 2026-12-25. Where there is one text and nothing else, `Resources.listed` has a comma.
test('no middle dot stands between two facts', () => {
  const phone = fileURLToPath(new URL('../../native/phone/', import.meta.url));
  // The only places that have one, and why.
  const allowed = [
    // The core joins its lines with it, and they are taken apart there: by the app those of a tool's call and the sentences, by the
    // library those of a quiet line.
    'CoreText.kt: private const val DOT = " \\u00b7 "',
    'rows.rs: const WIRE: &str = " \\u{b7} ";',
  ];
  const sources = readdirSync(phone, { recursive: true }).filter((path) => {
    const folders = path.split(sep);
    const product = !folders.some((folder) =>
      ['build', 'target', 'test', 'androidTest', 'tests', 'tests.rs'].includes(folder)
    );
    return product && folders.includes('src') && /\.(kt|rs)$/.test(path);
  });
  assert.ok(sources.length > 100, `the search finds the sources: ${sources.length}`);
  const found = sources.flatMap((path) => {
    // A comment may say what the core writes. An address in a string has two slashes, too.
    const code = readFileSync(join(phone, path), 'utf8').replace(
      /("""[\s\S]*?"""|"(?:\\.|[^"\\])*"|'(?:\\[^']+|[^'\\\n])')|\/\/[^\n]*|\/\*[\s\S]*?\*\//g,
      (_, literal) => literal ?? ''
    );
    const dotted = code.split('\n').filter((line) => /\u00b7|\\u00b7|\\u\{0*b7\}|middleDot/i.test(line));
    return dotted.map((line) => `${path.split(sep).at(-1)}: ${line.trim()}`);
  });
  assert.deepEqual(found.sort(), allowed, 'facts are shown with `Facts`, and listed with `listed`');

  // The phone's own words, and what it takes from the desktop's catalogs. Within a word the dot is spelling.
  const texts = Object.keys(LANGUAGES).map((language) => [
    `words/${language}.json`,
    readFileSync(join(phone, 'android', 'words', `${language}.json`), 'utf8'),
  ]);
  for (const [name, text] of [...texts, ...written]) {
    const dotted = text.split('\n').filter((line) => /\s\u00b7|\u00b7\s|\\u00b7/i.test(line));
    assert.deepEqual(dotted, [], `${name}: give it a string of the phone's own, or take its facts apart`);
  }
});

test('a text is written as Android reads it', () => {
  assert.equal(
    resource("it's {{count}} of {{name}} <b> & 5%", ['name', 'count']),
    "it\\'s %2$d of %1$s &lt;b> &amp; 5%%"
  );
  assert.equal(resource('100% "x"\n', []), '100% \\"x\\"\\n');
  assert.equal(resource('@you?', []), '\\@you?');
  assert.throws(() => resource('{{other}}', ['name']), /\{\{other\}\} is not in the English/);
  assert.deepEqual(placeholders('{{a}} {{ b }} {{a}}'), ['a', 'b']);
});

test('upstream names the program it was written for', () => {
  assert.equal(renamed('Mixdog이 Mixdog을 Mixdog'), 'Coy가 Coy를 Coy');
});

test('the tables of the desktop are found, and a change of their shape is noticed', () => {
  const { core } = collect();
  assert.ok(core.counted.length >= 24 && core.named.length >= 52 && core.ofTool.length >= 14, 'headers');
  assert.ok(core.conducts.length >= 12, 'agents and tasks');
  assert.ok(core.results.length >= 24 && core.states.length >= 13, 'outcomes');
  assert.ok(core.phrases.length >= 70 && core.sentences.length >= 30, 'notices and failures');
  assert.ok(core.phrases.some(({ code, when }) => code === 'acp-images-not-sent' && when.length === 2));
  assert.ok(core.failureReasons.length >= 13 && core.routeReasons.length >= 9, 'reasons');
});

test('a question about going back and the reasons for files left behind reach the phone', () => {
  const table = [...written].find(([path]) => path.endsWith('SettingWords.kt'))[1];
  for (const key of ['Undo the files too', 'Changed by hand', 'Turn {{number}}'])
    assert.ok(table.includes(`"${key}" to R.string.`), key);
  assert.ok(table.includes('"Partly undone, and {{count}} files were left as they are" to R.plurals.'));
});
