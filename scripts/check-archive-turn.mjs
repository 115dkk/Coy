#!/usr/bin/env node
// Run the packed core in place. Only the remote end of the model connection is a fixture. With --shell a hook that is written for bash runs
// before the tool as well: on Windows in the shell that Coy brings along (native-tools/shell).
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { randomUUID } from 'node:crypto';
import { EventEmitter, once } from 'node:events';
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { parseArgs } from 'node:util';
import { isolatedEnv, isolatedPaths } from './rust-core/lib/core-session.mjs';

const { values } = parseArgs({ options: { programs: { type: 'string' }, shell: { type: 'boolean' } } });
assert(values.programs, 'usage: node scripts/check-archive-turn.mjs --programs <dir> [--shell]');
const binary = resolve(values.programs, process.platform === 'win32' ? 'coyd.exe' : 'coyd');
const model = 'fixture';
const prompt = 'Create turn.txt in this project.';
const finalText = 'The requested file is ready.';
const args = { file_path: 'turn.txt', old_string: '', new_string: 'archive-turn\n' };
const tool = { name: 'edit', arguments: JSON.stringify(args) };
const callId = 'call_create_file';

// What hooks for Claude Code do: read the call with jq, compare, pipe through a tool and awk, and write below /tmp.
const hookLine = String.raw`input=$(cat)
name=$(jq -r .tool_name <<< "$input")
if [[ "$name" == edit ]]; then
  printf '%s one\n%s two\n' "$name" "$name" > /tmp/coy-turn-$$ && cat /tmp/coy-turn-$$ | sort -r | awk '{print $2}' > hook.txt
  rm /tmp/coy-turn-$$
fi`;

// Mutations require UUIDv7. Keep the random tail and variant, replacing the timestamp and version.
function opId() {
  const ms = Date.now().toString(16).padStart(12, '0');
  return `${ms.slice(0, 8)}-${ms.slice(8)}-7${randomUUID().slice(15)}`;
}

function fakeModel(requests, fail) {
  return createServer(async (req, res) => {
    try {
      const request = { method: req.method, path: req.url, body: '' };
      requests.push(request);
      req.setEncoding('utf8');
      for await (const chunk of req) request.body += chunk;
      if (req.method === 'HEAD' && req.url === '/') return res.end();
      if (req.method === 'GET' && req.url === '/v1/models') {
        res.writeHead(200, { 'Content-Type': 'application/json' });
        res.end(JSON.stringify({ data: [{ id: model }] }));
        return;
      }
      assert.equal(req.method, 'POST');
      assert.equal(req.url, '/v1/chat/completions');
      const body = JSON.parse(request.body);
      assert.equal(body.model, model);
      assert.equal(body.stream, true);
      const count = requests.filter((r) => r.method === 'POST').length;
      assert(count <= 2, `unexpected chat request ${count}`);
      if (count === 1) {
        assert(
          body.tools.some((t) => t.function.name === tool.name),
          'edit not offered'
        );
        assert(
          body.messages.some((m) => m.role === 'user' && JSON.stringify(m.content).includes(prompt)),
          'missing prompt'
        );
      } else {
        const result = body.messages.find((m) => m.role === 'tool' && m.tool_call_id === callId);
        assert.match(result?.content, /Created .*turn\.txt \(13 bytes\)/);
      }
      const delta =
        count === 1
          ? { tool_calls: [{ index: 0, id: callId, type: 'function', function: tool }] }
          : { content: finalText };
      res.writeHead(200, { 'Content-Type': 'text/event-stream' });
      const event = (choice) => res.write(`data: ${JSON.stringify({ model, choices: [{ index: 0, ...choice }] })}\n\n`);
      event({ delta: { role: 'assistant', ...delta }, finish_reason: null });
      event({ delta: {}, finish_reason: count === 1 ? 'tool_calls' : 'stop' });
      res.end('data: [DONE]\n\n');
    } catch (error) {
      res.writeHead(400).end();
      fail(error);
    }
  });
}

