// GitHub's releases as far as the app asks for them (native/phone/android, dev.dkk115.coy.update): a list with one release in it, and its
// app. The first download breaks off in its middle, as a phone's does on the way out of the house.
import { createHash } from 'node:crypto';
import { once } from 'node:events';
import { readFileSync } from 'node:fs';
import { createServer } from 'node:http';

export async function playReleases(file, version) {
  const app = readFileSync(file);
  // The ranges that were asked for, `undefined` for the whole.
  const asked = [];
  const server = createServer((request, response) => {
    if (request.url === '/list') {
      const asset = {
        name: `coy-phone-${version}.apk`,
        state: 'uploaded',
        size: app.length,
        digest: `sha256:${createHash('sha256').update(app).digest('hex')}`,
        browser_download_url: `${address}/app`,
      };
      const body = `Coy v${version}.\n\n## Changes since the one before\n\n### New\n\n- 새 버전입니다\n\n## Files\n`;
      response.writeHead(200, { 'content-type': 'application/json' });
      return response.end(
        JSON.stringify([{ tag_name: `v${version}`, draft: false, prerelease: true, body, assets: [asset] }])
      );
    }
    if (request.url !== '/app') return response.writeHead(404).end();
    const { range } = request.headers;
    asked.push(range);
    const from = Number(/^bytes=(\d+)-$/.exec(range ?? '')?.[1] ?? 0);
    const rest = app.subarray(from);
    const part = { 'content-range': `bytes ${from}-${app.length - 1}/${app.length}` };
    response.writeHead(from ? 206 : 200, { 'content-length': rest.length, ...(from ? part : {}) });
    if (asked.length > 1) return response.end(rest);
    response.write(rest.subarray(0, Math.floor(rest.length / 2)), () => response.destroy());
  });
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  const { port } = server.address();
  const address = `http://127.0.0.1:${port}`;
  const close = () => {
    server.closeAllConnections();
    server.close();
  };
  return { port, list: `${address}/list`, asked, close };
}
