#!/usr/bin/env node
// Writes the Android app's strings (native/phone/android, `res/values*/strings.xml`) in all its languages, and the tables that
// find a string for what the core says in English (`words/CoreWords.kt`).
//   words/shared.json   what the desktop says too: the app's name for a string, and the key of the desktop's catalogs
//   words/<lang>.json   what only the phone says; en.json is the one the others follow
//   and the tables in the desktop's own sources, for the headers of tools, the ends of turns and the notices.
// So the phone and the desktop call the same thing by the same words, and a string that the desktop changes changes here too.
// Usage: node scripts/phone/strings.mjs [--check]
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '..', '..');
const APP = join(ROOT, 'native', 'phone', 'android');
const DESKTOP = join(ROOT, 'native', 'desktop');
const CATALOGS = join(DESKTOP, 'assets', 'i18n');

/** The languages by the names of their catalogs: the folder of the resources, and the tag that Android's settings show. */
export const LANGUAGES = {
  en: { folder: 'values', tag: 'en' },
  de: { folder: 'values-de', tag: 'de' },
  es: { folder: 'values-es', tag: 'es' },
  fr: { folder: 'values-fr', tag: 'fr' },
  it: { folder: 'values-it', tag: 'it' },
  ja: { folder: 'values-ja', tag: 'ja' },
  ko: { folder: 'values-ko', tag: 'ko' },
  // Without the country, so that Portugal gets it too and not English.
  'pt-BR': { folder: 'values-pt', tag: 'pt-BR' },
  ru: { folder: 'values-ru', tag: 'ru' },
  vi: { folder: 'values-vi', tag: 'vi' },
  // By script, so that Singapore and Hong Kong each get the one they read.
  'zh-CN': { folder: 'values-b+zh+Hans', tag: 'zh-Hans' },
  'zh-TW': { folder: 'values-b+zh+Hant', tag: 'zh-Hant' },
};

/** The kinds of number that a whole number can be in a language: Android asks for these. */
const PLURALS = {
  en: ['one', 'other'],
  de: ['one', 'other'],
  es: ['one', 'many', 'other'],
  fr: ['one', 'many', 'other'],
  it: ['one', 'many', 'other'],
  ja: ['other'],
  ko: ['other'],
  'pt-BR': ['one', 'many', 'other'],
  ru: ['one', 'few', 'many', 'other'],
  vi: ['other'],
  'zh-CN': ['other'],
  'zh-TW': ['other'],
};

const json = (path) => JSON.parse(readFileSync(path, 'utf8'));

/** Upstream's strings call the program by its old name. What follows it in Korean goes by its last sound (`renamed` in coy-i18n). */
export function renamed(text) {
  return text
    .replaceAll('Mixdog을', 'Coy를')
    .replaceAll('Mixdog은', 'Coy는')
    .replaceAll('Mixdog이면', 'Coy이면')
    .replaceAll('Mixdog이', 'Coy가')
    .replaceAll('Mixdog', 'Coy');
}