async function exchange(doc, baseURL, projectPath, notifications, signal, fail) {
  const socket = new WebSocket(`ws://127.0.0.1:${doc.core.rpc.port}/rpc`, {
    headers: { Authorization: `Bearer ${doc.endpoints.session.token}` },
  });
  // A snapshot or approval can arrive before the reply to the call that triggered it.
  const inbox = new EventEmitter();
  let reply;
  socket.addEventListener('message', ({ data }) => {
    try {
      const frame = JSON.parse(data);
      if (frame.method) notifications.push(frame);
      else reply = frame;
      inbox.emit('changed');
    } catch (error) {
      fail(error);
    }
  });
  socket.addEventListener('error', (event) => fail(event.error ?? new Error('socket error')));
  const closed = () => fail(new Error('socket closed'));
  socket.addEventListener('close', closed);
  const send = (frame) => socket.send(JSON.stringify(frame));
  async function wait(read) {
    for (;;) {
      const frame = read();
      if (frame) return frame;
      await once(inbox, 'changed', { signal });
    }
  }
  let id = 0;
  async function call(method, params) {
    send({ id: ++id, method, params });
    await wait(() => reply?.id === id);
    assert(!reply.error, `${method}: ${JSON.stringify(reply.error)}`);
    return reply.result;
  }
  try {
    await once(socket, 'open', { signal });
    const clientInfo = { name: 'archive', version: doc.core.version, kind: 'desktop' };
    assert(await call('initialize', { clientInfo, capabilities: { approvalsInbox: true } }));
    send({ method: 'initialized' });
    const input = {
      schemaVersion: 2,
      name: 'Local',
      protocol: 'openai-chat',
      baseURL,
      auth: 'none',
      modelOverrides: { [model]: { manual: true } },
    };
    const provider = await call('account/saveCustomProvider', { opId: opId(), input });
    assert(provider.id);
    const defaultRoute = { provider: provider.id, model };
    await call('config/completeOnboarding', { opId: opId(), payload: { defaultRoute } });
    const route = await call('agent/getLeadHomeRoute', {});
    assert.equal(route.provider, provider.id);
    assert.equal(route.model, model);
    const { thread } = await call('thread/start', {
      opId: opId(),
      kind: 'task',
      projectPath,
      draft: { projectPath },
      session: { toolProfile: 'interactive' },
    });
    const threadId = thread.id;
    async function open() {
      const from = notifications.length;
      await call('thread/resume', { threadId, window: { lastItems: 512 } });
      const snapshot = await wait(() =>
        notifications.slice(from).find((n) => n.method === 'thread/snapshot' && n.params.thread.id === threadId)
      );
      return snapshot.params.items;
    }
    await open();
    const submittedAt = Date.now();
    const options = { displayText: prompt, submittedAt, clientSubmissionId: `coy-desktop-${submittedAt}` };
    const started = await call('turn/start', { opId: opId(), threadId, input: { prompt, options } });
    assert.equal(started.kind, 'started');
    const completed = (n) =>
      n.method === 'turn/completed' && n.params.threadId === threadId && n.params.turn.id === started.turnId;
    const approval = (n) => n.method === 'item/tool/requestApproval';
    const request = await wait(() => notifications.find((n) => approval(n) || completed(n)));
    assert(approval(request), 'turn ended without approval');
    assert.equal(request.params.threadId, threadId);
    assert.equal(request.params.turnId, started.turnId);
    assert.equal(request.params.name, tool.name);
    assert.deepEqual(request.params.args, args);
    const file = join(projectPath, 'turn.txt');
    assert(!existsSync(file), 'file written before approval');
    assert(request.id != null);
    const result = { approved: true };
    send({ id: request.id, result });
    const resolved = await wait(() =>
      notifications.find((n) => n.method === 'serverRequest/resolved' && n.params.requestId === request.id)
    );
    assert.equal(resolved.params.resolution.kind, 'decided');
    assert.equal(resolved.params.resolution.decision.approved, true);
    assert.equal(resolved.params.resolution.decision.remember, 'once');
    const end = await wait(() => notifications.find(completed));
    assert.equal(end.params.turn.status, 'completed');
    assert(!end.params.turn.error);
    assert.equal(notifications.filter(approval).length, 1);
    assert.equal(readFileSync(file, 'utf8'), 'archive-turn\n');
    if (values.shell) assert.equal(readFileSync(join(projectPath, 'hook.txt'), 'utf8'), 'two\none\n');
    const items = await open();
    assert(
      items.some((item) => item.type === 'agentMessage' && item.text === finalText),
      'missing final reply'
    );
  } finally {
    socket.removeEventListener('close', closed);
    socket.close();
  }
}

async function stopCore(doc, exited) {
  const stop = await fetch(`http://127.0.0.1:${doc.core.control.port}/mgmt/stop`, {
    method: 'POST',
    headers: { Authorization: `Bearer ${doc.endpoints.session.token}`, 'Content-Type': 'application/json' },
    body: JSON.stringify({ mode: 'whenIdle', reason: 'quit' }),
    signal: AbortSignal.timeout(3000),
  });
  assert(stop.ok, `stop: HTTP ${stop.status}`);
  const code = await Promise.race([exited, delay(12_000, undefined, { ref: false })]);
  assert.equal(code, 0, 'core did not stop cleanly');
}

