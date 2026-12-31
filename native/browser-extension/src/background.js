const api = globalThis.browser ?? chrome;
const firefox = api.runtime.getURL('').startsWith('moz-extension:');
const browserName = firefox ? 'firefox' : /Edg\//.test(navigator.userAgent) ? 'edge' : 'chrome';
const tabs = new Map();
const pages = new Map();
const opened = new Map();
const pending = new Map();
const closing = { queue: Promise.resolve() };
const popups = new Set();
const grants = new Set();
const seen = new Set();
/** App windows that show what this add-on may not see, by page id, for as long as Coy may ask to close one that it has opened. */
const strays = new Map();
/** When an app window came up, by its id. One that was there before cannot be what Coy has just opened. */
const born = new Map();
/** App windows that are looked at again in a moment. */
const awaited = new Set();
let sites = null;
let question = null;

let native = null;
/** `joins` until coy has said how it stands. */
let coy = 'joins';
let connection = 0;
let replaced = false;
const random = () =>
  Array.from(crypto.getRandomValues(new Uint8Array(16)), (b) => b.toString(16).padStart(2, '0')).join('');
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const info = { do: 'info' };
const gone = { code: -32011, message: 'The tab is not shared' };
const unsupported = { code: -32601, message: "not in a tab of the person's own browser" };
const stale = { code: -32013, message: 'Take a new snapshot' };
const failed = { code: -32000, message: 'The page did not answer' };
const noAccess = { code: -32011, message: 'Allow Coy access to this site in Firefox (about:addons)' };
// The words that Coy's own engines have for it.
const typed = {
  code: -32000,
  message: 'The person has typed something on this page. Ask them before you leave it.',
};
const unsure = {
  code: -32000,
  message: 'The page changed during the click. Look at it before you click again.',
};
const userInput = { code: -32012, message: 'The person holds the page', data: { until: null } };
const changed = () => ({ code: -32010, message: 'The document changed' });
const prefix = 'host/browser/';
const methods = new Set([
  ...(firefox ? ['link/open', 'link/current'] : []),
  'link/sites',
  'link/close',
  'page/navigate',
  'page/share',
  'page/unshare',
  'page/read',
  'page/eval',
  'page/domQuiet',
  'page/renderCheckpoint',
  'page/sync',
  'page/stop',
  'snapshot',
  'revision',
  'ref/call',
  'ref/mint',
  'input/batch',
]);

