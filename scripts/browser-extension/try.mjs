import assert from 'node:assert/strict';
import { once } from 'node:events';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { createServer as listen } from 'node:net';
import { endianness, tmpdir } from 'node:os';
import { join } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import { parseArgs } from 'node:util';
import { key, open, packed, press, start } from './drive.mjs';

const { values } = parseArgs({
  options: { browser: { type: 'string' }, firefox: { type: 'string' }, start: { type: 'boolean' } },
});
assert.ok(['chromium', 'firefox'].includes(values.browser), '--browser chromium|firefox');
const firefox = values.browser === 'firefox';
assert.ok(!values.start || !firefox, '--start needs Chromium');
const profile = mkdtempSync(join(tmpdir(), 'coy-tab-'));
const ids = JSON.parse(
  readFileSync(
    new URL('../../native/core/crates/mixdog-app-protocol-host/src/v2/browser_link_ids.json', import.meta.url)
  )
);
const secret = 'never-show-935812';
const html = `<!doctype html><meta charset=utf-8><title>Coy trial</title>
<h1>Trial page</h1><button onclick="document.querySelector('h1').textContent='Button worked'">Press here</button>
<input aria-label="Short" value="first"><textarea aria-label="Long">second</textarea>
<input aria-label="Redirect" onfocus="document.querySelector('textarea').focus()">
<div contenteditable="true" role="textbox" aria-label="Editor">third</div>
<button onpointerdown="this.replaceWith(this.cloneNode(true))" onclick="document.title='Wrong target'">Moving</button>
<a href="/lose">Leave</a><input type=password aria-label="Password" value="${secret}"><iframe src="/frame"></iframe>
<script>
if(location.pathname==='/dirty') document.querySelector('textarea').value='A draft';
HTMLElement.prototype.click=()=>{throw Error('page implementation')};
Document.prototype.execCommand=()=>false;
document.addEventListener('input',()=>{document.querySelector('h1').textContent=[document.querySelector('input').value,document.querySelector('textarea').value,document.querySelector('div').textContent].join(' ')});</script>`;
const serve = () =>
  createServer((req, res) => {
    if (req.url === '/mine' || req.url === '/coy') {
      // A stream in each document tells us which tab actually went away.
      res.setHeader('Content-Type', 'text/event-stream');
      res.write('data: here\n\n');
      events.push({ stream: req.url, response: res });
      res.on('close', () => events.push({ closed: req.url }));
      return;
    }
    if (req.url === '/person' || req.url === '/arrived') {
      const stream = req.url === '/person' ? '/mine' : '/coy';
      res.end(`<title>My tab</title><p>Arrived</p><script>window.stream=new EventSource("${stream}")</script>`);
      return;
    }
    res.setHeader('Content-Type', 'text/html; charset=utf-8');
    res.end(
      req.url === '/frame' ? '<a href="/next">Frame link</a>' : req.url === '/next' ? '<p>Frame worked</p>' : html
    );
  }).listen(0, '127.0.0.1');
const [web, other] = [serve(), serve()];
await Promise.all([web, other].map((server) => once(server, 'listening')));
const address = (server) => `http://127.0.0.1:${server.address().port}`;
const events = [];
let socket,
  failure,
  n = 0;
