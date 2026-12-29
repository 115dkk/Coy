// Node 22, no npm install required. The core of a packed desktop bundle, started in a home of its own and stopped again, for the checks that a
// release makes of its engines (check-bundle-page.mjs, check-bundle-agent.mjs, check-bundle-gecko.mjs).
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, statSync } from 'node:fs';
import { connect } from 'node:net';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { createInterface } from 'node:readline';
import { setTimeout as delay } from 'node:timers/promises';
import { isolatedEnv, isolatedPaths } from './rust-core/lib/core-session.mjs';

const exe = process.platform === 'win32' ? '.exe' : '';

async function serving(child, runtimeRoot, signal) {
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

/**
 * How a client of the core asks it over its socket: the answer is `{ result }` or `{ error }`. One listener hears them all: two messages can come at
 * once, and whoever waits for the next one alone misses the second.
 */
export function caller(socket, signal) {
  let id = 0;
  const waiting = new Map();
  socket.addEventListener('message', ({ data }) => {
    if (typeof data !== 'string') return;
    const reply = JSON.parse(data);
    if (!reply.method) waiting.get(reply.id)?.(reply);
  });
  return async (method, params = {}) => {
    const asked = ++id;
    const { promise, resolve: done, reject } = Promise.withResolvers();
    const late = () => reject(new Error(`${method}: no answer`));
    waiting.set(asked, done);
    signal.addEventListener('abort', late, { once: true });
    socket.send(JSON.stringify({ id: asked, method, params }));
    try {
      return await promise;
    } finally {
      waiting.delete(asked);
      signal.removeEventListener('abort', late);
    }
  };
}

/** What `wanted` makes of the first message of the core that it takes, or what it throws. */
function hearer(socket) {
  return (wanted) =>
    new Promise((done, fail) => {
      const listen = ({ data }) => {
        const said = typeof data === 'string' ? JSON.parse(data) : {};
        if (!said.method) return;
        try {
          const found = wanted(said);
          if (!found) return;
          done(found);
        } catch (error) {
          fail(error);
        }
        socket.removeEventListener('message', listen);
      };
      socket.addEventListener('message', listen);
    });
}

async function client(doc, signal) {
  const socket = new WebSocket(`ws://127.0.0.1:${doc.core.rpc.port}/rpc`, {
    headers: { Authorization: `Bearer ${doc.endpoints.session.token}` },
  });
  await once(socket, 'open', { signal });
  const call = caller(socket, signal);
  const clientInfo = { name: 'bundle', version: doc.core.version, kind: 'desktop' };
  const greeting = await call('initialize', { clientInfo, capabilities: {} });
  assert(greeting.result, JSON.stringify(greeting));
  socket.send(JSON.stringify({ method: 'initialized' }));
  return { socket, call, hears: hearer(socket), capabilities: greeting.result.capabilities };
}

/** What an engine says over the link of a page, until `enough` of it was said. */
async function hear({ address, token }, enough, signal) {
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
  assert(enough(said), `the engine said only ${JSON.stringify(said).slice(0, 4000)}`);
  return said;
}

/**
 * Starts the core of a bundle and hands `work` what it needs. Afterwards the core has to stop cleanly.
 * `env` is what the core runs with, for another program that is to find it.
 * `fence()` is what the engine that was started says of its fence: without one it goes on all the same, and nobody would notice (ADR 0029).
 */
export async function withCore({ bundle, engine, seconds, env = {} }, work) {
  const core = join(resolve(bundle), 'core');
  const program = join(core, 'native-tools', 'engine', `${engine}${exe}`);
  assert(statSync(program).isFile(), `missing ${program}`);
  const signal = AbortSignal.timeout(seconds * 1000);
  const root = mkdtempSync(join(tmpdir(), 'coy-page-'));
  const paths = isolatedPaths(root);
  for (const dir of [paths.runtimeRoot, paths.home, paths.appData, paths.localAppData, paths.tmp])
    mkdirSync(dir, { recursive: true });
  // What the engine says on its standard error is the core's log, of which only warnings are shown unless it is asked for more.
  const around = isolatedEnv(paths, { COY_DAEMON_SKIP_MEMORY: '1', RUST_LOG: 'warn,helper=info', ...env });
  const child = spawn(join(core, `coyd${exe}`), ['serve'], {
    env: around,
    cwd: paths.root,
    windowsHide: true,
    stdio: ['ignore', 'ignore', 'pipe'],
  });
  let diagnostics = '';
  const word = new Promise((done) => {
    child.stderr.setEncoding('utf8').on('data', (chunk) => {
      diagnostics = (diagnostics + chunk).slice(-8192);
      // biome-ignore lint/suspicious/noControlCharactersInRegex: the core colours its log
      const said = /the engine (is behind its fence|has no fence)[^\x1b\n]*?(?= *(?:\x1b|helper=|\n))/.exec(
        diagnostics
      );
      if (said) done(said[0]);
    });
  });
  // It says so before it claims, but over two pipes, and the page comes by another way.
  const fence = () => Promise.race([word, delay(5_000, 'the engine says nothing of its fence', { ref: false })]);
  const exited = once(child, 'close');
  try {
    await once(child, 'spawn');
    const doc = await serving(child, paths.runtimeRoot, signal);
    const { socket, call, hears, capabilities } = await client(doc, signal);
    const result = await work({
      call,
      hears,
      answer: (id, result) => socket.send(JSON.stringify({ id, result })),
      capabilities,
      fence,
      pid: child.pid,
      env: around,
      signal,
      hear: (page, enough) => hear(page, enough, signal),
    });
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
    return result;
  } catch (error) {
    console.error(diagnostics);
    throw error;
  } finally {
    if (child.pid && child.exitCode === null && child.signalCode === null) child.kill('SIGKILL');
    await exited.catch(() => {});
    // Windows lets go of an engine's profile a moment after the engine is gone.
    rmSync(root, { recursive: true, force: true, maxRetries: 10, retryDelay: 500 });
  }
}
