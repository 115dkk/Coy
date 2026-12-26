#!/usr/bin/env node
// Node 22, no npm install required. The Gecko that this version of Coy knows (native/coy-gecko/version.json, docs/adr/0040): Mozilla's long-term
// version (ESR), unchanged, by its checksum.
//   node scripts/gecko.mjs unpack <folder>   downloads the one for this system, compares it with its checksum and unpacks it, for the tests
//   node scripts/gecko.mjs newest            fails when Mozilla has a newer long-term version
//   node scripts/gecko.mjs newest --write    writes that one into version.json
// An installed Coy does the first itself (mixdog-app-server-daemon, engine_process/gecko.rs).
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { existsSync, mkdirSync, readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const FILE = fileURLToPath(new URL('../native/coy-gecko/version.json', import.meta.url));
const RELEASES = 'https://ftp.mozilla.org/pub/firefox/releases';
const VERSIONS = 'https://product-details.mozilla.org/1.0/firefox_versions.json';

/** The names of Mozilla's files for the systems that Coy is for. */
const FILES = {
  'linux-x86_64': (version) => `linux-x86_64/en-US/firefox-${version}.tar.xz`,
  'linux-aarch64': (version) => `linux-aarch64/en-US/firefox-${version}.tar.xz`,
  'windows-x86_64': (version) => `win64/en-US/Firefox Setup ${version}.exe`,
  'windows-aarch64': (version) => `win64-aarch64/en-US/Firefox Setup ${version}.exe`,
};

/** The answer to a request, tried three times. */
async function ask(url, options) {
  for (let attempt = 1; ; attempt += 1) {
    try {
      const answer = await fetch(url, { redirect: 'error', signal: AbortSignal.timeout(300_000), ...options });
      assert(answer.ok, `${url}: HTTP ${answer.status}`);
      return answer;
    } catch (error) {
      if (attempt === 3) throw error;
      await new Promise((done) => setTimeout(done, attempt * 5_000));
    }
  }
}

/** Mozilla's list of checksums, by the names of the files. */
export function sums(text) {
  const lines = text.split('\n').map((line) => /^([0-9a-f]{64}) [ *](.+)$/.exec(line));
  return new Map(lines.filter(Boolean).map(([, sum, name]) => [name, sum]));
}

/** What version.json says of a version. `bytes` asks for the size of a file. */
export async function describe(version, checksums, bytes) {
  const platforms = {};
  for (const [platform, name] of Object.entries(FILES)) {
    const file = name(version);
    const sha256 = checksums.get(file);
    assert(sha256, `Mozilla names no checksum for ${file}`);
    platforms[platform] = { file: encodeURI(file), bytes: await bytes(file), sha256 };
  }
  return { version, platforms };
}

async function newest(write) {
  const now = JSON.parse(readFileSync(FILE, 'utf8')).version;
  const { FIREFOX_ESR: version } = await (await ask(VERSIONS)).json();
  assert.match(version, /^\d+(\.\d+){1,2}esr$/);
  if (version === now) return console.log(`Gecko ${now} is Mozilla's newest long-term version.`);
  if (!write) {
    const how =
      'Write it with `node scripts/gecko.mjs newest --write` and open a pull request, which tries it on both systems.';
    console.error(
      `::error file=native/coy-gecko/version.json::Coy has Gecko ${now}, and Mozilla has ${version}. ${how}`
    );
    process.exit(1);
  }
  const folder = `${RELEASES}/${version}`;
  const checksums = sums(await (await ask(`${folder}/SHA256SUMS`)).text());
  const bytes = async (file) =>
    Number((await ask(`${folder}/${encodeURI(file)}`, { method: 'HEAD' })).headers.get('content-length'));
  writeFileSync(FILE, `${JSON.stringify(await describe(version, checksums, bytes), null, 2)}\n`);
  console.log(`Gecko ${now} -> ${version}`);
}

async function unpack(folder) {
  const { version, platforms } = JSON.parse(readFileSync(FILE, 'utf8'));
  const windows = process.platform === 'win32';
  const pin = platforms[`${windows ? 'windows' : 'linux'}-${process.arch === 'arm64' ? 'aarch64' : 'x86_64'}`];
  const body = Buffer.from(await (await ask(`${RELEASES}/${version}/${pin.file}`)).arrayBuffer());
  assert.equal(body.length, pin.bytes);
  assert.equal(createHash('sha256').update(body).digest('hex'), pin.sha256, 'not the file that version.json names');
  const beside = `${folder}.download`;
  mkdirSync(beside, { recursive: true });
  const archive = join(beside, windows ? 'setup.exe' : 'firefox.tar.xz');
  writeFileSync(archive, body);
  if (windows) {
    // Mozilla's setup unpacks itself into a folder and installs nothing.
    execFileSync(archive, [`/ExtractDir=${join(beside, 'out')}`], { stdio: 'inherit', timeout: 120_000 });
    const inside = [join(beside, 'out', 'core'), join(beside, 'out')].find((one) =>
      existsSync(join(one, 'firefox.exe'))
    );
    assert(inside, 'the setup has left no program');
    renameSync(inside, folder);
  } else {
    execFileSync('tar', ['-xJf', archive, '-C', beside], { stdio: 'inherit', timeout: 120_000 });
    renameSync(join(beside, 'firefox'), folder);
  }
  rmSync(beside, { recursive: true, force: true, maxRetries: 10, retryDelay: 500 });
  console.log(`Gecko ${version} is in ${folder}`);
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const [task, what] = process.argv.slice(2);
  if (task === 'unpack' && what) {
    mkdirSync(dirname(resolve(what)), { recursive: true });
    await unpack(resolve(what));
  } else if (task === 'newest') await newest(what === '--write');
  else {
    console.error('usage: node scripts/gecko.mjs unpack <folder> | newest [--write]');
    process.exit(2);
  }
}
