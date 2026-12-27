#!/usr/bin/env node
// What the phone's Rust library can do and its app never asks for. The two are written apart: the choice of a model was there for days,
// tried by the software phone, and no screen had it. Whoever adds a function of the library uses it in the app, or says below why not yet.
// Usage: node scripts/phone/used.mjs
import { readdirSync, readFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '..', '..');
const LIBRARY = join(ROOT, 'native', 'phone', 'crates', 'coy-phone', 'src');
const APP = join(ROOT, 'native', 'phone', 'android', 'app', 'src', 'main', 'kotlin');

/** The functions that the app does without, and why. */
export const WITHOUT = {
  add_hint: 'the app finds the computer in its network by itself and has no field for an address',
  core: 'the app keeps the name and the id of each computer itself, next to its key',
  new_file_id: 'the app names its files itself',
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

/** `unused`: nobody asks for them, and nothing says why. `needless`: said to be left out, and used or gone. */
export function compare(names, app, without) {
  const asks = (name) => new RegExp(`\\b${camel(name)}\\b\\s*\\(|::${camel(name)}\\b`).test(app);
  return {
    unused: names.filter((name) => !asks(name) && !(name in without)),
    needless: Object.keys(without).filter((name) => !names.includes(name) || asks(name)),
  };
}

export function check() {
  const names = read(LIBRARY, '.rs').flatMap(exported);
  if (names.length < 40)
    throw new Error(`only ${names.length} functions found: the library is written in another way now`);
  return compare(names, read(APP, '.kt').join('\n'), WITHOUT);
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const { unused, needless } = check();
  for (const name of unused)
    console.error(`the app never asks for ${name}: give it a screen, or say in WITHOUT why it has none`);
  for (const name of needless) console.error(`WITHOUT names ${name}, which is used or gone`);
  process.exit(unused.length + needless.length ? 1 : 0);
}
