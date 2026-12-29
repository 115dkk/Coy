#!/usr/bin/env node
// A tab of a real browser goes to an agent and back (docs/adr/0056): the add-on, `coy` as the program that the browser starts for it, the core of a
// packed bundle and its browser tool, none of them a stand-in. The add-on's own trial (try.mjs) answers for the add-on and the core's tests for the
// core. Here the two meet.
//   xvfb-run -a node scripts/browser-extension/check.mjs --bundle <dir> --browser chromium|firefox [--firefox <program>]
import assert from 'node:assert/strict';
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { delimiter, join } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import { parseArgs } from 'node:util';
import { withCore } from '../bundle-core.mjs';
import { listens, scriptedAgent } from '../lib/scripted-agent.mjs';
import { key, open, packed, press } from './drive.mjs';

const { values } = parseArgs({
  options: { bundle: { type: 'string' }, browser: { type: 'string' }, firefox: { type: 'string' } },
});
assert(values.bundle && ['chromium', 'firefox'].includes(values.browser), '--bundle <dir> --browser chromium|firefox');
const firefox = values.browser === 'firefox';
const browser = firefox ? 'firefox' : 'chrome';
const secret = 'never-show-935812';

const page = `<!doctype html><meta charset="utf-8"><title>My tab</title>
<style>#far { margin-top: 2500px } #log { position: fixed; top: 0; right: 0; width: 45% }</style>
<p><input id="name" aria-label="Name" value="before"> <input type="password" aria-label="Password" value="${secret}"></p>
<div id="editor" contenteditable role="textbox" aria-label="Editor">rich</div>
<p><button id="here">Press here</button></p>
<form id="order" action="/sent" method="post"><button>Send order</button></form>
<div id="far"><p><label><input id="agree" type="checkbox" aria-label="Agree"> Agree</label></p></div><p>The very end</p>
<pre id="log">log:</pre>
<script>
  const say = (text) => { document.getElementById('log').textContent += ' ' + text; };
  const on = (id, kind, text) => document.getElementById(id).addEventListener(kind, (event) => say(text(event)));
  on('name', 'input', (event) => 'name=' + event.target.value);
  on('editor', 'input', (event) => 'editor=' + event.target.textContent);
  on('here', 'click', () => 'pressed');
  on('agree', 'change', (event) => 'agree=' + event.target.checked);
</script>`;

let sent = 0;
const site = await listens((request, response) => {
  if (request.url === '/sent') sent++;
  response.setHeader('content-type', 'text/html; charset=utf-8');
  response.end(request.url === '/' ? page : '<!doctype html><title>Sent</title><p>The order is sent</p>');
});
const origin = `http://127.0.0.1:${site.address().port}`;

const tab = 'p1';
const named = (role, name) => ({ tab, target: { role, name } });
const refused = /^Error[\s\S]*own browser[\s\S]*Only snapshot, read, scroll, click/;
const work = [
  ['list_tabs', {}, /My tab/],
  ['snapshot', { tab }, /button "Press here"/],
  ['read', { tab }, /The very end/],
  ['scroll', { tab, text: 'The very end' }, /Scroll: [1-9]\d*px down/],
  ['scroll', { tab, dy: -5000 }, /Scroll: 0px down/],
  ['click', named('button', 'Press here'), /pressed/],
  ['fill', { ...named('textbox', 'Name'), text: '채운 이름' }, /name=채운 이름/],
  ['fill', { ...named('textbox', 'Editor'), text: '채운 글' }, /editor=채운 글/],
  ['fill', { ...named('checkbox', 'Agree'), checked: true }, /agree=true/],
  ['type', { ...named('textbox', 'Name'), text: 'x' }, refused],
  ['press', { tab, key: 'Enter' }, refused],
  ['hover', named('button', 'Press here'), refused],
  ['click', { ...named('button', 'Press here'), modifiers: ['Control'] }, refused],
  ['snapshot', { tab, mode: 'visual' }, refused],
  ['evaluate', { tab, script: 'document.title' }, refused],
  ['navigate', { tab, url: `${origin}/sent` }, refused],
];

const root = mkdtempSync(join(tmpdir(), 'coy-own-'));
const profile = join(root, 'profile');
const bin = join(root, 'bin');
for (const dir of [profile, bin]) mkdirSync(dir);
// The core looks whether the browser is installed. The one of the trial has another name.
for (const name of ['google-chrome', 'firefox']) writeFileSync(join(bin, name), '', { mode: 0o755 });