function site(url) {
  try {
    const u = new URL(url);
    if (!['https:', 'http:'].includes(u.protocol) || u.username || u.password || u.hostname.includes('*')) return '';
    if (
      [
        'chromewebstore.google.com',
        'chrome.google.com',
        'microsoftedge.microsoft.com',
        'addons.mozilla.org',
        'addons-stage.allizom.org',
        'accounts.firefox.com',
        'support.mozilla.org',
        'discovery.addons.mozilla.org',
        'install.mozilla.org',
      ].includes(u.hostname)
    )
      return '';
    return u.origin;
  } catch {
    return '';
  }
}
function pattern(origin) {
  const url = new URL(origin);
  return `${url.protocol}//${url.hostname}/*`;
}
const granted = (match) => api.permissions.contains({ origins: [match] }).catch(() => false);
async function release(match) {
  if (!match || !grants.has(match) || question?.match === match) return;
  // Two origins can have different ports but share a single browser permission.
  if ([...tabs.values()].some((s) => pattern(s.origin) === match)) return;
  if (sites && [...sites].some((origin) => pattern(origin) === match)) return;
  grants.delete(match);
  await api.permissions.remove({ origins: [match] }).catch(() => {});
}
async function reconcile(origins, epoch) {
  if (firefox) return;
  if (!Array.isArray(origins) || origins.some((o) => !o || site(o) !== o))
    throw { code: -32602, message: 'Expected site origins' };
  sites = new Set(origins);
  const permissions = await api.permissions.getAll();
  if (epoch !== connection) return;
  for (const match of permissions.origins ?? []) grants.add(match);
  await Promise.all([...grants].map(release));
  if (epoch !== connection) return;
  for (const s of tabs.values()) if (s.windowId != null && !s.announced) announce(s);
  tell();
  push();
}
function send(message) {
  if (!native) return;
  try {
    native.postMessage({ jsonrpc: '2.0', ...message });
  } catch {
    lost(native);
  }
}
function notify(method, params) {
  send({ method: prefix + method, params });
}
function idle() {
  if (firefox || tabs.size || popups.size || strays.size || question || !native) return;
  const old = native;
  native = null;
  connection++;
  old.disconnect();
  sites = null;
  grants.clear();
  coy = 'joins';
}
function retire() {
  connection++;
  for (const request of pending.values()) request.abort();
  pending.clear();
  forget(question);
  for (const s of opened.values()) closeTab(s);
  for (const s of tabs.values()) {
    if (s.shared && s.windowId != null) closeApp(s);
    end(s);
  }
  for (const [pageId, w] of strays) drop(pageId, w.own);
  sites = null;
  grants.clear();
}
function lost(port, why = '') {
  if (native !== port) return;
  native = null;
  // Coy puts itself down for a browser only while that is switched on. Chrome: "Specified native messaging host not found." Firefox: "No such
  // native application".
  const outdated = firefox && coy === 'outdated';
  if (!outdated) coy = /not found|no such native/i.test(why) ? 'off' : 'absent';
  retire();
  if (outdated && !replaced) {
    replaced = true;
    connect();
  }
  push();
}
function connect() {
  if (native) return;
  coy = 'joins';
  try {
    const port = api.runtime.connectNative('dev.dkk115.coy');
    native = port;
    port.onDisconnect.addListener(() => {
      lost(port, api.runtime.lastError?.message ?? port.error?.message);
    });
    port.onMessage.addListener((message) => {
      // coy forwards the core's JsonRpcRequest verbatim. That type omits the constant jsonrpc field.
      if (
        native !== port ||
        typeof message?.method !== 'string' ||
        (Object.hasOwn(message, 'jsonrpc') && message.jsonrpc !== '2.0')
      )
        return;
      if (message.method === 'link/state' && !Object.hasOwn(message, 'id')) {
        const next = message.params?.coy;
        if (!['ready', 'off', 'absent', 'outdated'].includes(next)) return;
        coy = next;
        if (next === 'ready') replaced = false;
        else retire();
        push();
      } else if (message.method === 'serverRequest/resolved' && !Object.hasOwn(message, 'id')) {
        const id = message.params?.requestId;
        pending.get(id)?.abort();
        pending.delete(id);
        // The answer may have been on its way already. Nobody will share that page.
        for (const s of pages.values())
          if (s.request === id && !s.shared) opened.get(s.tabId) === s ? closeTab(s) : end(s);
      } else if (coy === 'ready' && (typeof message.id === 'string' || Number.isSafeInteger(message.id)))
        answer(message, connection);
    });
    send({
      method: 'link/hello',
      params: { protocol: 1, version: api.runtime.getManifest().version, browser: browserName },
    });
  } catch {
    coy = 'off';
  }
}
/** A dot on the button, for as long as the tab is shared. The browser takes it away with each new document. */
function mark(tabId, on) {
  const said = [api.action.setBadgeText({ tabId, text: on ? ' ' : '' })];
  if (on) said.push(api.action.setBadgeBackgroundColor({ tabId, color: '#1a7f37' }));
  Promise.all(said).catch(() => {});
}
function live(s) {
  if (!s || tabs.get(s.tabId) !== s || pages.get(s.pageId) !== s || !native || coy !== 'ready') throw gone;
}
function end(s, reason, replacing = false) {
  if (tabs.get(s.tabId) !== s) return;
  tabs.delete(s.tabId);
  pages.delete(s.pageId);
  releaseAddress(s);
  if (opened.get(s.tabId) === s && reason === 'left' && !replacing) {
    // An unanswered opening keeps its ten seconds. After a share, allow the same time as for an app window.
    if (s.shared) s.expiry = setTimeout(() => closeTab(s), 40000);
  } else {
    clearTimeout(s.expiry);
    if (opened.get(s.tabId) === s) opened.delete(s.tabId);
  }
  clearTimeout(s.timer);
  s.port?.disconnect();
  if (s.shared) mark(s.tabId, false);
  if (s.token) run(s, { do: 'end' }, s.token).catch(() => {});
  if (reason) {
    if (s.shared && s.windowId != null && reason === 'left') hold(s.pageId, { ...s, own: true, told: true });
    if (s.shared) notify('page/shareEnded', { pageId: s.pageId, reason });
    else if (s.windowId == null || s.announced) notify('link/withdraw', { pageId: s.pageId });
  }
  if (!replacing) release(pattern(s.origin));
  push();
  // A reply to unshare or a last notification must get onto the wire before disconnect.
  if (!firefox) setTimeout(idle, 100);
}
function page(tab, origin, match) {
  const pageId = random();
  return {
    tabId: tab.id,
    pageId,
    origin,
    match,
    queue: Promise.resolve(),
    pending: 0,
    input: 0,
    generation: 0,
    facts: {
      pageId,
      seq: 0,
      alive: true,
      crashed: false,
      zoom: 1,
      actor: 'person',
      childSessions: [],
      openedPopups: [],
    },
  };
}
function remember(s) {
  tabs.set(s.tabId, s);
  pages.set(s.pageId, s);
}
async function appTab(windowId) {
  const w = await api.windows.get(windowId, { populate: true }).catch(() => null);
  return w?.type === 'app' && w.tabs?.length === 1 ? w.tabs[0] : null;
}
async function closeApp(s) {
  const tab = await appTab(s.windowId);
  if (tab?.id !== s.tabId || site(tab.url) !== s.origin || tab.discarded || tab.pendingUrl) return;
  if (tabs.has(s.tabId) && tabs.get(s.tabId) !== s) return;
  if (Date.now() - s.facts.userInputAt < 60000) return;
  // Retire before onRemoved so the core doesn't hear that the person closed it.
  end(s);
  // Even if another tab joins the window now, only this one can go.
  await api.tabs.remove(s.tabId).catch(() => {});
}
async function closeTab(s) {
  if (opened.get(s.tabId) !== s) return;
  opened.delete(s.tabId);
  clearTimeout(s.expiry);
  s.wake?.();
  end(s);
  // Two simultaneous closes must not each count the other tab as the one that stays.
  await enqueue(closing, async () => {
    const tab = await api.tabs.get(s.tabId).catch(() => null);
    if (!tab || tab.incognito) return;
    const window = await api.windows.get(tab.windowId, { populate: true }).catch(() => null);
    if (!window?.tabs || window.incognito || window.tabs.length < 2 || tabs.has(s.tabId)) return;
    const here = window.tabs.find((t) => t.id === s.tabId);
    if (!here || (window.focused && here.active)) return;
    if (Date.now() - Math.max(s.used ?? 0, s.facts.userInputAt ?? 0) < 60000) return;
    await api.tabs.remove(s.tabId).catch(() => {});
  });
}
async function describe(s, opening) {
  if (!(await granted(s.match))) throw noAccess;
  const { title } = await install(s, null, opening);
  const tab = await api.tabs.get(s.tabId);
  if (tab.incognito || tab.discarded || site(tab.url) !== s.origin) throw gone;
  return { pageId: s.pageId, origin: s.origin, title };
}
async function front(signal, deadline) {
  const tab = await current({ windowType: 'normal' }).catch(() => null);
  if (signal.aborted || Date.now() >= deadline) throw failed;
  if (!tab || tab.incognito || tab.discarded) throw gone;
  if (!tab.url) throw noAccess;
  const origin = site(tab.url);
  if (!origin) throw gone;
  const previous = tabs.get(tab.id);
  if (previous?.shared) throw { code: -32000, message: 'This tab is already shared with Coy' };
  const s = page(tab, origin, pattern(origin));
  const result = await describe(s).catch((error) => {
    throw error === noAccess ? error : gone;
  });
  const now = await current({ windowType: 'normal' });
  if (signal.aborted || Date.now() >= deadline) throw failed;
  if (!inFront(now, s) || tabs.get(tab.id) !== previous) throw gone;
  if (previous) end(previous, 'left', true);
  s.silent = true;
  remember(s);
  return result;
}
async function openTab({ url, timeoutMs }, signal) {
  const origin = typeof url === 'string' && site(url);
  if (!origin || !Number.isFinite(timeoutMs) || timeoutMs <= 0) throw failed;
  const deadline = Date.now() + timeoutMs;
  // Leave time for both injections and the tab check even when a subresource never finishes.
  const probe = deadline - Math.min(500, timeoutMs / 2);
  const match = pattern(origin);
  if (!(await granted(match))) throw noAccess;
  const windows = await api.windows.getAll({ windowTypes: ['normal'] });
  const ordinary = windows.filter((w) => w.type === 'normal' && !w.incognito);
  if (signal.aborted) throw gone;
  const window = ordinary.find((w) => w.focused) ?? ordinary[0] ?? (await api.windows.create({ incognito: false }));
  if (window.incognito || window.type !== 'normal' || signal.aborted) throw failed;
  const tab = await api.tabs.create({ windowId: window.id, url, active: false });
  const s = page(tab, origin, match);
  s.window = tab.windowId;
  s.focused = window.focused;
  opened.set(tab.id, s);
  try {
    while (!signal.aborted) {
      const update = new Promise((resolve) => {
        s.wake = resolve;
      });
      const now = await api.tabs.get(tab.id);
      if (signal.aborted || !now || now.incognito || now.discarded || tabs.has(tab.id)) throw failed;
      const at = site(now.url);
      const last = Date.now() >= probe;
      if (at === origin && (now.status === 'complete' || last) && !now.pendingUrl) {
        try {
          const result = await within(describe(s, { last }), deadline, signal);
          if (signal.aborted || tabs.has(tab.id)) throw failed;
          s.silent = true;
          s.expiry = setTimeout(() => closeTab(s), 10000);
          remember(s);
          return result;
        } catch (error) {
          if (error !== gone && error.code !== -32010) throw error;
          s.document = null;
        }
      }
      if (Date.now() >= deadline) {
        if (at && at !== origin) return { origin: at };
        throw failed;
      }
      await within(update, at === origin && !last ? probe : deadline, signal).catch(() => {});
    }
    throw failed;
  } catch (error) {
    throw error === noAccess ? error : failed;
  } finally {
    s.wake = null;
    if (pages.get(s.pageId) !== s) await closeTab(s);
  }
}
const here = async () => (await api.idle.queryState(60)) === 'active';
/** Whether the person is at a window whose page cannot be asked. */
async function used(windowId) {
  const w = await api.windows.get(windowId).catch(() => null);
  return !!w?.focused && (await here());
}
function hold(pageId, { tabId, windowId, own = false, told = false }) {
  // Longer than Coy waits for an opening. A window of its own that has left its site goes then.
  const w = { tabId, windowId, own, told, timer: setTimeout(() => drop(pageId, own), 40000) };
  strays.set(pageId, w);
  // A window that the person has had before them once is theirs, also while they look for a code in another one.
  used(windowId).then((met) => {
    if (met) w.met = true;
  });
}
async function drop(pageId, close) {
  const w = strays.get(pageId);
  if (!w) return;
  strays.delete(pageId);
  clearTimeout(w.timer);
  if (close && (await appTab(w.windowId))?.id === w.tabId && !tabs.has(w.tabId) && !(await used(w.windowId)) && !w.met)
    await api.tabs.remove(w.tabId).catch(() => {});
  setTimeout(idle, 100);
}
/** A site that has signed the person out leads elsewhere. The core hears that there is such a window, never where it is. */
async function stray(tab) {
  const { windowId, id } = tab;
  // Of two windows the core would not know which one is the person's own.
  const told = () => [...strays.values()].some((w) => w.windowId === windowId);
  const recent = () => Date.now() - (born.get(windowId) ?? 0) < 30000 && !told();
  if (tab.incognito || seen.has(windowId) || !recent()) return;
  if (!(await api.permissions.getAll()).origins?.length) return;
  if (tab.status !== 'complete') return again(windowId);
  if ((await appTab(windowId))?.id !== id || seen.has(windowId) || tabs.has(id) || !recent()) return;
  born.delete(windowId);
  hold(random(), { tabId: id, windowId });
  connect();
  tell();
}
function tell() {
  if (!sites || coy !== 'ready') return;
  for (const [pageId, w] of strays) {
    if (w.told) continue;
    w.told = true;
    notify('link/opened', { pageId, url: '', title: '' });
  }
}
function releaseAddress(s) {
  if (!s.address) return;
  clearTimeout(s.address.timer);
  s.address.resolve();
  s.address = null;
}
// Firefox can hide the address between documents even while it reports the tab as complete.
function waitingForAddress(s, tab, url) {
  if (!firefox) return false;
  if (!tab || tab.discarded || tab.url || (url && site(url) !== s.origin)) {
    releaseAddress(s);
    return false;
  }
  if (!s.address) {
    const gap = Promise.withResolvers();
    s.address = gap;
    gap.timer = setTimeout(async () => {
      const now = await api.tabs.get(s.tabId).catch(() => null);
      if (s.address !== gap) return;
      if (site(now?.url) !== s.origin || now.discarded) return end(s, 'left');
      releaseAddress(s);
      refresh(s);
    }, 2000);
  }
  return true;
}
async function tabFor(s) {
  live(s);
  const tab = s.windowId != null ? await appTab(s.windowId) : await api.tabs.get(s.tabId).catch(() => null);
  live(s);
  if (waitingForAddress(s, tab)) {
    await s.address.promise;
    return tabFor(s);
  }
  if (tab?.id !== s.tabId || site(tab.url) !== s.origin || tab.discarded) {
    end(s, tab ? 'left' : 'closed');
    throw gone;
  }
  return tab;
}

