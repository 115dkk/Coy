#!/usr/bin/env node
// A person's sign-in at one site comes over from their real Firefox into the engine of a packed desktop bundle (docs/adr/0057), and goes again. The
// core's tests write Firefox's database themselves, and the engine's tests ask for a core. Here all three meet: Firefox signs in while the core
// runs, an agent opens the site, and the site says whom it sees.
//   node scripts/check-bundle-signins.mjs --bundle <dir> [--program <firefox>]
// The site is behind a proxy of this script. It takes no window and no display.
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { existsSync, readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { connect } from 'node:net';
import { join } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import { parseArgs } from 'node:util';
import { withCore } from './bundle-core.mjs';
import { listens, scriptedAgent } from './lib/scripted-agent.mjs';

const { values } = parseArgs({
  options: { bundle: { type: 'string' }, program: { type: 'string', default: 'firefox' } },
});
assert(values.bundle, 'usage: node scripts/check-bundle-signins.mjs --bundle <dir> [--program <firefox>]');

const HOST = 'mail.example.com';
const SITE = 'example.com';
const origin = `http://${HOST}`;
const secret = 'signed-in-271828';
const signedIn = /Signed in as Mina/;
const signedOut = /Nobody is signed in/;

let signIns = 0;
const site = await listens((request, response) => {
  // A proxy is asked with the whole address.
  const { pathname } = new URL(request.url, origin);
  const headers = { 'content-type': 'text/html; charset=utf-8' };
  if (pathname === '/login') {
    signIns++;
    // The second one is gone with Firefox, and does not come over.
    headers['set-cookie'] = [`session=${secret}; Path=/; Max-Age=31536000; HttpOnly; SameSite=Lax`, 'brief=1; Path=/'];
  }
  const known = request.headers.cookie?.includes(`session=${secret}`);
  const brief = request.headers.cookie?.includes('brief=1');
  const said = known ? `Signed in as Mina${brief ? ' for now' : ''}` : 'Nobody is signed in';
  response.writeHead(200, headers).end(`<!doctype html><title>Mail</title><p>${said}</p>`);
});
const { port } = site.address();
// Servo asks a proxy for a tunnel, for http too. There is nothing behind this one but the site.
site.on('connect', (request, socket, first) => {
  // Firefox asks for addresses of its own as well, and gives up on them as it likes.
  socket.on('error', () => socket.destroy());
  if (request.url !== `${HOST}:80`) return socket.end('HTTP/1.1 502 Bad Gateway\r\n\r\n');
  const inside = connect(port, '127.0.0.1', () => {
    socket.write('HTTP/1.1 200 OK\r\n\r\n');
    inside.write(first);
    inside.pipe(socket).pipe(inside);
  });
  inside.on('error', () => socket.destroy());
  socket.on('error', () => inside.destroy());
});

/** Firefox as the person has it: started by its own name, with the profile that it makes for itself in their home. */
function firefox(home, address) {
  const env = { PATH: process.env.PATH, HOME: home, LANG: 'C.UTF-8', MOZ_HEADLESS: '1' };
  const child = spawn(values.program, [address], { stdio: 'ignore', env, detached: true });
  const gone = once(child, 'exit');
  return {
    async close() {
      if (child.exitCode === null && child.signalCode === null) child.kill();
      await Promise.race([gone, sleep(10_000, undefined, { ref: false })]);
      try {
        process.kill(-child.pid, 'SIGKILL');
      } catch {}
    },
  };
}

async function until(what, holds, seconds = 60) {
  for (const end = Date.now() + seconds * 1000; Date.now() < end; await sleep(200)) {
    const found = await holds();
    if (found) return found;
  }
  assert.fail(`never: ${what}`);
}

/** Ends the core's engine with all below it, as a computer does that goes off: nothing of it can write any more. */
function killEngine(core) {
  const parents = [];
  for (const name of readdirSync('/proc').filter((name) => /^\d+$/.test(name))) {
    try {
      const stat = readFileSync(`/proc/${name}/stat`, 'latin1');
      parents.push([Number(name), Number(stat.slice(stat.lastIndexOf(')') + 2).split(' ')[1])]);
    } catch {}
  }
  const below = (pid) => parents.filter(([, parent]) => parent === pid).flatMap(([child]) => [child, ...below(child)]);
  const isEngine = (pid) => readFileSync(`/proc/${pid}/cmdline`, 'latin1').includes('coy-engine');
  const engines = below(core).filter(isEngine);
  assert(engines.length, 'no engine runs');
  for (const pid of new Set(engines.flatMap((engine) => [engine, ...below(engine)]))) {
    try {
      process.kill(pid, 'SIGKILL');
    } catch {}
  }
}

/** The profiles that it has made, once it has written into them. */
function profiles(home) {
  const roots = ['.config/mozilla/firefox', '.mozilla/firefox'].map((dir) => join(home, dir));
  const all = roots.filter(existsSync).flatMap((root) => readdirSync(root).map((name) => join(root, name)));
  return all.filter((dir) => existsSync(join(dir, 'prefs.js')));
}

const agent = await scriptedAgent();
let browser;
try {
  const proxy = `http://127.0.0.1:${port}`;
  const env = {
    COY_DISABLE_MODEL_CATALOG_WARMUP: '1',
    COY_DISABLE_PROVIDER_WARMUP: '1',
    COY_DISABLE_LIVE_CLI_VERSIONS: '1',
    HTTP_PROXY: proxy,
    http_proxy: proxy,
    // A runner names its own here, and the home of the check is another.
    XDG_CONFIG_HOME: undefined,
  };
  const work = async (core) => {
    const ask = async (method, params = {}) => {
      const { result, error } = await core.call(method, params);
      assert(!error, `${method}: ${JSON.stringify(error)}`);
      return result;
    };
    const read = () => ask('browser/signIns/read');
    const refused = async (typed) => {
      const { error } = await core.call('browser/signIns/take', { site: typed, targets: ['agents'] });
      return error?.data?.code;
    };
    const { HOME: home } = core.env;
    const heard = [];
    core.hears((message) => void heard.push(JSON.stringify(message)));

    assert.deepEqual(await read(), { firefox: false, taken: [] });
    assert.equal(await refused(SITE), 'noFirefox');

    // The first start makes the profile. It is told of the proxy before the second.
    browser = firefox(home, 'about:blank');
    const [profile] = await until('a profile of Firefox', () => {
      const made = profiles(home);
      return made.length && made;
    });
    await browser.close();
    const prefs = {
      'network.proxy.type': 1,
      'network.proxy.http': '127.0.0.1',
      'network.proxy.http_port': port,
      'dom.security.https_first': false,
      'datareporting.policy.dataSubmissionEnabled': false,
      'app.update.enabled': false,
    };
    for (const dir of profiles(home)) {
      const lines = Object.entries(prefs).map(([name, value]) => `user_pref("${name}", ${JSON.stringify(value)});`);
      writeFileSync(join(dir, 'user.js'), `${lines.join('\n')}\n`);
    }
    browser = firefox(home, `${origin}/login`);
    await until('Firefox at the site', () => signIns);
    // It writes a cookie down a moment after it has come.
    const taken = await until('a cookie of the site', async () => {
      const { result } = await core.call('browser/signIns/take', { site: `${origin}/inbox`, targets: ['agents'] });
      return result;
    });
    assert.deepEqual(taken, { site: SITE, cookies: 1, targets: ['agents'] });
    assert.equal(await refused('example.org'), 'nothing');
    assert.equal(await refused('co.kr'), 'badSite');
    const [row, ...more] = (await read()).taken;
    assert.deepEqual([row.site, row.targets, more], [SITE, ['agents'], []]);

    const thread = await agent.begin(core);
    const page = ['navigate', { url: `${origin}/` }];
    const gone = [...page, /^Error: .*its tabs closed/];
    await agent.use(core, thread, 'signed in', [[...page, signedIn]]);

    // Taken away while the page is open, and taken over once more. Both are on the disk when the core answers.
    await ask('browser/signIns/forget', { site: SITE, target: 'agents' });
    killEngine(core.pid);
    assert.deepEqual((await read()).taken, []);
    await agent.use(core, thread, 'signed out', [gone, [...page, signedOut]]);
    await ask('browser/signIns/take', { site: SITE, targets: ['agents'] });
    killEngine(core.pid);
    assert.equal((await read()).taken.length, 1);
    await agent.use(core, thread, 'from the disk', [
      gone,
      [...page, signedIn],
      ['close_tab', { all: true }, /./],
    ]);

    // What lies in the core's folder names the site, and nothing of the cookie.
    const note = readFileSync(join(core.env.COY_DATA_DIR, 'sign-ins', 'taken.json'), 'utf8');
    assert(note.includes(SITE) && !note.includes(secret) && !note.includes('session'), note);
    assert(!heard.some((text) => text.includes(secret)), 'the cookie was told to a client');
    return profile.includes('.config') ? 'its profile is in ~/.config' : 'its profile is in ~/.mozilla';
  };
  const said = await withCore({ bundle: values.bundle, engine: 'coy-engine', seconds: 240, env }, async (core) => {
    try {
      return await work(core);
    } finally {
      // It lives in the home that goes with the core.
      await browser?.close();
    }
  });
  console.log(`a sign-in from Firefox OK: ${said}`);
} finally {
  site.closeAllConnections();
  site.close();
  agent.close();
}