const agent = await scriptedAgent();
let driven;
try {
  const env = {
    COY_DISABLE_MODEL_CATALOG_WARMUP: '1',
    COY_DISABLE_PROVIDER_WARMUP: '1',
    COY_DISABLE_LIVE_CLI_VERSIONS: '1',
    PATH: `${bin}${delimiter}${process.env.PATH}`,
  };
  const said = await withCore({ bundle: values.bundle, engine: 'coy-engine', seconds: 150, env }, async (core) => {
    const ask = async (method, params = {}) => {
      const { result, error } = await core.call(method, params);
      assert(!error, `${method}: ${JSON.stringify(error)}`);
      return result;
    };
    const status = async () => (await ask('browser/link/list')).browsers.find((known) => known.browser === browser);
    const until = async (what, holds) => {
      for (let tries = 0; tries < 100; tries++) {
        const links = await ask('browser/link/list');
        if (holds(links)) return links;
        await sleep(100);
      }
      assert.fail(`never: ${what}: ${JSON.stringify(await ask('browser/link/list'))}`);
    };
    const { HOME: home } = core.env;
    const hosts = firefox ? '.mozilla/native-messaging-hosts' : '.config/google-chrome/NativeMessagingHosts';
    const registration = join(home, hosts, 'dev.dkk115.coy.json');

    assert.deepEqual([(await status()).found, (await status()).on], [true, false]);
    assert(!existsSync(registration), 'registered before the person has switched it on');
    await ask('browser/link/set', { browser, on: true });
    assert(existsSync(JSON.parse(readFileSync(registration, 'utf8')).path), 'the program that is registered is there');
    if (!firefox) {
      // Chromium looks into the folder of its own profile when it is told another one.
      mkdirSync(join(profile, 'NativeMessagingHosts'));
      copyFileSync(registration, join(profile, 'NativeMessagingHosts', 'dev.dkk115.coy.json'));
    }
    const addon = packed(root, values.browser);
    // Chromium makes a socket in the temporary folder, and the one of the core's trial home is too long for its name.
    const env = { ...core.env, TMPDIR: tmpdir() };
    driven = await open(values.browser, { profile, addon, url: `${origin}/`, env, program: values.firefox });

    const thread = await agent.begin(core);
    const offered = () => until('an offer', ({ offers }) => offers.length === 1);
    const share = async () => {
      await press(values.browser, () =>
        until('joined', ({ browsers }) => browsers.some((known) => known.joined === 1))
      );
      const [offer] = (await offered()).offers;
      assert.deepEqual([offer.browser, offer.origin, offer.title], [browser, origin, 'My tab']);
      return offer.offerId;
    };
    assert.deepEqual(await ask('browser/link/answer', { offerId: await share() }), { shared: false });
    await until('refused', ({ offers }) => !offers.length);
    key('Escape');

    const answer = { offerId: await share(), threadId: thread };
    assert.deepEqual(await ask('browser/link/answer', answer), { shared: true });
    // The keys that closed the popup were the person's, and they come first.
    key('Escape');
    await sleep(1500);

    const heard = [];
    core.hears(({ params }) => void heard.push(JSON.stringify(params ?? null)));
    assert.deepEqual(await agent.use(core, thread, 'here', work), []);
    // What is sent waits for the person, who says no and then yes.
    const send = named('button', 'Send order');
    const denied = await agent.use(core, thread, 'and send', [['click', send, /^Error/]], () => false);
    assert.deepEqual([denied.length, sent], [1, 0], 'nothing goes without the person');
    const allowed = await agent.use(core, thread, 'and send now', [['click', send, /The order is sent/]]);
    assert.deepEqual([allowed.length, sent], [1, 1]);
    assert(!heard.some((text) => text.includes(secret)), 'the password has left the page');

    const [shared] = (await ask('browser/agentPages/list')).pages.filter((known) => known.browser === browser);
    await ask('browser/link/stop', { pageId: shared.pageId });
    await agent.use(core, thread, 'after it', [['snapshot', { tab }, /^Error/]]);
    await ask('browser/link/set', { browser, on: false });
    await until('gone', ({ browsers }) => browsers.every((known) => !known.joined));
    assert(!existsSync(registration), 'still registered');
    return `${driven.version}: ${work.length + 3} steps`;
  });
  console.log(`a tab of the person's own browser OK: ${said}`);
} finally {
  await driven?.close();
  site.closeAllConnections();
  site.close();
  agent.close();
  rmSync(root, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
}
