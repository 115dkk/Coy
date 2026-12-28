import assert from 'node:assert/strict';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import { playReleases } from './releases.mjs';

test('the first download breaks off, and the next one goes on where it stopped', async (t) => {
  const folder = mkdtempSync(join(tmpdir(), 'coy-releases-'));
  t.after(() => rmSync(folder, { recursive: true }));
  const app = Buffer.from(Array.from({ length: 200_000 }, (_, at) => at % 251));
  writeFileSync(join(folder, 'app.apk'), app);
  const releases = await playReleases(join(folder, 'app.apk'), '0.1.2');
  t.after(releases.close);
  const [release] = await (await fetch(releases.list)).json();
  assert.equal(release.tag_name, 'v0.1.2');
  const [asset] = release.assets;
  assert.deepEqual([asset.name, asset.size], ['coy-phone-0.1.2.apk', app.length]);
  const had = [];
  await assert.rejects(async () => {
    for await (const piece of (await fetch(asset.browser_download_url)).body) had.push(piece);
  });
  const half = Buffer.concat(had);
  assert.ok(half.length > 0 && half.length < app.length, `${half.length} of ${app.length}`);
  const rest = await fetch(asset.browser_download_url, { headers: { range: `bytes=${half.length}-` } });
  assert.equal(rest.status, 206);
  assert.equal(rest.headers.get('content-range'), `bytes ${half.length}-${app.length - 1}/${app.length}`);
  assert.ok(Buffer.concat([half, Buffer.from(await rest.arrayBuffer())]).equals(app));
  assert.deepEqual(releases.asked, [undefined, `bytes=${half.length}-`]);
});
