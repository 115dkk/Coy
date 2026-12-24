// Fails when a program of a folder needs a library that a freshly installed Windows does not have: Microsoft's C and C++ runtime
// (VCRUNTIME140.dll, MSVCP140.dll) comes with games and other programs, and without it Coy does not start at all. Such a library has to be
// linked in or to lie beside the program. Every runner of GitHub has it, so nothing else notices.
//   node scripts/check-windows-imports.mjs --folder <folder>
import { readdirSync, readFileSync } from 'node:fs';
import { basename, dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';

/** What Microsoft gives out in packages of its own ("Visual C++ Redistributable"). */
const GIVEN_OUT_APART = /^(vcruntime|msvcp|msvcr|vccorlib|concrt|vcomp|vcamp|mfc|atl)\d/i;

/** The libraries that a program of Windows (PE) names, those that are loaded only when they are needed included; `null` for other files. */
export function importsOf(bytes) {
  if (bytes.length < 0x40 || bytes.toString('latin1', 0, 2) !== 'MZ') return null;
  const header = bytes.readUInt32LE(0x3c);
  if (header + 24 > bytes.length || bytes.toString('latin1', header, header + 4) !== 'PE\0\0') return null;
  const optional = header + 24;
  const wide = bytes.readUInt16LE(optional) === 0x20b;
  const directories = optional + (wide ? 112 : 96);
  const sections = Array.from({ length: bytes.readUInt16LE(header + 6) }, (_, nth) => {
    const at = optional + bytes.readUInt16LE(header + 20) + 40 * nth;
    const [size, address, stored, place] = [8, 12, 16, 20].map((offset) => bytes.readUInt32LE(at + offset));
    return { address, end: address + Math.max(size, stored), place };
  });
  const placeOf = (address) => {
    const section = sections.find((one) => address >= one.address && address < one.end);
    if (!section) throw new Error(`no section holds ${address.toString(16)}`);
    return address - section.address + section.place;
  };
  const names = [];
  // The table of imports has its names at 12 of 20 bytes, the one of delayed imports at 4 of 32.
  for (const [directory, entry, name] of [
    [1, 20, 12],
    [13, 32, 4],
  ]) {
    if (directory >= bytes.readUInt32LE(directories - 4)) continue;
    const table = bytes.readUInt32LE(directories + 8 * directory);
    if (!table) continue;
    for (let at = placeOf(table); bytes.readUInt32LE(at + name); at += entry) {
      const from = placeOf(bytes.readUInt32LE(at + name));
      names.push(bytes.toString('latin1', from, bytes.indexOf(0, from)));
    }
  }
  return names;
}

/** What the programs under `folder` lack on a fresh Windows, each with the library, and how many there are. */
export function lacking(folder) {
  const files = readdirSync(folder, { recursive: true, withFileTypes: true }).filter((entry) => entry.isFile());
  const beside = (file) =>
    files.filter((one) => one.parentPath === dirname(file)).map(({ name }) => name.toLowerCase());
  let programs = 0;
  const missing = [];
  for (const { parentPath, name } of files) {
    if (!/\.(exe|dll|node)$/i.test(name)) continue;
    const file = join(parentPath, name);
    const imports = importsOf(readFileSync(file));
    if (!imports) throw new Error(`${file} is no program of Windows`);
    programs += 1;
    for (const library of imports)
      if (GIVEN_OUT_APART.test(library) && !beside(file).includes(library.toLowerCase()))
        missing.push(`${basename(file)} needs ${library}`);
  }
  return { programs, missing };
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const { values } = parseArgs({ options: { folder: { type: 'string' } } });
  if (!values.folder) throw new Error('usage: node scripts/check-windows-imports.mjs --folder <folder>');
  const { programs, missing } = lacking(resolve(values.folder));
  if (!programs) throw new Error(`${values.folder} has no program of Windows`);
  for (const one of missing) console.error(`::error::${one}, which a fresh Windows does not have`);
  if (missing.length) process.exitCode = 1;
  else console.log(`${programs} programs, none needs a library that Windows does not bring`);
}
