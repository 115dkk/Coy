#!/usr/bin/env node
// Drives the software phone (native/phone, `coy-soft-phone`: the phone's core in a console) against a real `coyd` on an isolated
// profile, with a scripted model over HTTP, and requires what a person would see:
//   New task: it starts in a folder with its first message. The connection is cut in the middle of the reply, the rest of the
//     turn runs while the phone is away, and the phone shows it all once: the same text a second phone reads afterwards.
//   Request: a command asks for leave. The connection is cut while it is on the screen, the answer typed meanwhile waits for the
//     next one, and the command runs once.
//   The rules that the core proposes for a command, taken on the phone, and a new folder for a task.
//   Message to a session that is there, a reply that streams, a turn that another phone stops, and the list of sessions.
// The phone connects through a proxy of this script, which cuts, so nothing in the phone or the core knows of the test. The proxy
// brings it to the core as what it is: a phone (origin `relay`), to which not every call is open.
// Usage: node scripts/rust-core/soft-phone.mjs --coyd <coyd> --phone <coy-soft-phone>
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { createServer as createHttpServer } from 'node:http';
import { connect, createServer } from 'node:net';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { startCore, within } from './lib/core-session.mjs';

// Something that has not come by now hangs: it fails with a message instead of waiting.
const HANG_MS = 60_000;
const MODEL = 'scripted';
const FIRST_HALF = 'One, two, three, ';
const SECOND_HALF = 'four, five and six.';

/** A hook that has the person asked before every command: the plain calls of a task ask nobody otherwise. */
function askBeforeCommands({ dataDir }) {
  const decision = {
    hookEventName: 'PreToolUse',
    permissionDecision: 'ask',
    permissionDecisionReason: 'It writes a file.',
  };
  const command = `echo '${JSON.stringify({ hookSpecificOutput: decision })}'`;
  const hooks = { PreToolUse: [{ matcher: '*', hooks: [{ type: 'command', command, shell: 'bash', timeout: 60 }] }] };
  writeFileSync(join(dataDir, 'hooks.json'), JSON.stringify({ hooks }));
}

/** The model: what it says depends on the last message of the person. A reply to "Count" stops in its middle until `go()`, and one
 *  to "Wait" never goes on. */
async function startModel() {
  const seen = [];
  let go;
  const held = new Promise((done) => (go = done));
  const server = createHttpServer(async (request, response) => {
    let body = '';
    for await (const part of request) body += part;
    if (request.method !== 'POST') {
      response.writeHead(200, { 'content-type': 'application/json' });
      return response.end(JSON.stringify({ object: 'list', data: [{ id: MODEL, object: 'model' }] }));
    }
    const { messages, tools } = JSON.parse(body);
    response.writeHead(200, { 'content-type': 'text/event-stream' });
    const event = (delta, finish_reason = null) =>
      response.write(`data: ${JSON.stringify({ model: MODEL, choices: [{ index: 0, delta, finish_reason }] })}\n\n`);
    const say = (content) => event({ role: 'assistant', content });
    const end = (reason) => {
      event({}, reason);
      response.end('data: [DONE]\n\n');
    };
    if (!tools?.length) {
      say('A title');
      return end('stop');
    }
    const last = JSON.stringify(messages.filter((message) => message.role === 'user').at(-1));
    const answersTool = messages.at(-1).role === 'tool';
    seen.push({ last, answersTool });
    if (last.includes('Count')) {
      say(FIRST_HALF);
      await held;
      say(SECOND_HALF);
    } else if (last.includes('Wait')) {
      return say('Let me see.');
    } else if (last.includes('Build') && !answersTool) {
      const call = { name: 'shell', arguments: JSON.stringify({ command: 'echo made >> made.txt' }) };
      event({ role: 'assistant', tool_calls: [{ index: 0, id: 'call_1', type: 'function', function: call }] });
      return end('tool_calls');
    } else if (last.includes('Build')) say('It is **built**.');
    else if (last.includes('Check') && !answersTool) {
      const call = { name: 'shell', arguments: JSON.stringify({ command: 'date -u' }) };
      event({ role: 'assistant', tool_calls: [{ index: 0, id: 'call_2', type: 'function', function: call }] });
      return end('tool_calls');
    } else for (const word of ['Fine, ', 'thank ', 'you.']) say(word);
    end('stop');
  });
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  const close = () => {
    server.closeAllConnections();
    server.close();
  };
  return { baseURL: `http://127.0.0.1:${server.address().port}`, seen, go, close };
}

