// Exercise the application through the office connection, with both fences in place.
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { existsSync, mkdtempSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { request } from 'node:http';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { createInterface } from 'node:readline';
import { test } from 'node:test';
import { setTimeout as wait } from 'node:timers/promises';
import { fileURLToPath, pathToFileURL } from 'node:url';

const gecko = process.env.COY_GECKO_DIR;
const target = process.env.CARGO_TARGET_DIR ?? fileURLToPath(new URL('../../../target', import.meta.url));
const windows = process.platform === 'win32';
const program = join(target, 'debug', windows ? 'coy-gecko.exe' : 'coy-gecko');
const options = { skip: (!gecko || !existsSync(program)) && 'Build coy-gecko and set COY_GECKO_DIR', timeout: 45000 };

async function launch(t) {
  const home = mkdtempSync(join(tmpdir(), 'coy-office-'));
  const profile = join(home, 'profile');
  const child = spawn(program, ['--layout', resolve(gecko), '--headless=new', `--user-data-dir=${profile}`, '--no-sandbox']);
  const closed = once(child, 'exit');
  t.after(async () => {
    child.stdin.end();
    const timer = setTimeout(() => child.kill('SIGKILL'), 5000);
    await closed;
    clearTimeout(timer);
    for (let i = 0; i < 100 && readdirSync(profile).length; i++) await wait(50);
    const left = readdirSync(profile);
    rmSync(home, { recursive: true, force: true });
    assert.deepEqual(left, []);
  });
  const ready = Promise.withResolvers();
  let log = '';
  createInterface({ input: child.stderr }).on('line', line => {
    if (line.startsWith('DevTools listening on ')) ready.resolve(line.split(' ').at(-1));
    else log += `${line}\n`;
  });
  closed.then(() => ready.reject(new Error(log)));
  const url = await ready.promise;
  assert.match(url, /^ws:\/\/127\.0\.0\.1:\d+\/[a-f0-9]{64}$/);
  return { child, url, home, profile, closed };
}

async function connect(url) {
  const socket = new WebSocket(url);
  await once(socket, 'open');
  let id = 0;
  const events = [];
  const pending = new Map();
  socket.onmessage = ({ data }) => {
    const message = JSON.parse(data);
    if (!message.id) return events.push(message);
    const promise = pending.get(message.id);
    pending.delete(message.id);
    if (message.error) promise.reject(Object.assign(new Error(message.error.message), { code: message.error.code }));
    else promise.resolve(message.result);
  };
  function ask(method, params = {}, sessionId) {
    const call = Promise.withResolvers();
    pending.set(++id, call);
    socket.send(JSON.stringify({ id, method, params, sessionId }));
    return call.promise;
  }
  const { browserContextId } = await ask('Target.createBrowserContext', { disposeOnDetach: true });
  const { targetId } = await ask('Target.createTarget', { url: 'about:blank', browserContextId });
  const { sessionId } = await ask('Target.attachToTarget', { targetId, flatten: true });
  const page = (method, params) => ask(method, params, sessionId);
  const evaluate = expression => page('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true, userGesture: true });
  const value = async expression => (await evaluate(expression)).result.value;
  await page('Page.enable');
  await page('Page.setLifecycleEventsEnabled', { enabled: true });
  const { frameTree } = await page('Page.getFrameTree');
  return { socket, ask, page, value, evaluate, targetId, browserContextId, events, sessionId, frameId: frameTree.frame.id };
}

test('Only a key opens a connection. Concurrent documents have separate storage and file addresses', options, async t => {
  const { url, home, profile } = await launch(t);
  assert.equal((await fetch(new URL('/', url.replace('ws:', 'http:')))).status, 403);
  const bad = request(url.replace('ws:', 'http:') + '0', { headers: {
    Connection: 'Upgrade', Upgrade: 'websocket', 'Sec-WebSocket-Key': 'dGhlIHNhbXBsZSBub25jZQ==', 'Sec-WebSocket-Version': '13',
  } });
  bad.end();
  const [response] = await once(bad, 'response');
  assert.equal(response.statusCode, 403);
  response.resume();
  const [a, b] = await Promise.all([connect(url), connect(url)]);
  await assert.rejects(a.ask('Browser.close'), { code: -32601 });
  await assert.rejects(a.ask('Target.closeTarget', { targetId: b.targetId }));
  const png = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=';
  const picture = join(home, '1 %23.png');
  writeFileSync(picture, Buffer.from(png, 'base64'));
  const file = join(home, '한 %.html');
  const image = pathToFileURL(picture).href;
  writeFileSync(file, `<!doctype html><style>body{height:3000px}</style><img src="${image}"><a href="next">link</a><script>let answer=41;</script>`);
  const source = pathToFileURL(file).href;
  await a.page('Emulation.setDeviceMetricsOverride', { width: 3840, height: 2160, deviceScaleFactor: 2, mobile: false });
  await a.page('Emulation.setTouchEmulationEnabled', { enabled: false });
  await a.page('Emulation.setEmulatedMedia', { media: 'print' });
  await Promise.all([a, b].map(async tab => {
    const { loaderId } = await tab.page('Page.navigate', { url: source, frameId: tab.frameId });
    assert.deepEqual(tab.events.map(e => e.params.name), ['DOMContentLoaded', 'load']);
    assert(tab.events.every(e => e.sessionId === tab.sessionId && e.params.loaderId === loaderId && e.params.frameId === tab.frameId));
  }));
  assert.deepEqual(await a.value(`[innerWidth,innerHeight,devicePixelRatio,document.documentElement.clientWidth,matchMedia('print').matches]`),
    [3840, 2160, 2, 3840, true]);
  assert.deepEqual(await a.value('[document.images[0].src, document.images[0].naturalWidth, document.links[0].href]'),
    [image, 1, new URL('next', source).href]);
  assert.equal(await a.value('Promise.resolve(answer + 1)'), 42);
  assert.equal((await a.evaluate('-0')).result.unserializableValue, '-0');
  assert.match((await a.evaluate('Promise.reject(new Error("bad"))')).exceptionDetails.exception.description, /bad/);
  await a.value(`document.cookie='key=a'; localStorage.marker='a'`);
  assert.deepEqual(await b.value(`[document.cookie,localStorage.marker,matchMedia('print').matches]`), ['', null, false]);
  assert.deepEqual(await a.value('[document.cookie,localStorage.marker]'), ['key=a', 'a']);
  for (const address of ['http://localhost:8123/', 'https://example.invalid/', source]) {
    assert.equal(await b.value(`fetch(${JSON.stringify(address)}).then(()=>true,()=>false)`), false);
  }
  assert.equal(await b.value(`new Promise(r=>{const s=new WebSocket('ws://127.0.0.1:8123');s.onerror=()=>r(false);s.onopen=()=>r(true)})`), false);
  a.socket.close();
  const html = `<!doctype html><style>@page{size:4in 5in}</style><img src="${image}"><p>${'x'.repeat(1100000)}</p>`;
  const write = await b.evaluate(`((html) => { document.open(); document.write(html); document.close(); })(${JSON.stringify(html)})`);
  assert(!write.exceptionDetails);
  assert.equal(b.events.length, 3);
  assert.equal(await b.value('document.images[0].naturalWidth'), 1);
  assert.equal((await b.value('document.querySelector("p").textContent')).length, 1100000);
  await b.page('Emulation.setDefaultBackgroundColorOverride', { color: { r: 0, g: 0, b: 0, a: 0 } });
  const shot = await b.page('Page.captureScreenshot', { clip: { x: 0, y: 0, width: 20, height: 10, scale: 1 } });
  const data = Buffer.from(shot.data, 'base64');
  assert.deepEqual([data.readUInt32BE(16), data.readUInt32BE(20)], [20, 10]);
  await b.page('Emulation.setDefaultBackgroundColorOverride');
  const { stream: handle } = await b.page('Page.printToPDF', {
    paperWidth: 8.5, paperHeight: 11, printBackground: true, scale: 1, pageRanges: '1', landscape: true, preferCSSPageSize: false,
    marginLeft: 0.3, marginRight: 0.3, marginTop: 0.3, marginBottom: 0.3, transferMode: 'ReturnAsStream',
  });
  const pdf = await b.page('IO.read', { handle });
  assert(pdf.base64Encoded && Buffer.from(pdf.data, 'base64').toString('ascii', 0, 5) === '%PDF-');
  await b.page('IO.close', { handle });
  await b.ask('Target.closeTarget', { targetId: b.targetId });
  await b.ask('Target.disposeBrowserContext', { browserContextId: b.browserContextId });
  b.socket.close();
  const frames = readdirSync(profile, { recursive: true }).find(name => name.includes('gecko-frames-'));
  assert.deepEqual(readdirSync(join(profile, frames)), []);
});

test('Killing the browser releases its temporary folder', options, async t => {
  const { child, closed, url } = await launch(t);
  await connect(url);
  child.kill('SIGKILL');
  await closed;
});

test('Closing the endpoint pipe ends the browser even with stdin open', { ...options, skip: options.skip || windows }, async t => {
  const { child, closed } = await launch(t);
  child.stderr.destroy();
  await closed;
});
