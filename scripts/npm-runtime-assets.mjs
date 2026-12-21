#!/usr/bin/env node
// Pack one Coy release archive from the built programs and the Office templates.
import { createHash } from 'node:crypto';
import { createReadStream, createWriteStream, existsSync, mkdirSync, statSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { pipeline } from 'node:stream/promises';
import { pathToFileURL } from 'node:url';
import { createGzip } from 'node:zlib';

import { OFFICE_TEMPLATES_DIR, OFFICE_TEMPLATES_SOURCE, OFFICE_TEMPLATE_FILES } from './core-layout.mjs';
import {
  NATIVE_PROGRAMS,
  NATIVE_TOOLS,
  NATIVE_TOOLS_DIR,
  platformOf,
  programFile,
  runtimeAssetName,
} from './npm-platforms.mjs';

/**
 * The files of the runtime of `platform`, as paths in the archive and in the runtime folder: the programs, the native
 * helpers in `native-tools/`, then the templates.
 */
export const runtimeFiles = (platform) => [
  ...NATIVE_PROGRAMS.map((name) => programFile(name, platform)),
  ...NATIVE_TOOLS.map((name) => `${NATIVE_TOOLS_DIR}/${programFile(name, platform)}`),
  ...OFFICE_TEMPLATE_FILES.map((name) => `${OFFICE_TEMPLATES_DIR}/${name}`),
];

const octalField = (value, length) => `${value.toString(8).padStart(length - 1, '0')}\0`;

/** The ustar header of an entry, a regular file unless `type` says otherwise (owner 0, time 0: the same files make the same archive). */
export function tarHeader(path, size, mode, type = 0x30) {
  if (Buffer.byteLength(path) > 100) throw new Error(`${path} is longer than a ustar name`);
  const block = Buffer.alloc(512);
  block.write(path, 0, 'utf8');
  block.write(octalField(mode, 8), 100, 'latin1');
  block.write(octalField(0, 8), 108, 'latin1');
  block.write(octalField(0, 8), 116, 'latin1');
  block.write(octalField(size, 12), 124, 'latin1');
  block.write(octalField(0, 12), 136, 'latin1');
  block.fill(0x20, 148, 156);
  block[156] = type;
  block.write('ustar\0', 257, 'latin1');
  block.write('00', 263, 'latin1');
  const sum = block.reduce((total, byte) => total + byte, 0);
  block.write(`${sum.toString(8).padStart(6, '0')}\0 `, 148, 'latin1');
  return block;
}

/** Writes the gzip-compressed ustar archive of `entries` ({ path, source, size, mode }) to `file`. */
async function writeTar(entries, file) {
  async function* blocks() {
    for (const { path, source, size, mode } of entries) {
      yield tarHeader(path, size, mode);
      let written = 0;
      for await (const chunk of createReadStream(source)) {
        written += chunk.length;
        yield chunk;
      }
      if (written !== size) throw new Error(`${source} changed while it was archived`);
      if (size % 512 !== 0) yield Buffer.alloc(512 - (size % 512));
    }
    yield Buffer.alloc(1024);
  }
  await pipeline(blocks(), createGzip({ level: 6 }), createWriteStream(file));
}

async function sha256Of(file) {
  const hash = createHash('sha256');
  for await (const chunk of createReadStream(file)) hash.update(chunk);
  return hash.digest('hex');
}

/**
 * Writes the archive of platform `key` into `out` from the programs and native helpers in the `from` folders (each found
 * by its file name in one of them) and the templates in `templates`; returns the archive details. Throws naming a file
 * that is not there.
 */
export async function writeRuntimeArchive({ key, from, out, templates = OFFICE_TEMPLATES_SOURCE }) {
  const { platform } = platformOf(key);
  const built = new Map([
    ...NATIVE_PROGRAMS.map((name) => [programFile(name, platform), programFile(name, platform)]),
    ...NATIVE_TOOLS.map((name) => [`${NATIVE_TOOLS_DIR}/${programFile(name, platform)}`, programFile(name, platform)]),
  ]);
  const entries = runtimeFiles(platform).map((path) => {
    const file = built.get(path);
    const source = file
      ? from.map((dir) => join(dir, file)).find((candidate) => existsSync(candidate))
      : join(templates, path.slice(OFFICE_TEMPLATES_DIR.length + 1));
    if (!source || !existsSync(source))
      throw new Error(`${path} of ${key} is not built (looked in ${file ? from.join(', ') : templates})`);
    return { path, source, size: statSync(source).size, mode: file ? 0o755 : 0o644 };
  });
  mkdirSync(out, { recursive: true });
  const asset = runtimeAssetName(key);
  const file = join(out, asset);
  await writeTar(entries, file);
  return {
    key,
    asset,
    file,
    length: statSync(file).size,
    sha256: await sha256Of(file),
    files: Object.fromEntries(entries.map(({ path, size }) => [path, size])),
  };
}

if (process.argv[1] && pathToFileURL(resolve(process.argv[1])).href === import.meta.url) {
  const args = process.argv.slice(2);
  const all = (name) => args.flatMap((arg, at) => (arg === name && args[at + 1] !== undefined ? [args[at + 1]] : []));
  const one = (name) => all(name)[0];
  const out = one('--out');
  if (all('--from').length > 0 && one('--key') && out) {
    const archive = await writeRuntimeArchive({
      key: one('--key'),
      from: all('--from').map((dir) => resolve(dir)),
      out: resolve(out),
    });
    process.stdout.write(`${archive.file} ${archive.length} ${archive.sha256}\n`);
  } else {
    process.stderr.write(
      'usage: node scripts/npm-runtime-assets.mjs --from <folder> [--from <folder>]... --key <key> --out <folder>\n'
    );
    process.exit(2);
  }
}
