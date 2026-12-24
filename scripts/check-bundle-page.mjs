#!/usr/bin/env node
// Node 22, no npm install required. The pre-release check of the browser engine in a packed desktop bundle (ADR 0009): the core under `core/`
// starts `core/native-tools/engine/coy-engine` when a client asks for a page of this computer, the engine loads the page from a server in
// this script and runs its script, a link to the web is not followed, and the engine ends with the core. The engine has to say that it is
// behind its fence (ADR 0029): without one it goes on all the same, and nobody would notice.
//   node scripts/check-bundle-page.mjs --bundle <dir>
// It takes no window, no display and no graphics card. That the engine paints is its own self test's to show (.github/actions/build-engine).
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, statSync } from 'node:fs';
import { createServer } from 'node:http';
import { connect } from 'node:net';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { createInterface } from 'node:readline';
import { setTimeout as delay } from 'node:timers/promises';
import { parseArgs } from 'node:util';
import { isolatedEnv, isolatedPaths } from './rust-core/lib/core-session.mjs';

const { values } = parseArgs({ options: { bundle: { type: 'string' } } });
assert(values.bundle, 'usage: node scripts/check-bundle-page.mjs --bundle <dir>');
const core = join(resolve(values.bundle), 'core');
const exe = process.platform === 'win32' ? '.exe' : '';
const engine = join(core, 'native-tools', 'engine', `coy-engine${exe}`);
assert(statSync(engine).isFile(), `missing ${engine}`);

const signal = AbortSignal.timeout(120_000);

/** A page whose title only its script can have written, and which then goes to an address of the web. */
const page = `<!doctype html><meta charset="utf-8"><title>not run</title>
<script>
  document.title = '한글 ' + [1, 2, 3].map((n) => n * 2).join('');
  setTimeout(() => { location.href = 'https://example.com/elsewhere'; }, 300);
</script>`;

async function serving(child, runtimeRoot) {
  const file = join(runtimeRoot, 'daemon.json');
  for (;;) {
    assert.equal(child.exitCode ?? child.signalCode, null, 'coyd exited before serving');
    if (existsSync(file)) {
      const doc = JSON.parse(readFileSync(file, 'utf8'));
      if (doc.core.state === 'serving') return doc;
    }
    await delay(50, undefined, { signal });
  }
}

async function client(doc) {
  const socket = new WebSocket(`ws://127.0.0.1:${doc.core.rpc.port}/rpc`, {
    headers: { Authorization: `Bearer ${doc.endpoints.session.token}` },
  });
  await once(socket, 'open', { signal });
  let id = 0;
  const call = async (method, params) => {
    const asked = ++id;
    socket.send(JSON.stringify({ id: asked, method, params }));
    for (;;) {
      const [event] = await once(socket, 'message', { signal });
      const reply = JSON.parse(event.data);
      if (reply.id === asked && !reply.method) return reply;
    }
  };
  return { socket, call };
}

/** What the engine says over the link of a page, until `enough` of it was said. */
async function hear({ address, token }, enough) {
  const [host, port] = address.split(':');
  const link = connect({ host, port: Number(port) });
  await once(link, 'connect', { signal });
  link.write(`${JSON.stringify({ type: 'hello', token })}\n`);
  const said = [];
  const lines = createInterface({ input: link });
  signal.addEventListener('abort', () => link.destroy(), { once: true });
  for await (const line of lines) {
    said.push(JSON.parse(line));
    if (enough(said)) break;
  }
  link.end(`${JSON.stringify({ type: 'close' })}\n`);
  assert(enough(said), `the engine said only ${JSON.stringify(said)}`);
  return said;
}