/** The desktop's catalog of a language as `coy-i18n` puts it together, and that of English with its singulars. */
function catalog(language) {
  const rename = (entries) => Object.entries(entries).map(([key, text]) => [renamed(key), renamed(text)]);
  if (language !== 'en') {
    const own = json(join(CATALOGS, 'coy', `${language}.json`));
    return new Map([...rename(json(join(CATALOGS, 'locales', `${language}.json`))), ...Object.entries(own)]);
  }
  const source = readFileSync(join(DESKTOP, 'crates', 'coy-i18n', 'src', 'catalog.rs'), 'utf8');
  const labels = literals(between(source, 'const CONTEXT_KEYS: &[&str] = &[', '];')).map((key) => [
    key,
    key.slice(key.indexOf(': ') + 2),
  ]);
  // The few that are said in other words than their key has.
  const said = [
    ...source.matchAll(/english\.insert\(\s*("(?:[^"\\]|\\.)*")\.into\(\),\s*("(?:[^"\\]|\\.)*")\.into\(\)/g),
  ];
  const english = new Map([...labels, ...said.map(([, key, text]) => [literals(key)[0], literals(text)[0]])]);
  const counted = literals(between(source, 'for (key, singular) in [', '] {'));
  const own = counted.flatMap((key, at) => (at % 2 ? [] : [[key, counted[at + 1]]]));
  for (const [key, singular] of [...rename(json(join(CATALOGS, 'ui-plurals.json'))), ...own]) {
    english.set(`${key}_one`, singular);
    english.set(`${key}_other`, english.get(key) ?? key);
  }
  return english;
}

function between(source, start, end) {
  const from = source.indexOf(start);
  if (from < 0) throw new Error(`${start} is not in the desktop's sources any more`);
  return source.slice(from + start.length, source.indexOf(end, from + start.length));
}

/** The string literals of a piece of Rust. A long one goes on in the next line after a backslash. */
function literals(source) {
  return [...source.matchAll(/"((?:[^"\\]|\\.)*)"/gs)].map(([, text]) =>
    text
      .replace(/\\\r?\n\s*/g, '')
      .replace(/\\u\{([0-9a-f]+)\}/g, (_, code) => String.fromCodePoint(Number.parseInt(code, 16)))
      .replace(/\\(.)/g, '$1')
  );
}

/** What stands in `{{…}}`, each once, in the order of the text. */
export function placeholders(text) {
  return [...new Set([...text.matchAll(/\{\{\s*(\w+)\s*\}\}/g)].map(([, name]) => name))];
}

/** A text as Android's resources write it. `names`: the arguments of its formatting, in the order in which the app gives them. */
export function resource(text, names) {
  const strange = placeholders(text).filter((name) => !names.includes(name));
  if (strange.length) throw new Error(`{{${strange[0]}}} is not in the English of: ${text}`);
  const formatted = names.length ? text.replaceAll('%', '%%') : text;
  return formatted
    .replace(/\{\{\s*(\w+)\s*\}\}/g, (_, name) => `%${names.indexOf(name) + 1}$${name === 'count' ? 'd' : 's'}`)
    .replaceAll('\\', '\\\\')
    .replaceAll("'", "\\'")
    .replaceAll('"', '\\"')
    .replaceAll('\n', '\\n')
    .replaceAll('&', '&amp;')
    .replaceAll('<', '&lt;')
    .replace(/^[@?]/, '\\$&');
}

/** The app's name for a string that it is not given one for. */
function named(key) {
  const words = key
    .replace(/\{\{\s*(\w+)\s*\}\}/g, ' $1 ')
    .toLowerCase()
    .match(/[a-z0-9]+/g);
  return `core_${words.slice(0, 9).join('_')}`;
}

