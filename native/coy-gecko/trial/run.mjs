#!/usr/bin/env node
// Runs the trial once and says what it found: node run.mjs --gecko <folder> --out <folder> --what measure[,sites] [--urls "<url> …"]
// [--around <program>] [--how fence|unmarked|named|low] [--scale 2] [--seconds 90] [--log <MOZ_LOG>]
import { execFileSync, spawn, spawnSync } from 'node:child_process';
import { cpSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { dirname, extname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';

const text = { type: 'string' };
const { values: asked } = parseArgs({
  options: { gecko: text, out: text, what: text, urls: text, around: text, how: text, scale: text, seconds: text, log: text, look: text },
});
const here = dirname(fileURLToPath(import.meta.url));
const windows = process.platform === 'win32';
const kinds = { '.html': 'text/html; charset=utf-8', '.mp4': 'video/mp4' };
const rows = Array.from({ length: 1500 }, (_, i) => `<p style="margin:4px;background:hsl(${(i * 7) % 360},60%,85%)">줄 ${i}: 다람쥐 헌 쳇바퀴에 타고파 ${i * i}</p>`);
const made = {
  '/still.html': '<!doctype html><meta charset="utf-8"><title>still</title><h1>still</h1>',
  '/long.html': `<!doctype html><meta charset="utf-8"><title>long</title><body style="font:16px sans-serif">${rows.join('')}`,
};
const server = createServer((request, response) => {
  const path = new URL(request.url, 'http://here').pathname;
  const file = join(here, 'www', path.slice(1));
  if (!made[path] && (!/^\/\w+\.\w+$/.test(path) || !existsSync(file))) return response.writeHead(404).end();
  const body = made[path] ? Buffer.from(made[path]) : readFileSync(file);
  const range = /^bytes=(\d+)-(\d*)$/.exec(request.headers.range ?? '');
  const head = { 'content-type': kinds[extname(path)], 'accept-ranges': 'bytes' };
  if (!range) return response.writeHead(200, { ...head, 'content-length': body.length }).end(body);
  const [from, to] = [Number(range[1]), range[2] ? Number(range[2]) : body.length - 1];
  const part = body.subarray(from, to + 1);
  return response.writeHead(206, { ...head, 'content-length': part.length, 'content-range': `bytes ${from}-${to}/${body.length}` }).end(part);
});
await new Promise((done) => server.listen(0, '127.0.0.1', done));

const base = mkdtempSync(join(tmpdir(), 'coy-gecko-'));
const place = (name) => join(base, name);
for (const name of ['profile', 'frames', 'picked', 'home']) mkdirSync(place(name));
// The app lies where the program does: that folder is open to the engine on both systems.
const gecko = resolve(asked.gecko);
const app = join(gecko, 'coy-trial');
rmSync(app, { recursive: true, force: true });
cpSync(join(here, 'app'), app, { recursive: true });
const settings = join(app, 'defaults', 'preferences', 'trial.js');
if (asked.scale) writeFileSync(settings, `${readFileSync(settings, 'utf8')}pref("layout.css.devPixelsPerPx", "${asked.scale}");\n`);

const program = join(gecko, windows ? 'firefox.exe' : 'firefox-bin');
const line = ['-app', join(app, 'application.ini'), '-no-remote', '-profile', place('profile')];
const start = asked.around ? [asked.around, ...(windows ? [asked.how ?? 'fence', place('profile')] : []), program, ...line] : [program, ...line];
const own = {
  MOZ_HEADLESS: '1',
  MOZ_HEADLESS_WIDTH: '1280',
  MOZ_HEADLESS_HEIGHT: '800',
  MOZ_CRASHREPORTER_DISABLE: '1',
  TRIAL_WHAT: asked.what ?? 'measure',
  TRIAL_URLS: asked.urls ?? '',
  TRIAL_AT: `http://127.0.0.1:${server.address().port}/`,
  TRIAL_OUT: place('frames'),
  TRIAL_REVERT: asked.around && windows ? '1' : '',
  TRIAL_CA: process.env.TRIAL_CA ?? '',
  TRIAL_PROXY: process.env.TRIAL_PROXY ?? '',
  ...(asked.log ? { MOZ_LOG: asked.log, MOZ_LOG_FILE: join(place('frames'), 'log'), MOZ_SANDBOX_LOGGING: '1' } : {}),
  ...(windows ? { TEMP: place('frames'), TMP: place('frames') } : { HOME: place('home'), TMPDIR: place('frames') }),
};
let said = '';
const child = spawn(start[0], start.slice(1), { env: { ...process.env, ...own }, stdio: ['ignore', 'pipe', 'pipe'] });
for (const stream of [child.stdout, child.stderr]) stream.on('data', (data) => (said += data));
// The processes of Gecko while it works, and what holds each of them.
let held = [];
const look = setTimeout(() => {
  try {
    held = windows ? onWindows() : onLinux();
  } catch (error) {
    held = [String(error)];
  }
}, 12_000);
function onWindows() {
  const list = 'Get-CimInstance Win32_Process -Filter "Name=\'firefox.exe\'" | ForEach-Object { "$($_.ProcessId) from $($_.ParentProcessId) $($_.CommandLine)" }';
  const lines = execFileSync('powershell', ['-NoProfile', '-Command', list], { encoding: 'utf8' }).split(/\r?\n/).filter(Boolean);
  if (!lines.length) return ['none'];
  const seen = asked.look ? spawnSync(asked.look, ['held', ...lines.map((line) => line.split(' ')[0])], { encoding: 'utf8' }).stderr : '';
  return [...lines.map((line) => line.replace(/-(app|profile) \S+/g, '').slice(0, 230)), ...seen.split(/\r?\n/).filter(Boolean)];
}
function onLinux() {
  const of = (process, what) => readFileSync(`/proc/${process}/${what}`, 'utf8');
  const ours = readdirSync('/proc').filter((name) => /^\d+$/.test(name) && existsSync(`/proc/${name}/cmdline`) && of(name, 'cmdline').includes(place('profile')));
  return ours.map((process) => `${process} ${of(process, 'comm').trim()} ${(of(process, 'status').match(/^Seccomp_filters:.*$/m) ?? [''])[0].replace(/\s+/, ' ')}`);
}
const patience = setTimeout(() => child.kill('SIGKILL'), Number(asked.seconds ?? 90) * 1000);
const code = await new Promise((done) => {
  child.on('error', (error) => done(String(error)));
  child.on('close', (code, signal) => done(code ?? signal));
});
clearTimeout(patience);
clearTimeout(look);
server.close();
const kept = join(place('frames'), 'said.txt');
const facts = existsSync(kept) ? readFileSync(kept, 'utf8').split('\n') : [...said.matchAll(/^TRIAL (.*)$/gm)].map((match) => match[1].trim());
console.log(`ended with ${code}`);
for (const fact of facts) console.log(fact.slice(0, 700));
for (const one of held) console.log(`held ${one}`);
const rest = new Map();
for (const other of said.split(/\r?\n/).filter((one) => one && !one.startsWith('TRIAL'))) rest.set(other, (rest.get(other) ?? 0) + 1);
console.log('---');
for (const [other, times] of [...rest].filter(([one]) => /sandbox|fence|exited|crash|WARN|denied|fail/i.test(one)).slice(0, 25)) console.log(`${times}x ${other.slice(0, 260)}`);
mkdirSync(asked.out, { recursive: true });
cpSync(place('frames'), asked.out, { recursive: true });
writeFileSync(join(asked.out, 'all.log'), said);
rmSync(base, { recursive: true, force: true });
process.exitCode = facts.some((fact) => fact.startsWith('["end"')) && !facts.some((fact) => fact.startsWith('["error"')) ? 0 : 1;
