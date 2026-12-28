import assert from 'node:assert/strict';
import test from 'node:test';
import { changed, NAMES, SOURCES } from './tools.mjs';

test('a source that no longer has the one place to change is not built', () => {
  assert.equal(changed('a text b', 'text', 'plain'), 'a plain b');
  assert.throws(() => changed('a b', 'text', 'plain'), /found 0/);
  assert.throws(() => changed('text text', 'text', 'plain'), /found 2/);
});

test('every source is held to a commit or a hash', () => {
  for (const { git, commit, url, sha256 } of Object.values(SOURCES)) {
    if (git) assert.match(commit, /^[0-9a-f]{40}$/);
    else assert.match(`${url} ${sha256}`, /^https:\/\/\S+ [0-9a-f]{64}$/);
  }
});

test('the names are those of tools, without the package manager and what has a program of its own', () => {
  assert.equal(new Set(NAMES).size, NAMES.length);
  for (const name of NAMES) assert.match(name, /^[a-z0-9]+$/);
  for (const name of ['cat', 'grep', 'sed', 'xargs']) assert.ok(NAMES.includes(name));
  for (const name of ['awk', 'bash', 'jq', 'sh', 'winuxcmd', 'wpm']) assert.ok(!NAMES.includes(name));
});
