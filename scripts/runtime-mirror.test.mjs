import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { fileURLToPath } from 'node:url';

import { MANIFESTS, collect, ffmpegVersion, manifestAssets, releaseText, sourceUrl } from './runtime-mirror.mjs';

const root = fileURLToPath(new URL('..', import.meta.url));
const read = (runtime) => JSON.parse(readFileSync(`${root}${MANIFESTS[runtime]}`, 'utf8'));

test('the memory manifest names one archive per platform, each with its SHA-256 and size', () => {
  const assets = manifestAssets('memory', read('memory'));
  assert.equal(assets.length, Object.keys(read('memory').assets).length);
  for (const asset of assets) {
    assert.match(asset.name, /^mixdog-runtime-[a-z0-9]+-[a-z0-9]+-pg[\d.]+-pgvector[\d.]+\.tar\.gz$/);
    assert.match(asset.sha256, /^[0-9a-f]{64}$/);
    assert.ok(asset.size > 0);
  }
});

test('the voice manifest names every ffmpeg build and every whisper-server variant once', () => {
  const manifest = read('voice');
  const assets = manifestAssets('voice', manifest);
  const variants = Object.values(manifest.platforms).flatMap((platform) => platform.variants);
  assert.equal(assets.length, Object.keys(manifest.ffmpeg.platforms).length + variants.length);
  assert.equal(new Set(assets.map((asset) => asset.name)).size, assets.length);
  assert.ok(assets.some((asset) => asset.name.startsWith('ffmpeg-')));
  assert.ok(assets.some((asset) => asset.name.startsWith('whisper-server-')));
  assert.equal(ffmpegVersion(manifest), manifest.ffmpeg.version.split('-')[0]);
});

test('an asset is fetched from the release of the same tag in the source repository', () => {
  assert.equal(
    sourceUrl('tribgames/mixdog', 'runtime-v0.4.2', 'mixdog-runtime-linux-x64-pg16.4-pgvector0.8.2.tar.gz'),
    'https://github.com/tribgames/mixdog/releases/download/runtime-v0.4.2/mixdog-runtime-linux-x64-pg16.4-pgvector0.8.2.tar.gz'
  );
});

test('nothing is accepted unless every download matches the manifest', async () => {
  const good = Buffer.from('the right bytes');
  const assets = [
    { name: 'a.tar.gz', size: good.length, sha256: createHash('sha256').update(good).digest('hex') },
    { name: 'b.tar.gz', size: good.length, sha256: '0'.repeat(64) },
  ];
  await assert.rejects(
    collect(
      assets,
      (name) => name,
      async () => good
    ),
    /b\.tar\.gz: 15 bytes, [0-9a-f]{64}; the manifest says 15 bytes, 0{64}/
  );
  const files = await collect(
    assets.slice(0, 1),
    (name) => name,
    async () => good
  );
  assert.deepEqual([...files.keys()], ['a.tar.gz']);
});

test('a manifest asset without a SHA-256 or a size is refused', () => {
  assert.throws(
    () => manifestAssets('memory', { assets: { x: { url: 'https://example.test/x.tar.gz', size: 1 } } }),
    /SHA-256/
  );
  assert.throws(() => manifestAssets('memory', { assets: {} }), /names no assets/);
});

test('the notes name every asset with its checksum, and the voice notes the FFmpeg source and licences', () => {
  for (const runtime of ['memory', 'voice']) {
    const manifest = read(runtime);
    const assets = manifestAssets(runtime, manifest);
    const extra =
      runtime === 'voice'
        ? [{ name: `ffmpeg-${ffmpegVersion(manifest)}.tar.xz`, size: 1, sha256: 'f'.repeat(64) }]
        : [];
    const { title, notes } = releaseText(runtime, manifest, 'tribgames/mixdog', assets, extra);
    assert.ok(title.length > 0);
    for (const asset of [...assets, ...extra])
      assert.ok(notes.includes(`| \`${asset.name}\` | ${asset.size} | \`${asset.sha256}\` |`));
    assert.match(notes, /This is not a Coy program release\./);
    if (runtime === 'voice') assert.match(notes, /Lesser General Public License version 2\.1 or later/);
    else assert.match(notes, /LICENSE\.postgresql/);
  }
});
