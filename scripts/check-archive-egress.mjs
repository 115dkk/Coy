#!/usr/bin/env node
// Which hosts a fresh core contacts while nothing is set up. README.md ("Network use") names them, and this holds a release to
// that. `coyd serve` starts in an isolated home and in a network of its own, which reaches nothing outside: a name server here
// writes down every name the core looks up and answers with this machine, and an interface that leads nowhere counts every
// packet the core sends past it. A desktop client connects and reads what the app's first screens show, the list of models
// among them, and the core is then left alone for --seconds.
// Linux only, as root or with sudo (network and mount namespaces of the kernel).
//   node scripts/check-archive-egress.mjs --programs <dir> [--seconds 60]
import assert from 'node:assert/strict';
import { execFileSync, spawn, spawnSync } from 'node:child_process';
import { createSocket } from 'node:dgram';
import { once } from 'node:events';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';

import { isolatedEnv, isolatedPaths } from './rust-core/lib/core-session.mjs';

const EXPECTED = {
  'api.github.com': 'the check for a newer release',
  'models.dev': 'model names, context windows and prices',
  'raw.githubusercontent.com': "LiteLLM's price table",
};

const { values } = parseArgs({
  options: { programs: { type: 'string' }, seconds: { type: 'string', default: '60' }, inside: { type: 'boolean' } },
});
assert(values.programs, 'usage: node scripts/check-archive-egress.mjs --programs <dir> [--seconds N]');
const coyd = join(resolve(values.programs), 'coyd');
assert(existsSync(coyd), `missing ${coyd}`);

if (!values.inside) {
  const own = ['unshare', '--net', '--mount', process.execPath, fileURLToPath(import.meta.url), '--inside'];
  const [program, ...args] = [...(process.getuid() === 0 ? [] : ['sudo']), ...own];
  const { status, error } = spawnSync(program, [...args, '--programs', values.programs, '--seconds', values.seconds], {
    stdio: 'inherit',
  });
  if (error) throw error;
  process.exit(status ?? 1);
}

const root = mkdtempSync(join(tmpdir(), 'coy-egress-'));
const ip = (...args) => execFileSync('ip', args, { stdio: 'inherit' });
/** The network of this process: the loopback, and a cable to nowhere that carries the default route. */
function isolateNetwork() {
  // The kernel announces itself on an IPv6 interface, which would count as traffic.
  if (existsSync('/proc/sys/net/ipv6/conf/all')) writeFileSync('/proc/sys/net/ipv6/conf/all/disable_ipv6', '1');
  ip('link', 'set', 'lo', 'up');
  ip('link', 'add', 'nowhere', 'type', 'veth', 'peer', 'name', 'far-end');
  ip('addr', 'add', '10.99.0.2/24', 'dev', 'nowhere');
  ip('link', 'set', 'nowhere', 'up');
  ip('link', 'set', 'far-end', 'up');
  // The gateway's address is given, so a packet leaves as itself and not as the question who the gateway is.
  ip('neigh', 'add', '10.99.0.1', 'lladdr', '02:00:00:00:00:01', 'dev', 'nowhere');
  ip('route', 'add', 'default', 'via', '10.99.0.1', 'dev', 'nowhere');
  const servers = join(root, 'resolv.conf');
  writeFileSync(servers, 'nameserver 127.0.0.1\n');
  execFileSync('mount', ['--bind', servers, '/etc/resolv.conf'], { stdio: 'inherit' });
}
/** The packets that left through the cable (/proc/net/dev: after the eight columns of what was received). */
const sentNowhere = () => {
  const row = readFileSync('/proc/net/dev', 'utf8')
    .split('\n')
    .find((line) => line.trim().startsWith('nowhere:'));
  return Number(row.split(':')[1].trim().split(/\s+/)[9]);
};

/** Proves the count: a packet to an address reserved for documentation must show. Returns the count to start from. */
async function proveCount() {
  const socket = createSocket('udp4');
  await new Promise((done, failed) => socket.send('.', 9, '192.0.2.1', (error) => (error ? failed(error) : done())));
  socket.close();
  assert.equal(sentNowhere(), 1, 'a packet that leaves this machine is not counted');
  return 1;
}

/** The addresses outside this machine that a TCP connection is being made to (/proc/net/tcp, state 02: SYN sent). */
function connecting() {
  const rows = readFileSync('/proc/net/tcp', 'utf8').trim().split('\n').slice(1);
  return rows
    .map((row) => row.trim().split(/\s+/))
    .filter(([, , , state]) => state === '02')
    .map(([, , remote]) => {
      const [address, port] = remote.split(':');
      return `${address
        .match(/../g)
        .reverse()
        .map((byte) => Number.parseInt(byte, 16))
        .join('.')}:${Number.parseInt(port, 16)}`;
    });
}

