import { Pages } from 'resource://coy/modules/Pages.sys.mjs';
import { SignIns } from 'resource://coy/modules/SignIns.sys.mjs';

const limit = 1024 * 1024;

// The chrome window supplies the system principal. A network error, including a
// refusal from Coy, is an answer, not an error on the control connection.
async function connect(win, url) {
  try {
    if (/^wss?:/.test(url)) {
      return await new Promise(resolve => {
        const ws = new win.WebSocket(url);
        const timer = win.setTimeout(() => {
          resolve(false);
          ws.close();
        }, 4000);
        ws.onerror = ws.onclose = () => {
          win.clearTimeout(timer);
          resolve(false);
        };
        ws.onopen = () => {
          win.clearTimeout(timer);
          resolve(true);
          ws.close();
        };
      });
    }
    if (!/^https?:/.test(url)) return false;
    const response = await win.fetch(url, { credentials: 'omit', cache: 'no-store', signal: win.AbortSignal.timeout(5000) });
    response.body?.cancel();
    return !response.headers.has('Coy-Why');
  } catch {
    return false;
  }
}

export function start(win) {
  // The ESR ignores a change of the Remote Settings server in release builds.
  // Use the same switch as its DisableRemoteSettings policy instead.
  const { EnterprisePoliciesManager } = ChromeUtils.importESModule('resource://gre/modules/EnterprisePoliciesParent.sys.mjs');
  EnterprisePoliciesManager.prototype.disallowFeature('remoteSettings');
  const at = /^127\.0\.0\.1:(\d+)$/.exec(Services.env.get('COY_GECKO_AT'));
  const key = Services.env.get('COY_GECKO_KEY');
  if (!at || !Number(at[1]) || Number(at[1]) > 65535 || !/^[a-f0-9]{64}$/i.test(key)) throw new Error('No Gecko endpoint');
  Services.env.set('COY_GECKO_KEY', '');
  const port = Number(at[1]);
  // Change defaults, not the profile. Tomorrow's port will be different.
  const defaults = Services.prefs.getDefaultBranch('');
  for (const kind of ['http', 'ssl']) defaults.setIntPref(`network.proxy.${kind}_port`, port);
  const languages = Services.env.get('COY_GECKO_LANGUAGES');
  if (languages) Services.prefs.setCharPref('intl.accept_languages', languages);
  else Services.prefs.clearUserPref('intl.accept_languages');

  const socket = new win.TCPSocket('127.0.0.1', port, { binaryType: 'arraybuffer' });
  const encoder = new TextEncoder();
  const decoder = new TextDecoder('utf-8', { fatal: true });
  let rest = '';
  let ended = false;
  function send(message) {
    if (ended) return;
    const line = encoder.encode(JSON.stringify(message) + '\n');
    if (line.length > limit) return;
    if (socket.readyState !== 'open' || socket.bufferedAmount > 8 * limit) return end();
    socket.send(line.buffer);
  }
  const layout = Services.env.get('COY_GECKO_LAYOUT') === '1';
  const Handler = layout ? ChromeUtils.importESModule('resource://coy/modules/Layout.sys.mjs').Layout : Pages;
  const pages = new Handler(win, send);
  const signIns = new SignIns();
  function end() {
    if (ended) return;
    ended = true;
    try {
      pages.close();
      socket.closeImmediately();
    } finally {
      Services.startup.quit(Ci.nsIAppStartup.eForceQuit);
    }
  }
  socket.onerror = socket.onclose = end;
  socket.onopen = () => {
    socket.send(`COY ${key}\n`);
    send({ type: 'ready', gecko: Services.appinfo.platformVersion });
  };
  socket.ondata = event => {
    try {
      const lines = (rest + decoder.decode(event.data, { stream: true })).split('\n');
      rest = lines.pop();
      if (rest.length > limit) return end();
      for (const line of lines) {
        if (ended || encoder.encode(line).length > limit) return end();
        const message = JSON.parse(line);
        if (message.type === 'end') return end();
        if (message.type === 'fonts' && Services.appinfo.OS === 'Linux') {
          // Fontconfig lists faces in the parent, but each content process opens the files itself.
          // The broker takes comma-separated paths, with a trailing slash for a directory tree.
          const paths = message.directories.filter(path => !path.includes(',')).map(path => `${path}/`);
          defaults.setStringPref('security.sandbox.content.read_path_whitelist', paths.join(','));
        } else if (message.type === 'connect') {
          connect(win, message.url).then(ok => send({ type: 'connected', id: message.id, ok }));
        } else if (message.type === 'cookies') {
          signIns.put(message).then(count => {
            if (message.last) send({ type: 'done', id: message.id, count });
          });
        } else if (message.type === 'forget') {
          signIns.forget(message.site).then(done => send({ type: 'done', id: message.id, count: done ? 0 : null }));
        } else {
          try {
            pages.handle(message);
          } catch (error) {
            pages.fail(message.page, error);
          }
        }
      }
    } catch (error) {
      console.error(error);
      end();
    }
  };
}
