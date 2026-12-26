// The front end of the trial: one window with one page in it, driven by a script that TRIAL_WHAT names. What it finds goes to the standard
// output and to a file, since not every way to start a program on Windows leaves it a standard output.
'use strict';

const env = (name) => Services.env.get(name);
const wait = (ms) => new Promise((done) => setTimeout(done, ms));
const lines = [];
const say = (what, more) => {
  const line = JSON.stringify([what, more ?? null]);
  lines.push(line);
  dump(`TRIAL ${line}\n`);
};
const keep = () => IOUtils.writeUTF8(PathUtils.join(env('TRIAL_OUT'), 'said.txt'), lines.join('\n')).catch((error) => dump(`TRIAL not kept: ${error}\n`));

/// Behind the fence of Windows the first thread starts with more rights than its process keeps, and gives them up itself.
function reverted() {
  if (Services.appinfo.OS !== 'WINNT' || !env('TRIAL_REVERT')) return null;
  const { ctypes } = ChromeUtils.importESModule('resource://gre/modules/ctypes.sys.mjs');
  const library = ctypes.open('advapi32.dll');
  const revert = library.declare('RevertToSelf', ctypes.winapi_abi, ctypes.bool);
  const answer = revert();
  library.close();
  return answer;
}

/// The authorities and the proxy of the place where the trial runs, if it has such.
async function trust() {
  if (env('TRIAL_CA')) {
    const db = Cc['@mozilla.org/security/x509certdb;1'].getService(Ci.nsIX509CertDB);
    let count = 0;
    for (const [, body] of (await IOUtils.readUTF8(env('TRIAL_CA'))).matchAll(/-----BEGIN CERTIFICATE-----([\s\S]*?)-----END/g)) {
      try {
        db.addCertFromBase64(body.replace(/\s/g, ''), 'C,,');
        count++;
      } catch {}
    }
    say('authorities', count);
  }
  if (env('TRIAL_PROXY')) {
    const [host, port] = env('TRIAL_PROXY').split(':');
    for (const kind of ['http', 'ssl']) {
      Services.prefs.setCharPref(`network.proxy.${kind}`, host);
      Services.prefs.setIntPref(`network.proxy.${kind}_port`, Number(port));
    }
    Services.prefs.setCharPref('network.proxy.no_proxies_on', '127.0.0.1');
    Services.prefs.setIntPref('network.proxy.type', 1);
  }
}

const page = () => document.getElementById('page');

function loaded(browser) {
  const { STATE_STOP, STATE_IS_WINDOW } = Ci.nsIWebProgressListener;
  return new Promise((done) => {
    const nothing = () => {};
    browser.listener = {
      QueryInterface: ChromeUtils.generateQI(['nsIWebProgressListener', 'nsISupportsWeakReference']),
      onStateChange(progress, _request, flags, status) {
        if (!progress.isTopLevel || !(flags & STATE_STOP) || !(flags & STATE_IS_WINDOW)) return;
        browser.removeProgressListener(browser.listener);
        done(status);
      },
      onLocationChange: nothing,
      onProgressChange: nothing,
      onStatusChange: nothing,
      onSecurityChange: nothing,
      onContentBlockingEvent: nothing,
    };
    browser.addProgressListener(browser.listener, Ci.nsIWebProgress.NOTIFY_STATE_ALL);
  });
}

async function go(url) {
  const end = loaded(page());
  page().fixupAndLoadURIString(url, { triggeringPrincipal: Services.scriptSecurityManager.createNullPrincipal({}) });
  const status = await Promise.race([end, wait(25000).then(() => 'no end after 25 s')]);
  say('page', { url, status, title: page().contentTitle, process: page().remoteType, at: page().currentURI?.spec.slice(0, 200) });
  await keep();
}

/// What is on the window as Gecko has put it together, pages of other processes included.
function grab(pen) {
  const flags = pen.DRAWWINDOW_DRAW_VIEW | pen.DRAWWINDOW_USE_WIDGET_LAYERS | pen.DRAWWINDOW_DRAW_CARET;
  pen.drawWindow(window, 0, 0, innerWidth, innerHeight, 'white', flags);
}

function pen() {
  const canvas = document.createElementNS('http://www.w3.org/1999/xhtml', 'canvas');
  canvas.width = innerWidth * devicePixelRatio;
  canvas.height = innerHeight * devicePixelRatio;
  const context = canvas.getContext('2d', { alpha: false, willReadFrequently: true });
  context.scale(devicePixelRatio, devicePixelRatio);
  return context;
}

async function picture(name) {
  const context = pen();
  grab(context);
  const blob = await new Promise((done) => context.canvas.toBlob(done));
  await IOUtils.write(PathUtils.join(env('TRIAL_OUT'), `${name}.png`), new Uint8Array(await blob.arrayBuffer()));
}

window.addEventListener(
  'load',
  async () => {
    try {
      say('reverted', reverted());
      await wait(300);
      say('window', { size: [innerWidth, innerHeight], scale: devicePixelRatio, fission: Services.appinfo.fissionAutostart });
      say('sandbox', { set: Services.prefs.getIntPref('security.sandbox.content.level', 0), works: Services.appinfo.effectiveContentSandboxLevel });
      await trust();
      for (const name of env('TRIAL_WHAT').split(',')) {
        Services.scriptloader.loadSubScript(`chrome://trial/content/${name}.js`, window);
        await window.trial();
        await keep();
      }
    } catch (error) {
      say('error', `${error} ${error.stack}`);
    }
    say('end');
    await keep();
    Services.startup.quit(Ci.nsIAppStartup.eForceQuit);
  },
  { once: true }
);
