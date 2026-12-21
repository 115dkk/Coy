import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';
import { runTree } from '../../../scripts/rust-core/lib/process-tree.mjs';

const script = fileURLToPath(new URL('./prebake-rust.ps1', import.meta.url));
// Each child runs under a deadline and is ended with its tree. Only an executable that is not there skips the tests; a probe
// that times out, fails to clean up or exits non-zero is a failure.
const DEADLINE_MS = 120_000;
let powershell;
for (const name of ['pwsh', 'powershell']) {
  try {
    const probe = await runTree(name, ['-NoProfile', '-Command', '1'], {
      label: `${name} probe`,
      deadlineMs: DEADLINE_MS,
    });
    if (probe.status !== 0) throw new Error(`${name} probe exited ${probe.status}: ${probe.stderr.slice(0, 300)}`);
    powershell = name;
    break;
  } catch (error) {
    if (error.code !== 'ENOENT') throw error;
  }
}

// The prebake consumes a bundle and its manifest, not the upstream staging tools.
function stage(root) {
  const serverCores = join(root, 'server-cores');
  mkdirSync(serverCores);
  const asset = 'mixdog-server-linux-x64.tgz';
  const bundle = join(serverCores, asset);
  const bytes = 'stand-in server bundle';
  writeFileSync(bundle, bytes);
  const sha256 = createHash('sha256').update(bytes).digest('hex');
  const manifest = { version: '9.9.9', binaries: { 'linux-x64': { bundle: { asset, sha256 } } } };
  writeFileSync(join(serverCores, 'servers.json'), JSON.stringify(manifest));
  return { serverCores, bundle };
}
const run = (serverCores, out, version = '9.9.9') =>
  runTree(
    powershell,
    ['-NoProfile', '-File', script, '-ServerCores', serverCores, '-MixdogVersion', version, '-OutDir', out],
    { label: 'prebake-rust.ps1', deadlineMs: DEADLINE_MS }
  );

test('the prebake copies the staged mixdogd bundle once its digest and version match the server manifest', {
  skip: !powershell,
}, async () => {
  const root = mkdtempSync(join(tmpdir(), 'prebake-rust-'));
  try {
    const out = join(root, 'out');
    const { serverCores, bundle } = stage(root);
    const result = await run(serverCores, out);
    assert.equal(result.status, 0, result.stderr);
    assert.deepEqual(readFileSync(join(out, 'mixdogd-linux-x64.tgz')), readFileSync(bundle));
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test("a bundle that is not the manifest's, or another version, is refused and nothing is copied", {
  skip: !powershell,
}, async () => {
  const root = mkdtempSync(join(tmpdir(), 'prebake-rust-'));
  try {
    const out = join(root, 'out');
    const { serverCores, bundle } = stage(root);
    assert.notEqual((await run(serverCores, out, '1.0.0')).status, 0);
    writeFileSync(bundle, 'other bytes');
    assert.notEqual((await run(serverCores, out)).status, 0);
    assert.equal(existsSync(join(out, 'mixdogd-linux-x64.tgz')), false);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});
