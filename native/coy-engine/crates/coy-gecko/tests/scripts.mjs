// Run with COY_GECKO_DIR pointing at an unpacked ESR. Nothing here needs a network outside this computer.
import './layout.mjs';
import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import { createHash, randomBytes } from 'node:crypto';
import { once } from 'node:events';
import { cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmdirSync, rmSync, writeFileSync } from 'node:fs';
import { createServer as http } from 'node:http';
import { createServer as https } from 'node:https';
import { createServer } from 'node:net';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { test } from 'node:test';
import { setTimeout as wait } from 'node:timers/promises';

const gecko = process.env.COY_GECKO_DIR;
const windows = process.platform === 'win32';
const site = 'http://127.0.0.1:8123';
const size = { width: 640, height: 480, scale: 1 };
const html = `<!doctype html><meta charset="utf-8"><title>loaded</title><link rel="icon" href="/badge.png">
<style>body{margin:0;background:#123456;height:1700px}body>*{display:block;height:40px;width:200px;box-sizing:border-box}</style>
<script>window.originalLog = console.log;</script>
<input oninput="document.title=this.value"
  onpaste="if(event.clipboardData.getData('text/plain')==='prevent'){event.preventDefault();document.title='prevented'}">
<a href="/next" target="_blank">new</a>
<select onchange="document.title=this.value"><optgroup label="group"><option>one<option>two</optgroup></select>
<button onclick="document.title=prompt('Question','initial') || 'left'">ask</button>
<input type=file accept=".txt" onchange="document.title=this.files[0].name">
<button onclick="window.open('/new');document.title='asked'">open</button>
<button onclick="this.style.background='red'">red</button>
<select multiple onchange="document.title=Array.from(this.selectedOptions,o=>o.label).join()">
  <optgroup label="list"><option>A<option>B<option disabled>C</optgroup></select>
<button onclick="alert('hello');document.title=confirm('sure?')?'yes':'no'">dialogs</button>
<a href="mailto:test@example.invalid">mail</a>
<button onclick="document.title='armed';onbeforeunload=()=>true">arm</button>`;

function chromeScript(app, source) {
  const page = join(app, 'content', 'page.xhtml');
  writeFileSync(page, readFileSync(page, 'utf8').replace('</window>', '<script src="chrome://coy/content/test.js"/></window>'));
  writeFileSync(join(app, 'content', 'test.js'), source);
}

