import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { existsSync, statSync } from 'node:fs';
import { mkdtemp, readdir, readFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { delimiter, join } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';

async function executable() {
  if (process.env.COY_CHROME) return process.env.COY_CHROME;
  const bundled = '/opt/pw-browsers/chromium';
  if (existsSync(bundled)) {
    if (statSync(bundled).isFile()) return bundled;
    for (const entry of await readdir(bundled, { recursive: true, withFileTypes: true })) {
      if (entry.isFile() && /^(chrome|chromium|headless_shell|chrome-headless-shell)$/.test(entry.name)) return join(entry.parentPath, entry.name);
    }
  }
  const paths = [];
  for (const dir of process.env.PATH.split(delimiter)) {
    for (const name of ['google-chrome', 'chromium', 'chromium-browser']) paths.push(join(dir, name));
  }
  for (const dir of [process.env.ProgramFiles, process.env['ProgramFiles(x86)'], process.env.LOCALAPPDATA]) {
    if (dir) paths.push(join(dir, 'Google/Chrome/Application/chrome.exe'), join(dir, 'Microsoft/Edge/Application/msedge.exe'));
  }
  const file = paths.find((path) => existsSync(path) && statSync(path).isFile());
  if (!file) throw new Error('Chrome not found. Set COY_CHROME to the browser executable.');
  return file;
}

async function endpoint(profile, child) {
  for (let i = 0; i < 300; i++) {
    if (child.exitCode !== null || child.signalCode) throw new Error('Chrome exited during startup');
    const result = await readFile(join(profile, 'DevToolsActivePort'), 'utf8').catch(() => '');
    const [port, path] = result.trim().split(/\r?\n/);
    if (port && path) return `ws://127.0.0.1:${port}${path}`;
    await delay(50);
  }
  throw new Error('Chrome did not open a debugging port');
}

export async function launch() {
  const browser = await executable();
  const profile = await mkdtemp(join(tmpdir(), 'coy-page-agent-'));
  const child = spawn(
    browser,
    [
      '--headless',
      '--remote-debugging-port=0',
      `--user-data-dir=${profile}`,
      '--no-first-run',
      '--no-default-browser-check',
      '--disable-background-networking',
      ...(process.getuid?.() === 0 ? ['--no-sandbox'] : []),
      'about:blank',
    ],
    { stdio: 'ignore' }
  );
  let socket;
  let id = 0;
  const pending = new Map();
  const exited = new Promise((resolve) => child.once('close', resolve));
  function send(method, params = {}, sessionId) {
    const key = ++id;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        pending.delete(key);
        reject(new Error(`Chrome timed out: ${method}`));
      }, 15000);
      pending.set(key, (reply) => {
        clearTimeout(timer);
        if (reply.error) reject(new Error(`${method}: ${reply.error.message}`));
        else resolve(reply.result);
      });
      socket.send(JSON.stringify({ id: key, method, params, sessionId }));
    });
  }
  async function close() {
    if (socket?.readyState === WebSocket.OPEN) {
      await send('Browser.close').catch(() => {});
      socket.close();
    } else child.kill();
    const timer = setTimeout(() => child.kill('SIGKILL'), 5000);
    await exited;
    clearTimeout(timer);
    await rm(profile, { recursive: true, force: true, maxRetries: 5 });
  }
  try {
    await once(child, 'spawn');
    socket = new WebSocket(await endpoint(profile, child));
    await once(socket, 'open');
    socket.onmessage = ({ data }) => {
      const reply = JSON.parse(data);
      pending.get(reply.id)?.(reply);
      pending.delete(reply.id);
    };
    socket.onclose = () => {
      for (const finish of pending.values()) finish({ error: { message: 'Chrome disconnected' } });
      pending.clear();
    };
    const { targetId } = await send('Target.createTarget', { url: 'about:blank' });
    const { sessionId } = await send('Target.attachToTarget', { targetId, flatten: true });
    const call = (method, params) => send(method, params, sessionId);
    await call('Page.enable');
    async function evaluate(expression) {
      const response = await call('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true });
      if (response.exceptionDetails) throw new Error(response.exceptionDetails.exception?.description || response.exceptionDetails.text);
      return response.result.value;
    }
    async function navigate(url) {
      const loaded = new Promise((resolve, reject) => {
        const timer = setTimeout(() => reject(new Error('Page did not load')), 10000);
        function receive({ data }) {
          const message = JSON.parse(data);
          if (message.sessionId !== sessionId || message.method !== 'Page.loadEventFired') return;
          socket.removeEventListener('message', receive);
          clearTimeout(timer);
          resolve();
        }
        socket.addEventListener('message', receive);
      });
      await Promise.all([loaded, call('Page.navigate', { url })]);
    }
    return { close, evaluate, navigate, call };
  } catch (error) {
    await close();
    throw error;
  }
}
