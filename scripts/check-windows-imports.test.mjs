import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import test from 'node:test';

import { importsOf, lacking } from './check-windows-imports.mjs';

/** The smallest program of Windows that names libraries: one section, whose addresses are 0x1000 more than its places in the file. */
function program(imports, delayed = []) {
  const bytes = Buffer.alloc(0x1000);
  bytes.write('MZ');
  bytes.writeUInt32LE(0x80, 0x3c);
  bytes.write('PE\0\0', 0x80);
  bytes.writeUInt16LE(1, 0x86); // One section,
  bytes.writeUInt16LE(240, 0x94); // after an optional header of this size,
  bytes.writeUInt16LE(0x20b, 0x98); // which is that of a 64-bit program,
  bytes.writeUInt32LE(16, 0x98 + 108); // with this many directories.
  const section = 0x98 + 240;
  for (const [nth, value] of [0xc00, 0x1400, 0xc00, 0x400].entries()) bytes.writeUInt32LE(value, section + 8 + 4 * nth);
  let words = 0x800;
  const table = (directory, at, entry, name, libraries) => {
    if (!libraries.length) return;
    bytes.writeUInt32LE(at + 0x1000, 0x98 + 112 + 8 * directory);
    libraries.forEach((library, nth) => {
      bytes.writeUInt32LE(words + 0x1000, at + entry * nth + name);
      bytes.write(`${library}\0`, words);
      words += library.length + 1;
    });
  };
  table(1, 0x400, 20, 12, imports);
  table(13, 0x600, 32, 4, delayed);
  return bytes;
}

test('the libraries that a program names are read, those for later included', () => {
  assert.deepEqual(importsOf(program(['KERNEL32.dll', 'VCRUNTIME140.dll'], ['MSVCP140.dll'])), [
    'KERNEL32.dll',
    'VCRUNTIME140.dll',
    'MSVCP140.dll',
  ]);
  assert.deepEqual(importsOf(program([])), []);
  assert.equal(importsOf(Buffer.from('#!/bin/sh\n')), null);
});

test('what a fresh Windows lacks has to lie beside the program, and not beside another', () => {
  const folder = mkdtempSync(join(tmpdir(), 'coy-imports-'));
  try {
    mkdirSync(join(folder, 'engine'));
    writeFileSync(
      join(folder, 'coy.exe'),
      program(['KERNEL32.dll', 'api-ms-win-crt-heap-l1-1-0.dll', 'VCRUNTIME140.dll'])
    );
    writeFileSync(join(folder, 'engine', 'coy-engine.exe'), program(['VCRUNTIME140.dll', 'MSVCP140.dll']));
    writeFileSync(join(folder, 'engine', 'vcruntime140.dll'), program(['KERNEL32.dll']));
    writeFileSync(join(folder, 'README.txt'), 'no program');
    const { programs, missing } = lacking(folder);
    assert.equal(programs, 3);
    assert.deepEqual(missing.sort(), ['coy-engine.exe needs MSVCP140.dll', 'coy.exe needs VCRUNTIME140.dll']);
  } finally {
    rmSync(folder, { recursive: true, force: true });
  }
});