async function start(t, { setup } = {}) {
  const home = mkdtempSync(join(tmpdir(), 'coy-scripts-'));
  const profile = join(home, 'profile');
  const frames = join(home, 'frames');
  const parent = join(resolve(gecko), 'coy-gecko-app');
  let own, app, secure;
  const key = randomBytes(32).toString('hex');
  const hosts = [];
  const requests = [];
  const stopped = Promise.withResolvers();
  const messages = [];
  const sockets = new Set();
  let child, closed, link, log = '';
  // The proxy is also the fixture server. No name or address sent here is ever dialled.
  const proxy = http((request, response) => {
    hosts.push(request.headers.host);
    const url = new URL(request.url);
    requests.push({ url, headers: request.headers });
    if (url.pathname === '/insecure.js') return response.writeHead(200, { 'Content-Type': 'text/javascript' }).end('window.insecure = true');
    if (url.pathname === '/badge.png') {
      const png = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=';
      return response.writeHead(200, { 'Content-Type': 'image/png' }).end(Buffer.from(png, 'base64'));
    }
    if (url.pathname === '/badge.svg') {
      const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="128" height="64">
        <script>fetch('/script')</script><rect width="128" height="64" fill="red"/></svg>`;
      response.writeHead(200, { 'Content-Type': 'image/svg+xml' });
      response.write(svg);
      if (url.search) {
        // Withhold the last chunk. An over-budget reader must cancel without waiting for EOF.
        response.on('close', () => stopped.resolve());
        response.write(' '.repeat(512 * 1024));
        return;
      }
      return response.end();
    }
    if (url.pathname === '/restricted') {
      response.setHeader('Content-Security-Policy', "img-src 'self'");
      return response.end(`<title>restricted</title><script>onsecuritypolicyviolation=e=>document.title='blocked '+e.blockedURI</script>
        <link rel="icon" href="/badge.svg">`);
    }
    if (url.pathname === '/icon') {
      const href = {
        bad: 'http://', port: 'http://127.0.0.1:99999/', large: '/badge.svg?large', svg: 'http://127.0.0.2:8123/badge.svg',
        data: 'data:image/svg+xml,' + encodeURIComponent('<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"/>'),
      }[url.search.slice(1)];
      return response.end(`<title>icon</title><link rel="icon" href="${href}"><body onkeydown="document.querySelector('link').href='/badge.png'">`);
    }
    if (url.pathname === '/moving') {
      const kind = url.search.slice(1);
      response.setHeader('Content-Type', 'text/html');
      const style = '<style>*{margin:0;border:0}body{background:white}canvas,video,iframe{display:block;width:320px;height:240px}</style>';
      if (kind === 'stripes') {
        return response.end(`${style}<style>body{background:#07111f}canvas{width:640px;height:2400px}
          aside{position:fixed;left:20px;top:22px;width:75px;height:33px;background:#9bf}</style>
          <canvas width="640" height="2400"></canvas><aside></aside><script>
          const ctx=document.querySelector('canvas').getContext('2d');
          for(let y=0;y<2400;y++) {ctx.fillStyle='rgb('+[y&255,y>>8,193].join(',')+')';ctx.fillRect(0,y,640,1)}
          onkeydown=()=>{let y=0;function step(){scrollTo(0,y+=17);if(y<1300)requestAnimationFrame(step)}step()};
        </script>`);
      }
      if (kind === 'wheel') {
        // A scrolled backing canvas repaints after the wheel settles, as a map or document viewer does.
        return response.end(`${style}<canvas width="640" height="1200" style="width:640px;height:1200px"></canvas><script>
          const pen=document.querySelector('canvas').getContext('2d');let timer;
          pen.fillStyle='red';pen.fillRect(0,0,640,1200);
          onscroll=()=>{clearTimeout(timer);timer=setTimeout(()=>{pen.fillStyle='blue';pen.fillRect(0,scrollY,640,480)},100)};
        </script>`);
      }
      if (kind === 'otherSite') return response.end(`${style}<iframe src="http://127.0.0.2:8123/moving?child"></iframe>
        <script>onkeydown=()=>frames[0].postMessage('change','*')</script>`);
      if (kind === 'pointer') return response.end(`${style}<iframe src="http://127.0.0.2:8123/moving?hover"></iframe>`);
      if (kind === 'hover') return response.end(`${style}<style>html{background:white}html:hover{background:blue}</style>`);
      if (kind === 'child') return response.end(`${style}<body><script>onmessage=()=>document.body.style.background='blue'</script>`);
      if (kind === 'settle') return response.end(`${style}<canvas width="320" height="240"></canvas><script>
        const pen=document.querySelector('canvas').getContext('2d');
        onkeydown=e=>{pen.fillStyle=e.key==='a'?'red':'blue';pen.fillRect(4,4,8,8);
          if(e.key==='b'){pen.fillStyle='green';pen.fillRect(300,220,8,8)}};
      </script>`);
      const tag = kind === 'video' ? 'video' : 'canvas';
      return response.end(`${style}<${tag} width="320" height="240" muted autoplay></${tag}><script>
        const view=document.body.firstElementChild;
        const canvas=view.localName==='video'?document.createElement('canvas'):view;
        canvas.width=320; canvas.height=240;
        const pen=canvas.getContext('2d');
        if(view!==canvas)view.srcObject=canvas.captureStream(30);
        function fill(color){pen.fillStyle=color;pen.fillRect(0,0,320,240)}
        fill('white'); onkeydown=()=>fill('blue');
      </script>`);
    }
    if (url.pathname === '/quick') {
      return response.end(`<title>quick</title><script>onkeydown=async event=>{
        if (event.key==='a') await navigator.clipboard.writeText('first');
        document.title=event.key;
      }</script>`);
    }
    if (url.pathname === '/copy') {
      return response.end(`<title>copy</title><style>button{display:block;height:40px;width:200px}</style>
        <button onclick="navigator.clipboard.writeText('button')">write</button>
        <button onclick="document.execCommand('copy')">copy</button>
        <button onclick="document.title='waiting';onblur=()=>{document.execCommand('copy');document.title='blurred'}">blur</button>
        <script>oncopy=e=>{e.preventDefault();e.clipboardData.setData('text/plain','command')};
        onkeydown=e=>navigator.clipboard.writeText(e.key)</script>`);
    }
    if (url.pathname === '/popups') {
      return response.end(`<title>popups</title><body style="margin:0">${Array.from({ length: 33 }, (_, i) =>
        `<a style="display:block;height:12px" href="/new?n=${i}">${i}</a>`).join('')}`);
    }
    if (url.pathname === '/files') {
      return response.end(`<title>files</title><style>input{width:300px;height:45px;display:block}</style>
        <input type=file multiple onchange="document.title='many'+this.files.length">
        <input type=file webkitdirectory onchange="document.title='dir'+this.files.length">`);
    }
    if (url.pathname === '/links') {
      return response.end(`<title>links</title><input value="one two three" style="font:20px monospace;width:350px;height:40px">
        <button onclick="location.href='mailto:test@example.invalid'">mail</button>`);
    }
    if (url.pathname === '/redirect') return response.writeHead(302, { Location: `${site}/next` }).end();
    if (url.pathname === '/reset') return response.socket.destroy();
    if (url.pathname === '/auth') return response.writeHead(401, { 'WWW-Authenticate': 'Basic realm="test"' }).end('<title>denied</title>');
    if (url.pathname === '/download') return response.writeHead(200, { 'Content-Disposition': 'attachment; filename=never.txt' }).end('no');
    if (url.pathname === '/scale') {
      return response.end(`<!doctype html><title>scale</title><style>body{margin:0;height:1800px;background:#123456}
        iframe{position:absolute;border:none;left:100px;top:100px}button{position:fixed;right:0;bottom:0;width:4px;height:4px;padding:0;border:none}
        </style><iframe src="http://127.0.0.2:8123/"></iframe><button onclick="document.title='corner'+innerWidth"></button>
        <script>onwheel=e=>{e.preventDefault();document.title='wheel'+Math.round(e.deltaY) + ':' + e.clientX}</script>`);
    }
    if (url.pathname === '/cross') {
      return response.end(`<title>cross</title><body style="margin:0">
        <iframe style="position:absolute;left:100px;top:100px;border:none" src="http://127.0.0.2:8123/"></iframe>`);
    }
    if (url.pathname === '/still') {
      return response.writeHead(200, { 'Cross-Origin-Opener-Policy': 'same-origin', 'Content-Type': 'text/html' }).end(`<!doctype html>
        <title>still</title><style>body{background:#123456;margin:0;height:1600px}div{position:absolute;left:200px;top:200px;width:32px;height:32px}</style>
        <div></div><script>onkeydown=()=>document.querySelector('div').style.background='red'</script>`);
    }
    if (url.pathname === '/policy') {
      return response.end(`<title>policy</title><script>
        document.title=[navigator.geolocation,window.RTCPeerConnection,window.Notification,document.fullscreenEnabled,
          document.createElement('canvas').getContext('webgl')].map(Boolean).join();</script>`);
    }
    if (url.pathname === '/missing') return response.writeHead(403, { 'Coy-Why': 'name' }).end();
    if (url.pathname === '/elsewhere') return response.writeHead(403, { 'Coy-Why': 'home', 'Coy-Elsewhere': '1', 'Content-Length': 0 }).end();
    // A page that goes on to where it is not let, each time a key is pressed.
    if (url.pathname === '/restless') {
      return response.end(`<title>0</title><script>let n=0;onkeydown=()=>{location.href='/elsewhere?'+(++n);setTimeout(()=>document.title=n,0)}</script>`);
    }
    if (url.pathname === '/next') return response.end('<title>next</title>');
    if (url.pathname === '/new') return response.end(`<title>from ${request.headers['sec-fetch-site']}</title>`);
    if (url.pathname === '/languages') {
      response.setHeader('Content-Type', 'text/html');
      return response.end(`<script>document.title=JSON.stringify([navigator.languages,navigator.userAgent,'${request.headers['accept-language']}'])</script>`);
    }
    response.writeHead(200, { 'Content-Type': 'text/html; charset=utf-8' }).end(html);
  });
  proxy.on('connect', (request, socket) => {
    hosts.push(request.url);
    if (secure && request.url === 'secure.test:443') {
      socket.write('HTTP/1.1 200 Connection Established\r\n\r\n');
      secure.emit('connection', socket);
      return;
    }
    if (request.url === '192.168.0.1:443') return socket.end('HTTP/1.1 421 Misdirected Request\r\nCoy-Why: home\r\nCoy-Elsewhere: 1\r\n\r\n');
    if (request.url === '127.0.0.1:8831') {
      socket.write('HTTP/1.1 200 Connection Established\r\n\r\n');
      socket.once('data', data => {
        const key = /Sec-WebSocket-Key: (.*)/i.exec(data.toString())[1].trim();
        const accept = createHash('sha1').update(`${key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11`).digest('base64');
        socket.write(`HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: ${accept}\r\n\r\n`);
        socket.once('data', () => socket.end());
      });
      return;
    }
    socket.end('HTTP/1.1 403 Forbidden\r\nCoy-Why: home\r\n\r\n');
  });
  const server = createServer(socket => {
    sockets.add(socket);
    socket.on('error', () => {});
    socket.on('close', () => sockets.delete(socket));
    let start = Buffer.alloc(0);
    function first(part) {
      start = Buffer.concat([start, part]);
      const end = start.indexOf(10);
      if (end < 0) return;
      socket.off('data', first);
      if (start.toString('utf8', 0, end) !== `COY ${key}`) {
        socket.unshift(start);
        proxy.emit('connection', socket);
        return;
      }
      assert(!link);
      link = socket;
      let rest = '';
      socket.unshift(start.subarray(end + 1));
      socket.setEncoding('utf8');
      socket.on('data', chunk => {
        const lines = (rest + chunk).split('\n');
        rest = lines.pop();
        for (const line of lines) {
          const message = JSON.parse(line);
          if (process.env.COY_TEST_LOG) console.log(line);
          messages.push(message);
        }
      });
    }
    socket.on('data', first);
  });
  t.after(async () => {
    if (closed) {
      if (link?.writable) link.end('{"type":"end"}\n');
      const timer = setTimeout(() => child.kill('SIGKILL'), 4000);
      await closed;
      clearTimeout(timer);
    }
    for (const socket of sockets) socket.destroy();
    server.close();
    rmSync(home, { recursive: true, force: true });
    if (app) rmSync(app, { recursive: true, force: true });
    if (own) {
      try { rmdirSync(parent); } catch (error) {
        if (error.code !== 'ENOTEMPTY') throw error;
      }
    }
  });
  own = !!mkdirSync(parent, { recursive: true });
  app = mkdtempSync(join(parent, 'test-'));
  cpSync(new URL('../app/', import.meta.url), app, { recursive: true });
  cpSync(new URL('../../../../page-agent/page-agent.js', import.meta.url), join(app, 'actors', 'page-agent.js'));
  mkdirSync(profile);
  secure = setup?.({ app, profile });
  writeFileSync(frames, Buffer.alloc(16 * 1024 * 1024));
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  const env = {
    ...process.env, COY_GECKO_KEY: key, COY_GECKO_AT: `127.0.0.1:${server.address().port}`, COY_GECKO_LANGUAGES: 'ko,en-US,en',
    MOZ_HEADLESS: '1', MOZ_CRASHREPORTER_DISABLE: '1', HOME: home, TMPDIR: home, TEMP: home, TMP: home,
  };
  child = spawn(join(resolve(gecko), windows ? 'firefox.exe' : 'firefox-bin'),
    ['-app', join(app, 'application.ini'), '-no-remote', '-profile', profile], { env, stdio: ['ignore', 'pipe', 'pipe'] });
  closed = once(child, 'close');
  for (const stream of [child.stdout, child.stderr]) stream.on('data', chunk => {
    log = (log + chunk).slice(-4000);
    if (process.env.COY_TEST_LOG) process.stderr.write(chunk);
  });
  const send = (type, fields = {}) => link.write(JSON.stringify({ ...(!['connect', 'end'].includes(type) && { page: 1 }), type, ...fields }) + '\n');
  const take = async (type, matches = () => true, within = 4500) => {
    const end = Date.now() + within;
    while (Date.now() < end && child.exitCode === null && !child.signalCode) {
      const index = messages.findIndex(message => message.type === type && matches(message));
      if (index >= 0) return messages.splice(index, 1)[0];
      await wait(10);
    }
    assert.fail(`No ${type}. ${JSON.stringify(messages.slice(-6))}\n${log}`);
  };
  const click = (y, button = 0, x = 25, clicks = 1) => {
    for (const kind of ['move', 'down', 'up']) send('pointer', { x, y, button, kind, clicks, modifiers: 0 });
  };
  const keypress = (key, modifiers = 0) => {
    for (const down of [true, false]) send('key', { key, down, modifiers, text: !modifiers && key.length === 1 ? key : '' });
  };
  // A Windows that sees these files for the first time looks through each of them. The core waits a minute, too.
  assert.match((await take('ready', undefined, windows ? 60_000 : 4500)).gecko, /^153\./);
  const seen = ({ number }) => send('seen', { number });
  const title = text => take('facts', m => m.title === text && !m.loading);
  const open = async (path = '/') => {
    send('open', { url: site + path, frames, ...size });
    const facts = await take('facts', m => !m.loading && m.url === site + path);
    send('visible', { on: true });
    send('focus', { on: true });
    // Let the compositor build its hit test tree before sending input. On a busy computer that takes longer than any fixed time, and there is
    // no tree before there is a picture.
    for (const until = Date.now() + 4000; Date.now() < until && !messages.some(m => m.type === 'frame');) await wait(10);
    await wait(200);
    return facts;
  };
  async function end(disconnect = false) {
    const start = Date.now();
    if (disconnect) link.destroy();
    else send('end');
    const timer = setTimeout(() => child.kill('SIGKILL'), 4000);
    const [code] = await closed;
    clearTimeout(timer);
    assert.equal(code, 0);
    assert(Date.now() - start < 4000);
    assert(existsSync(join(profile, 'prefs.js')));
  }
  return { send, take, click, keypress, hosts, requests, stopped: stopped.promise, messages, frames, profile, child, home, open, title, seen, end };
}

const options = { skip: !gecko && 'Set COY_GECKO_DIR to an unpacked Firefox ESR', timeout: 55000 };


test('An empty profile at rest asks nobody, and disconnect writes the profile', options, async t => {
  const { send, take, seen, frames, messages, hosts, end } = await start(t);
  send('open', { url: 'about:blank', frames, ...size });
  send('visible', { on: true });
  seen(await take('frame'));
  await wait(800);
  for (const m of messages.splice(0)) if (m.type === 'frame') seen(m);
  await wait(2000);
  assert.deepEqual(hosts, []);
  assert(!messages.some(m => m.type === 'frame'));
  await end(true);
});

test('HTTP and WebSocket probes reach only the proxy, even for loopback', options, async t => {
  const { send, take, hosts, end } = await start(t);
  for (const [id, url, ok] of [[1, site, true], [2, `${site}/missing`, false], [3, 'ws://127.0.0.1:8831/', true], [4, 'ws://localhost:8135/', false]]) {
    send('connect', { id, url });
    assert.equal((await take('connected', m => m.id === id)).ok, ok, url);
  }
  assert.deepEqual(hosts, ['127.0.0.1:8123', '127.0.0.1:8123', '127.0.0.1:8831', 'localhost:8135']);
  await end();
});

test('A sign-in that is taken over goes with the first request, and a site that is forgotten loses it', options, async t => {
  const { send, take, requests, messages, frames, home, profile, end } = await start(t);
  // What a Gecko that is killed now has kept: its files as they are, read elsewhere.
  const kept = () => {
    const to = mkdtempSync(join(home, 'kept-'));
    for (const name of ['cookies.sqlite', 'cookies.sqlite-wal']) {
      if (existsSync(join(profile, name))) cpSync(join(profile, name), join(to, name));
    }
    const file = new DatabaseSync(join(to, 'cookies.sqlite'));
    const names = file.prepare('SELECT name FROM moz_cookies ORDER BY name').all().map(({ name }) => name);
    file.close();
    return names.join(' ');
  };
  const cookie = (host, name, more) => ({
    host, name, value: `value-${name}`, path: '/', expires: Date.now() + 3_600_000, secure: false, httpOnly: true, sameSite: null, ...more,
  });
  const done = async (type, id, fields) => {
    send(type, { page: undefined, id, ...fields });
    return (await take('done', m => m.id === id)).count;
  };
  const sent = async url => {
    send('navigate', { url });
    await take('facts', m => !m.loading && m.url === url);
    const { headers } = requests.findLast(r => r.url.href === url);
    return Buffer.from(headers.cookie ?? '', 'latin1').toString().split('; ').sort().join('; ');
  };
  // In two parts, before any page is open. Gecko takes neither the one that is past nor one for all sites that is not secure.
  send('cookies', { page: undefined, id: 1, last: false, cookies: [cookie('.site.test', 'wide', { sameSite: 'lax' }), cookie('www.site.test', 'narrow')] });
  assert.equal(await done('cookies', 1, { last: true, cookies: [
    cookie('.site.test', '이름', { value: '한글' }), cookie('.site.test', 'past', { expires: 1 }),
    cookie('.site.test', 'everywhere', { sameSite: 'none' }), cookie('other.test', 'other', { sameSite: 'strict' }),
  ] }), 4);
  assert.equal(kept(), 'narrow other wide 이름');
  assert(!messages.some(m => m.type === 'done'));
  send('open', { url: 'about:blank', frames, ...size });
  assert.equal(await sent('http://www.site.test/'), 'narrow=value-narrow; wide=value-wide; 이름=한글');
  assert.equal(await sent('http://site.test/'), 'wide=value-wide; 이름=한글');
  assert.equal(await sent('http://other.test/'), 'other=value-other');
  assert.equal(await done('forget', 2, { site: 'site.test' }), 0);
  assert.equal(kept(), 'other');
  assert.equal(await sent('http://www.site.test/again'), '');
  assert.equal(await sent('http://other.test/again'), 'other=value-other');
  await end();
});

test('The browser identifies as ESR, speaks the requested languages and withholds devices', options, async t => {
  const { open, send, title, end } = await start(t);
  const [languages, ua, header] = JSON.parse((await open('/languages')).title);
  assert.deepEqual(languages, ['ko', 'en-US', 'en']);
  assert.match(header, /^ko,en-US;q=0.9,en;q=0.8$/);
  assert.match(ua, /Gecko\/20100101 Firefox\/153\.0$/);
  assert.doesNotMatch(ua, /coy/i);
  send('navigate', { url: site + '/policy' });
  await title('false,false,false,false,false');
  await end();
});

test('A trusted HTTPS document cannot run an HTTP script', options, async t => {
  const { send, take, frames, requests, end } = await start(t, { setup({ app, profile }) {
    const key = join(profile, 'key.pem'), cert = join(profile, 'cert.pem');
    const issuer = join(profile, 'issuer.pem'), signing = join(profile, 'issuer-key.pem');
    const openssl = (...args) => execFileSync('openssl', args, { stdio: 'pipe', timeout: 5000 });
    const fresh = ['-newkey', 'ec', '-pkeyopt', 'ec_paramgen_curve:prime256v1', '-nodes', '-days', '1'];
    openssl('req', '-x509', ...fresh, '-subj', '/CN=Test issuer', '-addext', 'basicConstraints=critical,CA:TRUE', '-keyout', signing, '-out', issuer);
    openssl('req', '-x509', ...fresh, '-subj', '/CN=secure.test', '-addext', 'subjectAltName=DNS:secure.test', '-addext', 'basicConstraints=CA:FALSE',
      '-CA', issuer, '-CAkey', signing, '-keyout', key, '-out', cert);
    const body = readFileSync(issuer, 'utf8').split('-----')[2].replace(/\s/g, '');
    chromeScript(app, `Cc['@mozilla.org/security/x509certdb;1'].getService(Ci.nsIX509CertDB).addCertFromBase64('${body}', 'C,,');`);
    return https({ key: readFileSync(key), cert: readFileSync(cert) }, (request, response) => {
      response.writeHead(200, { 'Content-Type': 'text/html' }).end(`<!doctype html><script src="http://insecure.test/insecure.js"></script>
        <script>document.title = window.insecure ? 'ran' : 'blocked'</script>`);
    });
  } });
  send('open', { url: 'https://secure.test/', frames, ...size });
  const result = await take('facts', m => !m.loading && (m.title || m.missing));
  assert.equal(result.missing, null);
  assert.equal(result.title, 'blocked');
  assert(!requests.some(r => r.url.pathname === '/insecure.js'));
  await end();
});

test('A page whose certificate does not hold is told with what is wrong, and the next page loads', options, async t => {
  const { send, take, title, messages, end, frames } = await start(t, { setup: ({ profile }) => {
    const key = join(profile, 'key.pem'), cert = join(profile, 'cert.pem');
    const issuer = join(profile, 'issuer.pem'), signing = join(profile, 'signing.pem');
    const openssl = (...rest) => execFileSync('openssl', ['req', '-x509', '-newkey', 'rsa:2048', '-nodes', '-days', '2', ...rest], { stdio: 'pipe', timeout: 4000 });
    openssl('-subj', '/CN=nobody', '-addext', 'keyUsage=critical,keyCertSign,cRLSign', '-keyout', signing, '-out', issuer);
    openssl('-subj', '/CN=secure.test', '-addext', 'subjectAltName=DNS:secure.test', '-addext', 'basicConstraints=CA:FALSE',
      '-CA', issuer, '-CAkey', signing, '-keyout', key, '-out', cert);
    return https({ key: readFileSync(key), cert: readFileSync(cert) }, (_, response) => response.end('<title>never</title>'));
  } });
  send('open', { url: 'https://secure.test/', frames, ...size });
  const facts = await take('facts', m => !m.loading);
  assert.deepEqual(facts.missing, { at: 'https://secure.test', why: 'unknownIssuer' });
  assert.equal(facts.url, 'https://secure.test/');
  send('navigate', { url: `${site}/reset` });
  await take('facts', m => m.missing?.why === 'broken' && !m.loading);
  // The program stops a page that leads to such an address, and drops what is told of it.
  assert.deepEqual(messages.filter(m => m.type === 'leads' && m.url.startsWith('about:')), [], 'Gecko\'s own page for an error is no place a page goes to');
  send('navigate', { url: `${site}/next` });
  await title('next');
  await end();
});

test('BGRA, damage, back pressure, hidden pages, scale and resize', options, async t => {
  const { send, take, seen, frames, messages, keypress, end } = await start(t);
  const pixel = (x, y, width = 640) => readFileSync(frames).readUInt32BE(4 * (y * width + x));
  send('open', { url: site + '/still', frames, ...size });
  await take('facts', m => m.title === 'still' && !m.loading);
  await wait(150);
  assert(!messages.some(m => m.type === 'frame'));
  send('visible', { on: true });
  send('focus', { on: true });
  let frame = await take('frame');
  assert.equal(frame.w * frame.h, 640 * 480);
  for (let i = 0; i < 3 && pixel(639, 479) !== 0x563412ff; i++) {
    seen(frame);
    frame = await take('frame');
  }
  assert.equal(pixel(639, 479), 0x563412ff, 'no outer scroll bar');
  keypress('a');
  send('seen', { number: frame.number + 1 });
  await wait(150);
  assert.equal(pixel(205, 205), 0x563412ff);
  assert(!messages.some(m => m.type === 'frame'));
  seen(frame);
  frame = await take('frame');
  assert.deepEqual([frame.x, frame.y, frame.w, frame.h], [200, 200, 32, 32]);
  assert.equal(pixel(205, 205), 0x0000ffff);
  send('resize', { width: 1280, height: 800, scale: 2 });
  await take('extent', m => m.viewWidth === 640 && m.viewHeight === 400);
  assert.equal(pixel(205, 205), 0x0000ffff);
  seen(frame);
  frame = await take('frame');
  assert.deepEqual([frame.width, frame.height, frame.w, frame.h], [1280, 800, 1280, 800]);
  assert.equal(pixel(410, 410, 1280), 0x0000ffff);
  send('visible', { on: false });
  seen(frame);
  send('resize', { width: 503, height: 401, scale: 1.5 });
  await wait(200);
  assert(!messages.some(m => m.type === 'frame'));
  send('visible', { on: true });
  frame = await take('frame');
  assert.deepEqual([frame.width, frame.height, frame.w, frame.h], [503, 401, 503, 401]);
  await end();
});

test('Each move of the pointer into and out of a page of another site is seen', options, async t => {
  const { open, send, seen, frames, messages, end } = await start(t);
  await open('/moving?pointer');
  const sample = 4 * (size.width * 220 + 80);
  const shown = () => readFileSync(frames).readUInt32BE(sample) === 0xff0000ff;
  const until = async (wanted, ms) => {
    for (const end = performance.now() + ms; performance.now() < end; await wait(5)) {
      for (const frame of messages.splice(0).filter(m => m.type === 'frame')) seen(frame);
      if (wanted()) return true;
    }
    return false;
  };
  await until(() => false, 600);
  // One in twenty was lost when the change fell into the reading of the picture. The pauses are uneven, so that it falls anywhere.
  for (let move = 0; move < 60; move++) {
    const inside = move % 2 === 0;
    send('pointer', { x: inside ? 100 : 500, y: 100, kind: 'move', button: 0, clicks: 0, modifiers: 0 });
    assert(await until(() => shown() === inside, 1500), `move ${move} is seen`);
    await until(() => false, 90 + move * 37 % 110);
  }
  await end();
});

for (const [kind, change] of Object.entries({
  canvas: 'a canvas draw', video: 'a captureStream video frame', otherSite: 'a repaint in another site',
  wheel: 'a wheel scroll and viewport repaint', settle: 'a last change outside the previous damage rectangle',
})) {
  test(`The frame file settles after ${change}`, options, async t => {
    const { open, send, take, seen, keypress, frames, messages, end } = await start(t);
    await open('/moving?' + kind);
    // Keep the displayed picture as the reader would, applying only announced damage.
    const { width, height } = size;
    const delivered = Buffer.alloc(width * height * 4);
    async function drain() {
      let last = performance.now();
      while (performance.now() - last < 400) {
        const at = messages.findIndex(m => m.type === 'frame');
        if (at < 0) { await wait(10); continue; }
        const [frame] = messages.splice(at, 1);
        last = performance.now();
        const file = readFileSync(frames);
        for (let y = frame.y; y < frame.y + frame.h; y++) {
          const start = 4 * (y * width + frame.x);
          file.copy(delivered, start, start, start + frame.w * 4);
        }
        seen(frame);
      }
    }
    await drain();
    const sample = kind === 'settle' ? 4 * (width * 4 + 4) : 4 * (width * 220 + 80);
    assert.notEqual(delivered.readUInt32BE(sample), 0xff0000ff);
    if (kind === 'wheel') send('wheel', { x: 80, y: 80, dx: 0, dy: 480, modifiers: 0 });
    else if (kind === 'settle') {
      keypress('a');
      await drain(); // Establish a small region; the last change also touches a distant corner.
      assert.equal(delivered.readUInt32BE(sample), 0x0000ffff);
      keypress('b');
    } else keypress('x');
    await drain();
    assert.equal(delivered.readUInt32BE(sample), 0xff0000ff, 'the changed blue pixel reached the reader');
    if (kind === 'settle') assert.equal(delivered.readUInt32BE(4 * (220 * width + 300)), 0x008000ff);
    send('visible', { on: false });
    send('visible', { on: true });
    const fresh = await take('frame');
    assert.deepEqual([fresh.w, fresh.h], [width, height]);
    assert(delivered.equals(readFileSync(frames).subarray(0, delivered.length)), 'all settled pixels match a fresh full capture');
    await end();
  });
}

test('Mid-scroll frames match one offset, including the fixed overlay', options, async t => {
  const { open, take, seen, keypress, frames, end } = await start(t);
  const { width, height } = size;
  await open('/moving?stripes');
  let frame;
  for (;;) {
    frame = await take('frame');
    if (readFileSync(frames).readUInt32BE(0) === 0xc10000ff) break;
    seen(frame);
  }
  const view = Buffer.alloc(width * height * 4);
  const expected = Buffer.alloc(view.length);
  readFileSync(frames).copy(view, 0, 0, view.length);
  seen(frame);
  keypress('x');
  let lastOffset = 0, checked = 0;
  while (checked < 3) {
    frame = await take('frame');
    const file = readFileSync(frames);
    for (let y = frame.y; y < frame.y + frame.h; y++) {
      const start = (y * width + frame.x) * 4;
      file.copy(view, start, start, start + frame.w * 4);
    }
    // The page encodes the document row in red and green. Decode one pixel,
    // then check every delivered pixel against that offset before acknowledging.
    const offset = view[2] + 256 * view[1];
    if (offset !== lastOffset) {
      assert(offset > lastOffset && offset < 1300, `expected an intermediate scroll offset, got ${offset}`);
      for (let y = 0; y < height; y++) {
        const color = Buffer.from([193, (offset + y) >> 8, (offset + y) & 255, 255]);
        expected.fill(color, y * width * 4, (y + 1) * width * 4);
        if (y >= 22 && y < 55) expected.fill(Buffer.from([255, 187, 153, 255]), (y * width + 20) * 4, (y * width + 95) * 4);
      }
      assert(view.equals(expected), `torn or incomplete frame at scroll offset ${offset}`);
      lastOffset = offset;
      checked++;
    }
    seen(frame);
  }
  await end();
});

test('The wheel, scrolling to the same place twice, and zoom use logical pixels', options, async t => {
  const { open, send, take, end } = await start(t);
  await open('/still');
  send('wheel', { x: 300, y: 200, dx: 0, dy: 200, modifiers: 0 });
  await take('extent', m => m.y > 0);
  await wait(300);
  send('zoom', { percent: 125 });
  await take('extent', m => m.percent === 125 && m.height === 1600 && m.viewWidth === 512 && m.viewHeight === 384);
  for (let i = 0; i < 2; i++) {
    send('scrollTo', { x: 0, y: 600 });
    await take('extent', m => m.y === 600 && m.percent === 125);
  }
  await end();
});

test('The chrome widget and the page agree on coordinates at five screen scales', options, async t => {
  const { open, send, take, click, seen, frames, messages, end } = await start(t);
  await open('/scale');
  let frame = await take('frame');
  const near = (n, expected, tolerance = 1) => assert(Math.abs(n - expected) <= tolerance, `${n} is not near ${expected}`);
  for (const scale of [1, 1.25, 1.5, 1.75, 2]) {
    messages.length = 0;
    const width = 800 * scale, height = 480 * scale;
    const ratio = 60 / Math.round(60 / scale);
    send('resize', { width, height, scale });
    const extent = await take('extent', m => m.percent === 100 && m.viewWidth === Math.round(width / ratio) && m.height === 1800);
    near(extent.viewHeight, height / ratio);
    seen(frame);
    frame = await take('frame', m => m.width === width && m.height === height);
    // Wait for the field in the other site, not just the window's first snapshot after resize.
    const pixel = () => readFileSync(frames).readUInt32BE(4 * (Math.round(120 * ratio) * width + Math.round(290 * ratio)));
    for (let i = 0; i < 8 && pixel() !== 0xffffffff; i++) {
      seen(frame);
      frame = await take('frame');
    }
    assert.equal(pixel(), 0xffffffff);
    click(120, 0, 120);
    const caret = await take('caret', m => m.height > 0);
    near(caret.x, 104 * ratio / scale, 3);
    near(caret.y + caret.height / 2, 120 * ratio / scale, 2);
    click(200, 0, 120);
    const list = await take('choice');
    near(list.x, 100 * ratio / scale);
    near(list.y, 180 * ratio / scale);
    near(list.width, 200 * ratio / scale);
    near(list.height, 40 * ratio / scale);
    send('leave', { id: list.id });
    click(160, 2, 120);
    const menu = await take('menu');
    near(menu.x, 120);
    near(menu.y, 160);
    assert(menu.link.endsWith('/next'));
    send('leave', { id: menu.id });
    click(478, 0, 798);
    await take('facts', m => m.title === `corner${extent.viewWidth}`);
    send('wheel', { x: 720, y: 360, dx: 0, dy: 100, modifiers: 0 });
    const event = await take('facts', m => m.title.startsWith('wheel'));
    const [delta, x] = event.title.slice(5).split(':').map(Number);
    near(delta, 100 * scale / ratio);
    near(x, 720 * scale / ratio);
    send('scrollTo', { x: 0, y: 600 });
    const at = await take('extent', m => m.y > 500 && m.viewWidth === extent.viewWidth);
    near(at.y, 600);
    send('scrollTo', { x: 0, y: 0 });
    await take('extent', m => m.y === 0 && m.viewWidth === extent.viewWidth);
  }
  await end();
});

test('A second window keeps its own scale when the first zooms or moves screens', options, async t => {
  const { open, send, take, home, end } = await start(t);
  await open('/still');
  const frames = join(home, 'second');
  writeFileSync(frames, Buffer.alloc(1000 * 750 * 4));
  send('open', { page: 2, url: site + '/still', frames, width: 1000, height: 750, scale: 1.25 });
  send('visible', { page: 2, on: true });
  await take('extent', m => m.page === 2 && m.viewWidth === 800 && m.percent === 100);
  send('resize', { width: 1200, height: 900, scale: 1.5 });
  send('zoom', { percent: 200 });
  await take('extent', m => m.page === 1 && m.viewWidth === 400 && m.percent === 200);
  send('scrollTo', { page: 2, x: 0, y: 240 });
  const other = await take('extent', m => m.page === 2 && m.y === 240);
  assert.deepEqual([other.viewWidth, other.viewHeight, other.percent], [800, 600, 100]);
  await end();
});

test('A key before the next clipboard check does not discard a completed copy', options, async t => {
  const { open, keypress, title, take, end } = await start(t, { setup({ app }) {
    // Hold the first clipboard poll until both key events have arrived.
    chromeScript(app, `const later = window.setTimeout.bind(window);
      window.setTimeout = (fn, delay, ...args) => later(fn, delay === 4 ? 10000 : delay, ...args);`);
  } });
  await open('/quick');
  keypress('a');
  await title('a');
  keypress('b');
  await title('b');
  assert.equal((await take('copied')).text, 'first');
  await end();
});

test('Copy buttons and keyboard handlers copy only during a focused gesture', options, async t => {
  const { open, send, take, click, keypress, messages, end } = await start(t);
  await open('/copy');
  for (const [y, text] of [[25, 'button'], [65, 'command'], [25, 'button']]) {
    click(y);
    assert.equal((await take('copied')).text, text);
  }
  keypress('k');
  assert.equal((await take('copied')).text, 'k');
  click(105);
  await take('facts', m => m.title === 'waiting');
  send('focus', { on: false });
  await take('facts', m => m.title === 'blurred');
  send('focus', { on: true });
  keypress('z');
  assert.equal((await take('copied')).text, 'z');
  assert(!messages.some(m => m.type === 'copied'));
  await end();
});

test('Composition, clipboard events, selection, undo and redo', options, async t => {
  const { open, send, take, click, keypress, title, end } = await start(t);
  await open();
  click(20);
  await take('caret', m => m.height > 0);
  for (const text of ['ㅎ', '하', '한']) {
    send('compose', { text, selection: [0, 1] });
    await title(text);
  }
  send('commit', { text: '한' });
  send('compose', { text: 'ㄱ', selection: null });
  await title('한ㄱ');
  click(20, 0, 350);
  await take('caret', m => !('x' in m));
  click(20);
  await take('caret', m => m.height > 0);
  keypress('a', 1);
  keypress('c', 1);
  assert.equal((await take('copied')).text, '한ㄱ');
  send('paste', { text: 'prevent' });
  await title('prevented');
  send('paste', { text: 'one two' });
  await title('one two');
  keypress('Backspace', 1);
  await title('one');
  keypress('z', 1);
  await title('one two');
  keypress('y', 1);
  await title('one');
  keypress('a', 1);
  keypress('x', 1);
  assert.equal((await take('copied')).text, 'one ');
  await end();
});

test('A field inside another site reports the caret relative to the outer window', options, async t => {
  const { open, take, click, send, end } = await start(t);
  await open('/cross');
  click(120, 0, 120);
  const caret = await take('caret', m => m.x >= 100 && m.y >= 100);
  send('compose', { text: '한', selection: null });
  await take('caret', m => m.x > caret.x);
  send('commit', { text: '' });
  await take('caret', m => m.x === caret.x);
  await end();
});

test('Dialogs resume on answer, leave, beforeunload and close', options, async t => {
  const { open, send, take, click, title, end } = await start(t);
  await open();
  click(140);
  const prompt = await take('dialog');
  assert.equal(prompt.kind, 'prompt');
  assert.equal(prompt.value, 'initial');
  send('answer', { id: prompt.id, accept: true, text: '한' });
  await title('한');
  click(340);
  send('leave', { id: (await take('dialog', m => m.kind === 'alert')).id });
  send('leave', { id: (await take('dialog', m => m.kind === 'confirm')).id });
  await title('no');
  click(420);
  await title('armed');
  send('navigate', { url: site + '/next' });
  send('leave', { id: (await take('dialog', m => m.kind === 'confirm')).id });
  await wait(150);
  click(140);
  const { id } = await take('dialog');
  send('close');
  await take('gone', m => m.id === id);
  await end();
});

test('Grouped choices use option indices and file selection reaches the page', options, async t => {
  const { open, send, click, take, title, home, end } = await start(t);
  await open();
  click(100);
  const list = await take('choice');
  assert(!list.multiple && list.rows[0].heading && list.rows[1].within && list.rows[1].chosen);
  send('choose', { id: list.id, options: [1] });
  await title('two');
  click(300);
  const many = await take('choice');
  assert(many.multiple && many.rows.at(-1).disabled);
  send('choose', { id: many.id, options: [0, 1] });
  await title('A,B');
  click(180);
  const files = await take('files');
  assert.deepEqual(files.kinds, ['txt']);
  const path = join(home, 'picked.txt');
  writeFileSync(path, 'chosen');
  send('picked', { id: files.id, paths: [path] });
  await title('picked.txt');
  await end();
});

test('A right click, a middle click, a new window and an external scheme', options, async t => {
  const { open, click, take, title, send, end } = await start(t);
  await open();
  click(60, 2);
  const menu = await take('menu');
  assert.equal(menu.link, site + '/next');
  send('leave', { id: menu.id });
  for (const button of [1, 0]) {
    click(60, button);
    assert.equal((await take('opens')).url, site + '/next');
  }
  click(220);
  assert.equal((await take('opens')).url, site + '/new');
  await title('asked');
  click(380);
  await take('leads', m => m.url.startsWith('mailto:'));
  await end();
});

test('Each request for the same address keeps its principal and a later typed address has none', options, async t => {
  const { open, click, take, title, send, end } = await start(t);
  await open();
  click(220);
  const { url } = await take('opens');
  // While window.open waits for its answer, Gecko throws away what is clicked in the page.
  await title('asked');
  click(220);
  assert.equal((await take('opens')).url, url);
  for (const from of ['same-origin', 'same-origin', 'none']) {
    send('navigate', { url });
    await title(`from ${from}`);
  }
  await end();
});

test('A full page keeps its first principal but cannot take the share of another page', options, async t => {
  const { open, click, take, title, send, messages, home, end } = await start(t);
  await open('/popups');
  for (let i = 0; i < 32; i++) {
    click(i * 12 + 6, 1);
    assert.equal((await take('opens')).url, `${site}/new?n=${i}`);
  }
  click(390, 1);
  click(390, 2);
  send('leave', { id: (await take('menu')).id });
  assert(!messages.some(m => m.type === 'opens'));
  const frames = join(home, 'second');
  writeFileSync(frames, Buffer.alloc(size.width * size.height * 4));
  send('open', { page: 2, url: site + '/', frames, ...size });
  send('visible', { page: 2, on: true });
  await title('loaded');
  await take('frame', m => m.page === 2);
  for (const kind of ['move', 'down', 'up']) send('pointer', { page: 2, x: 25, y: 220, button: 0, kind, clicks: 1, modifiers: 0 });
  assert.equal((await take('opens', m => m.page === 2)).url, site + '/new');
  send('close', { page: 2 });
  await take('closed');
  send('navigate', { url: site + '/new' });
  await title('from none');
  send('navigate', { url: site + '/new?n=0' });
  await title('from same-origin');
  await end();
});

test('An unused window request expires after one minute, independently of later requests', async () => {
  const { Askers } = await import('../app/modules/Askers.sys.mjs');
  let now = 0;
  const pending = new Askers({ performance: { now: () => now }, setTimeout, clearTimeout });
  try {
    pending.add(1, site, 'first');
    now = 1;
    for (let i = 1; i < 32; i++) pending.add(1, site, 'second');
    now = 59999;
    assert(!pending.add(1, site, 'too early'));
    now = 60000;
    assert(pending.add(1, site, 'last'));
    assert.equal(pending.take(site), 'second');
    now++;
    assert.equal(pending.take(site), 'last');
    now += 60000;
    assert.equal(pending.take(site), undefined);
  } finally {
    pending.clear();
  }
});

test('Only the top document can announce a navigation', async t => {
  // Honest child actors already withhold leads. Exercise the receiving side independently.
  globalThis.JSWindowActorParent = class {};
  globalThis.ChromeUtils = { registerWindowActor() {} };
  t.after(() => {
    delete globalThis.JSWindowActorParent;
    delete globalThis.ChromeUtils;
  });
  const { register, CoyPageParent } = await import('../app/actors/CoyPageParent.sys.mjs');
  const sent = [];
  register(() => ({ send: name => sent.push(name) }));
  const actor = new CoyPageParent();
  actor.manager = { isCurrentGlobal: true };
  const top = {};
  top.top = top;
  for (const context of [{ top }, top]) {
    actor.browsingContext = context;
    actor.receiveMessage({ name: 'leads', data: { url: site } });
  }
  assert.deepEqual(sent, ['leads']);
});

test('An extent in flight keeps the zoom at which it was measured', async t => {
  globalThis.JSWindowActorParent = class {};
  globalThis.ChromeUtils = { registerWindowActor() {} };
  t.after(() => {
    delete globalThis.JSWindowActorParent;
    delete globalThis.ChromeUtils;
  });
  const { register, CoyPageParent } = await import('../app/actors/CoyPageParent.sys.mjs');
  const sent = [];
  register(() => ({ scale: 1.5, zoom: 80, send: (name, data) => sent.push(data) }));
  const actor = new CoyPageParent();
  actor.manager = { isCurrentGlobal: true };
  actor.browsingContext = {};
  actor.browsingContext.top = actor.browsingContext;
  actor.receiveMessage({ name: 'extent', data: { fullZoom: 1.5, viewWidth: 800 } });
  assert.deepEqual(sent, [{ percent: 100, viewWidth: 800 }]);
});

test('Drawing an allowed SVG icon needs no data permission from the document', options, async t => {
  const { open, take, requests, end } = await start(t);
  const first = await open('/restricted');
  const result = first.icon || first.title.startsWith('blocked') ? first : await take('facts', m => m.icon || m.title.startsWith('blocked'));
  assert.equal(result.title, 'restricted');
  assert.match(result.icon, /^data:image\/png;base64,/);
  assert.equal(requests.filter(r => r.url.pathname === '/badge.svg').length, 1);
  assert(!requests.some(r => r.url.pathname === '/script'));
  await end();
});

test('Icons use image requests, stay within budget and arrive once as small PNGs', options, async t => {
  const { open, send, take, keypress, requests, stopped, messages, end } = await start(t);
  const first = await open('/icon?svg');
  const png = first.icon || (await take('facts', m => !!m.icon)).icon;
  assert.match(png, /^data:image\/png;base64,/);
  const bytes = Buffer.from(png.split(',')[1], 'base64');
  assert.equal(bytes.subarray(1, 4).toString(), 'PNG');
  assert.equal(bytes.readUInt32BE(16), 32);
  assert.equal(bytes.readUInt32BE(20), 16);
  const icons = requests.filter(r => r.url.pathname === '/badge.svg');
  assert.equal(icons.length, 1);
  assert.equal(icons[0].headers.referer, site + '/');
  assert(!requests.some(r => r.url.pathname === '/script'));
  send('navigate', { url: site + '/icon?data' });
  const inline = await take('facts', m => m.url.endsWith('/icon?data') && m.icon);
  assert.equal(Buffer.from(inline.icon.split(',')[1], 'base64').readUInt32BE(16), 10);
  for (const kind of ['bad', 'port', 'large']) {
    const url = `${site}/icon?${kind}`;
    send('navigate', { url });
    const facts = await take('facts', m => m.url === url && !m.loading && m.title === 'icon');
    assert.equal(facts.icon, null);
    if (kind === 'large') {
      const limit = AbortSignal.timeout(4500);
      await Promise.race([stopped, once(limit, 'abort').then(() => assert.fail('Gecko kept reading a large icon'))]);
    }
    keypress('x');
    const next = await take('facts', m => m.url === url && !!m.icon);
    assert.match(next.icon, /^data:image\/png;base64,/);
    assert.equal(Buffer.from(next.icon.split(',')[1], 'base64').readUInt32BE(16), 1);
  }
  assert(!messages.some(m => m.type === 'failed'));
  await end();
});

test('Reload opens a missing frame file again and navigation recovers from a failed picture', options, async t => {
  const { send, take, frames, title, end } = await start(t, { setup({ app }) {
    chromeScript(app, `
      const draw = CanvasRenderingContext2D.prototype.drawWindow;
      CanvasRenderingContext2D.prototype.drawWindow = function(...args) {
        if (this.canvas.width === 600) throw new Error('Cannot draw this picture');
        return draw.apply(this, args);
      };`);
  } });
  rmSync(frames);
  send('open', { url: site + '/still', frames, ...size });
  send('visible', { on: true });
  assert.match((await take('failed')).why, /open the frame file/);
  writeFileSync(frames, Buffer.alloc(size.width * size.height * 4));
  send('reload');
  await title('still');
  const first = await take('frame');
  send('resize', { ...size, width: 600 });
  send('seen', { number: first.number });
  assert.match((await take('failed')).why, /Cannot draw this picture/);
  rmSync(frames);
  send('resize', size);
  send('navigate', { url: site + '/next' });
  assert.match((await take('failed')).why, /open the frame file/);
  writeFileSync(frames, Buffer.alloc(size.width * size.height * 4));
  send('navigate', { url: site + '/next' });
  await title('next');
  const next = await take('frame');
  assert(next.number > first.number);
  assert.equal(next.w * next.h, size.width * size.height);
  await end();
});

test('A page command that throws does not end another page or the link', options, async t => {
  const { open, send, take, title, home, end } = await start(t);
  await open('/still');
  const frames = join(home, 'second');
  writeFileSync(frames, Buffer.alloc(size.width * size.height * 4));
  send('open', { page: 2, url: site + '/next', frames, ...size });
  await take('facts', m => m.page === 2 && !m.loading);
  send('key', { key: null, down: true });
  await take('failed', m => m.page === 1);
  send('navigate', { page: 2, url: site + '/links' });
  await take('facts', m => m.page === 2 && m.title === 'links');
  send('reload');
  await title('still');
  await end();
});

test('A refused CONNECT for another engine keeps the current document without stop', options, async t => {
  const { open, send, take, keypress, hosts, end } = await start(t);
  await open('/copy');
  send('navigate', { url: 'https://192.168.0.1/' });
  await take('facts', m => m.loading && m.title === 'copy');
  const after = await take('facts', m => !m.loading);
  assert(hosts.includes('192.168.0.1:443'));
  assert.equal(after.missing, null);
  assert.equal(after.url, site + '/copy');
  keypress('a');
  assert.equal((await take('copied')).text, 'a');
  await end();
});

test('A page stays when it goes to what another engine shows, however the stop falls in', options, async t => {
  const { open, take, send, keypress, messages, end } = await start(t);
  await open('/restless');
  for (let n = 1; n <= 80; n += 1) {
    keypress('a');
    await take('leads', m => m.url === `${site}/elsewhere?${n}`);
    // As the program does, sooner or later than the answer of the proxy.
    if (n % 4) await wait((n % 4) - 1);
    send('stop');
    await take('facts', m => m.title === String(n) && !m.loading);
    assert.deepEqual(messages.filter(m => m.type === 'facts' && m.missing), [], `the page is gone after ${n}`);
  }
  await end();
});

test('History, redirects, icons, proxy refusals, broken connections and recovery', options, async t => {
  const { open, take, title, send, messages, end } = await start(t);
  const first = await open();
  if (!first.icon) await take('facts', m => m.icon?.startsWith('data:image/png;base64,'));
  send('navigate', { url: site + '/redirect' });
  for (const path of ['/redirect', '/next']) await take('leads', m => m.url === site + path);
  assert((await title('next')).back);
  send('back');
  await take('facts', m => m.title === 'loaded' && m.forward);
  send('forward');
  await title('next');
  send('reload');
  await title('next');
  send('navigate', { url: site + '/auth' });
  await title('denied');
  send('navigate', { url: site + '/download' });
  await wait(200);
  assert(!messages.some(m => ['dialog', 'files'].includes(m.type)));
  for (const [path, why] of [['/missing', 'name'], ['/reset', 'broken']]) {
    send('navigate', { url: site + path });
    const facts = await take('facts', m => m.missing?.why === why && !m.loading);
    assert.equal(facts.url, site + path);
    assert.equal(facts.missing.at, site);
    await wait(150);
  }
  send('navigate', { url: site + '/' });
  await title('loaded');
  await end();
});

// On Linux the content process is a child of Gecko's fork server. Never pick one
// from another browser, even if two copies of the tests happen to run at once.
function contents(parent) {
  const children = new Map();
  const names = new Map();
  for (const entry of readdirSync('/proc')) {
    if (!/^\d+$/.test(entry)) continue;
    try {
      const status = readFileSync(`/proc/${entry}/status`, 'utf8');
      const pid = Number(entry);
      const owner = Number(/^PPid:\s+(\d+)/m.exec(status)[1]);
      if (!children.has(owner)) children.set(owner, []);
      children.get(owner).push(pid);
      names.set(pid, /^Name:\s+(.+)$/m.exec(status)[1]);
    } catch { /* Already gone. */ }
  }
  const below = pid => (children.get(pid) ?? []).flatMap(child => [child, ...below(child)]);
  return below(parent).filter(pid => names.get(pid).startsWith('Isolated Web Co'));
}

test('Reload and navigation each replace a dead page process', { ...options, skip: options.skip || windows && 'Needs procfs' }, async t => {
  const { open, send, take, title, child, end } = await start(t);
  await open('/still');
  for (const type of ['reload', 'navigate']) {
    const pages = contents(child.pid);
    assert.equal(pages.length, 1);
    process.kill(pages[0], 'SIGKILL');
    await take('failed');
    send(type, type === 'reload' ? {} : { url: site + '/next' });
    await title(type === 'reload' ? 'still' : 'next');
  }
  await end();
});

test('Clicks, drag selection, edits and word movement reach the focused field', options, async t => {
  const { open, send, take, click, keypress, end } = await start(t);
  await open('/links');
  click(25, 0, 69, 2);
  await take('caret');
  keypress('c', 1);
  assert.equal((await take('copied')).text.trim(), 'two');
  click(25, 0, 65, 3);
  keypress('c', 1);
  assert.equal((await take('copied')).text, 'one two three');
  for (const [kind, x] of [['move', 11], ['down', 11], ['move', 47], ['up', 47]]) {
    send('pointer', { x, y: 25, kind, button: 0, clicks: 1, modifiers: 0 });
  }
  keypress('c', 1);
  assert.equal((await take('copied')).text, 'one');
  keypress('End');
  keypress('ArrowLeft', 5);
  keypress('c', 1);
  assert.equal((await take('copied')).text.trim(), 'three');
  click(25, 2, 135);
  const menu = await take('menu');
  assert(menu.writes && menu.edits.includes('copy'));
  send('edit', { id: menu.id, edit: 'copy' });
  assert.equal((await take('copied')).text.trim(), 'three');
  click(27, 0, 385);
  await take('leads', m => m.url.startsWith('mailto:'));
  await end();
});

test('Two windows have separate frames, navigation and questions', options, async t => {
  const { open, send, take, click, home, title, end } = await start(t);
  await open();
  click(140);
  const { id } = await take('dialog');
  const frames = join(home, 'second');
  writeFileSync(frames, Buffer.alloc(320 * 240 * 4));
  send('open', { page: 2, url: site + '/next', frames, width: 320, height: 240, scale: 1 });
  send('visible', { page: 2, on: true });
  await take('facts', m => m.page === 2 && m.title === 'next' && !m.loading);
  await take('frame', m => m.page === 2 && m.w === 320 && m.h === 240);
  send('close', { page: 2 });
  await take('closed', m => m.page === 2);
  rmSync(frames);
  send('leave', { id });
  await title('left');
  await end();
});

test('A folder needs confirmation, and a cancelled picker changes nothing', options, async t => {
  const { open, send, click, take, home, title, end } = await start(t);
  await open('/files');
  const folder = join(home, 'picked');
  mkdirSync(folder);
  const paths = ['a.txt', 'b.txt'].map(name => join(folder, name));
  for (const path of paths) writeFileSync(path, 'chosen');
  click(23);
  send('leave', { id: (await take('files')).id });
  await wait(100);
  click(23);
  const many = await take('files');
  assert(many.multiple && !many.folder);
  send('picked', { id: many.id, paths });
  await title('many2');
  click(76);
  const directory = await take('files');
  assert(directory.folder && !directory.multiple);
  send('picked', { id: directory.id, paths: [folder] });
  const confirm = await take('dialog');
  assert.equal(confirm.kind, 'confirm');
  send('answer', { id: confirm.id, accept: true, text: null });
  await title('dir2');
  await end();
});


test('An agent keeps its refs in one document without painting for an absent desktop', options, async t => {
  const { send, take, frames, messages, end } = await start(t);
  send('open', { url: site + '/', agent: true, frames, ...size });
  send('visible', { on: true, alone: true });
  await take('facts', m => !m.loading && m.title === 'loaded');
  let id = 0;
  const ask = async request => {
    send('ask', { id: ++id, text: JSON.stringify(request) });
    const reply = await take('told', m => m.id === id);
    assert(!reply.error, reply.error);
    return JSON.parse(reply.text);
  };
  const { ok } = await ask({ do: 'snapshot', mode: 'full' });
  const ref = ok.payload.elements.find(e => e.tag === 'input').ref;
  const call = { do: 'call', name: 'connected', ref, snapshotId: ok.snapshotId };
  assert.equal((await ask(call)).ok, true);
  const unchanged = await ask({ do: 'evaluate', text: 'console.log === window.originalLog' });
  assert.equal(unchanged.ok, true);
  const probe = await ask({ do: 'evaluate', text: 'console.log("agent sample"); 1+2' });
  assert.equal(probe.ok, 3);
  assert(probe.events.some(m => m.text === 'agent sample'));
  const quiet = await ask({ do: 'quiet' });
  assert.equal(typeof quiet.ok.observation, 'string');
  assert(!messages.some(m => m.type === 'frame'));
  assert.deepEqual((await ask({ do: 'masks' })).ok.rects, []);
  send('picture', { capture: 17 });
  const fresh = await take('frame');
  assert.equal(fresh.capture, 17);
  send('seen', { number: fresh.number });
  messages.length = 0;
  send('reload');
  await take('document', m => m.loaded);
  await take('facts', m => !m.loading && m.title === 'loaded');
  assert.equal((await ask(call)).no, 'staleSnapshot');
  await end();
});
