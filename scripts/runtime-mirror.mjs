#!/usr/bin/env node
// Prepares a release of a runtime the core downloads, for .github/workflows/runtime-mirror.yml: the memory database
// (src/runtime/memory/data/runtime-manifest.json) or the voice tools (src/runtime/channels/data/voice-runtime-manifest.json).
// Every asset the repository's own manifest names is downloaded from the release of the same tag in --source and checked
// against the manifest's SHA-256 and size; nothing is written to --out unless every asset matches. The voice release also
// carries the FFmpeg source its ffmpeg builds come from, checked against FFmpeg's release signing key, because the builds
// are LGPL-2.1-or-later.
//   node scripts/runtime-mirror.mjs --runtime memory|voice --source tribgames/mixdog --out dist
// --out receives assets/, tag, title and notes.md.
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { basename, dirname, join, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { parseArgs } from 'node:util';

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '..');
export const MANIFESTS = {
  memory: 'src/runtime/memory/data/runtime-manifest.json',
  voice: 'src/runtime/channels/data/voice-runtime-manifest.json',
};
// FFmpeg's release signing key (https://ffmpeg.org/download.html#releases), pinned by fingerprint.
const FFMPEG_KEY_URL = 'https://ffmpeg.org/ffmpeg-devel.asc';
const FFMPEG_KEY_FINGERPRINT = 'FCF986EA15E6E293A5644F10B4322F04D67658D8';

/** The assets a manifest names: file name, SHA-256 and size, in manifest order. */
export function manifestAssets(runtime, manifest) {
  const entry = (asset) => {
    if (!asset?.url || !/^[0-9a-f]{64}$/.test(asset.sha256 ?? '') || !Number.isInteger(asset.size))
      throw new Error(`a ${runtime} manifest asset lacks a url, a SHA-256 or a size: ${JSON.stringify(asset)}`);
    return { name: basename(new URL(asset.url).pathname), sha256: asset.sha256, size: asset.size };
  };
  const assets =
    runtime === 'memory'
      ? Object.values(manifest.assets ?? {}).map(entry)
      : [
          ...Object.values(manifest.ffmpeg?.platforms ?? {}).map(entry),
          ...Object.values(manifest.platforms ?? {}).flatMap((platform) => (platform.variants ?? []).map(entry)),
        ];
  if (!assets.length) throw new Error(`the ${runtime} manifest names no assets`);
  const names = new Set(assets.map((asset) => asset.name));
  if (names.size !== assets.length) throw new Error(`the ${runtime} manifest names one file twice`);
  return assets;
}

/** The URL of an asset in the release of `tag` in the `source` repository. */
export const sourceUrl = (source, tag, name) =>
  `https://github.com/${source}/releases/download/${encodeURIComponent(tag)}/${encodeURIComponent(name)}`;

/** The FFmpeg version the voice manifest's builds come from: `6.1.1-mixdog.1` is FFmpeg 6.1.1. */
export function ffmpegVersion(manifest) {
  const version = /^(\d+\.\d+(?:\.\d+)?)/.exec(manifest.ffmpeg?.version ?? '')?.[1];
  if (!version)
    throw new Error(`the voice manifest's ffmpeg version is not an FFmpeg version: ${manifest.ffmpeg?.version}`);
  return version;
}

async function fetchBytes(url) {
  let failure;
  for (let attempt = 1; attempt <= 3; attempt += 1) {
    try {
      const response = await fetch(url, { signal: AbortSignal.timeout(180_000) });
      if (!response.ok) throw new Error(`${url}: HTTP ${response.status}`);
      return Buffer.from(await response.arrayBuffer());
    } catch (error) {
      failure = error;
      await new Promise((done) => setTimeout(done, attempt * 3000));
    }
  }
  throw failure;
}

const sha256 = (bytes) => createHash('sha256').update(bytes).digest('hex');

/** Downloads every asset and checks it; returns the bytes by name, or throws naming each mismatch. */
export async function collect(assets, urlOf, fetch = fetchBytes) {
  const files = new Map();
  const wrong = [];
  for (const asset of assets) {
    const bytes = await fetch(urlOf(asset.name));
    const digest = sha256(bytes);
    if (digest !== asset.sha256 || bytes.length !== asset.size)
      wrong.push(
        `${asset.name}: ${bytes.length} bytes, ${digest}; the manifest says ${asset.size} bytes, ${asset.sha256}`
      );
    files.set(asset.name, bytes);
  }
  if (wrong.length) throw new Error(`downloaded assets differ from the manifest:\n${wrong.join('\n')}`);
  return files;
}

/** Checks the FFmpeg source tarball against FFmpeg's release signing key with gpg in a throwaway keyring. */
function verifyFfmpegSource(tarball, signature, key) {
  const home = mkdtempSync(join(tmpdir(), 'ffmpeg-gpg-'));
  try {
    const gpg = (...args) =>
      execFileSync('gpg', ['--batch', '--homedir', home, ...args], { encoding: 'utf8', stdio: 'pipe' });
    writeFileSync(join(home, 'key.asc'), key);
    writeFileSync(join(home, 'source.tar.xz'), tarball);
    writeFileSync(join(home, 'source.tar.xz.asc'), signature);
    gpg('--import', join(home, 'key.asc'));
    const status = execFileSync(
      'gpg',
      [
        '--batch',
        '--homedir',
        home,
        '--status-fd',
        '1',
        '--verify',
        join(home, 'source.tar.xz.asc'),
        join(home, 'source.tar.xz'),
      ],
      { encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] }
    );
    if (!new RegExp(`^\\[GNUPG:\\] VALIDSIG ${FFMPEG_KEY_FINGERPRINT}\\b`, 'm').test(status))
      throw new Error(`the FFmpeg source is not signed by ${FFMPEG_KEY_FINGERPRINT}`);
  } finally {
    rmSync(home, { recursive: true, force: true });
  }
}