/** The core's designated listener takes a connection that names a peer for a phone's, with a phone's rights and no more. */
const AS_A_PHONE = 'Mixdog-Relay-Peer: 50f7c0de-0000-4000-8000-000000000001';

/** The way between the phone and the core. `cut()` ends what is connected, and nobody comes through until `mend()`. */
async function startWay(port) {
  const sockets = new Set();
  let whole = true;
  let opened = 0;
  const server = createServer((phone) => {
    if (!whole) return phone.destroy();
    opened += 1;
    const core = connect(port, '127.0.0.1');
    // The phone's first words are the head of its request, which gets one line more.
    phone.once('data', (head) => {
      core.write(head.toString('latin1').replace('\r\n', `\r\n${AS_A_PHONE}\r\n`), 'latin1');
      phone.pipe(core);
    });
    core.pipe(phone);
    for (const [from, to] of [
      [phone, core],
      [core, phone],
    ]) {
      sockets.add(from);
      from.on('error', () => {});
      from.on('close', () => {
        sockets.delete(from);
        to.destroy();
      });
    }
  });
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  const cut = () => {
    whole = false;
    for (const socket of sockets) socket.destroy();
  };
  const mend = () => (whole = true);
  return { port: server.address().port, cut, mend, opened: () => opened, close: () => server.close(cut) };
}

/** A phone with a command: what it prints, and a way to type. */
function startPhone(bin, discovery, args) {
  const child = spawn(bin, ['--core', discovery, '--device', 'Test phone', ...args], { stdio: 'pipe' });
  const said = { stdout: '', stderr: '' };
  const waiting = new Set();
  for (const stream of ['stdout', 'stderr']) {
    child[stream].setEncoding('utf8').on('data', (text) => {
      said[stream] += text;
      for (const look of waiting) look();
    });
  }
  const closed = once(child, 'close').then(([code]) => code);
  /** Resolves once `stream` has `text`, `times` times. */
  const says = (stream, text, times = 1) => {
    const said_ = new Promise((done) => {
      const look = () => {
        if (said[stream].split(text).length <= times) return;
        waiting.delete(look);
        done();
      };
      waiting.add(look);
      look();
    });
    const early = closed.then((code) => {
      if (said[stream].split(text).length <= times)
        throw new Error(`the phone ended (${code}) without ${text}\n${said.stderr}`);
    });
    return within(Promise.race([said_, early]), HANG_MS, `"${text}" on the phone's ${stream}`).catch((error) => {
      child.kill();
      throw new Error(`${error.message}\nstdout:\n${said.stdout}\nstderr:\n${said.stderr}`);
    });
  };
  const type = (line) => child.stdin.write(`${line}\n`);
  /** Everything of stdout, once the phone has ended well. */
  const end = async () => {
    const code = await within(closed, HANG_MS, `the phone's ${args[0]}`).catch((error) => {
      child.kill();
      throw new Error(`${error.message}\nstdout:\n${said.stdout}\nstderr:\n${said.stderr}`);
    });
    assert.equal(code, 0, `${args[0]}: ${said.stderr}`);
    return said.stdout;
  };
  return { says, type, end, said };
}

