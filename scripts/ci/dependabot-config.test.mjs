// What .github/dependabot.yml asks Dependabot to update must be something it can read: a directory it
// cannot parse stops the ecosystem's whole run, and the directories after it are never updated.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { existsSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';

import { parse } from 'yaml';

const ROOT = fileURLToPath(new URL('../..', import.meta.url));
const config = parse(readFileSync(join(ROOT, '.github/dependabot.yml'), 'utf8'));
const directories = (ecosystem) =>
  config.updates
    .filter((update) => update['package-ecosystem'] === ecosystem)
    .flatMap((update) => update.directories ?? [update.directory]);
const has = (directory, file) => existsSync(join(ROOT, directory.replace(/^\/+/, ''), file));

test('every cargo directory is a workspace root with its own lockfile', () => {
  const cargo = directories('cargo');
  assert.ok(cargo.length > 0, 'no cargo directories');
  for (const directory of cargo) {
    assert.ok(has(directory, 'Cargo.toml'), `${directory} has no Cargo.toml`);
    // A member crate has no lockfile of its own; Dependabot fails on it with "No Cargo.toml!".
    assert.ok(has(directory, 'Cargo.lock'), `${directory} has no Cargo.lock: list its workspace root instead`);
  }
});

test('every npm directory has its own manifest and lockfile', () => {
  const npm = directories('npm');
  assert.ok(npm.length > 0, 'no npm directories');
  for (const directory of npm) {
    assert.ok(has(directory, 'package.json'), `${directory} has no package.json`);
    assert.ok(has(directory, 'package-lock.json'), `${directory} has no package-lock.json`);
  }
});

test('no directory is listed twice for one ecosystem', () => {
  for (const ecosystem of new Set(config.updates.map((update) => update['package-ecosystem']))) {
    const listed = directories(ecosystem);
    assert.deepEqual([...new Set(listed)], listed, `${ecosystem} lists a directory twice`);
  }
});

test('no lockfile holds a vendored crate that is not built', () => {
  // A release that has moved past the copy takes its place without a word, and what was repaired in the copy is gone.
  for (const directory of directories('cargo')) {
    const lock = readFileSync(join(ROOT, directory.replace(/^\/+/, ''), 'Cargo.lock'), 'utf8');
    assert.doesNotMatch(
      lock,
      /^\[\[patch\.unused\]\]$/m,
      `${directory}/Cargo.lock passes over a crate of [patch.crates-io]`
    );
  }
});

test('every lockfile of the tree is updated, but for those named here', () => {
  const left = ['native/core/vendor/fancy-regex-differential/Cargo.lock'];
  const listed = directories('cargo').map((directory) => `${directory.replace(/^\/+/, '')}/Cargo.lock`);
  const all = execFileSync('git', ['ls-files', '*Cargo.lock'], { cwd: ROOT, encoding: 'utf8' }).trim().split('\n');
  assert.deepEqual([...listed, ...left].sort(), all.sort());
});