const size = endianness() === 'LE' ? 'UInt32LE' : 'UInt32BE';
function send(message) {
  // link/state has the version. The current core leaves it implicit on forwarded requests.
  const data = Buffer.from(JSON.stringify(message));
  const header = Buffer.alloc(4);
  header[`write${size}`](data.length);
  socket.write(Buffer.concat([header, data]));
}
const pipe = join(profile, 'host.sock');
const host = listen((client) => {
  socket = client;
  let buf = Buffer.alloc(0);
  client.on('error', () => {});
  client.on('data', (chunk) => {
    buf = Buffer.concat([buf, chunk]);
    while (buf.length >= 4) {
      const len = buf[`read${size}`](0);
      if (buf.length < len + 4) break;
      const text = buf.subarray(4, 4 + len).toString();
      if (text.includes(secret)) {
        failure = new Error('password escaped');
        client.destroy();
        return;
      }
      const message = JSON.parse(text);
      if (message.jsonrpc !== '2.0') failure = new Error('Expected JSON-RPC 2.0');
      buf = buf.subarray(4 + len);
      if (message.method === 'link/hello') {
        if (message.params.browser !== (firefox ? 'firefox' : 'chrome') || message.params.protocol !== 1)
          failure = new Error('Invalid link hello');
        send({ jsonrpc: '2.0', method: 'link/state', params: { coy: 'ready' } });
        if (values.start) send({ id: 'sites', method: 'host/browser/link/sites', params: { origins: [address(web)] } });
      }
      events.push(message);
    }
  });
}).listen(pipe);
function register() {
  const name = 'dev.dkk115.coy';
  const folder = join(profile, firefox ? '.mozilla/native-messaging-hosts' : 'NativeMessagingHosts');
  mkdirSync(folder, { recursive: true });
  const program = join(profile, 'trial.cjs');
  writeFileSync(
    program,
    `#!${process.execPath}\nconst sock=require('node:net').connect(${JSON.stringify(pipe)});process.stdin.pipe(sock).pipe(process.stdout);sock.on('error',()=>process.exit(1));sock.on('close',()=>process.exit());process.stdin.on('end',()=>process.exit());`,
    { mode: 0o700 }
  );
  const allow = firefox
    ? { allowed_extensions: ids.firefox }
    : { allowed_origins: [`chrome-extension://${ids.chrome[0]}/`] };
  writeFileSync(
    join(folder, `${name}.json`),
    JSON.stringify({ name, description: 'Coy trial', type: 'stdio', path: program, ...allow })
  );
}
async function wait(test, what, timeout = 5000) {
  const until = Date.now() + timeout;
  do {
    if (failure) throw failure;
    const i = events.findIndex(test);
    if (i >= 0) return events.splice(i, 1)[0];
    await sleep(10);
  } while (Date.now() < until);
  throw new Error(`No ${what}; saw ${events.map((e) => e.method ?? e.id).join(', ')}`);
}
const notice = (method, extra = () => true) =>
  wait((e) => e.method === `host/browser/${method}` && extra(e.params), method).then((e) => e.params);
