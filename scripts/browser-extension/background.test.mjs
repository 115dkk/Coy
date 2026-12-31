import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { mkdtempSync, readdirSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import test from 'node:test';
import { setTimeout as sleep } from 'node:timers/promises';
import { runInNewContext } from 'node:vm';
import { pack } from './pack.mjs';

const source = readFileSync(new URL('../../native/browser-extension/src/background.js', import.meta.url), 'utf8');
const origin = 'https://site.test:8443';
const match = 'https://site.test/*';
const prefix = 'host/browser/';
const click = {
  op: 'pointer',
  kind: 'click',
  x: 5,
  y: 10,
  button: 'left',
  hitGuard: { snapshotId: 's1', ref: 's1-e1' },
};
function event() {
  const handlers = [];
  return {
    addListener(fn) {
      handlers.push(fn);
    },
    fire(...args) {
      return handlers.map((fn) => fn(...args))[0];
    },
  };
}
function port(name, sender) {
  return {
    name,
    sender,
    onMessage: event(),
    onDisconnect: event(),
    sent: [],
    postMessage(message) {
      this.sent.push(structuredClone(message));
    },
    disconnect() {
      this.closed = true;
    },
  };
}
function setup(t, kind = 'chrome') {
  const firefox = kind === 'firefox';
  const url = `${firefox ? 'moz' : 'chrome'}-extension://test/`;
  const own = { id: 'test', url: `${url}popup.html` };
  const tab = { id: 7, windowId: 1, active: true, url: `${origin}/home`, title: 'Home', status: 'complete' };
  const active = new Map([[7, tab]]);
  const grants = new Set();
  const removed = [];
  const hosts = [];
  const commands = [];
  const docs = new Map();
  let id = 0,
    seq = 0;
  const runtime = {
    id: 'test',
    onMessage: event(),
    onConnect: event(),
    onStartup: event(),
    onInstalled: event(),
    getURL: (name) => url + name,
    getManifest: () => ({ version: '1.2.3' }),
    connectNative(name) {
      assert.equal(name, 'dev.dkk115.coy');
      const host = port('host');
      hosts.push(host);
      return host;
    },
  };
  const closed = [];
  const apps = new Set();
  const person = { at: null, idle: 'idle' };
  const windows = {
    onCreated: event(),
    onFocusChanged: event(),
    onRemoved: event(),
    async get(id) {
      return {
        id,
        focused: person.at === id,
        type: apps.has(id) ? 'app' : 'normal',
        tabs: [...active.values()].filter((t) => t.windowId === id),
      };
    },
    getAll: async () => {
      const ids = new Set([...active.values()].map((t) => t.windowId));
      return Promise.all([...ids].map((id) => windows.get(id)));
    },
  };
  const tabs = {
    onUpdated: event(),
    onActivated: event(),
    onRemoved: event(),
    query: async () => [...active.values()].filter((a) => a.active),
    get: async (id) => active.get(id),
    async create({ windowId, url, active: selected }) {
      const made = { id: 8, windowId, url, active: selected, status: 'complete' };
      active.set(made.id, made);
      return made;
    },
    remove: async (id) => {
      closed.push(id);
      active.delete(id);
      tabs.onRemoved.fire(id);
    },
  };
  const permissions = {
    onAdded: event(),
    getAll: async () => ({ origins: [...grants] }),
    onRemoved: event(),
    contains: async ({ origins }) => grants.has(origins[0]),
    remove: async ({ origins }) => {
      removed.push(origins[0]);
      grants.delete(origins[0]);
    },
  };
  const scripting = {
    async executeScript({ target, files, args }) {
      assert.deepEqual([...target.frameIds], [0]);
      const targetTab = active.get(target.tabId);
      if (!targetTab || targetTab.blocked) throw new Error('access lost');
      const frame = { frameId: 0, documentId: targetTab.doc ?? 'original' };
      if (files) {
        assert.deepEqual([...files], ['act.js']);
        return [frame];
      }
      const [site, token, command] = args;
      if (site !== new URL(targetTab.url).origin) return [frame];
      const meta = { url: targetTab.url, title: 'safe title', visible: true, loading: targetTab.status === 'loading' };
      const result = (value) => [{ ...frame, result: value }];
      if (!token || !command) {
        if (token) {
          const sender = {
            id: own.id,
            tab: targetTab,
            frameId: 0,
            documentId: frame.documentId,
            url: targetTab.url,
            origin: site,
          };
          const page = port(`page:${token}`, sender);
          docs.set(targetTab.id, page);
          runtime.onConnect.fire(page);
        }
        return result(meta);
      }
      if (docs.get(targetTab.id)?.name !== `page:${token}`) return [frame];
      if (command.do === 'info') return result(meta);
      commands.push(structuredClone(command));
      if (targetTab.intercept) return result(await targetTab.intercept(command));
      const ok = (value) => result({ ok: value });
      switch (command.do) {
        case 'snapshot':
          return ok({ snapshotId: `s${++seq}`, payload: { elements: [{ ref: 'e1' }] } });
        case 'read':
          return ok({ payload: { text: 'text' }, truncated: false });
        case 'revision':
          return ok({ revision: 2 });
        case 'quiet':
          return ok({ quietMs: 40, render: ++seq, mutations: 2, pendingImages: 0, pendingFonts: 0, loading: false });
        case 'call':
          return ok(command.name === 'fill-ref' ? { contentEditable: true } : {});
        case 'batch':
          return ok({ outcome: 'completed', completedSteps: command.action.count, timing: { keyEvents: 0 } });
        case 'mint':
        case 'run':
          return ok({ matches: [{ ref: 'e3' }] });
        default:
          return ok({});
      }
    },
  };
  const badges = [];
  const action = {
    async setBadgeText({ tabId, text }) {
      badges.push([tabId, text]);
    },
    async setBadgeBackgroundColor() {},
  };
  const idle = { queryState: async () => person.idle };
  const api = { runtime, tabs, windows, permissions, scripting, action, idle };
  const clock = { now: Date.now() };
  const timers = new Map();
  const advance = (ms) => {
    clock.now += ms;
    for (const [timer, by] of timers)
      if (by <= clock.now) {
        timers.delete(timer);
        timer();
      }
  };
  runInNewContext(source, {
    chrome: api,
    URL,
    crypto,
    navigator: { userAgent: kind === 'edge' ? 'Edg/130' : 'Chrome' },
    Date: { now: () => clock.now },
    setTimeout(fn, ms) {
      if (ms < (firefox ? 1000 : 5000)) return setTimeout(fn, ms);
      timers.set(fn, clock.now + ms);
      return fn;
    },
    clearTimeout(id) {
      if (!timers.delete(id)) clearTimeout(id);
    },
    AbortController,
  });
  const popup = port('popup', own);
  assert.equal(hosts.length, firefox ? 1 : 0);
  runtime.onConnect.fire(popup);
  const host = hosts[0];
  const state = (coy) => host.onMessage.fire({ jsonrpc: '2.0', method: 'link/state', params: { coy } });
  state('ready');
  t.after(() => {
    popup.onDisconnect.fire();
    host.onDisconnect.fire();
  });
  const ui = (type, params = {}) =>
    new Promise((resolve) =>
      assert.equal(
        runtime.onMessage.fire(
          { type: `popup/${type}`, tabId: [...active.values()].find((t) => t.active)?.id, ...params },
          own,
          (value) => resolve(structuredClone(value))
        ),
        true
      )
    );
  const notices = (name) => host.sent.filter((e) => e.method === prefix + name).map((e) => e.params);
  const rpc = async (name, params = {}, code) => {
    const requestId = ++id;
    host.onMessage.fire({
      jsonrpc: '2.0',
      id: requestId,
      method: prefix + name,
      params: { pageId: notices('link/offer').at(-1)?.pageId, ...params },
    });
    for (let i = 0; i < 500; i++) {
      const reply = host.sent.find((e) => e.id === requestId);
      if (reply) {
        assert.equal(reply.error?.code, code, `${name}: ${JSON.stringify(reply)}`);
        return reply.result;
      }
      await sleep(1);
    }
    assert.fail(`missing reply to ${name}`);
  };
  const offer = async () => {
    if (firefox) grants.add('https://site.test/*');
    await ui('state');
    assert.equal((await ui('offer', { origin })).offer, 'offered');
    return notices('link/offer').at(-1).pageId;
  };
  const share = async () => {
    const pageId = await offer();
    const { facts } = await rpc('page/share', { origin });
    assert.equal(facts.pageId, pageId);
    assert.equal(facts.url, tab.url);
    assert.equal(facts.seq, 1);
    return facts;
  };
  return {
    own,
    tab,
    active,
    docs,
    grants,
    removed,
    commands,
    advance,
    apps,
    windows,
    person,
    closed,
    runtime,
    tabs,
    scripting,
    permissions,
    badges,
    popup,
    host,
    hosts,
    state,
    ui,
    notices,
    rpc,
    offer,
    share,
  };
}

test('only the actual popup can offer a tab; hello identifies Edge and only supported sites are offered', async (t) => {
  const { host, own, runtime, tab, ui, popup } = setup(t, 'edge');
  assert.deepEqual(host.sent[0], {
    jsonrpc: '2.0',
    method: 'link/hello',
    params: { protocol: 1, version: '1.2.3', browser: 'edge' },
  });
  for (const sender of [
    {},
    { ...own, id: 'other' },
    { ...own, url: tab.url, tab },
    { ...own, tab },
    { ...own, url: `${own.url}#wrong` },
  ]) {
    for (const type of ['popup/offer', 'popup/always'])
      assert.equal(runtime.onMessage.fire({ type, origin, tabId: tab.id }, sender, assert.fail), false);
    const fake = port('popup', sender);
    runtime.onConnect.fire(fake);
    assert.ok(fake.closed);
  }
  assert.equal(runtime.onMessage.fire({ type: 'page/share' }, own, assert.fail), false);
  for (const url of [
    'about:blank',
    'file:///a',
    'chrome://settings',
    'edge://settings',
    'https://addons.mozilla.org/',
    'https://chromewebstore.google.com/',
    'https://microsoftedge.microsoft.com/addons',
    undefined,
  ]) {
    tab.url = url;
    assert.equal((await ui('state')).tab.can, false);
    assert.equal((await ui('offer', { origin })).offer, 'none');
  }
  assert.equal(host.sent.length, 1);
  assert.ok(popup.sent.some((e) => e.coy === 'ready'));
});

test('one new 128-bit id per press, offer withdrawal and idempotent unshare', async (t) => {
  const { offer, ui, rpc, notices, host, popup } = setup(t);
  const first = await offer();
  assert.match(first, /^[a-f0-9]{32}$/);
  await rpc('snapshot', {}, -32011);
  await rpc('page/share', { origin: 'https://site.test' }, -32011);
  const second = await offer();
  assert.notEqual(second, first);
  assert.deepEqual(notices('link/withdraw'), [{ pageId: first }]);
  await rpc('page/share', { pageId: first, origin }, -32011);
  await ui('withdraw');
  assert.deepEqual(notices('link/withdraw')[1], { pageId: second });
  await offer();
  await rpc('page/unshare');
  await rpc('page/unshare');
  popup.onDisconnect.fire();
  await sleep(120);
  assert.ok(host.closed);
});

test('all fixed services, prefixed refs, observation waits and stale handles', async (t) => {
  const { share, rpc, commands, ui } = setup(t);
  const { documentId } = await share();
  assert.equal((await ui('state')).offer, 'shared');
  assert.equal((await rpc('page/sync')).consoleFloor, 0);
  const snap = await rpc('snapshot', { mode: 'interactive', do: 'evaluate' });
  assert.equal(snap.documentId, documentId);
  assert.equal(snap.payload.elements[0].ref, 's1-e1');
  assert.equal((await rpc('ref/mint', { snapshotId: 's1' })).matches[0].ref, 's1-e3');
  assert.equal(
    (await rpc('page/eval', { asset: 'selector-query', assetArgs: ['s1', 'a', 3] })).value.matches[0].ref,
    's1-e3'
  );
  await rpc('ref/call', { ...click.hitGuard, asset: 'connected', functionDeclaration: 'bad' });
  assert.equal(commands.at(-1).ref, 'e1');
  assert.ok(!JSON.stringify(commands).includes('bad'));
  assert.equal((await rpc('revision')).revision, 2);
  assert.equal((await rpc('page/read', { kind: 'text' })).payload.text, 'text');
  assert.equal((await rpc('page/domQuiet', { quietMs: 30, timeoutMs: 50 })).quiet, true);
  assert.equal((await rpc('page/domQuiet', { quietMs: 50, timeoutMs: 0 })).quiet, false);
  assert.equal((await rpc('page/renderCheckpoint', { timeoutMs: 100 })).reached, true);
  await rpc('page/stop');
  assert.equal(commands.at(-1).do, 'stop');
  await rpc('snapshot');
  await rpc('ref/call', { ...click.hitGuard, asset: 'connected' }, -32013);
  await rpc('ref/mint', { snapshotId: 's1' }, -32013);
  await rpc('page/eval', { asset: 'selector-query', assetArgs: ['s1'] }, -32013);
});

test('an unsupported script or batch never touches the target, even with a valid first step', async (t) => {
  const { share, rpc, commands } = setup(t);
  const { documentId } = await share();
  await rpc('snapshot');
  const expect = { documentId };
  for (const name of [
    'page/eval',
    'ref/call',
    'page/navigate',
    'page/dialog/answer',
    'screenshot',
    'cookies',
    '__proto__',
  ])
    await rpc(name, { ...click.hitGuard, expression: 'bad' }, -32601);
  for (const asset of ['evaluate', '__proto__', 'open-custom', 'pick-custom', 'toString'])
    await rpc('ref/call', { ...click.hitGuard, asset }, -32601);
  const key = { op: 'press', key: 'Enter' };
  for (const steps of [
    [],
    [key],
    [{ op: 'type', text: 'bad' }],
    [click, key],
    [{ ...click, kind: 'dblclick' }],
    [{ ...click, button: 'middle' }],
    [{ ...click, clickCount: 2 }],
    [{ ...click, hitGuard: null }],
    [{ ...click, modifiers: ['Alt'] }],
    [
      { ...click, kind: 'down' },
      { ...click, kind: 'up', x: 3 },
    ],
    [{ op: 'press', key: 'Backspace' }],
    [{ op: 'insertText', text: 'no focus' }],
  ])
    await rpc('input/batch', { steps, expect }, -32601);
  for (const bad of [
    { documentId: 'different' },
    { origin: 'http://site.test:8443' },
    { url: origin },
    { childSessions: ['child'] },
    { snapshotId: 'wrong' },
    { receiverKey: 'wrong' },
  ])
    await rpc('input/batch', { steps: [click], expect: { ...expect, ...bad } }, -32010);
  assert.deepEqual(
    commands.map((c) => c.do),
    ['snapshot']
  );
});

test('accept the runner and expanded guarded click and fill forms, no actual keys', async (t) => {
  const { share, rpc } = setup(t);
  const { documentId } = await share();
  await rpc('snapshot');
  const batch = (steps) => rpc('input/batch', { steps, expect: { documentId } });
  for (const kinds of [['click'], ['down', 'up'], ['move', 'down', 'up']]) {
    const result = await batch(kinds.map((kind) => ({ ...click, kind })));
    assert.equal(result.completedSteps, kinds.length);
    assert.equal(result.timing.keyEvents, 0);
  }
  await rpc('ref/call', { ...click.hitGuard, asset: 'focus-ref' });
  assert.equal(
    (
      await batch([
        { op: 'press', key: 'a', modifiers: ['ControlOrMeta'] },
        { op: 'insertText', text: '편집' },
      ])
    ).completedSteps,
    2
  );
  await rpc('ref/call', { ...click.hitGuard, asset: 'fill-ref', assetArgs: [''] });
  assert.equal((await batch([{ op: 'press', key: 'Backspace' }])).completedSteps, 1);
});

test('only the bound top document can interrupt an action; the press to stop disposes it', async (t) => {
  const { share, rpc, docs, runtime, notices, ui, commands } = setup(t);
  const { documentId, pageId } = await share();
  await rpc('snapshot');
  const page = docs.get(7);
  for (const changes of [
    { id: 'other' },
    { tab: { id: 4 } },
    { frameId: 1 },
    { documentId: 'stale' },
    { url: 'https://site.test/' },
    { origin: 'https://other.test' },
  ]) {
    const fake = port(page.name, { ...page.sender, ...changes });
    runtime.onConnect.fire(fake);
    assert.ok(fake.closed);
    fake.onMessage.fire({ reason: 'key' });
  }
  page.onMessage.fire({ reason: 'script' });
  assert.equal(notices('userInput').length, 0);
  const pending = rpc('input/batch', { steps: [click], expect: { documentId } });
  await sleep(20);
  assert.equal((await ui('state')).agentActs, true);
  page.onMessage.fire({ reason: 'pointer' });
  assert.equal((await pending).outcome, 'userInput');
  assert.equal(notices('userInput')[0].held, true);
  assert.equal(notices('page/facts')[0].seq, notices('userInput')[0].seq);
  assert.ok(!commands.some((c) => c.do === 'batch'));
  await rpc('page/eval', { asset: 'scroll-page' }, -32012);
  await ui('stop');
  assert.ok(page.closed);
  assert.deepEqual(notices('page/shareEnded'), [{ pageId, reason: 'closed' }]);
  await rpc('page/read', {}, -32011);
});

test('a click that leads on is done, however soon the next page comes', async (t) => {
  const { tab, rpc, share, commands } = setup(t);
  await share();
  const { documentId } = await rpc('snapshot');
  const params = { steps: [click], expect: { documentId } };
  const done = { outcome: 'completed', completedSteps: 1, timing: { keyEvents: 0 } };
  tab.intercept = ({ do: what }) => {
    if (what !== 'batch') return { ok: {} };
    tab.doc = 'next';
    return { ok: done };
  };
  assert.equal((await rpc('input/batch', params)).outcome, 'completed');
  assert.equal(commands.filter((c) => c.do === 'batch').length, 1);
  // The next one names the document that has gone, and does nothing.
  await rpc('input/batch', params, -32010);
  assert.equal(commands.filter((c) => c.do === 'batch').length, 1);
});

test('a click whose answer is lost with the page is neither done nor undone', async (t) => {
  const { tab, rpc, share, host } = setup(t);
  await share();
  const { documentId } = await rpc('snapshot');
  tab.intercept = ({ do: what }) => {
    if (what === 'batch') throw new Error('Frame with ID 0 was removed.');
    return { ok: {} };
  };
  await rpc('input/batch', { steps: [click], expect: { documentId } }, -32000);
  assert.match(host.sent.at(-1).error?.message ?? host.sent.find((m) => m.error)?.error.message, /Look at it before/);
});

for (const url of [
  'https://site.test/home',
  'http://site.test:8443/',
  'https://site.test.attacker.test:8443/',
  'blob:https://site.test:8443/test',
  undefined,
])
  test(`drop an answer when tab access changes to ${url}`, async (t) => {
    const { share, rpc, tab, host, notices } = setup(t);
    await share();
    tab.intercept = () => {
      tab.url = url;
      return { ok: { text: 'must not escape' } };
    };
    await rpc('page/read', { kind: 'text' }, -32011);
    assert.equal(notices('page/shareEnded')[0].reason, 'left');
    assert.ok(!JSON.stringify(host.sent).includes('must not escape'));
  });

test('a new document at the same address loses the old reply and all old refs', async (t) => {
  const { share, rpc, tab, tabs, host, notices } = setup(t);
  const { documentId, loadId } = await share();
  await rpc('snapshot');
  tab.intercept = () => {
    tab.doc = 'new';
    delete tab.intercept;
    return { ok: { text: 'must not escape' } };
  };
  await rpc('page/read', { expect: { documentId } }, -32010);
  tabs.onUpdated.fire(tab.id, { status: 'complete' }, tab);
  await sleep(20);
  const { facts } = await rpc('page/sync');
  assert.notEqual(facts.documentId, documentId);
  assert.notEqual(facts.loadId, loadId);
  assert.ok(!JSON.stringify(host.sent).includes('must not escape'));
  await rpc('ref/call', { ...click.hitGuard, asset: 'connected' }, -32013);
  tab.url += '#part';
  tabs.onUpdated.fire(tab.id, { url: tab.url }, tab);
  await sleep(10);
  assert.equal(notices('page/facts').at(-1).facts.loadId, facts.loadId);
  tabs.onRemoved.fire(tab.id);
  assert.equal(notices('page/shareEnded')[0].reason, 'closed');
});

test('what only looks waits for the document that a click has led to, and a script with an old one does not', async (t) => {
  const { share, rpc, tab } = setup(t);
  await share();
  let asked = 0;
  tab.intercept = () => {
    asked++;
    tab.doc = `next ${asked}`;
    if (asked === 2) delete tab.intercept;
    return { ok: { text: 'of the old document' } };
  };
  assert.equal((await rpc('page/read')).payload.text, 'text');
  assert.equal(asked, 2);
  tab.intercept = () => {
    tab.doc = 'last';
    delete tab.intercept;
    return { ok: {} };
  };
  await rpc('page/eval', { asset: 'scroll-page', assetArgs: [0, 10] }, -32010);
});

test('unshare wins over a late reply, even before the next share of this tab', async (t) => {
  const { share, rpc, tab, host } = setup(t);
  await share();
  const wait = Promise.withResolvers();
  tab.intercept = () => wait.promise;
  const pending = rpc('page/read', {}, -32011);
  await sleep(10);
  await rpc('page/unshare');
  delete tab.intercept;
  await share();
  wait.resolve({ ok: { text: 'must not escape' } });
  await pending;
  assert.ok(!JSON.stringify(host.sent).includes('must not escape'));
});

test('loss of the native port or the ready state retires offers and shares, never reconnects them', async (t) => {
  const { share, offer, host, docs, state, ui, rpc, hosts } = setup(t);
  await share();
  state('absent');
  assert.ok(docs.get(7).closed);
  state('ready');
  await rpc('snapshot', {}, -32011);
  await offer();
  state('off');
  assert.equal((await ui('state')).offer, 'none');
  state('ready');
  await share();
  host.onDisconnect.fire();
  assert.ok(docs.get(7).closed);
  assert.equal((await ui('state')).offer, 'none');
  assert.equal(hosts.length, 2);
  state('ready');
  // The old connection says nothing about the new one.
  assert.equal((await ui('state')).coy, 'joins');
});

test('the popup hears that Coy is being asked, that it runs nowhere, and that this browser is not switched on', async (t) => {
  for (const [said, coy] of [
    ['Specified native messaging host not found.', 'off'],
    ['No such native application dev.dkk115.coy', 'off'],
    ['Native host has exited.', 'absent'],
    [undefined, 'absent'],
  ]) {
    const { host, popup, runtime, ui } = setup(t);
    assert.equal(popup.sent.at(-1)?.coy ?? 'joins', 'joins');
    runtime.lastError = said && { message: said };
    host.onDisconnect.fire(host);
    await sleep(1);
    assert.equal(popup.sent.at(-1).coy, coy, said);
    // Asking again begins anew.
    assert.equal((await ui('state')).coy, 'joins');
  }
});

test('the button has a dot while its tab is shared, in a new document too', async (t) => {
  const { share, badges, tab, tabs, rpc } = setup(t);
  await share();
  assert.deepEqual(badges, [[7, ' ']]);
  tab.doc = 'next';
  tabs.onUpdated.fire(7, { status: 'complete' }, tab);
  await sleep(40);
  assert.deepEqual(badges, [
    [7, ' '],
    [7, ' '],
  ]);
  await rpc('page/unshare');
  assert.deepEqual(badges.at(-1), [7, '']);
});

test('a page that would take the text of a person along says so in the words of the engines', async (t) => {
  const { share, tab, rpc } = setup(t);
  const { documentId } = await share();
  await rpc('snapshot');
  tab.intercept = async (command) => (command.do === 'batch' ? { no: 'typed' } : { ok: {} });
  const params = { steps: [click], expect: { documentId } };
  await rpc('input/batch', params, -32000);
});

test('Firefox keeps site access after a popup share but honours revocation', async (t) => {
  const { share, offer, rpc, removed, grants, permissions, notices } = setup(t, 'firefox');
  await share();
  await rpc('page/unshare');
  assert.deepEqual(removed, []);
  await offer();
  grants.clear();
  permissions.onRemoved.fire();
  await rpc('link/current', {}, -32011);
  assert.equal(notices('link/withdraw').length, 1);
});

test('Firefox keeps the host while Coy is away and rejoins a lost host only on activity', async (t) => {
  const { host, hosts, state, tabs, windows, popup, advance, rpc } = setup(t, 'firefox');
  assert.equal(host.sent[0].params.protocol, 1);
  assert.deepEqual(await rpc('link/sites', { origins: [] }), {});
  popup.onDisconnect.fire();
  state('absent');
  tabs.onActivated.fire({ tabId: 7, windowId: 1 });
  assert.equal(hosts.length, 1);
  assert.ok(!host.closed);
  host.error = { message: 'No such native application' };
  host.onDisconnect.fire();
  advance(60000);
  assert.equal(hosts.length, 1);
  windows.onFocusChanged.fire(1);
  assert.equal(hosts[1].sent[0].method, 'link/hello');
  hosts[1].onDisconnect.fire();
  tabs.onActivated.fire({ tabId: 7, windowId: 1 });
  assert.equal(hosts[2].sent[0].method, 'link/hello');
});

test('Firefox replaces an outdated host once without waiting for the person', async (t) => {
  const { host, hosts, popup, state, windows } = setup(t, 'firefox');
  state('outdated');
  host.onDisconnect.fire();
  assert.equal(hosts.length, 2);
  assert.equal(hosts[1].sent[0].method, 'link/hello');
  hosts[1].onMessage.fire({ method: 'link/state', params: { coy: 'outdated' } });
  hosts[1].onDisconnect.fire();
  await new Promise(setImmediate);
  assert.equal(hosts.length, 2);
  assert.equal(popup.sent.at(-1).coy, 'outdated');
  windows.onFocusChanged.fire(1);
  assert.equal(hosts.length, 3);
  hosts[2].onMessage.fire({ method: 'link/state', params: { coy: 'ready' } });
  await new Promise(setImmediate);
  assert.equal(popup.sent.at(-1).coy, 'ready');
});

test('only Firefox accepts requests for a new or current tab', async (t) => {
  for (const browser of ['chrome', 'edge']) {
    const { rpc } = setup(t, browser);
    await rpc('link/current', {}, -32601);
    await rpc('link/open', { url: origin, timeoutMs: 5000 }, -32601);
  }
});

test('Firefox holds the current tab silently and only for the last request and its exact origin', async (t) => {
  const { rpc, grants, badges, ui, notices, tab, tabs } = setup(t, 'firefox');
  grants.add(match);
  const first = await rpc('link/current');
  assert.deepEqual(first, { origin, title: 'safe title', pageId: first.pageId });
  const { pageId } = await rpc('link/current');
  assert.notEqual(first.pageId, pageId);
  assert.equal((await ui('state')).offer, 'none');
  assert.deepEqual(badges, []);
  assert.deepEqual(notices('link/withdraw'), [{ pageId: first.pageId }]);
  await rpc('page/share', first, -32011);
  await rpc('snapshot', { pageId }, -32011);
  await rpc('page/share', { pageId, origin: 'https://site.test' }, -32011);
  await rpc('page/share', { pageId, origin });
  await rpc('link/current', {}, -32000);
  await rpc('link/close', { pageId }, -32011);
  await rpc('page/unshare', { pageId });
  const held = await rpc('link/current');
  tab.url = 'https://site.test/';
  tabs.onUpdated.fire(tab.id, { url: tab.url }, tab);
  assert.deepEqual(notices('link/withdraw').at(-1), { pageId: held.pageId });
});

for (const how of ['open', 'current', 'timeout'])
  test(`Firefox drops a pending ${how} even during injection`, async (t) => {
    const { host, grants, scripting, closed, notices, tabs, tab, advance } = setup(t, 'firefox');
    grants.add(match);
    const started = Promise.withResolvers();
    const held = Promise.withResolvers();
    const execute = scripting.executeScript;
    scripting.executeScript = async (options) => {
      const frame = await execute(options);
      if (!options.files) {
        started.resolve();
        await held.promise;
      }
      return frame;
    };
    const id = 'waiting';
    const method = prefix + (how === 'open' ? 'link/open' : 'link/current');
    const params = how === 'open' ? { url: origin, timeoutMs: 20000 } : { timeoutMs: 20000 };
    host.onMessage.fire({ id, method, params });
    await started.promise;
    if (how === 'timeout') advance(20000);
    else host.onMessage.fire({ method: 'serverRequest/resolved', params: { requestId: id } });
    await new Promise(setImmediate);
    assert.deepEqual(closed, how === 'open' ? [8] : []);
    if (how === 'timeout') assert.equal(host.sent.find((m) => m.id === id)?.error?.code, -32000);
    held.resolve();
    await new Promise(setImmediate);
    tabs.onRemoved.fire(tab.id);
    assert.deepEqual(notices('link/withdraw'), []);
    assert.equal(host.sent.filter((m) => m.id === id).length, how === 'timeout' ? 1 : 0);
  });

for (const how of ['open', 'current'])
  test(`Firefox lets go of a ${how} page whose request ended while the answer was on its way`, async (t) => {
    const { host, rpc, grants, closed } = setup(t, 'firefox');
    grants.add(match);
    const id = 'crossing';
    const params = { timeoutMs: 20000, ...(how === 'open' && { url: origin }) };
    host.onMessage.fire({ id, method: `${prefix}link/${how}`, params });
    const sent = () => host.sent.find((m) => m.id === id);
    while (!sent()) await new Promise(setImmediate);
    host.onMessage.fire({ method: 'serverRequest/resolved', params: { requestId: id } });
    await new Promise(setImmediate);
    assert.deepEqual(closed, how === 'open' ? [8] : []);
    await rpc('page/share', { pageId: sent().result.pageId, origin }, -32011);
  });

test('Firefox refuses private and restricted tabs and will not open without access', async (t) => {
  const { rpc, tab, grants, active } = setup(t, 'firefox');
  await rpc('link/open', { url: origin, timeoutMs: 5000 }, -32011);
  grants.add(match);
  tab.incognito = true;
  await rpc('link/current', {}, -32011);
  tab.incognito = false;
  for (const url of ['about:config', 'https://addons.mozilla.org/', 'https://name@site.test/']) {
    tab.url = url;
    grants.add(`https://${new URL(url).hostname}/*`);
    await rpc('link/current', {}, -32011);
    await rpc('link/open', { url, timeoutMs: 5000 }, -32000);
  }
  assert.equal(active.size, 1);
});

test('Firefox waits through sign-in and closes a failed opening without sharing the other site', async (t) => {
  const { rpc, grants, active, tabs, advance, closed } = setup(t, 'firefox');
  grants.add(match);
  const create = tabs.create;
  const other = 'https://site.test';
  tabs.create = (opts) => create({ ...opts, url: `${other}/login` });
  const open = () => rpc('link/open', { url: origin, timeoutMs: 5000 });
  const away = open();
  await new Promise(setImmediate);
  advance(5000);
  assert.deepEqual(await away, { origin: other });
  assert.deepEqual(closed, [8]);
  const back = open();
  await new Promise(setImmediate);
  const tab = active.get(8);
  tab.url = `${origin}/back`;
  tabs.onUpdated.fire(tab.id, { status: 'complete' }, tab);
  const { pageId } = await back;
  assert.equal(tab.active, false);
  await rpc('page/share', { origin, pageId });
  advance(10000);
  tabs.update = async (_, { url }) => Object.assign(tab, { url, doc: 'next' });
  await rpc('page/navigate', { pageId, url: other }, -32601);
  const url = `${origin}/next`;
  assert.equal((await rpc('page/navigate', { pageId, url })).facts.url, url);
  await rpc('link/close', { pageId });
  assert.deepEqual(closed, [8, 8]);
  assert.ok(active.has(7));
});

test('Firefox navigation survives a complete tab with no address between documents', async (t) => {
  const { rpc, grants, active, tabs, docs } = setup(t, 'firefox');
  grants.add(match);
  const { pageId } = await rpc('link/open', { url: origin, timeoutMs: 20000 });
  await rpc('page/share', { pageId, origin });
  tabs.update = async (id, { url }) => {
    const tab = active.get(id);
    tab.url = undefined;
    tabs.onUpdated.fire(id, { isArticle: false }, tab);
    docs.get(id).onDisconnect.fire();
    setImmediate(() => {
      Object.assign(tab, { url, doc: 'next' });
      tabs.onUpdated.fire(id, { url }, tab);
    });
  };
  const url = `${origin}/next`;
  assert.equal((await rpc('page/navigate', { pageId, url })).facts.url, url);
  assert.equal((await rpc('snapshot', { pageId })).facts.url, url);
});

test('Firefox waits for the address before sharing or reading a tab the person navigates', async (t) => {
  const { grants, host, tabs, tab, rpc, docs, commands, advance } = setup(t, 'firefox');
  grants.add(match);
  const { pageId } = await rpc('link/current');
  for (const method of ['page/share', 'page/read']) {
    tab.url = undefined;
    docs.get(tab.id)?.onDisconnect.fire();
    tabs.onUpdated.fire(tab.id, { isArticle: false }, tab);
    const response = rpc(method, { pageId, origin, kind: 'text' });
    await new Promise(setImmediate);
    assert.equal(host.sent.filter((m) => m.id).length, method === 'page/share' ? 1 : 2);
    assert.deepEqual(commands, []);
    advance(1500);
    tab.doc = method;
    tab.url = `${origin}/${method}`;
    tabs.onUpdated.fire(tab.id, { url: tab.url }, tab);
    assert.equal((await response).facts.url, tab.url);
  }
});

test('Firefox ends shared and waiting pages when the address stays hidden', async (t) => {
  const { rpc, grants, tabs, tab, active, advance, notices, share } = setup(t, 'firefox');
  grants.add(match);
  const shared = await share();
  const waiting = await rpc('link/open', { url: origin, timeoutMs: 20000 });
  for (const page of [tab, active.get(8)]) {
    page.url = undefined;
    tabs.onUpdated.fire(page.id, { isArticle: false }, page);
  }
  advance(1500);
  assert.deepEqual(notices('page/shareEnded'), []);
  assert.deepEqual(notices('link/withdraw'), []);
  tabs.onUpdated.fire(tab.id, { status: 'loading' }, tab);
  advance(500);
  await new Promise(setImmediate);
  assert.deepEqual(notices('page/shareEnded'), [{ pageId: shared.pageId, reason: 'left' }]);
  assert.deepEqual(notices('link/withdraw'), [{ pageId: waiting.pageId }]);
});

test('Firefox shares a parsed page with an unfinished image before the opening times out', async (t) => {
  const { rpc, grants, tabs, advance } = setup(t, 'firefox');
  grants.add(match);
  const create = tabs.create;
  tabs.create = async (options) => Object.assign(await create(options), { status: 'loading' });
  const opening = rpc('link/open', { url: `${origin}/slow`, timeoutMs: 20000 });
  await new Promise(setImmediate);
  advance(19999);
  const { pageId } = await opening;
  const { facts } = await rpc('page/share', { pageId, origin });
  assert.equal(facts.loading, true);
  assert.equal((await rpc('snapshot', { pageId })).facts.url, `${origin}/slow`);
});

test('Firefox gives up its last tab instead of closing the window', async (t) => {
  const { grants, rpc, tabs, active, advance, docs } = setup(t, 'firefox');
  grants.add(match);
  const { pageId } = await rpc('link/open', { url: origin, timeoutMs: 20000 });
  await rpc('page/share', { pageId, origin });
  await tabs.remove(7);
  active.get(8).active = true;
  tabs.onActivated.fire({ tabId: 8, windowId: 1 });
  advance(60001);
  await rpc('link/close', { pageId });
  assert.ok(active.has(8));
  assert.ok(docs.get(8).closed);
  await rpc('link/close', { pageId }, -32011);
});

test('Firefox counts reading until the window loses focus', async (t) => {
  for (const age of [59999, 60001]) {
    const { rpc, grants, active, advance, closed, person, windows, tabs } = setup(t, 'firefox');
    grants.add(match);
    person.at = 1;
    const { pageId } = await rpc('link/open', { url: origin, timeoutMs: 5000 });
    await rpc('page/share', { pageId, origin });
    active.get(7).active = false;
    active.get(8).active = true;
    tabs.onActivated.fire({ tabId: 8, windowId: 1 });
    advance(90000);
    person.at = 2;
    windows.onFocusChanged.fire(2);
    advance(age);
    windows.onFocusChanged.fire(3);
    await rpc('link/close', { pageId });
    assert.deepEqual(closed, age < 60000 ? [] : [8]);
  }
});

test('Firefox closes abandoned openings but leaves a tab in use alone', async (t) => {
  for (const how of ['expiry', 'redirect', 'absent', 'front', 'recent', 'away']) {
    const { rpc, grants, active, docs, advance, closed, person, state, tabs } = setup(t, 'firefox');
    grants.add(match);
    const { pageId } = await rpc('link/open', { url: origin, timeoutMs: 5000 });
    if (how === 'expiry' || how === 'redirect') {
      if (how === 'redirect') {
        const tab = active.get(8);
        tab.url = 'https://site.test/';
        tabs.onUpdated.fire(8, { url: tab.url }, tab);
      }
      advance(9999);
      assert.ok(active.has(8));
      advance(1);
    } else {
      await rpc('page/share', { pageId, origin });
      if (how === 'absent') state('absent');
      else {
        if (how === 'front') {
          active.get(8).active = true;
          person.at = 1;
        } else {
          docs.get(8).onMessage.fire({ reason: 'key' });
          advance(how === 'recent' ? 59999 : 60001);
        }
        await rpc('link/close', { pageId });
      }
    }
    await new Promise(setImmediate);
    assert.deepEqual(closed, how === 'front' || how === 'recent' ? [] : [8], how);
  }
});

test('an offer is bound to the popup tab, and access lost at injection ends a share', async (t) => {
  const { ui, share, tab, rpc, notices, commands } = setup(t);
  assert.equal((await ui('offer', { tabId: 8, origin })).offer, 'none');
  const { documentId } = await share();
  await rpc('snapshot');
  const cancelled = await rpc('input/batch', { steps: [click], expect: { documentId }, timeoutMs: 0 });
  assert.equal(cancelled.outcome, 'cancelled');
  assert.ok(!commands.some((c) => c.do === 'batch'));
  tab.blocked = true;
  await rpc('page/read', { kind: 'text' }, -32011);
  assert.equal(notices('page/shareEnded').at(-1).reason, 'left');
});

test('a disconnected native host cannot send an in-flight result to its successor', async (t) => {
  const { share, host, hosts, tab, ui } = setup(t);
  const { pageId } = await share();
  const pending = Promise.withResolvers();
  tab.intercept = () => pending.promise;
  host.onMessage.fire({ id: 'old', method: `${prefix}page/read`, params: { pageId, kind: 'text' } });
  await sleep(10);
  host.onDisconnect.fire();
  await ui('state');
  hosts[1].onMessage.fire({ jsonrpc: '2.0', method: 'link/state', params: { coy: 'ready' } });
  pending.resolve({ ok: { text: 'old reply' } });
  await sleep(10);
  assert.ok(!hosts.some((port) => port.sent.some((m) => m.id === 'old')));
});

for (const first of ['popup', 'onAdded', 'popup closed'])
  test(`only one always offer when ${first} comes first`, async (t) => {
    const { ui, popup, host, notices, grants, permissions, rpc, removed } = setup(t, 'edge');
    await rpc('link/sites', { origins: [] });
    const ask = ui('always', { origin, question: 'one' });
    if (first === 'popup closed') popup.onDisconnect.fire();
    await ask;
    assert.ok(!host.closed);
    grants.add(match);
    await rpc('link/sites', { origins: [] });
    assert.deepEqual(removed, []);
    const reply = () => ui('offer', { origin, always: true, question: 'one' });
    if (first === 'popup') await reply();
    permissions.onAdded.fire({ origins: [match] });
    if (first === 'onAdded') await reply();
    await sleep(5);
    const offers = notices('link/offer');
    assert.equal(offers.length, 1);
    assert.equal(offers[0].always, true);
    await rpc('page/share', { origin });
    await rpc('link/sites', { origins: [origin] });
    await rpc('page/unshare');
    assert.ok(grants.has(match));
  });

test('denied, expired, superseded and wrong-tab questions cannot turn a grant into an offer', async (t) => {
  const { ui, tab, notices, grants, permissions, advance } = setup(t);
  for (const reason of ['denied', 'expired', 'replaced', 'wrong tab', 'left']) {
    tab.url = `${origin}/home`;
    await ui('always', { origin, question: reason, tabId: reason === 'wrong tab' ? 8 : tab.id });
    if (reason === 'denied') await ui('always', { origin, question: reason, granted: false });
    if (reason === 'expired') advance(60000);
    if (reason === 'replaced' || reason === 'left') tab.url = 'https://other.test/';
    if (reason === 'replaced') {
      await ui('always', { origin: 'https://other.test', question: 'new' });
      tab.url = `${origin}/home`;
    }
    grants.add(match);
    permissions.onAdded.fire({ origins: [match] });
    await ui('offer', { origin, question: reason, always: true });
    await sleep(5);
    assert.deepEqual(notices('link/offer'), [], reason);
    grants.clear();
  }
});

test('one grant covers both ports, but only an exact origin hides the checkbox', async (t) => {
  const { ui, rpc, grants, removed, share } = setup(t);
  const sibling = 'https://site.test';
  const list = (...origins) => rpc('link/sites', { origins });
  await list(origin);
  assert.equal((await ui('state')).tab.always, false);
  grants.add(match);
  grants.add('https://unused.test/*');
  await list(sibling, origin);
  assert.equal((await ui('state')).tab.always, true);
  await list(sibling);
  assert.equal((await ui('state')).tab.always, false);
  await share();
  await list();
  assert.deepEqual(removed, ['https://unused.test/*']);
  await rpc('page/unshare');
  assert.deepEqual(removed, ['https://unused.test/*', match]);
});

test('a personal share never allows navigation or close, even on a listed site', async (t) => {
  const { rpc, share, grants, closed } = setup(t);
  grants.add(match);
  await rpc('link/sites', { origins: [origin] });
  await share();
  await rpc('page/navigate', { url: `${origin}/next` }, -32601);
  await rpc('link/close', {}, -32011);
  await rpc('snapshot');
  assert.deepEqual(closed, []);
});

async function opening(t) {
  const b = setup(t);
  b.grants.add(match);
  b.apps.add(b.tab.windowId);
  await b.rpc('link/sites', { origins: [origin] });
  const update = (tab = b.tab) => b.tabs.onUpdated.fire(tab.id, { status: tab.status }, tab);
  update();
  await sleep(5);
  const [opened] = b.notices('link/opened');
  assert.equal(opened.url, b.tab.url);
  assert.equal(opened.title, 'safe title');
  const take = (pageId = opened.pageId) => b.rpc('page/share', { pageId, origin });
  return { ...b, pageId: opened.pageId, take, update };
}

for (const trigger of ['onStartup', 'onInstalled'])
  test(`${trigger} discovers an existing app and waits for the exact list before announcing it`, async (t) => {
    const { popup, hosts, apps, tab, runtime, grants, active, closed } = setup(t);
    popup.onDisconnect.fire();
    grants.add(match);
    apps.add(1);
    apps.add(2);
    apps.add(3);
    for (const [id, windowId] of [
      [8, 2],
      [9, 2],
      [10, 3],
    ])
      active.set(id, { ...tab, id, windowId, url: 'https://site.test/home' });
    runtime[trigger].fire();
    await sleep(5);
    assert.equal(hosts.length, 2);
    const host = hosts[1];
    host.onMessage.fire({ method: 'link/state', params: { coy: 'ready' } });
    await sleep(5);
    assert.equal(host.sent.length, 1);
    host.onMessage.fire({ id: 1, method: `${prefix}link/sites`, params: { origins: [origin] } });
    await sleep(5);
    const opened = host.sent.filter((m) => m.method === `${prefix}link/opened`);
    assert.equal(opened.length, 1);
    assert.equal(opened[0].params.url, tab.url);
    host.onDisconnect.fire();
    await sleep(5);
    assert.deepEqual(closed, []);
  });

test('one question per app window, not per origin, and an unanswered one stays personal', async (t) => {
  const { tab, apps, active, update, runtime, notices, rpc, pageId, advance, closed, docs } = await opening(t);
  const other = { ...tab, id: 8, windowId: 2 };
  active.set(8, other);
  apps.add(2);
  update(other);
  update(other);
  runtime.onStartup.fire();
  await sleep(5);
  const opened = notices('link/opened');
  assert.equal(opened.length, 2);
  assert.notEqual(pageId, opened[1].pageId);
  await rpc('page/share', { pageId: opened[1].pageId, origin });
  advance(5001);
  await rpc('page/share', { pageId, origin }, -32011);
  update();
  runtime.onInstalled.fire();
  await sleep(5);
  assert.equal(notices('link/opened').length, 2);
  assert.ok(!docs.has(tab.id));
  await rpc('link/close', { pageId: opened[1].pageId });
  assert.deepEqual(closed, [other.id]);
});

for (const shared of [false, true])
  test(`after a redirect from ${shared ? 'a share' : 'an opening'} the core and its end leave the app alone`, async (t) => {
    const { take, pageId, update, notices, tab, rpc, host, closed } = await opening(t);
    if (shared) await take();
    tab.url = 'https://site.test/elsewhere';
    update();
    assert.equal(notices(shared ? 'page/shareEnded' : 'link/withdraw')[0].pageId, pageId);
    if (!shared) await rpc('link/close', { pageId }, -32011);
    host.onDisconnect.fire();
    await sleep(5);
    assert.deepEqual(closed, shared ? [tab.id] : []);
  });

const away = { at: 9, idle: 'active' };
for (const [how, person, met, gone] of [
  ['nobody is there', {}, false, true],
  ['the person has never had it before them', away, false, true],
  ['the person has gone from it to look for a code', away, true, false],
  ['the person is at it', { at: 1, idle: 'active' }, false, false],
]) {
  const visit = async (b) => {
    if (met) b.windows.onFocusChanged.fire(b.tab.windowId);
    b.windows.onFocusChanged.fire(9);
    await sleep(5);
  };
  test(`a window that leads elsewhere is told without its address, and goes when ${how}: ${gone}`, async (t) => {
    const b = setup(t);
    Object.assign(b.person, person);
    b.grants.add(match);
    b.apps.add(b.tab.windowId);
    await b.rpc('link/sites', { origins: [origin] });
    const login = { ...b.tab, url: undefined, status: 'loading' };
    b.active.set(b.tab.id, login);
    const update = async () => {
      b.tabs.onUpdated.fire(login.id, { status: login.status }, login);
      await sleep(5);
    };
    b.windows.onCreated.fire(await b.windows.get(b.tab.windowId));
    await update();
    assert.deepEqual(b.notices('link/opened'), []);
    login.status = 'complete';
    await update();
    await update();
    await visit(b);
    const [told, ...more] = b.notices('link/opened');
    assert.deepEqual([told.url, told.title, more], ['', '', []]);
    await b.rpc('link/close', { pageId: told.pageId });
    assert.deepEqual(b.closed, gone ? [login.id] : []);
    await b.rpc('link/close', { pageId: told.pageId }, -32011);
  });
  test(`a shared app that has left its site goes after a while when ${how}: ${gone}`, async (t) => {
    const b = await opening(t);
    const { take, update, tab, advance, closed } = b;
    Object.assign(b.person, person);
    await take();
    tab.url = 'https://login.test/';
    update();
    await visit(b);
    advance(39000);
    await sleep(5);
    assert.deepEqual(closed, []);
    advance(1001);
    await sleep(5);
    assert.deepEqual(closed, gone ? [tab.id] : []);
  });
}

test('a web app of the person that was there before is not taken for what Coy has opened', async (t) => {
  const b = setup(t);
  b.grants.add(match);
  b.apps.add(b.tab.windowId);
  await b.rpc('link/sites', { origins: [origin] });
  const theirs = { ...b.tab, url: undefined };
  b.active.set(theirs.id, theirs);
  const load = async () => {
    b.tabs.onUpdated.fire(theirs.id, { status: 'complete' }, theirs);
    await sleep(5);
  };
  await load();
  b.active.set(8, { ...b.tab, id: 8, windowId: 2 });
  b.runtime.onInstalled.fire();
  await sleep(5);
  await load();
  b.windows.onCreated.fire(await b.windows.get(theirs.windowId));
  b.advance(30001);
  await load();
  assert.deepEqual(b.notices('link/opened'), []);
});

for (const trigger of ['onStartup', 'onInstalled'])
  test(`${trigger} knows the window that the browser has come up with, also where it may not look`, async (t) => {
    const b = setup(t);
    b.grants.add(match);
    b.apps.add(b.tab.windowId);
    await b.rpc('link/sites', { origins: [origin] });
    b.tab.url = undefined;
    b.runtime[trigger].fire();
    await sleep(5);
    assert.deepEqual(
      b.notices('link/opened').map((o) => o.url),
      ['']
    );
  });

for (const from of ['onCreated', 'onInstalled'])
  test(`${from}: a window that has loaded without a word from the browser is found all the same`, async (t) => {
    const b = setup(t);
    b.grants.add(match);
    b.apps.add(b.tab.windowId);
    await b.rpc('link/sites', { origins: [origin] });
    const { url } = b.tab;
    Object.assign(b.tab, { url: undefined, status: 'loading' });
    if (from === 'onCreated') b.windows.onCreated.fire(await b.windows.get(b.tab.windowId));
    else b.runtime.onInstalled.fire();
    await sleep(600);
    assert.deepEqual(b.notices('link/opened'), [], 'it still loads');
    b.tab.status = 'complete';
    await sleep(600);
    b.tab.url = url;
    b.tabs.onUpdated.fire(b.tab.id, {}, b.tab);
    await sleep(600);
    assert.deepEqual(
      b.notices('link/opened').map((o) => o.url),
      ['', url]
    );
  });

test('a window is told once, also when the browser speaks of it again after it was told', async (t) => {
  const b = setup(t);
  b.grants.add(match);
  b.apps.add(b.tab.windowId);
  await b.rpc('link/sites', { origins: [origin] });
  b.tab.url = undefined;
  for (const again of [false, true]) {
    if (again) b.runtime.onInstalled.fire();
    else b.windows.onCreated.fire(await b.windows.get(b.tab.windowId));
    b.tabs.onUpdated.fire(b.tab.id, { status: 'complete' }, b.tab);
    await sleep(600);
    assert.equal(b.notices('link/opened').length, 1);
  }
});

test('a sign-in that comes back is announced as the site, and its window stays', async (t) => {
  const b = setup(t);
  b.grants.add(match);
  b.apps.add(b.tab.windowId);
  await b.rpc('link/sites', { origins: [origin] });
  const { url } = b.tab;
  b.tab.url = undefined;
  b.windows.onCreated.fire(await b.windows.get(b.tab.windowId));
  const update = async () => {
    b.tabs.onUpdated.fire(b.tab.id, { status: b.tab.status }, b.tab);
    await sleep(5);
  };
  await update();
  b.tab.url = url;
  await update();
  assert.deepEqual(
    b.notices('link/opened').map((o) => o.url),
    ['', url]
  );
  b.advance(40001);
  await sleep(5);
  assert.deepEqual(b.closed, []);
});

test('removing a permission in settings ends the app share and restores the checkbox', async (t) => {
  const { take, pageId, ui, permissions, grants, notices, closed } = await opening(t);
  await take();
  grants.clear();
  permissions.onRemoved.fire({ origins: [match] });
  assert.equal((await ui('state')).tab.always, false);
  assert.deepEqual(notices('page/shareEnded'), [{ pageId, reason: 'left' }]);
  assert.deepEqual(closed, []);
});

for (const how of ['close', 'disconnect', 'absent'])
  test(`${how} closes only confirmed windows without recent input`, async (t) => {
    for (const age of [null, 59999, 60001]) {
      const { take, pageId, docs, closed, state, host, rpc, advance, tab } = await opening(t);
      await take();
      if (age != null) {
        docs.get(tab.id).onMessage.fire({ reason: how === 'close' ? 'key' : 'pointer' });
        advance(age);
      }
      if (how === 'close') {
        await rpc('link/close', { pageId });
        await rpc('snapshot', { pageId }, -32011);
      } else if (how === 'disconnect') host.onDisconnect.fire();
      else state('absent');
      await sleep(5);
      assert.deepEqual(closed, age === 59999 ? [] : [tab.id]);
    }
  });

test('navigation guards drafts, input, origin and generation and waits past the old complete document', async (t) => {
  const { take, pageId, tab, tabs, docs, advance, rpc } = await opening(t);
  const { facts } = await take();
  const { snapshotId } = await rpc('snapshot', { pageId });
  const expect = { documentId: facts.documentId, snapshotId };
  const url = `${origin}/next`;
  const go = (extra, code) => rpc('page/navigate', { pageId, url, expect, ...extra }, code);
  let moves = 0;
  tabs.update = async (id, to) => {
    moves++;
    assert.equal(id, tab.id);
    assert.equal(to.url, url);
    setTimeout(() => {
      tab.status = 'loading';
      tab.url = url;
      tab.doc = 'next';
      docs.get(id).onDisconnect.fire();
      setTimeout(() => {
        tab.status = 'complete';
      }, 30);
    }, 10);
  };
  await go({ kind: 'back' }, -32601);
  await go({ url: 'https://site.test/next' }, -32601);
  await go({ expect: { documentId: 'old' } }, -32010);
  await go({ timeoutMs: 0 }, -32000);
  tab.intercept = () => ({ no: 'typed' });
  await go({}, -32000);
  delete tab.intercept;
  docs.get(tab.id).onMessage.fire({ reason: 'key' });
  await go({}, -32012);
  advance(1100);
  assert.equal(moves, 0);
  const next = await go({ kind: 'url' });
  assert.equal(moves, 1);
  assert.equal(next.facts.url, url);
  assert.notEqual(next.facts.documentId, expect.documentId);
  assert.equal(docs.get(tab.id).sender.documentId, 'next');
  await rpc('ref/call', { pageId, ...click.hitGuard, asset: 'connected' }, -32013);
  await rpc('snapshot', { pageId });
});

test('a navigation blocked on a document cannot start after its deadline', async (t) => {
  const { take, pageId, tab, tabs, rpc, advance } = await opening(t);
  await take();
  const held = Promise.withResolvers();
  tab.intercept = () => held.promise;
  let moved = false;
  tabs.update = async () => {
    moved = true;
  };
  await rpc('page/navigate', { pageId, url: `${origin}/next`, timeoutMs: 25 }, -32000);
  advance(30);
  delete tab.intercept;
  held.resolve({ ok: {} });
  await rpc('snapshot', { pageId });
  assert.equal(moved, false);
});

test('a window with another tab cannot be closed by Coy', async (t) => {
  const { take, pageId, active, tab, closed, rpc } = await opening(t);
  await take();
  active.set(8, { ...tab, id: 8 });
  await rpc('link/close', { pageId });
  assert.deepEqual(closed, []);
});

test('refusing an always offer releases the new permission, Firefox never remembers it', async (t) => {
  for (const browser of ['chrome', 'firefox']) {
    const { ui, grants, rpc, removed, notices } = setup(t, browser);
    await rpc('link/sites', { origins: [] });
    await ui('always', { origin });
    grants.add(match);
    await ui('offer', { origin, always: true });
    if (browser === 'firefox') {
      assert.deepEqual(notices('link/offer'), []);
      await rpc('link/sites', { origins: [origin] });
      assert.equal((await ui('state')).tab.always, false);
    } else {
      assert.equal(notices('link/offer').length, 1);
      await rpc('page/unshare');
      assert.deepEqual(removed, [match]);
    }
  }
});

test('both archives are reproducible, identities match, only Firefox requests site access at install', (t) => {
  const dir = mkdtempSync(join(tmpdir(), 'coy-pack-'));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const ids = JSON.parse(
    readFileSync(
      new URL('../../native/core/crates/mixdog-app-protocol-host/src/v2/browser_link_ids.json', import.meta.url)
    )
  );
  pack(dir, { version: '0.21.0-rehearsal.241', zipped: true });
  for (const browser of ['chrome', 'firefox']) {
    const manifest = JSON.parse(readFileSync(join(dir, browser, 'manifest.json')));
    const base = ['activeTab', 'scripting', 'nativeMessaging'];
    assert.deepEqual(manifest.permissions, manifest.browser_specific_settings ? base : [...base, 'idle']);
    assert.ok(!manifest.externally_connectable && !manifest.content_scripts);
    assert.equal(manifest.manifest_version, 3);
    assert.equal(manifest.version, '0.21.0');
    for (const icon of Object.values(manifest.icons)) assert.ok(readFileSync(join(dir, browser, icon)).length);
    const words = (name) => JSON.parse(readFileSync(join(dir, browser, '_locales', name, 'messages.json')));
    const locales = readdirSync(join(dir, browser, '_locales'));
    assert.equal(locales.length, 12);
    for (const name of locales) assert.deepEqual(Object.keys(words(name)), Object.keys(words('en')), name);
    // Every word that the popup asks for is there.
    const popup = ['popup.js', 'background.js'].map((name) => readFileSync(join(dir, browser, name), 'utf8')).join();
    const { about, ...said } = words('en');
    assert.ok(about);
    for (const key of Object.keys(said)) assert.match(popup, new RegExp(`['.]?\\b${key}\\b`), key);
    if (browser === 'chrome') {
      assert.ok(!manifest.host_permissions);
      assert.deepEqual(manifest.optional_host_permissions, ['http://*/*', 'https://*/*']);
      const hash = createHash('sha256').update(Buffer.from(manifest.key, 'base64')).digest('hex').slice(0, 32);
      assert.equal(
        hash.replace(/./g, (c) => String.fromCharCode(97 + Number.parseInt(c, 16))),
        ids.chrome[0]
      );
    } else {
      assert.ok(!manifest.optional_host_permissions);
      assert.deepEqual(manifest.host_permissions, ['http://*/*', 'https://*/*']);
      assert.equal(manifest.browser_specific_settings.gecko.id, ids.firefox[0]);
    }
    const path = join(dir, `${browser}.zip`);
    const bytes = readFileSync(path);
    pack(dir, { version: '0.21.0-rehearsal.241', zipped: true });
    assert.deepEqual(readFileSync(path), bytes);
    assert.equal(bytes.readUInt32LE(bytes.length - 22), 0x06054b50);
  }
});
