#!/usr/bin/env node
// Node 22, no npm install required. An agent uses a page of this computer with the engine of a packed desktop bundle: every action of its browser
// tool goes from a model through the core to the engine, and what comes of it is read from the page. The core's tests answer for an engine and the
// engine's tests ask for a core; here the two meet. 0.20.0 was published with a `type` that never worked, because one named a key that the other
// did not know.
//   node scripts/check-bundle-agent.mjs --bundle <dir> [--only here|web]
// It does all of it twice: on this computer, where nobody is asked, and on a site of the web, where the person is asked before a script runs and
// before something is sent. The site is behind a proxy of this script. Only the far end of the connection to the model is a fixture. It takes no
// window and no display.
import assert from 'node:assert/strict';
import { randomUUID } from 'node:crypto';
import { once } from 'node:events';
import { mkdtempSync, rmSync } from 'node:fs';
import { createServer } from 'node:http';
import { connect } from 'node:net';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { parseArgs } from 'node:util';
import { withCore } from './bundle-core.mjs';

const { values } = parseArgs({ options: { bundle: { type: 'string' }, only: { type: 'string' } } });
assert(values.bundle, 'usage: node scripts/check-bundle-agent.mjs --bundle <dir> [--only here|web]');

/** It writes down what happens to it. What is of use below the screen has to be brought into view first. */
const page = `<!doctype html><meta charset="utf-8"><title>Agent</title>
<style>#far { margin-top: 2500px } #log { position: fixed; top: 0; right: 0; width: 45% }</style>
<p><input id="name" aria-label="Name" value="before"></p>
<p><select id="color" aria-label="Color"><option value="red">Red</option><option value="blue">Blue</option></select></p>
<p id="spot" role="button" aria-label="Spot">Spot</p>
<div id="editor" contenteditable role="textbox" aria-label="Editor">rich</div>
<p><button id="ask">Ask</button> <a href="/next">Next</a></p>
<div id="far"><p><label><input id="agree" type="checkbox" aria-label="Agree"> Agree</label></p>
<p><button id="deep">Deep</button></p></div><p>The very end</p>
<pre id="log">log:</pre>
<script>
  const say = (text) => { log.textContent += ' ' + text; };
  const { log, name: field } = Object.fromEntries(['log', 'name'].map((id) => [id, document.getElementById(id)]));
  const on = (id, kind, text) => document.getElementById(id).addEventListener(kind, (event) => say(text(event)));
  on('name', 'change', () => 'change=' + field.value);
  on('color', 'change', (event) => 'color=' + event.target.value);
  on('agree', 'change', (event) => 'agree=' + event.target.checked);
  on('spot', 'mouseover', () => 'hover');
  on('spot', 'click', (event) => (event.ctrlKey ? 'ctrl-' : '') + 'click=' + event.isTrusted);
  on('deep', 'click', () => 'deep');
  on('editor', 'input', (event) => 'editor=' + event.target.textContent);
  on('ask', 'click', () => 'answer=' + confirm('Go on?'));
  document.addEventListener('keydown', (event) => {
    if (event.target === field && event.key.length === 1 && !event.ctrlKey) return;
    say('key=' + (event.ctrlKey ? 'Ctrl+' : '') + (event.shiftKey ? 'Shift+' : '') + event.key);
  });
  console.error('from the page');
</script>`;

