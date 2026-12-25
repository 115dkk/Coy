import assert from 'node:assert/strict';
import {
  existsSync,
  mkdirSync,
  mkdtempSync,
  rmSync,
  writeFileSync,
  realpathSync,
  lstatSync,
  symlinkSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname, relative } from 'node:path';
import test from 'node:test';

import { pruneTarget, packageNames, readLockfile, resolveVerifiedCacheRoot } from './prune-core-target.mjs';

const H = '0123456789abcdef';
const target = realpathSync(mkdtempSync(join(tmpdir(), 'prune-core-target-')));
test.after(() => {
  assert.equal(realpathSync(dirname(target)), realpathSync(tmpdir()));
  assert.equal(lstatSync(target).isSymbolicLink(), false);
  rmSync(target, { recursive: true, force: true });
});

function put(path, size = 10) {
  const full = join(target, path);
  assert.ok(!relative(target, full).startsWith('..'));
  mkdirSync(join(full, '..'), { recursive: true });
  writeFileSync(full, 'x'.repeat(size));
}

// Third-party dependencies: kept. The workspace's own crates, test and binary executables, build state: removed.
const KEPT = [
  `debug/deps/libserde-${H}.rlib`,
  `debug/deps/libserde-${H}.rmeta`,
  `debug/deps/serde-${H}.d`,
  `debug/deps/libserde_derive-${H}.so`,
  `debug/deps/libtokio_macros-${H}.dylib`,
  `debug/deps/proc_macro2-${H}.dll`,
  `debug/.fingerprint/serde-${H}/lib-serde.json`,
  `debug/build/ring-${H}/output`,
];
const REMOVED = [
  `debug/deps/libmixdog_core-${H}.rlib`,
  `debug/deps/libmixdog_core-${H}.rmeta`,
  `debug/deps/mixdog_core-${H}.d`,
  `debug/deps/stores-${H}`,
  `debug/deps/it-${H}.exe`,
  `debug/deps/it-${H}.pdb`,
  `debug/.fingerprint/mixdog-core-${H}/lib-mixdog_core.json`,
  `debug/build/mixdog-cli-${H}/output`,
  `debug/incremental/mixdog_core-abc/x`,
  `debug/coyd`,
  `debug/coyd.exe`,
  `debug/coyd.pdb`,
  `debug/coyd.d`,
  `nextest/ci/junit.xml`,
];

test('only the third-party dependencies stay, and the removed bytes are counted', () => {
  for (const path of [...KEPT, ...REMOVED]) put(path);
  const removed = pruneTarget({ target, cacheRoot: target, profile: 'debug', packages: ['mixdog-core', 'mixdog-cli'] });
  for (const path of KEPT) assert.ok(existsSync(join(target, path)), `${path} must stay`);
  for (const path of REMOVED) assert.ok(!existsSync(join(target, path)), `${path} must go`);
  assert.equal(removed.bytes, 10 * REMOVED.length - 0);
  assert.ok(removed.entries > 0);
});

