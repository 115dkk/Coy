import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';

import { describe, sums } from './gecko.mjs';

const pinned = JSON.parse(readFileSync(new URL('../native/coy-gecko/version.json', import.meta.url), 'utf8'));

test('a version is written as the core reads it', async () => {
  // As Mozilla has it: two spaces, one file a line, and a great many of other systems and languages.
  const lines = Object.values(pinned.platforms).map(({ file, sha256 }) => `${sha256}  ${decodeURI(file)}`);
  const list = [`${'0'.repeat(64)}  linux-x86_64/ko/firefox-${pinned.version}.tar.xz`, ...lines, ''].join('\n');
  const asked = [];
  const written = await describe(pinned.version, sums(list), async (file) => {
    asked.push(file);
    return Object.values(pinned.platforms).find((platform) => decodeURI(platform.file) === file).bytes;
  });
  assert.deepEqual(written, pinned);
  assert.equal(asked.length, 4);
});

test('a file without a checksum of Mozilla is not taken', async () => {
  await assert.rejects(
    describe('200.0esr', sums(''), async () => 1),
    /no checksum for linux-x86_64/
  );
});
