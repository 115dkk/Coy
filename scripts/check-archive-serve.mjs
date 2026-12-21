#!/usr/bin/env node
// Node 22, no npm install or tree-helper build required. Run the programs in place, not a dev staging copy.
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, statSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { parseArgs } from 'node:util';
import { isolatedEnv, isolatedPaths } from './rust-core/lib/core-session.mjs';

const { values } = parseArgs({ options: { programs: { type: 'string' } } });
assert(values.programs, 'usage: node scripts/check-archive-serve.mjs --programs <dir>');
const programs = resolve(values.programs);
const binary = (name) => join(programs, process.platform === 'win32' ? `${name}.exe` : name);
for (const name of ['coyd', 'coy', 'coy-askpass']) assert(statSync(binary(name)).isFile(), `missing ${name}`);
// The helpers the core runs from native-tools/ beside coyd (its package root when no JavaScript runtime is supplied).
for (const name of ['mixdog-graph', 'mixdog-computer']) {
  const tool = join(programs, 'native-tools', process.platform === 'win32' ? `${name}.exe` : name);
  assert(statSync(tool).isFile(), `missing native-tools/${name}`);
}
assert(!existsSync(join(programs, 'js-runtime.json')), 'the archive must not supply a JavaScript runtime manifest');

async function exchange(doc, dataDir, signal) {
  const socket = new WebSocket(`ws://127.0.0.1:${doc.core.rpc.port}/rpc`, {
    headers: { Authorization: `Bearer ${doc.endpoints.session.token}` },
  });
  let id = 0;
  async function call(method, params) {
    socket.send(JSON.stringify({ id: ++id, method, params }));
    for (;;) {
      const [event] = await once(socket, 'message', { signal });
      if (typeof event.data !== 'string') continue;
      const reply = JSON.parse(event.data);
      if (reply.id !== id || reply.method) continue;
      assert(!reply.error, `${method}: ${reply.error?.message}`);
      return reply.result;
    }
  }
  try {
    await once(socket, 'open', { signal });
    const clientInfo = { name: 'archive', version: doc.core.version, kind: 'desktop' };
    assert(await call('initialize', { clientInfo, capabilities: {} }));
    socket.send(JSON.stringify({ method: 'initialized' }));
    const { skills } = await call('skills/skillsStatus', {});
    const rules = await call('instructions/listInstructionFiles', { group: 'shared' });
    const builtins = skills.filter((row) => row.owner?.kind === 'builtin');
    const skill = builtins.find((row) => row.name === 'skill-creator');
    assert(skill, 'missing built-in skill-creator');
    assert(
      rules.some((row) => row.id === '05-tool-calls' && row.defaultBody),
      'missing shipped shared rule'
    );
    const shipped = join(dataDir, 'shipped');
    const [hash, ...extra] = readdirSync(shipped);
    assert.match(hash, /^[a-f0-9]{64}$/);
    assert.equal(extra.length, 0);
    assert.equal(readFileSync(join(shipped, hash, 'hash'), 'utf8'), hash);
    const src = join(shipped, hash, 'src');
    assert.equal(realpathSync(skill.filePath), realpathSync(join(src, 'defaults/skills/skill-creator/SKILL.md')));
    assert(statSync(join(src, 'rules/shared/05-tool-calls.md')).size > 0);
    return `initialize OK; ${builtins.length} built-in skills, ${rules.length} shared rules; shipped/${hash}/src`;
  } finally {
    socket.close();
  }
}

async function check(paths) {
  for (const dir of [paths.runtimeRoot, paths.home, paths.appData, paths.localAppData, paths.tmp])
    mkdirSync(dir, { recursive: true });
  const env = isolatedEnv(paths, { COY_DAEMON_SKIP_MEMORY: '1' });
  const child = spawn(binary('coyd'), ['serve'], {
    env,
    cwd: paths.root,
    windowsHide: true,
    stdio: ['ignore', 'ignore', 'pipe'],
  });
  let diagnostics = '';
  child.stderr.setEncoding('utf8').on('data', (chunk) => {
    diagnostics = (diagnostics + chunk).slice(-4096);
  });
  const exited = once(child, 'close');
  const signal = AbortSignal.timeout(90_000);
  try {
    await once(child, 'spawn');
    for (;;) {
      assert.equal(child.exitCode ?? child.signalCode, null, 'coyd exited before serving');
      const file = join(paths.runtimeRoot, 'daemon.json');
      if (existsSync(file)) {
        const doc = JSON.parse(readFileSync(file, 'utf8'));
        if (doc.core.state === 'serving') {
          assert.equal(doc.pid, child.pid);
          const result = await exchange(doc, paths.dataDir, signal);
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
        }
      }
      await delay(50, undefined, { signal });
    }
  } catch (error) {
    console.error(diagnostics);
    throw error;
  } finally {
    if (child.pid && child.exitCode === null && child.signalCode === null) child.kill('SIGKILL');
    await exited.catch(() => {});
  }
}

const root = mkdtempSync(join(tmpdir(), 'coy-archive-'));
try {
  console.log(await check(isolatedPaths(root)));
} finally {
  rmSync(root, { recursive: true, force: true, maxRetries: 5 });
}