// Only these packaged entry points run in the top frame. A token dies with the document, even on a reload of the same URL.
async function inject(s, script) {
  if (s.address) await tabFor(s);
  const [frame] = await api.scripting
    .executeScript({
      target: { tabId: s.tabId, frameIds: [0] },
      ...(opened.get(s.tabId) === s && { injectImmediately: true }),
      ...script,
    })
    .catch(async () => {
      // A document that goes takes the script with it, and nobody knows how far that had come. Whether the tab has left is what the tab says.
      await tabFor(s);
      throw Object.defineProperty(changed(), 'lost', { value: true });
    });
  if (frame?.frameId !== 0 || frame.error || (s.document && frame.documentId !== s.document)) throw changed();
  return frame;
}
async function install(s, token, opening) {
  const frame = await inject(s, { files: ['act.js'] });
  s.document = frame.documentId;
  if (token) live(s);
  const { result } = await inject(s, {
    func: async (origin, id, opening) => {
      if (opening && location.origin === origin) {
        if (document.readyState === 'loading')
          await new Promise((resolve) => document.addEventListener('DOMContentLoaded', resolve, { once: true }));
        if (!opening.last && document.querySelector('meta[http-equiv="refresh" i]')) return null;
      }
      return globalThis.coyInstall?.(origin, id);
    },
    args: [s.origin, token, opening ?? null],
  });
  if (!result || site(result.url) !== s.origin) throw gone;
  return result;
}
async function run(s, request, token = s.token) {
  const { result } = await inject(s, {
    func: (origin, id, command) => {
      const page = globalThis.coyPage;
      return location.origin === origin && page?.token === id ? page.run(command) : null;
    },
    args: [s.origin, token, request],
  });
  if (!result) throw changed();
  return result;
}
function publish(s, fields) {
  live(s);
  if (Object.keys(fields).every((k) => s.facts[k] === fields[k])) return;
  Object.assign(s.facts, fields);
  const seq = ++s.facts.seq;
  if (s.shared) notify('page/facts', { pageId: s.pageId, seq, facts: s.facts });
}
function update(s, data, load = false) {
  live(s);
  if (site(data.url) !== s.origin) {
    end(s, 'left');
    throw gone;
  }
  const { url, title, visible, loading } = data;
  const fields = { url, title, visible, background: !visible, loading, mainFrameLoading: loading };
  if (load || url !== s.facts.url) {
    s.snapshot = null;
    s.focus = null;
    fields.documentId = `${s.pageId}:${++s.generation}`;
    if (load) fields.loadId = fields.documentId;
  }
  publish(s, fields);
}
async function attach(s) {
  await tabFor(s);
  const old = s.port;
  s.port = null;
  s.document = null;
  s.token = random();
  old?.disconnect();
  const token = s.token;
  const data = await install(s, token);
  // The content port and executeScript arrive over different channels. Do not act without the input listener.
  for (let n = 0; !s.port && n < 50; n++) {
    live(s);
    await sleep(10);
  }
  await tabFor(s);
  if (!s.port || s.token !== token) throw changed();
  update(s, data, true);
  if (s.shared) mark(s.tabId, true);
}
async function verify(s, token) {
  await tabFor(s);
  if (!token || token !== s.token || !s.port) throw changed();
  const data = await run(s, info, token);
  const tab = await tabFor(s);
  if (!data.redacted && tab.url !== data.url) throw changed();
  if (token !== s.token) throw changed();
  update(s, data);
  return data;
}
function enqueue(s, work) {
  const operation = s.queue.then(work);
  s.queue = operation.catch(() => {});
  return operation;
}
function refresh(s) {
  if (s.refreshing) return;
  s.refreshing = true;
  enqueue(s, async () => {
    s.refreshing = false;
    const tab = await tabFor(s);
    if (!s.shared) return;
    try {
      await verify(s, s.token);
    } catch {
      live(s);
      if (tab.status === 'loading') return;
      try {
        await attach(s);
      } catch {
        end(s, 'left');
      }
    }
  });
}
// A person's installed web app can look exactly like an opening. Only page/share makes it Coy's.
async function announce(s) {
  if (s.announcing || s.announced || !sites || coy !== 'ready') return;
  s.announcing = true;
  try {
    if (!sites.has(s.origin) || !(await granted(s.match))) return end(s);
    await tabFor(s);
    const data = await install(s, null);
    await tabFor(s);
    if (!sites.has(s.origin)) return end(s);
    s.announced = true;
    clearTimeout(s.expiry);
    s.expiry = setTimeout(() => end(s, 'closed'), 5000);
    notify('link/opened', { pageId: s.pageId, url: data.url, title: data.title });
  } catch {
    end(s, 'left');
  }
}
/** A Chromium that is just coming up does not always tell that a page has loaded, and then nothing else would lead here. */
async function again(windowId) {
  if (awaited.has(windowId)) return;
  awaited.add(windowId);
  await sleep(500);
  awaited.delete(windowId);
  const tab = await appTab(windowId);
  if (tab) consider(tab);
}
async function consider(tab) {
  const { windowId, id } = tab;
  const origin = site(tab.url);
  if (tab.discarded || tab.incognito || seen.has(windowId) || tabs.has(id)) return;
  const match = origin && pattern(origin);
  if (!match || !(await granted(match))) return stray(tab);
  const now = await appTab(windowId);
  if (now?.id !== id || site(now.url) !== origin || seen.has(windowId) || tabs.has(id)) return;
  seen.add(windowId);
  const s = page(tab, origin, match);
  s.windowId = windowId;
  remember(s);
  // Bound the wait for hello and the exact origins as well as the wait for a share.
  s.expiry = setTimeout(() => end(s), 10000);
  connect();
  if (!native || !['joins', 'ready'].includes(coy)) return end(s);
  announce(s);
}
if (firefox) {
  api.windows.onFocusChanged.addListener((id) => {
    connect();
    for (const s of opened.values()) {
      // Reading can last longer than a minute without a key press.
      if (s.active && (s.focused || s.window === id)) s.used = Date.now();
      s.focused = s.window === id;
    }
  });
  api.windows.onCreated.addListener(connect);
} else {
  const app = { windowTypes: ['app'] };
  const scan = async (starts) => {
    const windows = await api.windows.getAll({ populate: true, windowTypes: ['app', 'normal', 'popup'] });
    for (const w of windows) {
      if (w.type !== 'app') continue;
      // A browser that shows this window alone has come up with it. Nobody installs an add-on from there.
      if (starts || windows.length === 1) born.set(w.id, Date.now());
      if (w.tabs?.length === 1) consider(w.tabs[0]);
      else again(w.id);
    }
  };
  // Coy may have started the browser. An add-on from a folder on the command line is installed anew each time, and hears of no start.
  api.runtime.onStartup.addListener(() => scan(true));
  api.runtime.onInstalled.addListener(() => scan(false));
  api.windows.onCreated.addListener((w) => {
    if (w.type !== 'app') return;
    born.set(w.id, Date.now());
    again(w.id);
  }, app);
  api.windows.onRemoved.addListener((id) => {
    seen.delete(id);
    born.delete(id);
  }, app);
  api.windows.onFocusChanged.addListener(async (id) => {
    const met = [...strays.values()].filter((w) => w.windowId === id);
    if (met.length && (await here())) for (const w of met) w.met = true;
  }, app);
}
api.tabs.onUpdated.addListener((id, change, tab) => {
  if (firefox) {
    if (change.status === 'complete') connect();
    opened.get(id)?.wake?.();
  }
  const s = tabs.get(id);
  if (s) {
    if (waitingForAddress(s, tab, change.url)) return;
    if (site(tab.url) !== s.origin || (change.url && site(change.url) !== s.origin) || tab.discarded) end(s, 'left');
    else if (s.shared || s.windowId == null) refresh(s);
  } else if (!firefox) consider(tab);
  if (question?.tabId === id && site(tab.url) !== question.origin) forget(question);
  if (tab.active) push();
});
api.tabs.onRemoved.addListener((id) => {
  opened.get(id)?.wake?.();
  if (question?.tabId === id) forget(question);
  const s = tabs.get(id);
  if (s) end(s, 'closed');
});
api.tabs.onActivated.addListener(({ tabId, windowId } = {}) => {
  if (firefox) {
    connect();
    for (const s of opened.values()) {
      if (s.tabId !== tabId && s.window !== windowId) continue;
      if (s.active || s.tabId === tabId) s.used = Date.now();
      s.active = s.tabId === tabId;
      s.window = windowId;
    }
  }
  for (const s of tabs.values()) refresh(s);
  push();
});
api.permissions.onRemoved.addListener(({ origins = [] } = {}) => {
  for (const match of origins) {
    grants.delete(match);
    if (question?.match === match) forget(question);
  }
  for (const s of tabs.values()) {
    if (s.match)
      granted(s.match).then((has) => {
        if (!has) end(s, 'left');
      });
    else refresh(s);
  }
  push();
});
function person(s, reason) {
  const now = Date.now();
  s.input++;
  s.focus = null;
  s.until = now + 1000;
  clearTimeout(s.timer);
  publish(s, { actor: 'person', userInputAt: now });
  const tell = (held) =>
    notify('userInput', { pageId: s.pageId, seq: s.facts.seq, held, reason, until: held ? s.until : null });
  tell(true);
  s.timer = setTimeout(() => {
    if (tabs.get(s.tabId) === s) tell(false);
  }, 1000);
}
function pagePort(port) {
  const sender = port.sender;
  const s = tabs.get(sender?.tab?.id);
  if (
    !s?.token ||
    sender.id !== api.runtime.id ||
    sender.frameId !== 0 ||
    site(sender.url) !== s.origin ||
    (sender.origin && sender.origin !== s.origin) ||
    (sender.documentId && s.document && sender.documentId !== s.document) ||
    port.name !== `page:${s.token}` ||
    s.port
  ) {
    port.disconnect();
    return;
  }
  s.port = port;
  port.onDisconnect.addListener(() => {
    if (s.port !== port || tabs.get(s.tabId) !== s) return;
    s.port = null;
    s.token = null;
    refresh(s);
  });
  port.onMessage.addListener((message) => {
    if (s.port === port && tabs.get(s.tabId) === s && s.shared && ['pointer', 'key'].includes(message?.reason))
      person(s, message.reason);
  });
}

