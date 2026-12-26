#!/usr/bin/env node
// Node 22, no npm install required. The pre-release check of the browser engine in a packed desktop bundle (ADR 0009): the core under `core/`
// starts `core/native-tools/engine/coy-engine` when a client asks for a page of this computer, the engine loads the page from a server in
// this script and runs its script, a link to the web is not followed, and the engine ends with the core. The engine has to say that it is
// behind its fence (ADR 0029).
//   node scripts/check-bundle-page.mjs --bundle <dir>
// It takes no window, no display and no graphics card. That the engine paints is its own self test's to show (.github/actions/build-engine).
import assert from 'node:assert/strict';
import { once } from 'node:events';
import { createServer } from 'node:http';
import { parseArgs } from 'node:util';
import { withCore } from './bundle-core.mjs';

const { values } = parseArgs({ options: { bundle: { type: 'string' } } });
assert(values.bundle, 'usage: node scripts/check-bundle-page.mjs --bundle <dir>');

/** A page whose title only its script can have written, and which then goes to an address of the web. */
const page = `<!doctype html><meta charset="utf-8"><title>not run</title>
<script>
  document.title = '한글 ' + [1, 2, 3].map((n) => n * 2).join('');
  setTimeout(() => { location.href = 'https://example.com/elsewhere'; }, 300);
</script>`;

const asked = [];
const site = createServer((request, response) => {
  asked.push(request.url);
  response.setHeader('content-type', 'text/html');
  response.end(page);
}).listen(0, '127.0.0.1');
await once(site, 'listening');

try {
  const found = await withCore({ bundle: values.bundle, engine: 'coy-engine', seconds: 120 }, async (core) => {
    assert.deepEqual(core.capabilities.browserEngine, { state: 'available' });
    const elsewhere = await core.call('browser/surface/attach', { url: 'https://example.com/' });
    assert.equal(
      elsewhere.error?.data?.code ?? elsewhere.error?.data?.error?.code,
      'refused',
      JSON.stringify(elsewhere)
    );

    const began = Date.now();
    const attached = await core.call('browser/surface/attach', { url: `http://localhost:${site.address().port}/` });
    assert(attached.result?.token, JSON.stringify(attached));
    const said = await core.hear(
      attached.result,
      (heard) =>
        heard.some(({ type, title }) => type === 'facts' && title === '한글 246') &&
        heard.some(({ type }) => type === 'elsewhere')
    );
    const seconds = ((Date.now() - began) / 1000).toFixed(1);
    assert.equal(said[0].type, 'ready', JSON.stringify(said[0]));
    assert.equal(said.find(({ type }) => type === 'elsewhere').url, 'https://example.com/elsewhere');
    assert(asked.includes('/'), 'the page came from this server');
    const fence = await core.fence();
    assert.match(fence, /^the engine is behind its fence: /);
    return `${fence}, the page ran its script and went nowhere else, ${seconds} s`;
  });
  console.log(`page OK: coyd started the engine, ${found}`);
} finally {
  site.closeAllConnections();
  site.close();
}
