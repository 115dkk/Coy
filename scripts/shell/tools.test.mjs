import assert from 'node:assert/strict';
import { readdirSync, readFileSync } from 'node:fs';
import test from 'node:test';
import { NAMES, SOURCES } from './tools.mjs';

test('there is a patch for each source that is changed, and it says which file of it', () => {
  const folder = new URL('../../native/coy-shell/patches/', import.meta.url);
  const names = readdirSync(folder).map((file) => file.replace(/\.patch$/, ''));
  assert.deepEqual(names.sort(), ['goawk', 'jq', 'unabashed']);
  for (const name of names) {
    assert.ok(SOURCES[name], name);
    assert.match(readFileSync(new URL(`${name}.patch`, folder), 'utf8'), /^diff --git a\/\S+ b\/\S+$/m);
  }
});

test('every source is held to a commit or a hash', () => {
  for (const { git, commit, url, sha256 } of Object.values(SOURCES)) {
    if (git) assert.match(commit, /^[0-9a-f]{40}$/);
    else assert.match(`${url} ${sha256}`, /^https:\/\/\S+ [0-9a-f]{64}$/);
  }
});

test('the names are those of tools, without the package manager and what has a program of its own', () => {
  assert.equal(new Set(NAMES).size, NAMES.length);
  for (const name of NAMES) assert.match(name, /^([a-z0-9]+|\[)$/);
  // Bash has some of these itself, but `find -exec test` and `xargs kill` start a program.
  for (const name of ['[', 'cat', 'false', 'grep', 'kill', 'sed', 'test', 'true', 'xargs'])
    assert.ok(NAMES.includes(name));
  for (const name of ['awk', 'bash', 'jq', 'sh', 'winuxcmd', 'wpm']) assert.ok(!NAMES.includes(name));
});