/** The tables that the desktop words the core's English with, read from its sources. */
function tables() {
  const words = readFileSync(join(DESKTOP, 'crates', 'coy-desktop', 'src', 'tool_words.rs'), 'utf8');
  const notices = readFileSync(join(DESKTOP, 'crates', 'coy-desktop', 'src', 'notices.rs'), 'utf8');
  const errors = readFileSync(
    join(ROOT, 'native', 'core', 'crates', 'mixdog-view-model', 'src', 'errors', 'error_presentation.rs'),
    'utf8'
  ).split('#[cfg(test)]')[0];
  const rowsOf = readFileSync(join(DESKTOP, 'crates', 'coy-presentation', 'src', 'rows.rs'), 'utf8');
  const waysOn = readFileSync(join(DESKTOP, 'crates', 'coy-presentation', 'src', 'ways_on.rs'), 'utf8');
  const table = (source, name) => between(source, `const ${name}: `, '\n];').replace(/^[^=]*= \[/, '');
  const rows = (source, name, width) => {
    const all = literals(table(source, name));
    if (!all.length || all.length % width) throw new Error(`${name} does not read as rows of ${width}`);
    return Array.from({ length: all.length / width }, (_, row) => all.slice(row * width, (row + 1) * width));
  };
  const counted = [...table(words, 'COUNTED').matchAll(/(looked|acted)\(([^)]*)\)/g)].map(([, how, args]) => {
    const [active, done, noun, many, one] = literals(args);
    return { active, done, noun, many, one, koreanCountsOne: how === 'looked' };
  });
  const phrases = [
    ...table(notices, 'PHRASES').matchAll(/\(\s*"([^"]+)",\s*&\[(.*?)\],\s*("(?:[^"\\]|\\.)*"),?\s*\)/gs),
  ];
  const pairs = (source, from, to) =>
    [...between(source, from, to).matchAll(/((?:"[^"]*"\s*\|?\s*)+)=> "([^"]*)"/g)].flatMap(([, names, key]) =>
      literals(names).map((name) => [name, key])
    );
  return {
    counted,
    named: rows(words, 'NAMED', 4).map(([active, done, noun, name]) => ({ active, done, noun, name })),
    ofTool: rows(words, 'OF_TOOL', 2),
    conducts: rows(words, 'CONDUCTS', 1),
    results: rows(words, 'RESULTS', 2),
    states: rows(words, 'STATES', 2),
    phrases: phrases.map(([, code, when, phrase]) => {
      const conditions = literals(when);
      return {
        code,
        when: Array.from({ length: conditions.length / 2 }, (_, at) => conditions.slice(at * 2, at * 2 + 2)),
        phrase: literals(phrase)[0],
      };
    }),
    routeReasons: pairs(notices, 'fn route_reason', '\n}'),
    failureReasons: pairs(notices, 'fn failure_reason', '\n}'),
    // The sentences of the failures that have one. What is not in the catalogs is English on the desktop too.
    sentences: [
      ...new Set(
        [
          ...literals(errors.replace(/^\s*\/\/.*$/gm, '')),
          ...literals(table(rowsOf, 'POLICY_COPY')),
          ...literals(table(waysOn, 'PASSING')).map((text) => `${text}.`),
        ].filter((text) => /^[A-Z].* .*\.$/.test(text) && !text.includes('{}'))
      ),
    ],
  };
}

/** Everything else that the words of a tool need, by the app's own names for it. */
const CORE = {
  core_times: '{{label}} ×{{count}}',
  core_mcp_tool: 'MCP tool use',
  core_mcp_server: 'MCP {{value0}}',
  core_call_tool: 'Call tool',
  core_agent_replies: '{{count}} agent replies',
  core_tool_description: 'Tool description',
  core_hand_off: 'Hand off to user',
  core_tool_loading: 'Tool loading',
  core_loaded: 'Loaded {{name}}',
  core_background_task: 'Background task',
  core_background_output: 'Background task output',
  core_page: 'Page {{page}}',
  core_exit: 'Exit {{code}}',
  core_no_output: 'No output',
  core_no_results: 'No results',
  core_completed: 'Completed',
  core_in_files: '{{matches}} in {{files}}',
  core_provider_wait: 'The provider asked to wait {{wait}} before retrying.',
  core_route_unavailable: 'unavailable',
  core_hook_refuses: 'What it was asked about is refused until it works.',
  core_hook_passed_over: 'Coy went on without it.',
  core_hook_said: 'The hook said: {{said}}',
};

/** The keys carried by Say come from both shared tables. */
export function settingKeys() {
  return [...new Set([...keysOf('settings'), ...keysOf('rewind')])];
}

function keysOf(folder) {
  const source = readFileSync(join(DESKTOP, 'crates', 'coy-presentation', 'src', folder, 'words.rs'), 'utf8');
  const table = between(source, 'keys! {', '\n}');
  const keys = literals(table);
  if (!keys.length || keys.length !== table.match(/=>/g)?.length || new Set(keys).size !== keys.length)
    throw new Error(`each entry in ${folder} needs one distinct catalog key`);
  return keys;
}

/** All strings: the app's name, the key in the desktop's catalogs or the text of the phone's own, and what they are given. */
export function collect(core = tables()) {
  const strings = new Map();
  const byKey = new Map();
  const add = (name, key) => {
    if (strings.has(name)) throw new Error(`two strings are called ${name}`);
    strings.set(name, { key, names: placeholders(key) });
    byKey.set(key, name);
  };
  const english = json(join(APP, 'words', 'en.json'));
  for (const [name, text] of Object.entries(english)) {
    const names = placeholders(typeof text === 'string' ? text : text.other);
    if (typeof text !== 'string' && names[0] !== 'count') throw new Error(`${name}: the count comes first`);
    strings.set(name, { own: true, names });
  }
  for (const [name, key] of Object.entries(json(join(APP, 'words', 'shared.json')))) add(name, key);
  for (const [name, key] of Object.entries(CORE)) if (!byKey.has(key)) add(name, key);
  const shared = (key) => {
    if (!byKey.has(key)) {
      let name = named(key);
      for (let more = 2; strings.has(name); more++) name = `${named(key)}_${more}`;
      add(name, key);
    }
    return byKey.get(key);
  };
  const known = catalog('ko');
  const sentences = core.sentences.flatMap((text) => {
    // The catalogs have some sentences without their full stop.
    const key = [text, text.slice(0, -1)].find((it) => known.has(it));
    return key ? [[text, shared(key)]] : [];
  });
  const settings = settingKeys().map((key) => [key, shared(key)]);
  return {
    strings,
    settings,
    core: {
      ...core,
      counted: core.counted.map((row) => ({ ...row, many: shared(row.many), one: shared(row.one) })),
      named: core.named.map((row) => ({ ...row, name: shared(row.name) })),
      ofTool: core.ofTool.map(([tool, key]) => [tool, shared(key)]),
      conducts: core.conducts.map(([key]) => [key, shared(key)]),
      results: core.results.map(([noun, key]) => [noun, shared(key)]),
      states: core.states.map(([word, key]) => [word, shared(key)]),
      phrases: core.phrases.map((row) => ({ ...row, names: placeholders(row.phrase), phrase: shared(row.phrase) })),
      routeReasons: core.routeReasons.map(([reason, key]) => [reason, shared(key)]),
      failureReasons: core.failureReasons.map(([reason, key]) => [reason, shared(key)]),
      sentences,
    },
    /** The name of a string of the core's by its key, for the few that the app's code asks for. */
    nameOf: (key) => byKey.get(key),
  };
}

/** The forms of a string in a language: `{ other }` alone for one that does not count. */
function forms(language, { key, own }, name, words, texts, plural) {
  if (own) {
    const text = words[name];
    if (text === undefined) throw new Error(`${language}: ${name} is missing`);
    return typeof text === 'string' ? { text } : { ...text };
  }
  const whole = texts.get(key) ?? (language === 'en' ? key : undefined);
  const kinds = PLURALS[language]
    .map((kind) => [kind, texts.get(`${key}_${kind}`)])
    .filter(([, text]) => text !== undefined);
  if (!plural) {
    if (whole === undefined) throw new Error(`${language}: the catalogs do not have "${key}"`);
    return { text: whole };
  }
  const found = Object.fromEntries(kinds);
  found.other ??= whole;
  if (found.other === undefined) throw new Error(`${language}: the catalogs do not have "${key}"`);
  return found;
}

const HEAD =
  "Made by scripts/phone/strings.mjs from native/phone/android/words and the desktop's catalogs. Change those, not this.";

/** All files that this script writes: path and content. */
export function files() {
  const { strings, core, settings } = collect();
  const english = catalog('en');
  const plural = (string, name) =>
    string.own ? typeof json(join(APP, 'words', 'en.json'))[name] !== 'string' : english.has(`${string.key}_one`);
  const counts = new Map([...strings].map(([name, string]) => [name, plural(string, name)]));
  const out = new Map();
  for (const [language, { folder, tag }] of Object.entries(LANGUAGES)) {
    const words = json(join(APP, 'words', `${language}.json`));
    const extra = Object.keys(words).find((name) => !strings.get(name)?.own);
    if (extra) throw new Error(`${language}: ${extra} is not in en.json`);
    const texts = catalog(language);
    const lines = [...strings]
      .sort(([a], [b]) => (a < b ? -1 : 1))
      .map(([name, string]) => {
        const said = forms(language, string, name, words, texts, counts.get(name));
        if (!counts.get(name))
          return `    <string name="${name}">${resource(said.text ?? said.other, string.names)}</string>`;
        const kinds = PLURALS[language].map((kind) => [kind, said[kind] ?? said.other]);
        const items = kinds.map(
          ([kind, text]) => `        <item quantity="${kind}">${resource(text, string.names)}</item>`
        );
        return [`    <plurals name="${name}">`, ...items, '    </plurals>'].join('\n');
      });
    // Which of these files the system chose is not the language that the phone is set to: that one may not be among them.
    lines.push(`    <string name="language" translatable="false">${tag}</string>`);
    out.set(
      join(APP, 'app', 'src', 'main', 'res', folder, 'strings.xml'),
      `<?xml version="1.0" encoding="utf-8"?>\n<!-- ${HEAD} -->\n<resources>\n${lines.join('\n')}\n</resources>\n`
    );
  }
  const locales = Object.values(LANGUAGES).map(({ tag }) => `    <locale android:name="${tag}" />`);
  out.set(
    join(APP, 'app', 'src', 'main', 'res', 'xml', 'locales_config.xml'),
    `<?xml version="1.0" encoding="utf-8"?>\n<!-- ${HEAD} -->\n<locale-config xmlns:android="http://schemas.android.com/apk/res/android">\n${locales.join('\n')}\n</locale-config>\n`
  );
  out.set(
    join(APP, 'app', 'src', 'main', 'kotlin', 'dev', 'dkk115', 'coy', 'words', 'CoreWords.kt'),
    kotlin(core, counts)
  );
  const entries = (plural) =>
    settings
      .filter(([, name]) => counts.get(name) === plural)
      .map(
        ([key, name]) =>
          `        ${JSON.stringify(key).replaceAll('$', '\\$')} to R.${plural ? 'plurals' : 'string'}.${name},`
      );
  out.set(
    join(APP, 'app', 'src', 'main', 'kotlin', 'dev', 'dkk115', 'coy', 'words', 'SettingWords.kt'),
    `// ${HEAD}
@file:Suppress("ktlint")

package dev.dkk115.coy.words

import dev.dkk115.coy.R

// For Say.own show text unchanged. Otherwise pass given[name] to getString once per distinct
// {{name}}, in first-occurrence order in the English key (not map order or translation order).
internal val SETTINGS: Map<String, Int> =
    mapOf(
${entries(false).join('\n')}
    )

// Pass given["count"] to getQuantityString as the quantity and the first argument.
internal val COUNTED_SETTINGS: Map<String, Int> =
    mapOf(
${entries(true).join('\n')}
    )
`
  );
  return out;
}

function kotlin(core, counts) {
  const text = (value) => `"${value.replaceAll('\\', '\\\\').replaceAll('"', '\\"').replaceAll('$', '\\$')}"`;
  const id = (name) => `R.${counts.get(name) ? 'plurals' : 'string'}.${name}`;
  const word = (name) => `Word(${id(name)}, counts = ${counts.get(name)})`;
  const list = (name, type, rows) =>
    `internal val ${name}: List<${type}> =\n    listOf(\n${rows.map((row) => `        ${row},`).join('\n')}\n    )\n`;
  const map = (name, value, rows) =>
    `internal val ${name}: Map<String, ${value}> =\n    mapOf(\n${rows.map(([key, it]) => `        ${text(key)} to ${it},`).join('\n')}\n    )\n`;
  return `// ${HEAD}
@file:Suppress("ktlint")

package dev.dkk115.coy.words

import dev.dkk115.coy.R

/** A string that may count something. */
internal class Word(val id: Int, val counts: Boolean)

/** Work that has a phrase with a count: the core's verbs and noun for it. Korean counts one as well, unless that is said shorter. */
internal class Counted(val active: String, val done: String, val noun: String, val many: Word, val one: Word, val koreanCountsOne: Boolean)

/** Work that has a name. */
internal class Named(val active: String, val done: String, val noun: String, val name: Int)

/** A notice of the core: its code, what must stand in its names, and the names that the phrase is given, in their order. */
internal class Phrase(val code: String, val given: Map<String, String>, val names: List<String>, val text: Int)

${list(
  'COUNTED',
  'Counted',
  core.counted.map(
    (it) =>
      `Counted(${text(it.active)}, ${text(it.done)}, ${text(it.noun)}, ${word(it.many)}, ${word(it.one)}, koreanCountsOne = ${it.koreanCountsOne})`
  )
)}
${list(
  'NAMED',
  'Named',
  core.named.map((it) => `Named(${text(it.active)}, ${text(it.done)}, ${text(it.noun)}, ${id(it.name)})`)
)}
/** What a tool's calls are called when the kind of work has no words of its own. */
${map(
  'OF_TOOL',
  'Int',
  core.ofTool.map(([tool, name]) => [tool, id(name)])
)}
/** What a call that conducts an agent or work beside the turn is called. */
${map(
  'CONDUCTS',
  'Int',
  core.conducts.map(([label, name]) => [label, id(name)])
)}
/** What a result was counted in. */
${map(
  'RESULTS',
  'Word',
  core.results.map(([noun, name]) => [noun, word(name)])
)}
/** How a call stands. */
${map(
  'STATES',
  'Int',
  core.states.map(([state, name]) => [state, id(name)])
)}
${list(
  'PHRASES',
  'Phrase',
  core.phrases.map((it) => {
    const given = it.when.length
      ? `mapOf(${it.when.map(([name, value]) => `${text(name)} to ${text(value)}`).join(', ')})`
      : 'emptyMap()';
    const names = it.names.length ? `listOf(${it.names.map(text).join(', ')})` : 'emptyList()';
    return `Phrase(${text(it.code)}, ${given}, ${names}, ${id(it.phrase)})`;
  })
)}
/** Why a model was left for another one. */
${map(
  'ROUTE_REASONS',
  'Int',
  core.routeReasons.map(([reason, name]) => [reason, id(name)])
)}
/** Why something else failed. */
${map(
  'FAILURE_REASONS',
  'Int',
  core.failureReasons.map(([reason, name]) => [reason, id(name)])
)}
/** Whole sentences about a turn that failed. Some have a value in them, which the core has filled in already. */
${map(
  'SENTENCES',
  'Int',
  core.sentences.map(([sentence, name]) => [sentence, id(name)])
)}`;
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const check = process.argv.includes('--check');
  const stale = [...files()].filter(([path, content]) => {
    let before = null;
    try {
      before = readFileSync(path, 'utf8');
    } catch {}
    if (before === content) return false;
    if (!check) {
      mkdirSync(dirname(path), { recursive: true });
      writeFileSync(path, content);
    }
    return true;
  });
  for (const [path] of stale) console.log(`${check ? 'stale' : 'written'}: ${path}`);
  if (check && stale.length) {
    console.error('Run node scripts/phone/strings.mjs');
    process.exitCode = 1;
  }
}