test('of the folders that cargo 1.100 keeps by package, those stay whose sources the lockfile has', () => {
  const locked = readLockfile(
    `version = 4

[[package]]
name = "coy-desktop"
version = "0.1.0"
dependencies = [
 "serde",
]

[[package]]
name = "gpui"
version = "0.3.0"

[[package]]
name = "serde"
version = "1.0.2"
source = "registry+https://github.com/rust-lang/crates.io-index"
checksum = "00"

[[package]]
name = "kit"
version = "0.1.0"
source = "git+https://example.com/kit?rev=abcdef0#abcdef0123456789abcdef0123456789abcdef01"
`.replaceAll('\n', '\r\n')
  );
  assert.deepEqual(locked.own, ['coy-desktop', 'gpui']);
  const root = realpathSync(mkdtempSync(join(target, 'by-package-')));
  const unit = (at, name, source) => {
    put(join(relative(target, root), `debug/build/${at}/out/lib${name}.rlib`));
    const paths = join(target, relative(target, root), `debug/build/${at}/out/${name}.d`);
    writeFileSync(paths, `lib${name}.rlib: ${source}\n`);
  };
  const crates = '/home/runner/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f';
  unit('coy-desktop/1', 'coy_desktop', 'crates/coy-desktop/src/lib.rs');
  unit('gpui/1', 'gpui', 'vendor/gpui/src/gpui.rs');
  unit('serde/1', 'serde', `${crates}/serde-1.0.1/src/lib.rs`);
  unit('serde/2', 'serde', `${crates}/serde-1.0.2/src/lib.rs`);
  unit('serde/3', 'serde', 'D:\\.cargo\\registry\\src\\index.crates.io-1949cf8c6b5b557f\\serde-1.0.2\\src\\lib.rs');
  unit('serde/4', 'serde', 'D:\\.cargo\\registry\\src\\index.crates.io-1949cf8c6b5b557f\\serde-1.0.1\\src\\lib.rs');
  unit('kit/1', 'kit', '/home/runner/.cargo/git/checkouts/kit-00/abcdef0/src/lib.rs');
  unit('kit/2', 'kit', '/home/runner/.cargo/git/checkouts/kit-00/1234567/src/lib.rs');
  put(join(relative(target, root), 'debug/build/serde/5/run/invoked.timestamp'));
  put(join(relative(target, root), 'debug/libcoy_desktop.rlib'));
  put(join(relative(target, root), 'tmp/left-by-a-test'));
  pruneTarget({ target: root, cacheRoot: root, profile: 'debug', packages: locked.own, locked });
  const there = (path) => existsSync(join(root, path));
  const kept = ['debug/build/serde/2', 'debug/build/serde/3', 'debug/build/serde/5', 'debug/build/kit/1'];
  const gone = [
    'debug/build/coy-desktop',
    'debug/build/gpui',
    'debug/build/serde/1',
    'debug/build/serde/4',
    'debug/build/kit/2',
  ];
  for (const path of kept) assert.ok(there(path), `${path} must stay`);
  for (const path of [...gone, 'debug/libcoy_desktop.rlib', 'tmp']) assert.ok(!there(path), `${path} must go`);
  rmSync(root, { recursive: true });
  assert.throws(() => readLockfile('version = 4\n'), /not a lockfile/);
});

test('a target with nothing to remove, or no profile directory, is left alone', () => {
  assert.deepEqual(pruneTarget({ target, cacheRoot: target, profile: 'debug', packages: ['mixdog-core'] }), {
    bytes: 0,
    entries: 0,
  });
  assert.deepEqual(pruneTarget({ target, cacheRoot: target, profile: 'release', packages: ['mixdog-core'] }), {
    bytes: 0,
    entries: 0,
  });
});

test('profile escape, unverified target, and junction descendants are rejected before deletion', () => {
  assert.throws(() => pruneTarget({ target, cacheRoot: target, profile: '../outside', packages: [] }), /profile/);
  assert.throws(() => pruneTarget({ target, profile: 'debug', packages: [] }), /verified CI cache root/);
  put('debug/incremental/must-remain-until-plan-valid');
  const linked = join(target, 'debug', 'examples');
  symlinkSync(join(target, 'debug', 'deps'), linked, process.platform === 'win32' ? 'junction' : 'dir');
  assert.throws(() => pruneTarget({ target, cacheRoot: target, profile: 'debug', packages: [] }), /link or junction/);
  assert.ok(existsSync(join(target, KEPT[0])));
  assert.ok(existsSync(join(target, 'debug/incremental/must-remain-until-plan-valid')));
  assert.throws(
    () => pruneTarget({ target: linked, cacheRoot: linked, profile: 'debug', packages: [] }),
    /link or junction/
  );
  // Remove only the junction itself; no recursive traversal of its target.
  rmSync(linked);
});

test('the CLI splits package names on whitespace, never on the letter s', () => {
  assert.deepEqual(packageNames('mixdog-services  mixdog-spawn\nmixdog-core'), [
    'mixdog-services',
    'mixdog-spawn',
    'mixdog-core',
  ]);
});

test('resolveVerifiedCacheRoot allows only the reviewed CI checkout target roots', () => {
  const ws = join(tmpdir(), 'fake-ci-ws');
  assert.equal(resolveVerifiedCacheRoot(join(ws, 'native/core/target'), ws), join(ws, 'native/core/target'));
  assert.equal(resolveVerifiedCacheRoot(join(ws, 'native/desktop/target'), ws), join(ws, 'native/desktop/target'));
  assert.equal(
    resolveVerifiedCacheRoot(join(ws, 'native/mixdog-spawn/target'), ws),
    join(ws, 'native/mixdog-spawn/target')
  );
  assert.throws(() => resolveVerifiedCacheRoot(join(ws, 'native/other/target'), ws), /only this CI checkout target/);
  assert.throws(() => resolveVerifiedCacheRoot(join(ws, '../escape/target'), ws), /only this CI checkout target/);
});