function check(s, expect, required) {
  if (!required && expect == null) return;
  let reason;
  if (expect?.documentId !== s.facts.documentId) reason = 'document';
  else if (expect.origin != null && expect.origin !== s.origin) reason = 'origin';
  else if (expect.url != null && expect.url !== s.facts.url) reason = 'url';
  else if (expect.childSessions != null && (!Array.isArray(expect.childSessions) || expect.childSessions.length))
    reason = 'childSession';
  else if (expect.receiverKey != null) reason = 'receiver';
  else if (expect.snapshotId != null && expect.snapshotId !== s.snapshot) reason = 'snapshot';
  if (reason) throw { code: -32010, message: `The page changed: ${reason}`, data: { reason, facts: s.facts } };
}
function ref(s, p) {
  if (!s.snapshot || s.snapshot !== p.snapshotId || typeof p.ref !== 'string' || !p.ref.startsWith(`${s.snapshot}-`))
    throw stale;
  const short = p.ref.slice(s.snapshot.length + 1);
  if (!/^e\d+$/.test(short)) throw stale;
  return { do: 'call', snapshotId: s.snapshot, ref: short };
}
const only = (value, names) => value && Object.keys(value).every((key) => names.includes(key));
const plain = (step) => step.modifiers == null || (Array.isArray(step.modifiers) && !step.modifiers.length);
function batch(s, steps) {
  if (!Array.isArray(steps) || !steps.length || steps.length > 3) throw unsupported;
  const count = steps.length;
  const last = steps.at(-1);
  if (last?.op === 'pointer') {
    // The runner folds move, down and up into one guarded click.
    const kinds = [[], ['click'], ['down', 'up'], ['move', 'down', 'up']][count];
    const { x, y } = last;
    if (!Number.isFinite(x) || !Number.isFinite(y)) throw unsupported;
    let guard;
    for (const [i, step] of steps.entries()) {
      if (
        !only(step, ['op', 'kind', 'x', 'y', 'button', 'modifiers', 'hitGuard', 'clickCount']) ||
        step.op !== 'pointer' ||
        step.kind !== kinds[i] ||
        step.x !== x ||
        step.y !== y ||
        !plain(step) ||
        (step.button != null && step.button !== 'left') ||
        (step.clickCount != null && step.clickCount !== 1)
      )
        throw unsupported;
      if (step.hitGuard != null) {
        if (
          !only(step.hitGuard, ['ref', 'snapshotId']) ||
          (guard && (guard.ref !== step.hitGuard.ref || guard.snapshotId !== step.hitGuard.snapshotId))
        )
          throw unsupported;
        guard = step.hitGuard;
      }
    }
    if (!guard) throw unsupported;
    return { point: { x, y }, guard: { ...ref(s, guard), name: 'ref-point-probe' }, count, move: count !== 2 };
  }
  if (count > 2) throw unsupported;
  if (count === 2) {
    const first = steps[0];
    if (
      !only(first, ['op', 'key', 'modifiers']) ||
      first.op !== 'press' ||
      first.key !== 'a' ||
      !Array.isArray(first.modifiers) ||
      first.modifiers.length !== 1 ||
      first.modifiers[0] !== 'ControlOrMeta'
    )
      throw unsupported;
  }
  if (last?.op === 'insertText' && only(last, ['op', 'text']) && typeof last.text === 'string')
    return { text: last.text, count };
  if (last?.op === 'press' && only(last, ['op', 'key', 'modifiers']) && last.key === 'Backspace' && plain(last))
    return { text: '', count };
  throw unsupported;
}
const calls = new Set([
  'connected',
  'connected-key',
  'node-identity',
  'element-probe',
  'editability',
  'fill-ref',
  'focus-ref',
  'read-editor-text',
  'read-checked',
  'read-select-options',
  'scroll-within-ref',
  'ref-rect',
  'ref-point-probe',
  'approval-inspect',
  'payment-evidence',
]);
const runs = new Set([
  'visual-locator',
  'scroll-page',
  'scroll-text',
  'scroll-text-match',
  'scroll-text-apply',
  'page-geometry',
  'selector-query',
  'approval-inspect',
  'payment-evidence',
]);
function command(s, method, p) {
  switch (method) {
    case 'input/batch':
      return { do: 'batch', action: batch(s, p.steps) };
    case 'page/stop':
      return { do: 'stop' };
    case 'page/domQuiet':
    case 'page/renderCheckpoint':
      return { do: 'quiet' };
    case 'page/read':
      return { do: 'read', kind: p.kind, options: p.options };
    case 'ref/mint':
      if (!s.snapshot || p.snapshotId !== s.snapshot) throw stale;
      return { do: 'mint', snapshotId: p.snapshotId, selector: p.selector, limit: p.limit };
    case 'snapshot':
      return {
        do: 'snapshot',
        mode: p.mode,
        query: p.query,
        maxElements: p.maxElements,
        textChars: p.textChars,
        frame: p.frame,
      };
    case 'revision':
      return { do: 'revision' };
    case 'page/eval':
    case 'ref/call': {
      const call = method === 'ref/call';
      if (!(call ? calls : runs).has(p.asset) || (p.assetArgs != null && !Array.isArray(p.assetArgs)))
        throw unsupported;
      if (p.asset === 'selector-query' && (!s.snapshot || p.assetArgs?.[0] !== s.snapshot)) throw stale;
      if (p.asset === 'fill-ref' && typeof p.assetArgs?.[0] !== 'string') throw unsupported;
      return { ...(call ? ref(s, p) : { do: 'run', frame: p.frame }), name: p.asset, args: p.assetArgs ?? [] };
    }
    default:
      throw unsupported;
  }
}
function unpack(reply, script) {
  if (Object.hasOwn(reply, 'ok')) return script ? { value: reply.ok } : reply.ok;
  if (reply.no === 'staleSnapshot') throw stale;
  if (reply.no === 'userInput') throw userInput;
  if (reply.no === 'gone') throw { code: -32000, message: 'Detached element or frame' };
  if (reply.no === 'badRequest') throw { code: -32602, message: 'Invalid page request' };
  if (reply.no === 'typed') throw typed;
  if (reply.no === 'refused') throw { code: -32015, message: 'The page refused the request' };
  if (reply.no === 'threw' && script) return { exception: { text: 'Page exception' } };
  throw failed;
}
async function perform(s, method, p, token, input) {
  if (method === 'page/sync') return { consoleFloor: 0 };
  const request = command(s, method, p);
  const batch = request.do === 'batch';
  const script = ['run', 'call'].includes(request.do);
  check(s, p.expect, batch);
  if (request.do === 'quiet') {
    const deadline = Date.now() + (Number.isFinite(p.timeoutMs) ? Math.min(10000, Math.max(0, p.timeoutMs)) : 1000);
    let prev;
    for (;;) {
      live(s);
      const sample = unpack(await run(s, request, token));
      const expired = Date.now() >= deadline;
      if (method === 'page/domQuiet') {
        const quiet = !sample.loading && sample.quietMs >= (p.quietMs ?? 0);
        if (quiet || expired) return { quiet, mutations: sample.mutations };
      } else {
        const reached =
          !!prev &&
          !sample.loading &&
          !sample.pendingImages &&
          !sample.pendingFonts &&
          sample.render !== prev.render &&
          sample.mutations === prev.mutations;
        if (reached || expired) return { reached };
      }
      prev = sample;
      await sleep(20);
    }
  }
  if (batch && request.action.text != null && (!s.focus || (request.action.count === 1 && s.focus !== 'rich')))
    throw unsupported;
  if (batch || script) {
    if (s.input !== input && batch)
      return { outcome: 'userInput', completedSteps: 0, timing: { inputMs: 0, keyEvents: 0, mouseEvents: 0 } };
    if (s.input !== input || s.until > Date.now()) throw userInput;
    if (batch || ['fill-ref', 'focus-ref'].includes(request.name)) s.focus = null;
    s.acting = true;
    push();
  }
  if (batch) {
    // Yield between aiming and committing, so the person's input or Stop can win.
    const started = Date.now();
    const budget = Number.isFinite(p.timeoutMs) ? Math.max(0, p.timeoutMs) : 10000;
    await sleep(Math.min(80, budget));
    await verify(s, token);
    check(s, p.expect, true);
    if (Date.now() - started >= budget)
      return { outcome: 'cancelled', completedSteps: 0, timing: { inputMs: 0, keyEvents: 0, mouseEvents: 0 } };
    if (input !== s.input)
      return { outcome: 'userInput', completedSteps: 0, timing: { inputMs: 0, keyEvents: 0, mouseEvents: 0 } };
  }
  live(s);
  const answered = await run(s, request, token).catch((error) => {
    throw batch && error?.lost ? unsure : error;
  });
  let result = unpack(answered, script);
  if (['ref-point-probe', 'ref-rect'].includes(request.name) && Number.isFinite(result.value?.x)) {
    await sleep(20);
    live(s);
    const before = result.value;
    result = unpack(await run(s, request, token), true);
    if (['x', 'y', 'width', 'height'].some((k) => Math.abs((before[k] ?? 0) - (result.value?.[k] ?? 0)) > 2))
      result = { value: { error: 'moving' } };
  }
  if (request.name === 'focus-ref' && result.value && !result.value.error) s.focus = 'field';
  if (request.name === 'fill-ref' && result.value?.contentEditable) s.focus = 'rich';
  let list;
  if (method === 'snapshot') {
    s.focus = null;
    s.snapshot = result.snapshotId;
    result.documentId = s.facts.documentId;
    list = result.payload.elements;
  } else if (method === 'ref/mint') list = result.matches;
  else if (request.name === 'selector-query') list = result.value?.matches;
  if (list) for (const element of list) element.ref = `${s.snapshot}-${element.ref}`;
  return result;
}
async function within(work, deadline, signal) {
  let timer, cancel;
  const limit = new Promise((_, reject) => {
    cancel = () => reject(failed);
    timer = setTimeout(cancel, Math.max(0, deadline - Date.now()));
    signal?.addEventListener('abort', cancel);
  });
  try {
    return await Promise.race([work, limit]);
  } finally {
    clearTimeout(timer);
    signal?.removeEventListener('abort', cancel);
  }
}
async function navigate(s, p, input, deadline) {
  if (
    (s.windowId == null && opened.get(s.tabId) !== s) ||
    (p.kind != null && p.kind !== 'url') ||
    typeof p.url !== 'string' ||
    site(p.url) !== s.origin
  )
    throw unsupported;
  check(s, p.expect, false);
  if (s.until > Date.now() || input !== s.input) throw userInput;
  s.acting = true;
  push();
  const token = s.token;
  const before = s.generation;
  const document = s.document;
  unpack(await run(s, { do: 'leave' }, token));
  live(s);
  if (input !== s.input) throw userInput;
  if (token !== s.token) throw changed();
  if (Date.now() >= deadline) throw failed;
  const url = new URL(p.url).href;
  await api.tabs.update(s.tabId, { url });
  // update resolves at the start, often with the old document still complete. Refresh is queued behind us.
  while (Date.now() < deadline) {
    const tab = await tabFor(s);
    if (tab.status === 'complete' && !tab.pendingUrl) {
      try {
        await verify(s, s.token);
      } catch (error) {
        if (error.code !== -32010) throw error;
        await attach(s);
        await verify(s, s.token);
      }
      if (input !== s.input) throw userInput;
      // A fragment can change the address without replacing the document.
      if (s.generation !== before && (s.document !== document || tab.url === url) && !s.facts.loading)
        return { facts: s.facts };
    }
    await sleep(20);
  }
  throw failed;
}
async function request(s, method, p, input, deadline) {
  live(s);
  if (method === 'page/share') {
    if (s.shared || p.origin !== s.origin) throw gone;
    if (s.windowId != null && (!s.announced || !sites?.has(s.origin))) throw gone;
    if (!firefox) clearTimeout(s.expiry);
    try {
      if (s.match && !(await granted(s.match))) throw gone;
      await attach(s);
      await verify(s, s.token);
    } catch {
      end(s, 'left');
      throw gone;
    }
    live(s);
    if (firefox) clearTimeout(s.expiry);
    s.shared = true;
    mark(s.tabId, true);
    push();
    return { facts: s.facts };
  }
  if (!s.shared) throw gone;
  const token = s.token;
  const before = s.generation;
  await verify(s, token);
  if (s.generation !== before) throw changed();
  const doc = s.facts.documentId;
  let result;
  try {
    if (method === 'page/navigate') return await navigate(s, p, input, deadline);
    result = await perform(s, method, p, token, input);
    try {
      await verify(s, token);
      if (token !== s.token || doc !== s.facts.documentId) throw changed();
    } catch (error) {
      // A click that has led on is done. An agent that hears of a failure would click, and send, once more.
      if (method !== 'input/batch' || result.outcome !== 'completed' || error?.code !== -32010) throw error;
    }
    if (s.acting && input !== s.input) {
      if (method !== 'input/batch') throw userInput;
      result.outcome = 'userInput';
    } else if (
      p.edits &&
      !result.value?.error &&
      !result.exception &&
      !result.value?.unchanged &&
      (method === 'ref/call' || result.outcome === 'completed')
    )
      publish(s, { actor: 'agent' });
    return { ...result, facts: s.facts };
  } finally {
    if (s.acting) {
      s.acting = false;
      push();
    }
  }
}
/** What only looks waits for the document that comes, when it does not ask for the one that was there. A click has just led to it. */
const looks = new Set(['page/renderCheckpoint', 'page/domQuiet', 'page/read', 'snapshot', 'revision']);