const table = (rows) =>
  [
    '| Asset | Size | SHA-256 |',
    '|---|---:|---|',
    ...rows.map((row) => `| \`${row.name}\` | ${row.size} | \`${row.sha256}\` |`),
  ].join('\n');

/** The release's title and notes. */
export function releaseText(runtime, manifest, source, assets, extra = []) {
  const tag = manifest.release_tag;
  if (runtime === 'memory') {
    return {
      title: `Memory runtime ${tag.replace(/^runtime-/, '')} (PostgreSQL ${manifest.pg.major}.${manifest.pg.minor}, pgvector ${manifest.pgvector.version})`,
      notes: [
        `PostgreSQL ${manifest.pg.major}.${manifest.pg.minor} with pgvector ${manifest.pgvector.version}, the database Coy's memory runs on. Coy downloads the archive for its platform the first time memory is used and checks it against the SHA-256 in \`${MANIFESTS.memory}\`.`,
        '',
        `These are byte-identical copies of the assets of the \`${tag}\` release of ${source}, so that Coy downloads its runtime from its own releases. Each archive carries the PostgreSQL and pgvector licences (\`LICENSE.postgresql\`, \`LICENSE.pgvector\`, both under the PostgreSQL License).`,
        '',
        'This is not a Coy program release.',
        '',
        table(assets),
        '',
      ].join('\n'),
    };
  }
  const ffmpeg = ffmpegVersion(manifest);
  return {
    title: `Voice runtime ${tag.replace(/^voice-runtime-/, '')} (whisper.cpp, FFmpeg ${ffmpeg})`,
    notes: [
      `The tools Coy's voice input runs: \`whisper-server\` from ${manifest.source} and a minimal audio-transcode build of FFmpeg ${ffmpeg}. Coy downloads the files for its platform when voice is turned on and checks them against the SHA-256 in \`${MANIFESTS.voice}\`; the speech models come from Hugging Face.`,
      '',
      `The builds are byte-identical copies of the assets of the \`${tag}\` release of ${source}, so that Coy downloads them from its own releases.`,
      '',
      '- `whisper-server`: whisper.cpp is under the MIT License, whose text each zip carries (`LICENSE-whisper.cpp.txt`).',
      `- \`ffmpeg\`: FFmpeg is under the GNU Lesser General Public License version 2.1 or later; these builds enable no GPL or non-free part (\`ffmpeg -buildconf\` prints the configuration). The corresponding source, \`ffmpeg-${ffmpeg}.tar.xz\` as FFmpeg publishes it, is attached, checked against FFmpeg's release signing key (${FFMPEG_KEY_FINGERPRINT}).`,
      '',
      'This is not a Coy program release.',
      '',
      table([...assets, ...extra]),
      '',
    ].join('\n'),
  };
}

async function main() {
  const { values } = parseArgs({
    options: { runtime: { type: 'string' }, source: { type: 'string' }, out: { type: 'string' } },
  });
  const { runtime, source, out } = values;
  if (!Object.hasOwn(MANIFESTS, runtime ?? '') || !/^[\w.-]+\/[\w.-]+$/.test(source ?? '') || !out)
    throw new Error('usage: node scripts/runtime-mirror.mjs --runtime memory|voice --source owner/name --out dir');
  const manifest = JSON.parse(readFileSync(join(ROOT, MANIFESTS[runtime]), 'utf8'));
  const tag = manifest.release_tag;
  if (!/^[\w.-]+$/.test(tag ?? '') || /^v\d/.test(tag))
    throw new Error(`the manifest's release tag is not a runtime tag: ${tag}`);
  const assets = manifestAssets(runtime, manifest);
  const files = await collect(assets, (name) => sourceUrl(source, tag, name));
  const extra = [];
  if (runtime === 'voice') {
    const version = ffmpegVersion(manifest);
    const name = `ffmpeg-${version}.tar.xz`;
    const tarball = await fetchBytes(`https://ffmpeg.org/releases/${name}`);
    verifyFfmpegSource(
      tarball,
      await fetchBytes(`https://ffmpeg.org/releases/${name}.asc`),
      await fetchBytes(FFMPEG_KEY_URL)
    );
    files.set(name, tarball);
    extra.push({ name, size: tarball.length, sha256: sha256(tarball) });
  }
  const dir = resolve(out);
  mkdirSync(join(dir, 'assets'), { recursive: true });
  for (const [name, bytes] of files) writeFileSync(join(dir, 'assets', name), bytes);
  const { title, notes } = releaseText(runtime, manifest, source, assets, extra);
  writeFileSync(join(dir, 'tag'), tag);
  writeFileSync(join(dir, 'title'), title);
  writeFileSync(join(dir, 'notes.md'), notes);
  console.log(`${tag}: ${files.size} files checked against ${MANIFESTS[runtime]}`);
}

if (process.argv[1] && pathToFileURL(resolve(process.argv[1])).href === import.meta.url) {
  main().catch((error) => {
    console.error(`[runtime-mirror] ${error.message}`);
    process.exitCode = 1;
  });
}
