import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import test from 'node:test';

import { GNOME_EXTENSION_DIR, GNOME_EXTENSION_FILES, GNOME_EXTENSION_SOURCE } from './core-layout.mjs';
import { NATIVE_PROGRAMS, NATIVE_TOOLS, PLATFORMS, programFile } from './npm-platforms.mjs';
import { runtimeFiles, writeRuntimeArchive } from './npm-runtime-assets.mjs';

const root = mkdtempSync(join(tmpdir(), 'coy-archive-'));
test.after(() => rmSync(root, { recursive: true, force: true }));

test('the archive of each platform holds its programs and what the core reads beside them', async () => {
  for (const { key, platform } of PLATFORMS) {
    const from = join(root, key);
    mkdirSync(from);
    for (const name of [...NATIVE_PROGRAMS, ...NATIVE_TOOLS])
      writeFileSync(join(from, programFile(name, platform)), name);
    const { file, files } = await writeRuntimeArchive({ key, from: [from], out: join(root, 'out') });
    const listed = execFileSync('tar', ['-tzf', file.replaceAll('\\', '/')], { cwd: root, encoding: 'utf8' });
    assert.deepEqual(listed.trim().split(/\r?\n/), runtimeFiles(platform));
    assert.deepEqual(Object.keys(files), runtimeFiles(platform));
  }
});

test('the Linux archive holds every file of the GNOME extension, where the core looks for it', () => {
  assert.deepEqual([...GNOME_EXTENSION_FILES].sort(), readdirSync(GNOME_EXTENSION_SOURCE).sort());
  const { uuid } = JSON.parse(readFileSync(join(GNOME_EXTENSION_SOURCE, 'metadata.json'), 'utf8'));
  assert.equal(GNOME_EXTENSION_DIR, `gnome-extension/${uuid}`);
  const extension = (platform) => runtimeFiles(platform).filter((path) => path.startsWith('gnome-extension/'));
  assert.equal(extension('linux').length, GNOME_EXTENSION_FILES.length);
  assert.deepEqual(extension('win32'), []);
});

test('a file that is missing stops the packing', async () => {
  const from = join(root, 'empty');
  mkdirSync(from);
  await assert.rejects(
    writeRuntimeArchive({ key: 'linux-x64', from: [from], out: root }),
    /coy of linux-x64 is not there/
  );
});