function attempt(s, name, p, input, deadline) {
  const accepted = s.token;
  const generation = s.generation;
  s.pending++;
  return enqueue(s, () => {
    if (accepted !== s.token || generation !== s.generation) throw changed();
    return request(s, name, p, input, deadline);
  }).finally(() => {
    s.pending--;
  });
}

async function attempts(s, name, p, input, deadline) {
  for (;;) {
    try {
      return await attempt(s, name, p, input, deadline);
    } catch (error) {
      if (error?.code !== -32010 || p.expect != null || !looks.has(name) || Date.now() >= deadline) throw error;
      refresh(s);
      await sleep(50);
      live(s);
    }
  }
}

async function answer({ id, method, params: p }, epoch) {
  const name = typeof method === 'string' && method.startsWith(prefix) ? method.slice(prefix.length) : '';
  const s = pages.get(p?.pageId);
  let response, link;
  try {
    if (!methods.has(name)) throw unsupported;
    if (name === 'link/open' || name === 'link/current') {
      link = new AbortController();
      pending.set(id, link);
      if (name === 'link/open') response = { result: await openTab(p, link.signal) };
      else {
        const deadline = Date.now() + (Number.isFinite(p?.timeoutMs) ? p.timeoutMs : 20000);
        response = { result: await within(front(link.signal, deadline), deadline, link.signal) };
      }
    } else if (name === 'link/sites') {
      await reconcile(p?.origins, epoch);
      response = { result: {} };
    } else if (name === 'link/close') {
      if (firefox) {
        const owned = [...opened.values()].find((tab) => tab.pageId === p?.pageId);
        if (!owned) throw gone;
        await closeTab(owned);
      } else if (strays.has(p?.pageId)) await drop(p.pageId, true);
      else {
        if (s?.windowId == null || !s.announced) throw gone;
        if (s.shared || !(await used(s.windowId))) await closeApp(s);
        end(s);
      }
      response = { result: {} };
    } else if (name === 'page/unshare') {
      if (s) end(s);
      response = { result: {} };
    } else {
      live(s);
      if (s.pending >= 32) throw failed;
      const input = s.input;
      const deadline = Date.now() + (Number.isFinite(p.timeoutMs) ? Math.min(p.timeoutMs, 10000) : 10000);
      const work = attempts(s, name, p, input, deadline);
      // A page can keep even executeScript waiting. Answer on time but keep the queue serial.
      const result = name === 'page/navigate' ? await within(work, deadline) : await work;
      live(s);
      response = { result };
    }
  } catch (error) {
    const code = error?.code;
    response = { error: s && tabs.get(s.tabId) !== s ? gone : Number.isInteger(code) && code < 0 ? error : failed };
    if (s && (code === -32010 || response.error === failed)) refresh(s);
  }
  if (link) {
    if (link.signal.aborted) return;
    pending.delete(id);
    if (response.error) link.abort();
    else if (pages.has(response.result.pageId)) pages.get(response.result.pageId).request = id;
  }
  if (connection === epoch) send({ id, ...response });
}