let pageId;
async function rpc(name, params = {}, code) {
  const id = ++n;
  send({ id, method: `host/browser/${name}`, params: { pageId, ...params } });
  const message = await wait((e) => e.id === id, name);
  assert.equal(message.error?.code, code, `${name}: ${JSON.stringify(message.error)}`);
  return message.result;
}
async function share() {
  await press(values.browser, () => firefox || wait((e) => e.method === 'link/hello', 'hello'));
  const offer = await notice('link/offer');
  assert.notEqual(offer.pageId, pageId);
  pageId = offer.pageId;
  const { facts } = await rpc('page/share', { origin: new URL(offer.url).origin });
  key('Escape');
  await sleep(1150);
  events.splice(0, events.length);
  console.log('Shared', facts.url);
  return facts;
}
async function exercise(navigate) {
  if (firefox) {
    await wait((e) => e.method === 'link/hello', 'hello');
    const origin = address(web);
    await rpc('link/sites', { origins: [] });
    const opened = await rpc('link/open', { url: `${origin}/arrived`, timeoutMs: 4000 });
    assert.equal(opened.origin, origin);
    await rpc('page/share', { pageId: opened.pageId, origin });
    await wait((e) => e.stream === '/coy', 'the background tab');
    const front = await rpc('link/current');
    assert.equal(front.title, 'Coy trial');
    await rpc('link/close', { pageId: opened.pageId });
    await wait((e) => e.closed === '/coy', 'the background tab closing');
    await rpc('page/share', { pageId: front.pageId, origin });
    await rpc('page/unshare', { pageId: front.pageId });
    console.log('Opened, shared and closed a background tab; the current tab stayed');
  }
  await share();
  const { payload, snapshotId, facts } = await rpc('snapshot', { mode: 'full' });
  const expect = { documentId: facts.documentId, snapshotId };
  const element = (name) => {
    const row = payload.elements.find((e) => e.name === name);
    assert.ok(row, `Missing ${name} in ${payload.elements.map((e) => e.name).join(', ')}`);
    return { snapshotId, ref: row.ref };
  };
  const call = async (name, asset, ...assetArgs) =>
    (await rpc('ref/call', { ...element(name), asset, assetArgs, expect })).value;
  const read = async (text) => {
    const result = await rpc('page/read', { kind: 'text' });
    assert.ok(result.payload.text.includes(text), `Expected ${text} in ${result.payload.text}`);
  };
  await read('Trial page');
  await rpc('page/read', { kind: 'text', options: { selector: 'input[type=password]', attributes: ['value'] } });
  const click = async (name) => {
    const { x, y } = await call(name, 'ref-point-probe');
    assert.ok(Number.isFinite(x));
    return { op: 'pointer', kind: 'click', button: 'left', x, y, hitGuard: element(name) };
  };
  const batch = (steps) => rpc('input/batch', { expect, steps, timeoutMs: 2000, stopOnDialog: true });
  const button = await click('Press here');
  for (const [step, after] of [
    [button, 'Button worked'],
    [await click('Frame link'), 'Frame worked'],
  ]) {
    assert.equal((await batch([step])).outcome, 'completed');
    await sleep(150);
    await read(after);
  }
  const moved = await batch([await click('Moving')]);
  assert.equal(moved.outcome, 'hitGuard');
  assert.equal(moved.completedSteps, 0);
  assert.equal(moved.facts.title, 'Coy trial');
  console.log('Snapshot, read, guarded clicks in page and frame, target replacement passed');
  for (const [name, text] of [
    ['Short', '한글'],
    ['Long', '여러 줄'],
    ['Editor', '편집기'],
  ]) {
    const reply = await call(name, 'fill-ref', text);
    assert.ok(!reply.error, `${name}: ${reply.error}`);
    if (reply.contentEditable) {
      const result = await batch([{ op: 'insertText', text }]);
      assert.equal(result.outcome, 'completed');
      assert.equal(result.timing.keyEvents, 0);
    }
    await read(text);
  }
  assert.ok((await call('Redirect', 'fill-ref', 'wrong field')).error);
  assert.ok((await call('Password', 'fill-ref', 'wrong field')).error);
  await read('여러 줄');
  await rpc('input/batch', { expect, steps: [{ op: 'press', key: 'Enter' }] }, -32601);
  await rpc('page/eval', { expression: 'document.title' }, -32601);
  console.log('Three fills, password redaction, key and script refusal passed');
  const [interrupted] = await Promise.all([
    batch([button]),
    sleep(30).then(() => key('Shift_L')),
    notice('userInput', (p) => p.held && p.reason === 'key'),
  ]);
  assert.equal(interrupted.outcome, 'userInput');
  await read('편집기');
  await navigate(`${address(web)}/dirty`);
  const next = await notice('page/facts', (p) => p.facts.url.endsWith('/dirty') && !p.facts.loading);
  assert.notEqual(next.facts.documentId, expect.documentId);
  await rpc('ref/call', { ...element('Short'), asset: 'connected' }, -32013);
  console.log('Same-origin navigation retired the old refs');
  await navigate(`${address(other)}/dirty`);
  await notice('page/shareEnded', (p) => p.pageId === pageId && p.reason === 'left');
  console.log('Person interrupted the act; a different port ended the share');
  await sleep(300);
  await share();
  await read('Trial page');
  const dirty = await rpc('snapshot', { mode: 'full' });
  const hitGuard = { snapshotId: dirty.snapshotId, ref: dirty.payload.elements.find((e) => e.name === 'Leave').ref };
  const { x, y } = (await rpc('ref/call', { ...hitGuard, asset: 'ref-point-probe' })).value;
  const leave = [{ op: 'pointer', kind: 'click', x, y, hitGuard }];
  await rpc('input/batch', { expect: { documentId: dirty.documentId }, steps: leave }, -32000);
  assert.ok((await rpc('snapshot', { mode: 'full' })).facts.url.endsWith('/dirty'));
  console.log('A draft from before the share blocked leaving the page');
  await rpc('page/unshare');
  console.log('Second share and unshare passed');
  if (!firefox) {
    await press(values.browser, () => wait((e) => e.method === 'link/hello', 'hello'), true);
    const offer = await notice('link/offer');
    assert.equal(offer.always, true);
    pageId = offer.pageId;
    await rpc('page/share', { origin: address(other) });
    await rpc('link/sites', { origins: [address(other)] });
    await rpc('page/unshare');
    assert.ok(!events.some((e) => e.method === 'host/browser/link/offer'));
    console.log('Always checkbox and browser permission made one offer');
  }
}
let driven, launcher;
async function openings() {
  const origin = address(web);
  const addon = packed(profile, values.browser, origin);
  for (const running of [false, true]) {
    const url = `${origin}/app`;
    let mine;
    if (running) {
      driven = start(profile, addon, `${origin}/person`, false);
      mine = (await wait((e) => e.stream === '/mine', 'the personal tab')).response;
      launcher = start(profile, addon, url);
      assert.equal(await launcher.exited, 0);
    } else driven = start(profile, addon, url);
    assert.deepEqual((await wait((e) => e.id === 'sites', 'sites')).result, {});
    const opened = await notice('link/opened');
    assert.equal(opened.url, url);
    assert.notEqual(opened.pageId, pageId);
    pageId = opened.pageId;
    await rpc('page/share', { origin });
    const { payload, snapshotId, documentId } = await rpc('snapshot', { mode: 'full' });
    const expect = { documentId, snapshotId };
    const ref = payload.elements.find((e) => e.name === 'Short').ref;
    await rpc('ref/call', { ref, snapshotId, expect, asset: 'fill-ref', assetArgs: ['from Coy'] });
    assert.match((await rpc('page/read', { kind: 'text' })).payload.text, /from Coy/);
    const next = `${origin}/arrived`;
    const { facts } = await rpc('page/navigate', { kind: 'url', url: next, expect });
    assert.equal(facts.url, next);
    assert.notEqual(facts.documentId, documentId);
    assert.equal(facts.loading, false);
    await rpc('page/navigate', { kind: 'url', url: address(other), expect: { documentId: facts.documentId } }, -32601);
    assert.match((await rpc('page/read', { kind: 'text' })).payload.text, /Arrived/);
    await wait((e) => e.stream === '/coy', 'the app document');
    await rpc('link/close');
    await wait((e) => e.closed === '/coy', 'the app closing');
    if (running) {
      assert.ok(driven.running() && !mine.destroyed);
      console.log(
        'Already running: opened, shared, snapshot, fill, navigate, origin refusal, closed; personal tab stayed'
      );
    } else {
      assert.equal(await driven.exited, 0);
      console.log('From off: opened, shared, snapshot, fill, navigate, origin refusal, closed; process exited 0');
    }
    events.length = 0;
  }
}
async function close() {
  socket?.destroy();
  host.close();
  web.close();
  other.close();
  await launcher?.close();
  await driven?.close();
  rmSync(profile, { recursive: true, force: true, maxRetries: 3 });
}
const hardStop = setTimeout(() => process.exit(1), 59000);
hardStop.unref();
const deadline = setTimeout(async () => {
  console.error('Trial timed out');
  await close();
  process.exit(1);
}, 53000);
try {
  register();
  if (values.start) await openings();
  else {
    driven = await open(values.browser, {
      profile,
      addon: packed(profile, values.browser),
      url: address(web),
      program: values.firefox,
      env: { TMPDIR: profile },
    });
    console.log(driven.version);
    await exercise(driven.navigate);
  }
  if (failure) throw failure;
} finally {
  await close();
  clearTimeout(deadline);
}
