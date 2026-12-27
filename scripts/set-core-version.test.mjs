import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdir, mkdtemp, readFile, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';

import { workspaceVersion } from './check-release-version.mjs';
import { CORE_VERSION_LOCKS, setCoreVersion } from './set-core-version.mjs';

const MANIFEST =
  '[workspace]\nmembers = ["crates/a"]\n\n[workspace.package]\nversion = "1.4.5" # == root package.json version\nedition = "2024"\n\n[workspace.dependencies]\nserde = { version = "1.4.5" }\n';
const LOCK = [
  'version = 4',
  '',
  '[[package]]',
  'name = "mixdog-a"',
  'version = "1.4.5"',
  'dependencies = [',
  ' "mixdog-lib",',
  ' "serde",',
  ']',
  '',
  '[[package]]',
  'name = "mixdog-lib"',
  'version = "0.0.0"',
  '',
  '[[package]]',
  'name = "serde"',
  'version = "1.4.5"',
  'source = "registry+https://github.com/rust-lang/crates.io-index"',
  'checksum = "00"',
  '',
  '[[package]]',
  'name = "mixdog-workspace-hack"',
  'version = "0.1.0"',
  '',
].join('\n');
const PACKAGE =
  '{\n  "name": "coy",\n  "version": "1.4.5",\n  "dependencies": {\n    "left": { "version": "9.9.9" }\n  }\n}\n';

async function tree() {
  const root = await mkdtemp(join(tmpdir(), 'core-version-'));
  await mkdir(join(root, 'native/core'), { recursive: true });
  await writeFile(join(root, 'native/core/Cargo.toml'), MANIFEST);
  await writeFile(join(root, 'native/core/Cargo.lock'), LOCK);
  await writeFile(join(root, 'package.json'), PACKAGE);
  return root;
}

test('the workspace version and the workspace-versioned binaries of Cargo.lock move; pinned libraries and registry crates stay', async () => {
  const root = await tree();
  assert.deepEqual(await setCoreVersion('1.4.6', root), { from: '1.4.5', lockEntries: 1 });
  assert.equal(await workspaceVersion(join(root, 'native/core/Cargo.toml')), '1.4.6');
  const manifest = await readFile(join(root, 'native/core/Cargo.toml'), 'utf8');
  assert.match(manifest, /serde = \{ version = "1\.4\.5" \}/);
  assert.match(manifest, /version = "1\.4\.6" # == root package\.json version/);
  const lock = await readFile(join(root, 'native/core/Cargo.lock'), 'utf8');
  assert.match(lock, /name = "mixdog-a"\nversion = "1\.4\.6"/);
  assert.match(lock, /name = "mixdog-lib"\nversion = "0\.0\.0"/);
  assert.match(lock, /name = "serde"\nversion = "1\.4\.5"\nsource/);
  assert.match(lock, /name = "mixdog-workspace-hack"\nversion = "0\.1\.0"/);
});

test('a pre-release version is written to the manifest, the lockfile and the root package.json', async () => {
  const root = await tree();
  assert.deepEqual(await setCoreVersion('0.1.0-pre.1', root), { from: '1.4.5', lockEntries: 1 });
  assert.equal(await workspaceVersion(join(root, 'native/core/Cargo.toml')), '0.1.0-pre.1');
  assert.match(
    await readFile(join(root, 'native/core/Cargo.lock'), 'utf8'),
    /name = "mixdog-a"\nversion = "0\.1\.0-pre\.1"/
  );
  // The desktop compiles the root package.json's version in: only the top-level field moves, and the formatting stays.
  assert.equal(
    await readFile(join(root, 'package.json'), 'utf8'),
    PACKAGE.replace('"version": "1.4.5"', '"version": "0.1.0-pre.1"')
  );
});

// Compare the working tree, even when a removed crate is still in the index.
function trackedFiles(root, ...patterns) {
  const files = (...flags) =>
    execFileSync('git', ['ls-files', '-z', ...flags, '--', ...patterns], { cwd: root, encoding: 'utf8' })
      .split('\0')
      .filter(Boolean);
  const deleted = new Set(files('--deleted'));
  return files('--cached').filter((path) => !deleted.has(path));
}

test('the version stamp updates every tracked lock carrying workspace-versioned crates', async () => {
  const root = fileURLToPath(new URL('..', import.meta.url));
  const version = await workspaceVersion(join(root, 'native/core/Cargo.toml'));
  const member = new RegExp(
    `name = "mixdog-[^"]+"\\r?\\nversion = "${version.replaceAll('.', '\\.')}"\\r?\\n(?!source = )`
  );
  const tracked = trackedFiles(root, '*Cargo.lock');
  const carrying = [];
  for (const path of tracked) if (member.test(await readFile(join(root, path), 'utf8'))) carrying.push(path);
  assert.deepEqual(carrying.sort(), [...CORE_VERSION_LOCKS].sort());
});

test('a version that is not a strict non-zero version changes nothing', async () => {
  const root = await tree();
  await assert.rejects(setCoreVersion('1.4', root), /strict/);
  await assert.rejects(setCoreVersion('0.0.0', root), /strict/);
  await assert.rejects(setCoreVersion('1.2.3-', root), /strict/);
  await assert.rejects(setCoreVersion('1.2.3-01', root), /strict/);
  assert.equal(await readFile(join(root, 'native/core/Cargo.lock'), 'utf8'), LOCK);
  assert.equal(await readFile(join(root, 'native/core/Cargo.toml'), 'utf8'), MANIFEST);
  assert.equal(await readFile(join(root, 'package.json'), 'utf8'), PACKAGE);
});
