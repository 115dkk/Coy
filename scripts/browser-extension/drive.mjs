// A real browser with the packed add-on in a profile of its own, for the trials (try.mjs, check.mjs). It needs an X screen and `xdotool`: the keys
// go to the window in front.
import assert from 'node:assert/strict';
import { execFileSync, spawn, spawnSync } from 'node:child_process';
import { once } from 'node:events';
import { readFileSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { connect, createServer } from 'node:net';
import { join } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import { pack } from './pack.mjs';

export const key = (chord) => execFileSync('xdotool', ['key', '--clearmodifiers', chord]);

/** Packs the add-on into `profile`. A keyboard shortcut opens its real popup, and with it the access to the tab, wherever the button stands. */
export function packed(profile, browser, site) {
  pack(profile);
  const addon = join(profile, browser === 'firefox' ? 'firefox' : 'chrome');
  const path = join(addon, 'manifest.json');
  const manifest = JSON.parse(readFileSync(path));
  manifest.commands = { _execute_action: { suggested_key: { default: 'Alt+Shift+Y' } } };
  if (site) {
    const { protocol, hostname } = new URL(site);
    manifest.host_permissions = [`${protocol}//${hostname}/*`];
  }
  writeFileSync(path, JSON.stringify(manifest));
  // The person of a trial is away after 15 seconds, the least that a browser can tell, and not after a minute.
  const script = join(addon, 'background.js');
  const [before, after, ...more] = readFileSync(script, 'utf8').split('queryState(60)');
  assert(after && !more.length, 'the add-on asks once whether the person is there');
  writeFileSync(script, `${before}queryState(15)${after}`);
  return addon;
}

/** Presses the button of the popup as a person does it with the keys. `joined` waits until the add-on and Coy have found each other. */
export async function press(browser, joined, always = false) {
  await sleep(350);
  key('alt+shift+y');
  await joined();
  await sleep(400);
  key('Tab');
  if (always) key('space');
  if (browser !== 'firefox') key('Tab');
  key('Return');
  if (always) {
    // Chromium puts Cancel first in its permission dialog.
    await sleep(900);
    key('Tab');
    key('Return');
    return;
  }
  if (browser !== 'firefox') return;
  // Firefox asks for the site, and holds its Allow button back for a second. This is the English access key.
  await sleep(1300);
  key('alt+a');
}

async function firefox({ profile, addon, url, env, program = 'firefox' }) {
  const free = createServer().listen(0, '127.0.0.1');
  await once(free, 'listening');
  const { port } = free.address();
  free.close();
  const prefs = {
    'marionette.port': port,
    'browser.shell.checkDefaultBrowser': false,
    'datareporting.policy.dataSubmissionEnabled': false,
    'app.update.enabled': false,
    'browser.aboutwelcome.enabled': false,
    'network.proxy.type': 0,
  };
  const lines = Object.entries(prefs).map(([name, value]) => `user_pref("${name}", ${value});`);
  writeFileSync(join(profile, 'user.js'), lines.join('\n'));
  const child = spawn(program, ['--marionette', '--no-remote', '--profile', profile], {
    stdio: 'ignore',
    env: { ...process.env, HOME: profile, ...env },
    detached: true,
  });
  await once(child, 'spawn');
  let marionette;
  // On a computer that has not started it before, Firefox may take far longer than ten seconds.
  const end = Date.now() + 90_000;
  while (!marionette && child.exitCode === null && child.signalCode === null && Date.now() < end) {
    marionette = await new Promise((done) => {
      const socket = connect(port, '127.0.0.1', () => done(socket));
      socket.on('error', () => done(null));
    });
    if (!marionette) await sleep(100);
  }
  if (!marionette) {
    const ended = child.exitCode ?? child.signalCode;
    if (ended === null) process.kill(-child.pid, 'SIGKILL');
    assert.fail(
      ended === null ? 'Firefox did not answer within 90 seconds' : `Firefox ended with ${ended} before it answered`
    );
  }
  let buffer = Buffer.alloc(0);
  let serial = 0;
  const pending = new Map();
  marionette.on('data', (data) => {
    buffer = Buffer.concat([buffer, data]);
    for (;;) {
      const colon = buffer.indexOf(58);
      if (colon < 0) return;
      const end = colon + 1 + Number(buffer.subarray(0, colon));
      if (buffer.length < end) return;
      const message = JSON.parse(buffer.subarray(colon + 1, end));
      buffer = buffer.subarray(end);
      if (!Array.isArray(message)) continue;
      pending.get(message[1])?.(message);
      pending.delete(message[1]);
    }
  });
  const command = (name, params = {}) =>
    new Promise((done, fail) => {
      const id = ++serial;
      pending.set(id, ([, , error, answer]) => (error ? fail(new Error(error.message)) : done(answer)));
      const text = JSON.stringify([0, id, name, params]);
      marionette.write(`${Buffer.byteLength(text)}:${text}`);
    });
  const session = await command('WebDriver:NewSession');
  const navigate = (to) => command('WebDriver:Navigate', { url: to });
  await navigate(url);
  await command('Addon:Install', { path: addon, temporary: true });
  const close = async () => {
    marionette.destroy();
    if (child.exitCode !== null) return;
    child.kill();
    await Promise.race([once(child, 'exit'), sleep(1500)]);
    try {
      process.kill(-child.pid, 'SIGKILL');
    } catch {}
  };
  return { version: `Firefox ${session.capabilities?.browserVersion}`, navigate, close };
}

/** A second invocation hands the address to the running process, just as Coy does. */
export function start(profile, addon, url, app = true) {
  const { chromium } = createRequire(import.meta.url)('playwright');
  const child = spawn(
    chromium.executablePath(),
    [
      `--user-data-dir=${profile}`,
      '--no-first-run',
      '--no-sandbox',
      `--disable-extensions-except=${addon}`,
      `--load-extension=${addon}`,
      app ? `--app=${url}` : url,
    ],
    { stdio: 'ignore', env: { ...process.env, TMPDIR: profile } }
  );
  const exited = once(child, 'exit').then(([code]) => code);
  return {
    exited,
    running: () => child.exitCode === null && child.signalCode === null,
    async close() {
      if (!this.running()) return;
      child.kill();
      await Promise.race([exited, sleep(1500)]);
      if (this.running()) child.kill('SIGKILL');
      await exited;
    },
  };
}

const quit = async (child, gone) => {
  if (child.exitCode !== null || child.signalCode !== null) return;
  child.kill();
  await Promise.race([gone, sleep(3000)]);
  if (child.exitCode === null && child.signalCode === null) child.kill('SIGKILL');
  await gone;
};

/** Whether a window with this title is on the screen. `xdotool` ends with 1 where there is none. */
const shown = (title) => !spawnSync('xdotool', ['search', '--onlyvisible', '--name', title]).status;

/**
 * The one that `--chromium` names, started as a person starts it. An address that it is given later comes in a tab of its own. All pages that it is
 * sent to have the `title`.
 */
async function plain({ profile, addon, url, title, env, program }) {
  const flags = [
    `--user-data-dir=${profile}`,
    '--no-first-run',
    '--no-default-browser-check',
    '--no-sandbox',
    '--password-store=basic',
    `--disable-extensions-except=${addon}`,
    `--load-extension=${addon}`,
  ];
  const options = { stdio: 'ignore', env: { ...process.env, ...env } };
  const child = spawn(program, [...flags, url], options);
  const gone = once(child, 'exit');
  // A first start can take longer than any time that is set for it, and keys that are pressed before the window is there go nowhere.
  const settled = async () => {
    const end = Date.now() + 90_000;
    while (!shown(title)) {
      const ended = child.exitCode ?? child.signalCode;
      assert(ended === null, `the browser ended with ${ended} before it showed "${title}"`);
      assert(Date.now() < end, `the browser shows no "${title}" within 90 seconds`);
      await sleep(100);
    }
    await sleep(1500);
  };
  await settled();
  const navigate = async (to) => {
    await once(spawn(program, [...flags, to], options), 'exit');
    await settled();
  };
  const version = execFileSync(program, ['--version'], { encoding: 'utf8' }).trim();
  return { version, navigate, close: () => quit(child, gone) };
}

async function chromium({ profile, addon, url, title, env, program: named }) {
  if (named) return plain({ profile, addon, url, title, env, program: named });
  const { chromium: program } = createRequire(import.meta.url)('playwright');
  const context = await program.launchPersistentContext(profile, {
    headless: false,
    env: { ...process.env, ...env },
    args: [`--disable-extensions-except=${addon}`, `--load-extension=${addon}`],
  });
  const page = await context.newPage();
  await page.goto(url);
  await page.bringToFront();
  const version = `Chromium ${context.browser()?.version()}`;
  return { version, navigate: (to) => page.goto(to), close: () => context.close() };
}

/** `{ version, navigate, close }` of the browser, with `url` in the tab in front. `env` goes on to the program that it starts for the add-on. */
export const open = (browser, options) => (browser === 'firefox' ? firefox(options) : chromium(options));