const named = (role, name) => ({ target: { role, name } });
const field = named('textbox', 'Name');
const editor = named('textbox', 'Editor');
/** Servo has no editor for rich text yet (Gecko has), and then the agent has to hear so. */
const edited = (text) => new RegExp(`^Error[\\s\\S]*no editor for rich text|editor=${text}`);
/** What the agent does, and what has to be in the answer. */
const steps = (origin) => [
  ['navigate', { url: `${origin}/` }, /Agent/],
  ['snapshot', {}, /textbox "Name" value="before"/],
  ['type', { ...field, text: 'typed Text 1' }, /value="typed Text 1"/],
  ['press', { key: 'Control+A' }, /key=Ctrl\+a/],
  ['press', { key: 'Backspace' }, /textbox "Name"(?! value)/],
  ['fill', { ...field, text: 'filled' }, /change=filled/],
  ['press', { key: 'Shift+Tab' }, /key=Shift\+Tab/],
  ['fill', { ...editor, text: 'filled' }, edited('filled')],
  ['type', { ...editor, text: 'typed' }, edited('typed')],
  ['select', { ...named('combobox', 'Color'), values: ['blue'] }, /color=blue/],
  ['hover', named('button', 'Spot'), /hover/],
  ['click', { ...named('button', 'Spot'), modifiers: ['Control'] }, /ctrl-click=true/],
  ['fill', { ...named('checkbox', 'Agree'), checked: true }, /agree=true/],
  ['click', named('button', 'Deep'), /deep/],
  ['scroll', { dy: -5000 }, /Scroll: 0px down/],
  ['scroll', { text: 'The very end' }, /Scroll: [1-9]\d*px down/],
  // The dialog holds the page, so this one is told as an error although the click has arrived.
  ['click', named('button', 'Ask'), /^Error[\s\S]*blocking the page: "Go on\?"/],
  ['handle_dialog', { accept: true }, /answer=true/],
  [
    'sequence',
    {
      steps: [
        { action: 'fill', ...field, text: 'row' },
        { action: 'press', key: 'End' },
      ],
    },
    /key=End/,
  ],
  ['evaluate', { script: '[...document.querySelectorAll("option")].map((o) => o.value).join("+")' }, /red\+blue/],
  ['extract', { selector: 'option' }, /Blue/],
  ['locate', { query: 'Deep' }, /Deep/],
  ['wait', { text: 'The very end' }, /The very end/],
  ['console', {}, /from the page/],
  ['read', {}, /The very end/],
  ['snapshot', { mode: 'visual' }, /image/i],
  ['click', named('link', 'Next'), /The next page/],
  ['back', {}, /textbox "Name"/],
  ['navigate', { reload: true }, /log:\s*$/],
  ['status', {}, /./],
  ['hide', {}, /./],
  ['open', {}, /./],
  ['list_tabs', {}, /Agent/],
  ['close_tab', { all: true }, /./],
];

// Mutations require UUIDv7. Keep the random tail and variant, replacing the timestamp and version.
function opId() {
  const ms = Date.now().toString(16).padStart(12, '0');
  return `${ms.slice(0, 8)}-${ms.slice(8)}-7${randomUUID().slice(15)}`;
}

async function listens(handler) {
  const server = createServer(handler).listen(0, '127.0.0.1');
  await once(server, 'listening');
  return server;
}

const HOST = 'agent.example.com';
const site = await listens((request, response) => {
  // A proxy is asked with the whole address.
  const { pathname } = new URL(request.url, `http://${HOST}`);
  response.setHeader('content-type', 'text/html; charset=utf-8');
  response.end(pathname === '/' ? page : '<!doctype html><title>Next</title><p>The next page</p>');
});
const { port } = site.address();
// Servo asks a proxy for a tunnel, for http too. There is nothing behind this one but the site.
site.on('connect', (request, socket, first) => {
  if (request.url !== `${HOST}:80`) return socket.end('HTTP/1.1 502 Bad Gateway\r\n\r\n');
  const inside = connect(port, '127.0.0.1', () => {
    socket.write('HTTP/1.1 200 OK\r\n\r\n');
    inside.write(first);
    inside.pipe(socket).pipe(inside);
  });
  inside.on('error', () => socket.destroy());
  socket.on('error', () => inside.destroy());
});

const { promise: failed, reject: fail } = Promise.withResolvers();
failed.catch(() => {});

const words = (content) =>
  typeof content === 'string' ? content : content.map((part) => part.text ?? `[${part.type}]`).join('\n');

/** By the prompt of its turn: what the agent does, and what came back of each step. */
const turns = new Map();
const model = await listens(async (request, response) => {
  try {
    let text = '';
    for await (const chunk of request) text += chunk;
    if (request.method !== 'POST') return response.end(JSON.stringify({ data: [{ id: 'fixture' }] }));
    const { messages } = JSON.parse(text);
    const asked = messages.filter(({ role }) => role === 'user').map(({ content }) => words(content));
    const { todo, answers } = [...turns].find(([prompt]) => asked.some((said) => said.includes(prompt)))[1];
    const done = messages.filter(({ role }) => role === 'tool');
    const last = messages.at(-1);
    // A picture comes in a message of its own after the answer.
    if (done.length)
      answers[done.length - 1] = words(done.at(-1).content) + (last.role === 'user' ? words(last.content) : '');
    const [action, input] = todo[done.length] ?? [];
    // The browser is one of the tools that a model gets on demand.
    const call = action && {
      name: 'call_tool',
      arguments: JSON.stringify({ name: 'browser', arguments: { action, input } }),
    };
    const delta = call
      ? { tool_calls: [{ index: 0, id: `call_${done.length}`, type: 'function', function: call }] }
      : { content: 'Done.' };
    response.writeHead(200, { 'content-type': 'text/event-stream' });
    for (const choice of [
      { delta: { role: 'assistant', ...delta }, finish_reason: null },
      { delta: {}, finish_reason: call ? 'tool_calls' : 'stop' },
    ])
      response.write(`data: ${JSON.stringify({ model: 'fixture', choices: [{ index: 0, ...choice }] })}\n\n`);
    response.end('data: [DONE]\n\n');
  } catch (error) {
    response.writeHead(400).end();
    fail(error);
  }
});

