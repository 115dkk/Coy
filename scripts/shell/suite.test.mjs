import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdtempSync, readFileSync, readdirSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import test from 'node:test';
import { compare, difference, fails, options, table } from './suite.mjs';

const good = { status: 0, stdout: 'one\ntwo\n', stderr: '' };
const bad = { ...good, status: 7 };
const id = 'cases/one';
const report = (name, cases, optional = false) => ({ name, cases, optional, skipped: [] });

test('keep the order of shells and tool folders, including spaces and drive letters', () => {
  const exe = 'C:\\Program Files\\Git\\bin\\bash.exe';
  const parsed = options([
    '--shell',
    `?git=${exe},tools,한 글`,
    '--shell',
    'new=./bash',
    '--reference',
    'git',
    '--json',
    'out',
  ]);
  assert.deepEqual(parsed, {
    shells: [
      { name: 'git', optional: true, exe: resolve(exe), folders: [resolve('tools'), resolve('한 글')] },
      { name: 'new', optional: false, exe: resolve('bash'), folders: [] },
    ],
    reference: 'git',
    json: 'out',
  });
});

test('reject empty paths, duplicate names, unknown references and candidate recordings', () => {
  for (const spec of ['', 'bash', '=bad', '?=bad', 'a=,tools', 'a=b,']) assert.throws(() => options(['--shell', spec]));
  assert.throws(() => options(['--shell', 'a=b', '--shell', '?a=c']));
  assert.throws(() => options(['--shell', 'a=b', '--reference', 'b']));
  assert.throws(() => options(['--record', '--shell', 'a=b']));
});

test('show the first different line, including a missing newline, or an exit status', () => {
  assert.equal(difference(good, good), '');
  assert.equal(difference(good, { ...good, stdout: 'one\n한글\nthree' }), 'stdout:2 wanted "two", got "한글"');
  assert.equal(difference(good, { ...good, stdout: 'one\ntwo' }), 'stdout:3 wanted "", got <end>');
  assert.match(difference(good, { ...good, stderr: 'why' }), /stderr:1.*why/);
  assert.equal(difference(good, bad), 'exit: wanted 0, got 7');
  assert.match(difference(good, { ...bad, stdout: '', status: 'timeout after 25 s' }), /timeout after 25 s/);
  const prefix = 'x'.repeat(120);
  assert.match(difference({ ...good, stdout: `${prefix}a` }, { ...good, stdout: `${prefix}b` }), /a", got .*b"/);
  assert.match(difference({ ...good, stdout: 'ok\n' }, { ...bad, stdout: '', stderr: 'argv: got x' }), /argv: got x/);
});

test('a match on only one run is flaky and fails the gate', () => {
  for (const runs of [
    [bad, good],
    [good, bad],
    [bad, { ...bad, stderr: 'different' }],
  ]) {
    const result = compare(id, good, runs);
    assert.equal(result.result, 'flaky');
    assert.equal(fails([report('new', [result])]), true);
  }
});

test('optional and explained failures stay visible without masking another failure', () => {
  const known = { [id]: 'missing feature' };
  const explained = compare(id, good, [bad, bad], known);
  const required = compare(id, good, [bad, bad], { [id]: ' ' });
  const fixed = compare(id, good, [good, good], known);
  const reports = [report('ref', [fixed]), report('trial', [required], true), report('new', [explained])];
  assert.equal(fails(reports), false);
  assert.equal(fails([...reports, report('other', [required])]), true);
  const output = table(reports, 'ref');
  assert.match(output, /ref\t1\t0\t0\t0/);
  assert.match(output, /\?trial\t0\t1\t0\t0/);
  assert.match(output, /ref: passed.*wanted 0, got 7/);
  assert.match(output, /known: missing feature/);
  assert.match(output, /now passes: missing feature/);
});

// The recordings are those of Bash 5.2 and jq 1.7 (Ubuntu 24.04). An older runner says some errors in other words; the workflow `shell` has the
// right one.
function older() {
  if (process.platform !== 'linux') return 'not Linux';
  const version = (program) =>
    /(\d+)\.(\d+)/.exec(spawnSync(program, ['--version'], { encoding: 'utf8' }).stdout ?? '');
  const [bash, jq] = [version('/bin/bash'), version('jq')].map((found) =>
    found ? found[1] * 100 + Number(found[2]) : 0
  );
  return bash < 502 || jq < 107 ? `Bash ${bash}, jq ${jq}` : false;
}

test('the system Bash matches every recording twice', { skip: older() }, (t) => {
  const dir = mkdtempSync(join(tmpdir(), 'suite '));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const json = join(dir, 'results.json');
  const run = spawnSync(
    process.execPath,
    [join(import.meta.dirname, 'suite.mjs'), '--shell', 'bash=/bin/bash', '--json', json],
    {
      encoding: 'utf8',
      env: { ...process.env, BASH_ENV: '/definitely/missing', B: 'not exported to cases' },
    }
  );
  assert.equal(run.status, 0, run.stdout + run.stderr);
  const [bash] = JSON.parse(readFileSync(json, 'utf8')).reports;
  const files = readdirSync(join(import.meta.dirname, 'cases'))
    .filter((f) => f.endsWith('.sh'))
    .sort();
  assert.ok(files.length >= 44);
  assert.deepEqual(
    bash.cases.map((c) => `${c.id}.sh`),
    files.map((file) => `cases/${file}`)
  );
  assert.deepEqual(bash.skipped, []);
  for (const c of bash.cases) {
    assert.equal(c.runs.length, 2);
    assert.equal(c.result, 'passed', `${c.id}: ${c.detail}`);
  }
  for (const key of ['startMs', 'externalMs', 'pipelineMs']) assert.ok(Number.isFinite(bash.timing[key]), key);
});
