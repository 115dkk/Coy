#!/usr/bin/env node
// What the phone's Rust library can do and its app never asks for. The two are written apart: the choice of a model was there for days,
// tried by the software phone, and no screen had it. Whoever adds a function of the library uses it in the app, or says below why not yet.
// Usage: node scripts/phone/used.mjs
import { readdirSync, readFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '..', '..');
const LIBRARY = join(ROOT, 'native', 'phone', 'crates', 'coy-phone', 'src');
const APP = join(ROOT, 'native', 'phone', 'android', 'app', 'src', 'main', 'kotlin', 'dev', 'dkk115', 'coy');

/** The functions that the app does without, and why. */
export const WITHOUT = {
  add_hint: 'the app finds the computer in its network by itself and has no field for an address',
  ask_beside: "the side chat's screen follows",
  choose_side_model: "the side chat's screen follows",
  clear_side_chat: "the side chat's screen follows",
  stop_side_chat: "the side chat's screen follows",
  unwatch_side_chat: "the side chat's screen follows",
  core: 'the app keeps the name and the id of each computer itself, next to its key',
  new_file_id: 'the app names its files itself',
  over_loopback: 'only the door for developers takes this way, and no release has that',
  refresh_sessions: 'the library reads the list anew by itself when it has changed',
};

const read = (folder, ending) =>
  readdirSync(folder, { recursive: true, withFileTypes: true })
    .filter((entry) => entry.isFile() && entry.name.endsWith(ending))
    .map((entry) => readFileSync(join(entry.parentPath, entry.name), 'utf8'));

/** The names of the functions that a source of the library hands to the app: those under `#[uniffi::export]`. */
export function exported(source) {
  const names = [];
  for (const mark of source.matchAll(/^#\[uniffi::export[^\n]*\]\n(?:#\[[^\n]*\]\n|\/\/\/[^\n]*\n)*/gm)) {
    const rest = source.slice(mark.index + mark[0].length);
    if (/^impl\b/.test(rest)) {
      const block = rest.slice(0, rest.indexOf('\n}'));
      names.push(...[...block.matchAll(/^ {4}pub (?:async )?fn (\w+)/gm)].map(([, name]) => name));
    } else {
      const one = rest.match(/^pub (?:async )?fn (\w+)/);
      if (one) names.push(one[1]);
    }
  }
  return names;
}

const camel = (name) => name.replace(/_(\w)/g, (_, letter) => letter.toUpperCase());

/** The functions of a Kotlin source with what is written until the next one: near enough to see which other functions each calls. */
export function bodies(source) {
  const starts = [...source.matchAll(/^[^\n/*]*\bfun (?:<[^>]*> )?(?:[\w<>?.]+\.)?(\w+)\s*\(/gm)];
  return starts.map((start, at) => [
    start[1],
    source.slice(start.index + start[0].length, starts[at + 1]?.index ?? source.length),
  ]);
}

const calls = (name) => new RegExp(`(?<!fun )\\b${name}\\b\\s*[({]|::${name}\\b`);

/**
 * `unused`: no screen comes to them, and nothing says why. `needless`: said to be left out, and used or gone. [core]: the app's own layer over
 * the library. A function of it counts only when the rest of the [app] calls it, itself or by way of others there: the library's choice of a
 * model had its function there and no screen. What this does not see is an argument that is always the same.
 */
export function compare(names, app, core, without) {
  const all = core.flatMap(bodies);
  const reached = new Set();
  let news = all.filter(([name]) => calls(name).test(app));
  while (news.length) {
    for (const one of news) reached.add(one);
    news = all.filter((one) => !reached.has(one) && [...reached].some(([, body]) => calls(one[0]).test(body)));
  }
  const said = [app, ...[...reached].map(([, body]) => body)];
  const asks = (name) => said.some((text) => calls(camel(name)).test(text));
  return {
    unused: names.filter((name) => !asks(name) && !(name in without)),
    needless: Object.keys(without).filter((name) => !names.includes(name) || asks(name)),
  };
}

export function check(without = WITHOUT) {
  const names = read(LIBRARY, '.rs').flatMap(exported);
  if (names.length < 40)
    throw new Error(`only ${names.length} functions found: the library is written in another way now`);
  const rest = ['markdown', 'model', 'store', 'telling', 'ui', 'words'].flatMap((part) => read(join(APP, part), '.kt'));
  const top = ['CoyApp.kt', 'MainActivity.kt'].map((name) => readFileSync(join(APP, name), 'utf8'));
  return compare(names, [...rest, ...top].join('\n'), read(join(APP, 'core'), '.kt'), without);
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const { unused, needless } = check();
  for (const name of unused)
    console.error(`the app never asks for ${name}: give it a screen, or say in WITHOUT why it has none`);
  for (const name of needless) console.error(`WITHOUT names ${name}, which is used or gone`);
  process.exit(unused.length + needless.length ? 1 : 0);
}