const project = mkdtempSync(join(tmpdir(), 'coy-agent-page-'));

async function use({ call, hears, answer, signal }, provider, name, origin) {
  const began = Date.now();
  const ask = async (method, params) => {
    const { result, error } = await call(method, params);
    assert(!error, `${method}: ${JSON.stringify(error)}`);
    return result;
  };
  if (!provider.id) {
    const input = {
      schemaVersion: 2,
      name: 'Local',
      protocol: 'openai-chat',
      baseURL: `http://127.0.0.1:${model.address().port}/v1`,
      auth: 'none',
      modelOverrides: { fixture: { manual: true } },
    };
    Object.assign(provider, await ask('account/saveCustomProvider', { opId: opId(), input }));
    const defaultRoute = { provider: provider.id, model: 'fixture' };
    await ask('config/completeOnboarding', { opId: opId(), payload: { defaultRoute } });
  }
  const { thread } = await ask('thread/start', {
    opId: opId(),
    kind: 'task',
    projectPath: project,
    draft: { projectPath: project },
    session: { toolProfile: 'interactive' },
  });
  await ask('thread/resume', { threadId: thread.id, window: { lastItems: 512 } });
  /** What the person was asked about, and allowed once. */
  const allowed = [];
  const ended = hears(({ id, method, params }) => {
    if (method === 'item/browser/requestApproval') {
      allowed.push(params.action);
      answer(id, { approved: true });
    }
    return method === 'turn/completed' && params.threadId === thread.id && params.turn;
  });
  const [prompt, at] = [`Use the page ${name}.`, Date.now()];
  const [todo, answers] = [steps(origin), []];
  turns.set(prompt, { todo, answers });
  const options = { displayText: prompt, submittedAt: at, clientSubmissionId: `coy-desktop-${at}` };
  await ask('turn/start', { opId: opId(), threadId: thread.id, input: { prompt, options } });
  const late = new Promise((_, reject) => {
    const end = () => reject(new Error(`no end after ${answers.length} steps: ${answers.at(-1)}`));
    signal.addEventListener('abort', end, { once: true });
  });
  const turn = await Promise.race([ended, failed, late]);
  assert.equal(turn.status, 'completed', JSON.stringify(turn.error));
  const wrong = todo.flatMap(([action, input, expected], step) => {
    const got = answers[step] ?? 'nothing';
    if (expected.test(got) && (!got.startsWith('Error') || expected.source.startsWith('^Error'))) return [];
    return [`${action} ${JSON.stringify(input)}\n  expected ${expected}, got: ${got.slice(0, 1500)}`];
  });
  assert.equal(wrong.length, 0, `${name}: ${wrong.length} of ${todo.length} steps failed\n${wrong.join('\n')}`);
  // Pages of this computer are free. On the web the model's script waits for the person.
  assert.deepEqual([...new Set(allowed)], name === 'here' ? [] : ['evaluate'], `asked about ${allowed}`);
  return `${name}: ${todo.length} steps, ${((Date.now() - began) / 1000).toFixed(1)} s`;
}

try {
  const proxy = `http://127.0.0.1:${port}`;
  const env = {
    COY_DISABLE_MODEL_CATALOG_WARMUP: '1',
    COY_DISABLE_PROVIDER_WARMUP: '1',
    COY_DISABLE_LIVE_CLI_VERSIONS: '1',
    HTTP_PROXY: proxy,
    http_proxy: proxy,
  };
  const places = Object.entries({ here: `http://localhost:${port}`, web: `http://${HOST}` });
  const wanted = places.filter(([name]) => !values.only || name === values.only);
  assert(wanted.length, `unknown: ${values.only}`);
  const said = await withCore({ bundle: values.bundle, engine: 'coy-engine', seconds: 240, env }, async (core) => {
    const [provider, results] = [{}, []];
    for (const [name, origin] of wanted) results.push(await use(core, provider, name, origin));
    return results;
  });
  console.log(`agent OK with the packed engine: ${said.join('; ')}`);
} finally {
  for (const server of [site, model]) {
    server.closeAllConnections();
    server.close();
  }
  rmSync(project, { recursive: true, force: true, maxRetries: 5 });
}