/** Answers every question with this machine, and writes its name down. */
async function nameServer(asked) {
  const server = createSocket('udp4');
  server.on('message', (question, from) => {
    const labels = [];
    let at = 12;
    for (; question[at]; at += question[at] + 1)
      labels.push(question.toString('latin1', at + 1, at + 1 + question[at]));
    asked.add(labels.join('.').toLowerCase());
    const end = at + 5;
    const ipv4 = question.readUInt16BE(at + 1) === 1;
    const header = Buffer.from([question[0], question[1], 0x81, 0x80, 0, 1, 0, ipv4 ? 1 : 0, 0, 0, 0, 0]);
    const answer = Buffer.from(ipv4 ? [0xc0, 12, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4, 127, 0, 0, 1] : []);
    server.send(Buffer.concat([header, question.subarray(12, end), answer]), from.port, from.address);
  });
  server.bind(53, '127.0.0.1');
  await once(server, 'listening');
  return server;
}

async function use(doc) {
  const socket = new WebSocket(`ws://127.0.0.1:${doc.core.rpc.port}/rpc`, {
    headers: { Authorization: `Bearer ${doc.endpoints.session.token}` },
  });
  const signal = AbortSignal.timeout(90_000);
  let id = 0;
  const call = async (method, params) => {
    socket.send(JSON.stringify({ id: ++id, method, params }));
    for (;;) {
      const [event] = await once(socket, 'message', { signal });
      const reply = typeof event.data === 'string' ? JSON.parse(event.data) : {};
      if (reply.id !== id || reply.method) continue;
      assert(!reply.error, `${method}: ${reply.error?.message}`);
      return reply.result;
    }
  };
  await once(socket, 'open', { signal });
  const clientInfo = { name: 'egress', version: doc.core.version, kind: 'desktop' };
  await call('initialize', { clientInfo, capabilities: { approvalsInbox: true } });
  socket.send(JSON.stringify({ method: 'initialized' }));
  await call('thread/list', { limit: 100 });
  await call('model/list', {});
  return socket;
}

async function serving(file, child, said) {
  for (const deadline = Date.now() + 90_000; Date.now() < deadline; await delay(100)) {
    assert.equal(child.exitCode ?? child.signalCode, null, `coyd ended before it served\n${said()}`);
    const doc = existsSync(file) ? JSON.parse(readFileSync(file, 'utf8')) : null;
    if (doc?.core?.state === 'serving') return doc;
  }
  throw new Error(`coyd did not serve within 90 s\n${said()}`);
}

const asked = new Set();
let server;
try {
  isolateNetwork();
  const before = await proveCount();
  server = await nameServer(asked);
  const paths = isolatedPaths(root);
  for (const dir of [paths.runtimeRoot, paths.home, paths.appData, paths.localAppData, paths.tmp])
    mkdirSync(dir, { recursive: true });
  const child = spawn(coyd, ['serve'], { env: isolatedEnv(paths, {}), cwd: root, stdio: ['ignore', 'ignore', 'pipe'] });
  let said = '';
  child.stderr.setEncoding('utf8').on('data', (chunk) => {
    said = (said + chunk).slice(-8192);
  });
  const exited = once(child, 'close');
  const outside = new Set();
  try {
    const doc = await serving(join(paths.runtimeRoot, 'daemon.json'), child, () => said);
    const socket = await use(doc);
    for (const end = Date.now() + Number(values.seconds) * 1000; Date.now() < end; await delay(200))
      for (const address of connecting()) outside.add(address);
    socket.close();
    await fetch(`http://127.0.0.1:${doc.core.control.port}/mgmt/stop`, {
      method: 'POST',
      headers: { Authorization: `Bearer ${doc.endpoints.session.token}`, 'Content-Type': 'application/json' },
      body: JSON.stringify({ mode: 'whenIdle', reason: 'quit' }),
    });
    const stopped = await Promise.race([exited, delay(20_000, null, { ref: false })]);
    assert(stopped, 'coyd did not stop');
  } finally {
    if (child.exitCode === null && child.signalCode === null) child.kill('SIGKILL');
    await exited.catch(() => {});
  }

  const names = [...asked].sort();
  const sent = sentNowhere() - before;
  console.log(`names looked up: ${names.join(', ') || 'none'}; packets sent elsewhere: ${sent}`);
  const strangers = names.filter((name) => !(name in EXPECTED));
  assert.deepEqual(strangers, [], `README.md names ${Object.keys(EXPECTED).join(', ')}; the core also asked for these`);
  // Every start reads the model catalog: without it the record itself is in doubt.
  assert(asked.has('models.dev'), 'the core looked up nothing it is known to look up');
  assert.equal(
    sent,
    0,
    `the core sent packets to addresses it did not look up: ${[...outside].join(', ') || 'no TCP connection'}`
  );
} finally {
  // The mount ends with this process's namespace.
  server?.close();
  rmSync(root, { recursive: true, force: true, maxRetries: 5 });
}
