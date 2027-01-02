import assert from 'node:assert/strict';
import { readdirSync, readFileSync } from 'node:fs';
import test from 'node:test';
import { ARCHIVES, LINES, LINKS, NAMES, PROGRAMS, SOURCES } from './tools.mjs';

test('there is a patch for each source that is changed, and it says which file of it', () => {
  const folder = new URL('../../native/coy-shell/patches/', import.meta.url);
  const names = readdirSync(folder).map((file) => file.replace(/\.patch$/, ''));
  assert.deepEqual(names.sort(), ['goawk', 'jq', 'unabashed', 'winuxcmd']);
  for (const name of names) {
    assert.ok(SOURCES[name], name);
    assert.match(readFileSync(new URL(`${name}.patch`, folder), 'utf8'), /^diff --git a\/\S+ b\/\S+$/m);
  }
});

// The core refuses a shell.json that names a program it does not know, and no command runs then.
test('the core copies what is built, under every name', () => {
  const core = new URL('../../native/core/crates/mixdog-tools/src/exec/own_shell.rs', import.meta.url);
  const [, known] = readFileSync(core, 'utf8').match(/^const PROGRAMS: \[&str; \d+\] = (\[.*\]);$/m);
  assert.deepEqual(JSON.parse(known), PROGRAMS);
  for (const name of Object.keys(LINKS)) assert.ok(PROGRAMS.includes(name), name);
});

test('the archives have the names that the program knows', () => {
  const main = readFileSync(new URL('../../native/coy-shell/unixtools/main.go', import.meta.url), 'utf8');
  for (const name of ARCHIVES) {
    assert.match(main, new RegExp(`"${name}"`), name);
    assert.ok(!NAMES.includes(name), name);
  }
});

test('every source is held to a commit or a hash', () => {
  for (const { git, commit, url, sha256 } of Object.values(SOURCES)) {
    if (git) assert.match(commit, /^[0-9a-f]{40}$/);
    else assert.match(`${url} ${sha256}`, /^https:\/\/\S+ [0-9a-f]{64}$/);
  }
});

test('the names are those of tools, without the package manager and what has a program of its own', () => {
  assert.deepEqual(LINES, ['grep', 'egrep', 'fgrep', 'sed', 'du', 'stat']);
  assert.equal(new Set(NAMES).size, NAMES.length);
  for (const name of NAMES) assert.match(name, /^([a-z0-9]+|\[)$/);
  // Bash has some of these itself, but `find -exec test` and `xargs kill` start a program.
  for (const name of ['[', 'cat', 'false', 'kill', 'test', 'true', 'xargs']) assert.ok(NAMES.includes(name));
  for (const name of ['awk', 'bash', 'jq', 'perl', 'sh', 'lines', ...LINES, 'winuxcmd', 'wpm'])
    assert.ok(!NAMES.includes(name));
});
