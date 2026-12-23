import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import { ABIS, API, loadAlignment, NDK, ndkTools, toolchainEnv } from './build-android.mjs';

test('the pinned NDK is taken from the SDK, and another one is refused by its number', (t) => {
  const sdk = mkdtempSync(join(tmpdir(), 'coy-ndk-'));
  t.after(() => rmSync(sdk, { recursive: true, force: true }));
  assert.throws(() => ndkTools({}), new RegExp(`no Android NDK ${NDK}.*ANDROID_HOME`));
  assert.throws(() => ndkTools({ ANDROID_HOME: sdk }), /no Android NDK/);
  const ndk = join(sdk, 'ndk', NDK);
  mkdirSync(ndk, { recursive: true });
  writeFileSync(join(ndk, 'source.properties'), `Pkg.Desc = Android NDK\nPkg.Revision = ${NDK}\n`);
  const tools = ndkTools({ ANDROID_HOME: sdk });
  assert.ok(tools.startsWith(ndk) && tools.endsWith('bin'), tools);
  assert.equal(ndkTools({ ANDROID_NDK_HOME: ndk }), tools);
  writeFileSync(join(ndk, 'source.properties'), 'Pkg.Revision = 28.2.13676358\n');
  assert.throws(() => ndkTools({ ANDROID_NDK_HOME: ndk }), /is NDK 28\.2\.13676358/);
});

test('each target has its compiler of the oldest Android the app runs on', () => {
  for (const target of Object.values(ABIS)) {
    const env = toolchainEnv('/ndk/bin', target);
    const name = target.replaceAll('-', '_');
    const clang = env[`CC_${name}`];
    assert.ok(clang.includes(`${target}${API}-clang`), clang);
    assert.equal(env[`CARGO_TARGET_${name.toUpperCase()}_LINKER`], clang);
    assert.ok(env[`AR_${name}`].includes('llvm-ar'));
  }
});

test('the alignment is the smallest of the parts that are loaded', () => {
  const headers = [
    '  Type           Offset   VirtAddr           PhysAddr           FileSiz  MemSiz   Flg Align',
    '  PHDR           0x000040 0x0000000000000040 0x0000000000000040 0x0002a0 0x0002a0 R   0x8',
    '  LOAD           0x000000 0x0000000000000000 0x0000000000000000 0x3f0e10 0x3f0e10 R   0x4000',
    '  LOAD           0x3f0e10 0x00000000003f4e10 0x00000000003f4e10 0x6f3a40 0x6f3a40 R E 0x1000',
  ].join('\n');
  assert.equal(loadAlignment(headers), 0x1000);
  assert.equal(loadAlignment(headers.replace('R E 0x1000', 'R E 0x4000')), 0x4000);
  assert.throws(() => loadAlignment('no headers'), /no LOAD/);
});