async function check(paths) {
  for (const dir of [paths.runtimeRoot, paths.home, paths.appData, paths.localAppData, paths.tmp])
    mkdirSync(dir, { recursive: true });
  const asked = [];
  const site = createServer((request, response) => {
    asked.push(request.url);
    response.setHeader('content-type', 'text/html');
    response.end(page);
  }).listen(0, '127.0.0.1');
  await once(site, 'listening');
  // What the engine says on its standard error is the core's log, of which only warnings are shown unless it is asked for more.
  const env = isolatedEnv(paths, { COY_DAEMON_SKIP_MEMORY: '1', RUST_LOG: 'warn,helper=info' });
  const child = spawn(join(core, `coyd${exe}`), ['serve'], {
    env,
    cwd: paths.root,
    windowsHide: true,
    stdio: ['ignore', 'ignore', 'pipe'],
  });
  let diagnostics = '';
  const word = new Promise((resolve) => {
    child.stderr.setEncoding('utf8').on('data', (chunk) => {
      diagnostics = (diagnostics + chunk).slice(-8192);
      // biome-ignore lint/suspicious/noControlCharactersInRegex: the core colours its log
      const said = /the engine (is behind its fence|has no fence)[^\x1b\n]*?(?= *(?:\x1b|helper=|\n))/.exec(
        diagnostics
      );
      if (said) resolve(said[0]);
    });
  });
  const exited = once(child, 'close');
  try {
    await once(child, 'spawn');
    const doc = await serving(child, paths.runtimeRoot);
    const { socket, call } = await client(doc);
    const clientInfo = { name: 'bundle', version: doc.core.version, kind: 'desktop' };
    const greeting = await call('initialize', { clientInfo, capabilities: {} });
    assert.deepEqual(greeting.result?.capabilities?.browserEngine, { state: 'available' }, JSON.stringify(greeting));
    socket.send(JSON.stringify({ method: 'initialized' }));

    const elsewhere = await call('browser/surface/attach', { url: 'https://example.com/' });
    assert.equal(
      elsewhere.error?.data?.code ?? elsewhere.error?.data?.error?.code,
      'refused',
      JSON.stringify(elsewhere)
    );

    const url = `http://localhost:${site.address().port}/`;
    const began = Date.now();
    const attached = await call('browser/surface/attach', { url });
    assert(attached.result?.token, JSON.stringify(attached));
    const said = await hear(
      attached.result,
      (heard) =>
        heard.some(({ type, title }) => type === 'facts' && title === '한글 246') &&
        heard.some(({ type }) => type === 'elsewhere')
    );
    const took = Date.now() - began;
    assert.equal(said[0].type, 'ready', JSON.stringify(said[0]));
    assert.equal(said.find(({ type }) => type === 'elsewhere').url, 'https://example.com/elsewhere');
    assert(asked.includes('/'), 'the page came from this server');
    // It says so before it claims, but over two pipes, and the page comes by another way.
    const fence = await Promise.race([word, delay(5_000, 'the engine says nothing of its fence', { ref: false })]);
    assert.match(fence, /^the engine is behind its fence: /);
    socket.close();

    const stop = await fetch(`http://127.0.0.1:${doc.core.control.port}/mgmt/stop`, {
      method: 'POST',
      headers: { Authorization: `Bearer ${doc.endpoints.session.token}`, 'Content-Type': 'application/json' },
      body: JSON.stringify({ mode: 'whenIdle', reason: 'quit' }),
      signal,
    });
    assert(stop.ok, `stop: HTTP ${stop.status}`);
    const [code] = await Promise.race([exited, delay(15_000, [], { ref: false })]);
    assert.equal(code, 0, 'coyd did not stop cleanly');
    const seconds = (took / 1000).toFixed(1);
    return `page OK: coyd started the engine, ${fence}, the page ran its script and went nowhere else, ${seconds} s`;
  } catch (error) {
    console.error(diagnostics);
    throw error;
  } finally {
    if (child.pid && child.exitCode === null && child.signalCode === null) child.kill('SIGKILL');
    await exited.catch(() => {});
    site.closeAllConnections();
    site.close();
  }
}

const root = mkdtempSync(join(tmpdir(), 'coy-page-'));
try {
  console.log(await check(isolatedPaths(root)));
} finally {
  // Windows lets go of the engine's profile a moment after the engine is gone.
  rmSync(root, { recursive: true, force: true, maxRetries: 10, retryDelay: 500 });
}
