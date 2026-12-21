// Runs Coy beside a running Mixdog and proves from a system-call trace that Coy's whole process tree touches neither
// Mixdog's data folder nor its discovery folder and never connects to its daemon (ADR 0007). Linux only (strace).
//
//   node scripts/brand/coexistence.mjs --mixdog <folder holding mixdogd> [--coy <folder holding coy, coyd, coy-askpass>]
//
// Any build from before the rename stands in for Mixdog; --coy defaults to native/core/target/debug. The fake home and
// temp folders are made under the system temp folder and removed afterwards; only the trace is kept, for inspection.
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { chmodSync, copyFileSync, existsSync, linkSync, writeFileSync, mkdirSync, mkdtempSync, readFileSync, readlinkSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';

const args = process.argv.slice(2);
const option = (flag) => {
  const at = args.indexOf(flag);
  return at < 0 ? undefined : args[at + 1];
};
const mixdogDir = option('--mixdog');
if (!mixdogDir) throw new Error('Usage: node scripts/brand/coexistence.mjs --mixdog <folder holding mixdogd> [--coy <folder>]');
const coyDir = resolve(option('--coy') ?? 'native/core/target/debug');
const root = mkdtempSync(join(tmpdir(), 'coy-coexist-'));
// A fresh profile needs a route to open the REPL. No model request is made.
const env = { COY_DISABLE_PROVIDER_WARMUP: '1', COY_DISABLE_MODEL_CATALOG_WARMUP: '1', SHELL: '/bin/bash', PATH: '/usr/bin:/bin', LANG: 'C.UTF-8' };
for (const key of ['HOME', 'TMPDIR', 'XDG_DATA_HOME', 'XDG_STATE_HOME', 'XDG_CACHE_HOME', 'XDG_CONFIG_HOME', 'XDG_RUNTIME_DIR']) {
  env[key] = join(root, key);
  mkdirSync(env[key], { mode: 0o700 });
}
env.USERPROFILE = env.HOME;
const options = { cwd: root, env, stdio: ['pipe', 'pipe', 'pipe'] };
// Coy runs in a project inside the home folder, as most projects are: walking up from it for a project's folder reaches the
// home folder, where `.mixdog` is Mixdog's data folder and must not be read as a project's.
const project = join(env.HOME, 'work', 'proj');
mkdirSync(project, { recursive: true });
const log = join(root, 'trace');
// Each daemon requires a runtime manifest beside its executable, so the programs are staged in a folder of their own:
// hard links where the file system allows them, copies elsewhere.
const bin = join(root, 'bin');
mkdirSync(bin);
const stage = (from, to) => {
  try {
    linkSync(from, to);
  } catch (error) {
    if (error.code !== 'EXDEV') throw error;
    copyFileSync(from, to);
    chmodSync(to, 0o755);
  }
};
const old = join(bin, 'mixdogd');
const cli = join(bin, 'coy');
stage(join(resolve(mixdogDir), 'mixdogd'), old);
for (const name of ['coy', 'coyd', 'coy-askpass']) stage(join(coyDir, name), join(bin, name));
writeFileSync(join(bin, 'js-runtime.json'), JSON.stringify({ program: process.execPath, packageRoot: resolve('.') }));
const runtime = (name) => join(env.TMPDIR, `${name}-${process.getuid()}`);
const data = (name) => join(env.HOME, `.${name}`);
const live = (pid, exe) => {
  try {
    return readlinkSync(`/proc/${pid}/exe`) === exe && !/^\d+ \(.*\) Z/.test(readFileSync(`/proc/${pid}/stat`, 'utf8'));
  } catch {
    return false;
  }
};
function record(name) {
  try {
    return JSON.parse(readFileSync(join(runtime(name), 'daemon.json'), 'utf8'));
  } catch {
    return null;
  }
}
async function wait(what, check) {
  const deadline = Date.now() + 45000;
  do {
    const result = check();
    if (result) return result;
    await delay(100);
  } while (Date.now() < deadline);
  throw new Error(`Timed out: ${what}`);
}
async function stop(pid, exe) {
  if (!live(pid, exe)) return;
  process.kill(pid, 'SIGTERM');
  for (let i = 0; i < 100 && live(pid, exe); i++) await delay(100);
  if (live(pid, exe)) process.kill(pid, 'SIGKILL');
  await wait(`stop ${pid}`, () => !live(pid, exe));
}
let tracer, ended, output = '', error = '';
const daemon = spawn(old, ['serve'], options);
daemon.stderr.on('data', (s) => { error += s; });
daemon.stdout.resume();
const daemonExe = `${cli}d`;
try {
  const serving = (name, child) => wait(`${name} discovery`, () => {
    assert.equal(child.exitCode, null, `${name} exited: ${error.slice(-500)}`);
    const row = record(name);
    return row?.core?.state === 'serving' && existsSync(data(name)) && row;
  });
  const upstream = await serving('mixdog', daemon);
  assert.equal(upstream.pid, daemon.pid);
  assert(live(upstream.pid, old));
  const ports = [upstream.core.rpc.port, upstream.core.control.port, upstream.endpoints.session.port];
  assert(ports.every((port) => Number.isInteger(port) && port > 0));
  tracer = spawn('strace', ['-f', '-s', '4096', '-e', 'trace=%file,%network,%process', '-o', log, cli, '--plain', '--provider', 'openai', '--model', 'local-placeholder'], { ...options, cwd: project });
  ended = once(tracer, 'close');
  tracer.stdout.on('data', (s) => { output += s; });
  tracer.stderr.on('data', (s) => { error += s; });
  tracer.stdin.end('/help\n/quit\n');
  const own = await serving('coy', tracer);
  assert(live(own.pid, daemonExe));
  await wait('successful CLI exit', () => {
    const trace = readFileSync(log, 'utf8');
    const pid = trace.split(' ', 1)[0];
    const exit = trace.split('\n').find((line) => line.startsWith(`${pid} `) && line.includes('+++ exited with'));
    if (!exit) return false;
    assert(exit.includes('exited with 0'), `${exit}: ${error.slice(-500)}`);
    return true;
  });
  await stop(own.pid, daemonExe);
  await wait('tracer completion', () => tracer.exitCode !== null);
  assert.equal((await ended)[0], 0, error.slice(-500));
  assert(output.includes('Slash commands (plain REPL)'));
  const trace = readFileSync(log, 'utf8');
  assert(trace.includes(`execve("${daemonExe}"`));
  for (const path of [data('coy'), runtime('coy')]) assert(trace.includes(path), `missing path: ${path}`);
  for (const path of [data('mixdog'), runtime('mixdog')]) assert(!trace.includes(path), `unexpected path: ${path}`);
  const connects = trace.split('\n').filter((line) => line.includes('connect('));
  const contacted = (port) => connects.some((line) => line.includes(`htons(${port})`));
  assert(contacted(own.core.rpc.port), 'no connection to Coy RPC');
  assert(!ports.some(contacted), 'connection to Mixdog');
  assert(live(upstream.pid, old));
  console.log(`Mixdog ${upstream.pid} serving on ${[...new Set(ports)]}, still alive; Coy ${own.pid} served RPC on ${own.core.rpc.port}.`);
  console.log(`CLI /help and /quit passed. Both Coy paths present; zero Mixdog paths and zero connections to Mixdog. Trace: ${log}`);
} finally {
  await stop(record('coy')?.pid, daemonExe);
  await stop(daemon.pid, old);
  if (tracer && tracer.exitCode === null) tracer.kill('SIGINT');
  for (const path of new Set([bin, ...Object.values(env)])) {
    if (path.startsWith(`${root}/`)) rmSync(path, { recursive: true, force: true });
  }
}
