#!/usr/bin/env node
// Node 22, no npm install required. The pre-release check of the Gecko engine in a packed desktop bundle (docs/adr/0040), as a person has it who
// wants it for the first time: the core downloads Gecko from Mozilla, compares it with the checksum that this version of Coy knows and unpacks it,
// `core/native-tools/engine/coy-gecko` starts it behind its fence, it shows a page of the web and stays away from this computer, and it is removed.
//   node scripts/check-bundle-gecko.mjs --bundle <dir>
// Unlike the other checks it needs the web: Mozilla's server and example.com.
import assert from 'node:assert/strict';
import { once } from 'node:events';
import { createServer } from 'node:http';
import { setTimeout as delay } from 'node:timers/promises';
import { parseArgs } from 'node:util';
import { withCore } from './bundle-core.mjs';

const { values } = parseArgs({ options: { bundle: { type: 'string' } } });
assert(values.bundle, 'usage: node scripts/check-bundle-gecko.mjs --bundle <dir>');

// Nothing may ever ask this server.
const asked = [];
const home = createServer((request, response) => {
  asked.push(request.url);
  response.end();
}).listen(0, '127.0.0.1');
await once(home, 'listening');

/** What a proxy or an authority of the machine that runs this needs. A runner of GitHub has neither. */
const env = Object.fromEntries(
  ['HTTPS_PROXY', 'HTTP_PROXY', 'NO_PROXY', 'SSL_CERT_FILE']
    .filter((name) => process.env[name])
    .map((name) => [name, process.env[name]])
);

try {
  const found = await withCore({ bundle: values.bundle, engine: 'coy-gecko', seconds: 420, env }, async (core) => {
    assert.deepEqual(core.capabilities.browserGecko, { state: 'available' });
    const ask = async (method, params) => {
      const { result, error } = await core.call(method, params);
      assert(!error, `${method}: ${JSON.stringify(error)}`);
      return result;
    };
    const want = { engine: 'gecko', url: 'https://example.com/' };
    assert.equal((await ask('browser/gecko/read')).state, 'absent');
    assert(JSON.stringify((await core.call('browser/surface/attach', want)).error).includes('geckoNotInstalled'));

    let began = Date.now();
    const took = () => `${((Date.now() - began) / 1000).toFixed(1)} s`;
    let status = await ask('browser/gecko/install');
    // Mozilla's server is not ours: one more try, as a person would press the button again.
    for (let tries = 1; status.state !== 'ready'; ) {
      if (status.state === 'failed') {
        assert(tries < 3, JSON.stringify(status));
        console.log(`Gecko did not come: ${status.error}`);
        tries += 1;
        await delay(10_000);
        await ask('browser/gecko/install');
      }
      await delay(200, undefined, { signal: core.signal });
      status = await ask('browser/gecko/read');
    }
    const came = took();

    began = Date.now();
    // A page that cannot be loaded is told as well, with the reason.
    const ends = ({ type, title, loading, missing }) => type === 'facts' && !loading && Boolean(title || missing);
    const said = await core.hear(await ask('browser/surface/attach', want), (heard) => heard.some(ends));
    const { title, missing } = said.find(ends);
    assert(!missing, `the page did not load: ${JSON.stringify(missing)}`);
    assert.equal(title, 'Example Domain');
    const shown = took();
    const fence = await core.fence();
    assert.match(fence, /^the engine is behind its fence: /);
    assert.equal(said[0].type, 'ready', JSON.stringify(said[0]));

    // This computer is not for a page of the web, by whatever name (ADR 0030).
    const inside = await core.call('browser/surface/attach', {
      engine: 'gecko',
      url: `http://127.0.0.1:${home.address().port}/`,
    });
    assert(inside.error, JSON.stringify(inside));
    assert.deepEqual(asked, []);

    assert.equal((await ask('browser/gecko/remove')).state, 'absent');
    return `Gecko ${status.version} came in ${came}, ${fence}, a page of the web was shown in ${shown}, and it was removed`;
  });
  console.log(`gecko OK: ${found}`);
} finally {
  home.closeAllConnections();
  home.close();
}
