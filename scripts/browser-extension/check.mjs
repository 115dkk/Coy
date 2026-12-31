#!/usr/bin/env node
// A tab of a real browser goes to an agent and back (docs/adr/0056): the add-on, `coy` as the program that the browser starts for it, the core of a
// packed bundle and its browser tool, none of them a stand-in. In Firefox the agent also asks by itself (docs/adr/0061). The add-on's own trial (try.mjs) answers for the add-on and the core's tests for the
// core. Here the two meet.
//   xvfb-run -a node scripts/browser-extension/check.mjs --bundle <dir> --browser chromium|firefox [--program <browser>]
// Without a program it is the Firefox on PATH, or the Chromium of Playwright.
import assert from 'node:assert/strict';
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { tmpdir } from 'node:os';
import { delimiter, join } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import { parseArgs } from 'node:util';
import { withCore } from '../bundle-core.mjs';
import { listens, scriptedAgent } from '../lib/scripted-agent.mjs';
import { key, open, packed, press } from './drive.mjs';

const { values } = parseArgs({
  options: { bundle: { type: 'string' }, browser: { type: 'string' }, program: { type: 'string' } },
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
  // The site has signed the person out.
  if (request.url === '/account') return response.writeHead(302, { location: `${elsewhere}/sign-in` }).end();
  response.setHeader('content-type', 'text/html; charset=utf-8');
  response.end(request.url === '/' ? page : '<!doctype html><title>Sent</title><p>The order is sent</p>');
});
const origin = `http://127.0.0.1:${site.address().port}`;
const other = await listens((_request, response) => response.end('<!doctype html><title>Sign in</title>'));
// Another host for the browser, which does not tell ports apart in what it allows.
const elsewhere = `http://localhost:${other.address().port}`;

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
/** What the core starts as Chrome is Chromium with the profile of the trial. Its end is written down. */
const ended = join(root, 'ended');
const started = join(root, 'started');
const lines = (file) => (existsSync(file) ? readFileSync(file, 'utf8').trim().split('\n').length : 0);
function chrome(addon) {
  const program = values.program ?? createRequire(import.meta.url)('playwright').chromium.executablePath();
  const own = `--user-data-dir=${profile} --no-first-run --no-sandbox --load-extension=${addon} --disable-extensions-except=${addon}`;
  const run = `echo "$*" >> ${started}\nTMPDIR=${tmpdir()} ${program} ${own} "$@" > /dev/null 2>&1\necho $? >> ${ended}\n`;
  writeFileSync(join(bin, 'google-chrome'), `#!/bin/sh\n${run}`, { mode: 0o755 });
}

const agent = await scriptedAgent();
let driven;

/** Coy opens a site that the person has allowed for good, in their browser, on or off, and leaves nothing of it behind. */
async function itself({ ask, core, thread, share, status, until }) {
  let steps = 0;
  const use = async (label, ...todo) => {
    steps += todo.length;
    assert.deepEqual(await agent.use(core, thread, label, todo), []);
  };
  const page = (path) => ({ own: true, url: `${origin}${path}` });
  const opened = /Opened tab (\S+) in the person's browser/;
  await use('not yet', ['open', page('/'), /^Error[\s\S]*has not allowed this site/]);
  await driven.navigate(`${origin}/`);
  assert.deepEqual(await ask('browser/link/answer', { offerId: await share(true), threadId: thread }), {
    shared: true,
  });
  key('Escape');
  assert.deepEqual((await status()).sites, [origin]);
  const mine = async () => (await ask('browser/agentPages/list')).pages.filter((known) => known.browser === browser);
  for (const { pageId } of await mine()) await ask('browser/link/stop', { pageId });

  // With the browser on, beside what the person has there, and with the browser off. Its handle goes on counting.
  let handle = 3;
  for (const on of [true, false]) {
    if (!on) await driven.close();
    const before = lines(ended);
    const tab = `p${handle++}`;
    await use(
      on ? 'beside' : 'from off',
      ['list_tabs', {}, new RegExp(`own:true: ${origin} \\(Chrome\\)`)],
      ['open', page('/'), opened],
      ['fill', { tab, target: { role: 'textbox', name: 'Name' }, text: 'Coy itself' }, /name=Coy itself/],
      ['navigate', { tab, url: `${origin}/sent` }, /The order is sent/],
      ['navigate', { tab, url: `${elsewhere}/` }, /^Error/],
      ['close_tab', { tab }, /./]
    );
    assert.deepEqual(await mine(), []);
    // The program goes at once when another one is running, and with the window when it is the browser itself.
    for (let tries = 0; lines(ended) === before && tries < 100; tries++) await sleep(100);
    assert.equal(lines(ended), before + 1, 'the browser goes on after its only window');
  }

  // Nobody has been there for a while: the window that a signed out site leads to goes as well. Chromium takes its own start for a sign of life.
  await sleep(20_000);
  const before = lines(ended);
  await use('signed out', ['open', page('/account'), /^Error[\s\S]*went to another address[\s\S]*signed out/]);
  for (let tries = 0; lines(ended) === before && tries < 100; tries++) await sleep(100);
  assert.equal(lines(ended), before + 1, 'a window has stayed behind');
  const starts = lines(started);
  assert.deepEqual(
    (await ask('browser/link/forget', { browser, origin })).browsers.find((b) => b.browser === browser).sites,
    []
  );
  await use('forgotten', ['open', page('/'), /^Error[\s\S]*has not allowed this site/]);
  assert.equal(lines(started), starts, 'nothing was started for it');
  await until('nobody', ({ browsers }) => browsers.every((known) => !known.joined));
  return steps;
}