async function check(paths) {
  for (const dir of [paths.runtimeRoot, paths.dataDir, paths.appData, paths.localAppData, paths.tmp, paths.workspace])
    mkdirSync(dir, { recursive: true });
  // A coding task normally edits local files without asking. Keep its default mode and ask only for this edit.
  const toolBefore = [{ tool: 'edit', match: 'turn.txt', action: 'ask' }];
  const handler = { type: 'command', shell: 'bash', command: hookLine, timeout: 30, onFailure: 'block' };
  const hooks = values.shell ? { PreToolUse: [{ matcher: 'edit', hooks: [handler] }] } : undefined;
  writeFileSync(join(paths.dataDir, 'hooks.json'), JSON.stringify({ toolBefore, hooks }));
  const requests = [];
  const notifications = [];
  const controller = new AbortController();
  const fail = (error) => controller.abort(error);
  const signal = AbortSignal.any([controller.signal, AbortSignal.timeout(70_000)]);
  const server = fakeModel(requests, fail);
  let diagnostics = '';
  try {
    server.listen(0, '127.0.0.1');
    await once(server, 'listening', { signal });
    const baseURL = `http://127.0.0.1:${server.address().port}/v1`;
    const child = spawn(binary, ['serve'], {
      env: isolatedEnv(paths, {
        COY_DAEMON_SKIP_MEMORY: '1',
        COY_DISABLE_MODEL_CATALOG_WARMUP: '1',
        COY_DISABLE_PROVIDER_WARMUP: '1',
        COY_DISABLE_LIVE_CLI_VERSIONS: '1',
      }),
      cwd: paths.root,
      windowsHide: true,
      stdio: ['ignore', 'ignore', 'pipe'],
    });
    child.stderr.setEncoding('utf8').on('data', (chunk) => {
      diagnostics = (diagnostics + chunk).slice(-4096);
    });
    const exited = new Promise((resolveExit) => child.once('close', resolveExit));
    const earlyExit = (code) => fail(new Error(`core exited: ${code}`));
    child.once('close', earlyExit);
    let doc;
    let failure;
    try {
      await once(child, 'spawn', { signal });
      const file = join(paths.runtimeRoot, 'daemon.json');
      for (;;) {
        if (existsSync(file)) {
          const state = JSON.parse(readFileSync(file, 'utf8'));
          assert.equal(state.pid, child.pid);
          if (state.core.state === 'serving') {
            doc = state;
            break;
          }
        }
        await delay(50, undefined, { signal });
      }
      await exchange(doc, baseURL, paths.workspace, notifications, signal, fail);
    } catch (error) {
      failure = signal.reason ?? error;
    }
    child.off('close', earlyExit);
    try {
      if (doc) await stopCore(doc, exited);
    } catch (error) {
      if (failure) throw new AggregateError([failure, error], 'turn and shutdown failed');
      throw error;
    } finally {
      if (child.pid && child.exitCode === null && child.signalCode === null) child.kill('SIGKILL');
      await Promise.race([exited, delay(3000, undefined, { ref: false })]);
    }
    if (failure) throw failure;
    signal.throwIfAborted();
    assert.equal(requests.filter((r) => r.method === 'POST').length, 2);
    if (values.shell && process.platform === 'win32') {
      const laidOut = readdirSync(join(paths.dataDir, 'shell'), { withFileTypes: true })
        .filter((entry) => entry.isDirectory())
        .map((entry) => entry.name);
      assert(laidOut.length === 1 && /^[0-9a-f]{12}$/.test(laidOut[0]), `the shell was laid out as ${laidOut}`);
    }
  } catch (error) {
    console.error(diagnostics);
    for (const n of notifications) console.error(JSON.stringify(n));
    for (const r of requests) console.error(r.method, r.path);
    throw error;
  } finally {
    server.close();
    server.closeAllConnections();
  }
}

const start = performance.now();
const root = mkdtempSync(join(tmpdir(), 'archive-turn-'));
try {
  await check(isolatedPaths(root));
} finally {
  rmSync(root, { recursive: true, force: true, maxRetries: 5 });
}
console.log(
  `turn OK: approval answered, edit wrote turn.txt, ${values.shell ? 'a hook ran in bash, ' : ''}2 model requests, ${((performance.now() - start) / 1000).toFixed(1)} s`
);
