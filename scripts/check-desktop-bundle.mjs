#!/usr/bin/env node
// Node 22, no npm install required. The pre-release check of a packed desktop bundle: `coy-desktop` at the top of the folder
// and the core's programs under `core/`, where the desktop looks for `coyd` (mixdog-launch `core_binary`). In a fresh,
// isolated home the desktop runs with `--smoke`: it finds `core/coyd`, starts it, and ends with status 0 once the core has
// accepted its `initialize`, so the two programs were built at one version. The core it started is then stopped.
//   node scripts/check-desktop-bundle.mjs --bundle <dir>
// On Linux the window opens in a virtual display (`xvfb-run`, which the caller installs).
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, statSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { parseArgs } from 'node:util';
import { isolatedEnv, isolatedPaths } from './rust-core/lib/core-session.mjs';

const { values } = parseArgs({ options: { bundle: { type: 'string' } } });
assert(values.bundle, 'usage: node scripts/check-desktop-bundle.mjs --bundle <dir>');
const bundle = resolve(values.bundle);
const exe = process.platform === 'win32' ? '.exe' : '';
const desktop = join(bundle, `coy-desktop${exe}`);
assert(statSync(desktop).isFile(), `missing ${desktop}`);
// On Windows also what listens for phones (docs/adr/0051).
for (const name of ['coyd', 'coy', 'coy-askpass', ...(exe ? ['coy-port'] : [])])
  assert(statSync(join(bundle, 'core', `${name}${exe}`)).isFile(), `missing core/${name}${exe}`);
// The add-on that the core gives to the person's own browsers (docs/adr/0056).
for (const browser of ['chrome', 'firefox']) {
  const { version } = JSON.parse(readFileSync(join(bundle, 'core', 'browser-extension', browser, 'manifest.json')));
  assert.match(version, /^\d+\.\d+\.\d+$/, `the add-on for ${browser} says ${version}`);
}
// The licences ask for these beside the program: the crates' notices, and the fonts' licence with their copyright lines.
for (const name of ['LICENSE', 'NOTICE.md', 'licenses/rust-crates-NOTICE.txt', 'licenses/desktop-fonts-OFL-1.1.txt'])
  assert(statSync(join(bundle, name)).size > 0, `empty ${name}`);

// The desktop's own limit is 120 s (smoke.rs); this one only catches a program that never starts.
const LIMIT_MS = 180_000;

/** Runs the desktop's smoke check; resolves with its exit status and what it wrote. */
async function smoke(paths) {
  // The verdict also goes to a file: a release build on Windows is a window program and may have no stderr to read.
  const report = join(paths.root, 'smoke-report.txt');
  const env = isolatedEnv(paths, {
    COY_DAEMON_SKIP_MEMORY: '1',
    COY_DESKTOP_LOG: 'info',
    COY_DESKTOP_SMOKE_REPORT: report,
  });
  const [command, args] =
    process.platform === 'linux'
      ? ['xvfb-run', ['-a', '-s', '-screen 0 1920x1080x24', desktop, '--smoke']]
      : [desktop, ['--smoke']];
  // Both streams: xvfb-run sends the program's stderr to its stdout.
  const child = spawn(command, args, { env, cwd: paths.root, windowsHide: false, stdio: ['ignore', 'pipe', 'pipe'] });
  let said = '';
  for (const stream of [child.stdout, child.stderr]) {
    stream.setEncoding('utf8').on('data', (chunk) => {
      process.stderr.write(chunk);
      said = (said + chunk).slice(-8192);
    });
  }
  const exited = once(child, 'close');
  const timer = delay(LIMIT_MS, 'timeout', { ref: false });
  const outcome = await Promise.race([exited, timer]);
  if (outcome === 'timeout') {
    child.kill('SIGKILL');
    await exited.catch(() => {});
    return { code: null, said };
  }
  if (existsSync(report)) said += readFileSync(report, 'utf8');
  return { code: outcome[0], said };
}

/** Stops the core the desktop started, as the core's own clients do, and waits until its process is gone. */
async function stopCore(paths) {
  const file = join(paths.runtimeRoot, 'daemon.json');
  if (!existsSync(file)) return 'no core was left running';
  const doc = JSON.parse(readFileSync(file, 'utf8'));
  const running = () => {
    try {
      process.kill(doc.pid, 0);
      return true;
    } catch {
      return false;
    }
  };
  if (!running()) return 'the core had already ended';
  const stop = await fetch(`http://127.0.0.1:${doc.core.control.port}/mgmt/stop`, {
    method: 'POST',
    headers: { Authorization: `Bearer ${doc.endpoints.session.token}`, 'Content-Type': 'application/json' },
    body: JSON.stringify({ mode: 'whenIdle', reason: 'quit' }),
    signal: AbortSignal.timeout(15_000),
  });
  assert(stop.ok, `stop: HTTP ${stop.status}`);
  for (let waited = 0; running(); waited += 100) {
    if (waited >= 15_000) {
      process.kill(doc.pid, 'SIGKILL');
      throw new Error(`the core (pid ${doc.pid}) did not stop within 15 s`);
    }
    await delay(100);
  }
  return `the core it started (pid ${doc.pid}) stopped`;
}

const root = mkdtempSync(join(tmpdir(), 'coy-bundle-'));
const paths = isolatedPaths(root);
let failure;
try {
  for (const dir of [paths.runtimeRoot, paths.home, paths.appData, paths.localAppData, paths.tmp])
    mkdirSync(dir, { recursive: true });
  const { code, said } = await smoke(paths);
  if (code !== 0)
    failure = new Error(`coy-desktop --smoke ended with ${code ?? `no exit within ${LIMIT_MS / 1000} s`}`);
  else
    assert.match(
      said,
      /coy-desktop --smoke: the core accepted this desktop/,
      'the desktop did not report a ready link'
    );
} catch (error) {
  failure = error;
} finally {
  try {
    console.log(await stopCore(paths));
  } catch (error) {
    failure ??= error;
  }
  rmSync(root, { recursive: true, force: true, maxRetries: 5 });
}
if (failure) throw failure;
console.log('desktop bundle OK: coy-desktop started core/coyd and the core accepted it');