export async function drive({ coyd, phone: bin }) {
  const root = realpathSync(mkdtempSync(join(tmpdir(), 'coy-soft-phone-')));
  const model = await startModel();
  let core;
  let way;
  let failure;
  try {
    core = await startCore({ staged: coyd, root, prepare: askBeforeCommands, readyTimeoutMs: HANG_MS });
    // What a person does once at the PC: a provider, and the main model. The phone names none for a new task.
    const { id: provider } = await core.call('account/saveCustomProvider', {
      input: { schemaVersion: 2, name: 'Scripted', protocol: 'openai-chat', baseURL: model.baseURL, auth: 'none' },
    });
    await core.call('config/completeOnboarding', { payload: {} });
    await core.call('route/set', { route: { provider, model: MODEL, keepMainModel: false } });
    way = await startWay(core.discovery.core.sshRpc.port);
    const discovery = join(root, 'phone.json');
    const doc = structuredClone(core.discovery);
    doc.core.rpc.port = way.port;
    writeFileSync(discovery, JSON.stringify(doc));
    const run = (...args) => startPhone(bin, discovery, args);
    const folder = join(root, 'project');
    mkdirSync(folder);

    const starting = run('new', folder, 'Count to six');
    await starting.says('stdout', FIRST_HALF);
    way.cut();
    await starting.says('stderr', 'connecting again');
    // The turn goes on without the phone.
    model.go();
    const session = /^session (\S+)$/m.exec(starting.said.stderr)[1];
    way.mend();
    const counted = `> Count to six\n${FIRST_HALF}${SECOND_HALF}\n- done\n`;
    assert.equal(await starting.end(), counted);
    assert.equal(await run('show', session).end(), counted, 'a second phone reads the same');

    const building = run('say', session, 'Build it');
    await building.says('stderr', 'or deny?');
    way.cut();
    await building.says('stderr', 'connecting again');
    building.type('allow');
    way.mend();
    const built = await building.end();
    assert.match(built, /^> Build it\n\* .*echo made.*\nIt is \*\*built\*\*\.\n- done\n$/);
    assert.equal(readFileSync(join(folder, 'made.txt'), 'utf8').trim(), 'made', 'the command ran once');

    const thanked = await run('say', session, 'Thanks, how are you?').end();
    assert.equal(thanked, '> Thanks, how are you?\nFine, thank you.\n- done\n');
    const waiting = run('say', session, 'Wait for it');
    await waiting.says('stdout', 'Let me see.');
    assert.equal(await run('stop', session).end(), '', 'a message that something has come of stays');
    const stopped = await waiting.end();
    assert.equal(stopped, '> Wait for it\nLet me see.\n- stopped\n');
    assert.equal(await run('show', session).end(), counted + built + thanked + stopped, 'each turn is there once');
    assert.deepEqual(
      model.seen.map(({ last, answersTool }) => [/Count|Build|Thanks|Wait/.exec(last)?.[0], answersTool]),
      [
        ['Count', false],
        ['Build', false],
        ['Build', true],
        ['Thanks', false],
        ['Wait', false],
      ],
      'the model was asked once for each step'
    );

    const listed = await run('list').end();
    const [id, mark, where] = listed.trim().split('\t');
    assert.deepEqual([id, mark, where], [session, '-', folder], listed);
    // The rules that the core proposes go on the list by a press on the phone, and the next command of the kind asks nobody.
    const checking = run('say', session, 'Check the time');
    await checking.says('stderr', 'or deny?');
    checking.type('rules');
    await checking.says('stderr', 'rules: date');
    await checking.end();
    const { config } = await core.call('config/read', { keys: ['commandRules'] });
    assert.deepEqual(config.commandRules, { allow: ['date'] });
    const unasked = run('say', session, 'Check the time again');
    await unasked.end();
    assert.doesNotMatch(unasked.said.stderr, /or deny\?/);

    const made = join(folder, 'notes');
    assert.equal((await run('make', folder, 'notes').end()).trim(), made);
    assert.ok(statSync(made).isDirectory());
    const refused = run('make', folder, 'notes');
    await assert.rejects(refused.end(), /Taken/, 'the same name a second time');
    // Twelve phones, two of which had to connect twice.
    assert.equal(way.opened(), 14);
  } catch (error) {
    failure = error;
    throw error;
  } finally {
    way?.close();
    model.close();
    // A core that does not stop is a failure of its own, unless it only follows from the first one.
    await core?.stop().catch((error) => {
      if (!failure) throw error;
    });
    rmSync(root, { recursive: true, force: true, maxRetries: 5 });
  }
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const named = (name) => {
    const at = process.argv.indexOf(name);
    return at > 0 && process.argv[at + 1] ? resolve(process.argv[at + 1]) : null;
  };
  const [coyd, phone] = [named('--coyd'), named('--phone')];
  if (!coyd || !phone) {
    console.error('usage: node scripts/rust-core/soft-phone.mjs --coyd <coyd> --phone <coy-soft-phone>');
    process.exit(2);
  }
  await drive({ coyd, phone });
  console.log(
    'the software phone started a task, was cut off twice, answered requests, made a folder, was stopped, and read it all again'
  );
}
