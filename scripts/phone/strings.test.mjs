import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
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
    // `Message` and `{{count}} questions` are French too.
    assert.ok(same.length <= 4, `${language}: ${same.join(', ')}`);
  }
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
  assert.ok(core.counted.length >= 27 && core.named.length >= 49 && core.ofTool.length >= 14, 'headers');
  assert.ok(core.results.length >= 24 && core.states.length >= 13, 'outcomes');
  assert.ok(core.phrases.length >= 70 && core.sentences.length >= 30, 'notices and failures');
  assert.ok(core.phrases.some(({ code, when }) => code === 'acp-images-not-sent' && when.length === 2));
  assert.ok(core.failureReasons.length >= 13 && core.routeReasons.length >= 9, 'reasons');
});