/** The agent asks for a site and for the tab in front. Nobody touches the browser, and the one question is Coy's (docs/adr/0061). */
async function asks({ ask, core, thread, status }) {
  let steps = 0;
  const use = async (label, answers, ...todo) => {
    steps += todo.length;
    return (await agent.use(core, thread, label, todo, answers)).length;
  };
  const no = () => false;
  const page = (path) => ({ own: true, url: `${origin}${path}` });
  const opened = /Opened tab (\S+) in the person's browser/;
  await driven.navigate(`${origin}/`);
  assert.equal(await use('not now', no, ['open', page('/'), /^Error[\s\S]*did not allow this/]), 1);
  assert.equal(await use('not that one', no, ['open', { own: true }, /^Error[\s\S]*did not allow this/]), 1);
  // Its handle goes on counting.
  let handle = 2;
  for (const [answer, questions] of [
    [true, 1],
    ['always', 1],
    [no(), 0],
  ]) {
    const tab = `p${handle++}`;
    const asked = await use(
      `with ${answer}`,
      () => answer,
      ['open', page('/'), opened],
      ['fill', { tab, target: { role: 'textbox', name: 'Name' }, text: 'Coy itself' }, /name=Coy itself/],
      ['navigate', { tab, url: `${origin}/sent` }, /The order is sent/],
      ['navigate', { tab, url: `${elsewhere}/` }, /^Error/],
      ['close_tab', { tab }, /./]
    );
    assert.equal(asked, questions);
    assert.deepEqual((await status()).sites, answer === true ? [] : [origin]);
  }
  assert.equal(
    await use('signed out', no, ['open', page('/account'), /^Error[\s\S]*went to http[\s\S]*signed out/]),
    0
  );
  await ask('browser/link/forget', { browser, origin });
  const tab = `p${handle}`;
  const front = [
    ['open', { own: true }, new RegExp(`tab in front. It is tab ${tab} `)],
    ['read', { tab }, /The very end/],
  ];
  assert.equal(await use('the tab in front', () => true, ...front), 1);
  const mine = (await ask('browser/agentPages/list')).pages.filter((known) => known.browser === browser);
  assert.deepEqual(
    mine.map((known) => known.title),
    ['My tab'],
    'the tabs that Coy has opened are gone, and the person has theirs'
  );
  return steps;
}

try {
  const env = {
    COY_DISABLE_MODEL_CATALOG_WARMUP: '1',
    COY_DISABLE_PROVIDER_WARMUP: '1',
    COY_DISABLE_LIVE_CLI_VERSIONS: '1',
    PATH: `${bin}${delimiter}${process.env.PATH}`,
  };
  const said = await withCore({ bundle: values.bundle, engine: 'coy-engine', seconds: 270, env }, async (core) => {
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
    if (!firefox) chrome(addon);
    // Chromium makes a socket in the temporary folder, and the one of the core's trial home is too long for its name.
    const env = { ...core.env, TMPDIR: tmpdir() };
    driven = await open(values.browser, {
      profile,
      addon,
      url: `${origin}/`,
      title: 'My tab',
      env,
      program: values.program,
    });

    const thread = await agent.begin(core);
    const offered = () => until('an offer', ({ offers }) => offers.length === 1);
    const share = async (always = false) => {
      const joined = () => until('joined', ({ browsers }) => browsers.some((known) => known.joined === 1));
      await press(values.browser, joined, always);
      const [offer] = (await offered()).offers;
      assert.deepEqual([offer.browser, offer.origin, offer.title, offer.always], [browser, origin, 'My tab', always]);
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
    const more = await (firefox ? asks : itself)({ ask, core, thread, share, status, until });
    await ask('browser/link/set', { browser, on: false });
    await until('gone', ({ browsers }) => browsers.every((known) => !known.joined));
    assert(!existsSync(registration), 'still registered');
    return `${driven.version}: ${work.length + 3 + more} steps`;
  });
  console.log(`a tab of the person's own browser OK: ${said}`);
} finally {
  await driven?.close();
  site.closeAllConnections();
  site.close();
  other.closeAllConnections();
  other.close();
  agent.close();
  rmSync(root, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
}