async function current(filter) {
  return (await api.tabs.query({ active: true, lastFocusedWindow: true, ...filter }))[0];
}
async function state() {
  const tab = await current();
  const origin = site(tab?.url);
  const always = !!sites?.has(origin) && (await granted(pattern(origin)));
  const s = tabs.get(tab?.id);
  return {
    coy,
    tab: { title: tab?.title ?? '', origin, can: !!origin && !tab.discarded, always },
    offer: s?.shared ? 'shared' : s && !s.silent ? 'offered' : 'none',
    agentActs: !!s?.acting,
  };
}
async function push() {
  if (!popups.size) return;
  const value = await state();
  for (const port of popups) {
    try {
      port.postMessage(value);
    } catch {
      popups.delete(port);
    }
  }
}
function forget(q) {
  if (!q || q !== question) return;
  clearTimeout(q.timer);
  question = null;
  release(q.match);
  setTimeout(idle, 100);
}
function sameQuestion(message) {
  return (
    question &&
    question.tabId === message.tabId &&
    question.origin === message.origin &&
    question.question === message.question
  );
}
function inFront(tab, message) {
  return (
    coy === 'ready' &&
    tab &&
    (!firefox || !tab.incognito) &&
    !tab.discarded &&
    tab.id === message.tabId &&
    message.origin &&
    site(tab.url) === message.origin &&
    !tabs.get(tab.id)?.shared
  );
}
async function offer(message, q) {
  const { origin } = message;
  const match = (firefox || q) && site(origin) ? pattern(origin) : null;
  const epoch = connection;
  if (q) grants.add(match);
  try {
    const tab = await current();
    if (!inFront(tab, message) || (match && !(await granted(match)))) return;
    const previous = tabs.get(tab.id);
    const s = page(tab, origin, match);
    const data = await install(s, null);
    if (match && !(await granted(match))) return;
    const now = await current();
    if (
      epoch !== connection ||
      !inFront(now, message) ||
      now.url !== tab.url ||
      tabs.get(tab.id) !== previous ||
      (q && q !== question)
    )
      return;
    if (previous) end(previous, 'left', previous.origin === origin);
    remember(s);
    const params = { pageId: s.pageId, url: data.url, title: data.title };
    if (q) params.always = true;
    notify('link/offer', params);
    push();
  } finally {
    if (q) forget(q);
    else release(match);
  }
}
// Either the popup or onAdded can hear first. Keep the question until the offer itself holds the permission.
async function accepted(q) {
  if (!q || q !== question || q.offering) return;
  q.offering = true;
  await offer(q, q);
}
if (!firefox)
  api.permissions.onAdded.addListener(({ origins }) => {
    if (question && origins?.includes(question.match)) accepted(question).catch(() => {});
    push();
  });
async function popup(message) {
  if (message.type === 'popup/state') {
    connect();
  } else if (message.type === 'popup/always') {
    if (firefox || !site(message.origin)) return state();
    if (message.granted === false) {
      if (sameQuestion(message)) forget(question);
    } else {
      // Reserve synchronously: the popup port can disconnect before tabs.query returns.
      const q = { ...message, match: pattern(message.origin) };
      forget(question);
      question = q;
      q.timer = setTimeout(() => forget(q), 60000);
      if (!inFront(await current(), q)) forget(q);
    }
  } else if (message.type === 'popup/offer') {
    if (message.always) {
      if (sameQuestion(message)) await accepted(question);
    } else {
      forget(question);
      await offer(message);
    }
  } else {
    const tab = await current();
    const previous = tabs.get(tab?.id);
    if (previous && message.tabId === tab.id && (message.type === 'popup/stop' ? previous.shared : !previous.shared))
      end(previous, 'closed');
  }
  return state();
}
const own = (sender) => sender?.id === api.runtime.id && sender.url === api.runtime.getURL('popup.html') && !sender.tab;
api.runtime.onMessage.addListener((message, sender, reply) => {
  if (
    !own(sender) ||
    !['popup/state', 'popup/always', 'popup/offer', 'popup/withdraw', 'popup/stop'].includes(message?.type)
  )
    return false;
  popup(message).then(reply, () => reply(null));
  return true;
});
api.runtime.onConnect.addListener((port) => {
  if (!own(port.sender) || port.name !== 'popup') {
    pagePort(port);
    return;
  }
  popups.add(port);
  port.onDisconnect.addListener(() => {
    popups.delete(port);
    idle();
  });
  connect();
  push();
});
if (firefox) connect();
