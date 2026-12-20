import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';

import { contentHash, makeRecord, integrityProblems, EVIDENCE_VERSION } from './evidence.mjs';
import { exceptionProblems } from './exceptions.mjs';
import { idKey } from './ids.mjs';
import { loadPlan, planProblems } from './plan.mjs';
import { packagesByName, parseJunit, targetOfBinaryId, junitRecords } from './adapters.mjs';
import { invocationRecords, runIgnoredMode } from '../run-nextest.mjs';
import { doctestRecords } from '../run-doctest.mjs';
import { parseToml } from './toml-lite.mjs';

const SHA = 'f'.repeat(40);
const RUN = {
  sha: SHA,
  runId: '7',
  attempt: '1',
  repository: 'o/r',
  workflow: 'o/r/.github/workflows/ci.yml@refs/heads/main',
};
// a spawned runner reads the commit from the git repository it starts in, never from the environment it inherits
const CLEAN_ENV = () =>
  Object.fromEntries(
    Object.entries(process.env).filter(
      ([key]) => !/^(?:GIT_DIR|GIT_WORK_TREE|GIT_INDEX_FILE|NODE_TEST_CONTEXT)$/.test(key)
    )
  );
function gitRepo(dir) {
  const git = (...args) =>
    spawnSync('git', ['-c', 'user.name=t', '-c', 'user.email=t@t', ...args], {
      cwd: dir,
      encoding: 'utf8',
      env: CLEAN_ENV(),
    });
  git('init', '-q');
  git('commit', '-q', '--allow-empty', '-m', 'x');
  return { git, head: git('rev-parse', 'HEAD').stdout.trim() };
}

const NODE_FILE = `import test, { describe, it } from 'node:test';
describe('outer', () => { it('a', () => {}); it('b', () => {}); });
test('top', () => {});
`;
const pass = (id) => ({ kind: 'case', id, status: 'pass' });
const node = (file, ...path) => ['node', file, ...path];

test("receipt identities are validated by producer, family and kind: a case must carry the runner's case component", () => {
  const make = (producer, records) => {
    const made = records.map((record, seq) => makeRecord(seq, record));
    return {
      v: EVIDENCE_VERSION,
      id: 'x',
      kind: producer,
      platform: 'linux',
      complete: true,
      exitCode: 0,
      envelope: {
        repository: 'o/r',
        sha: 'a'.repeat(40),
        workflow: 'w',
        runId: '1',
        attempt: '1',
        leg: 'linux/node/1of1',
        os: 'linux',
        slot: 'root',
        parentSlot: null,
        parentInvocation: null,
        producer,
      },
      records: made,
      trailer: { recordCount: made.length, contentHash: contentHash(made) },
    };
  };
  assert.deepEqual(integrityProblems(make('node', [pass(node('src/a.test.mjs', 'case'))])), []);
  assert.match(
    integrityProblems(make('node', [pass(['node', 'src/a.test.mjs'])])).join('\n'),
    /does not carry the runner's case component/
  );
  assert.match(
    integrityProblems(make('node', [pass(['rust', 'c/Cargo.toml', 'lib', 'c', 'x'])])).join('\n'),
    /is not a node identity/
  );
  assert.match(
    integrityProblems(make('nextest', [pass(['rust', 'c/Cargo.toml', 'lib', 'c'])])).join('\n'),
    /does not carry the runner's case component/
  );
  assert.match(integrityProblems(make('shell', [pass(['shell', 'd/x.test.sh'])])).join('\n'), /does not carry/);
  assert.match(
    integrityProblems(make('unittest', [pass(['python', 'p/test_a.py', 'C'])])).join('\n'),
    /does not carry/
  );
});

test('the real plan and the real exception list are valid: every replacement names a declared obligation, every Node tuple a tracked file', () => {
  const plan = loadPlan();
  assert.deepEqual(planProblems(plan), []);
  const list = JSON.parse(readFileSync(new URL('./exceptions.json', import.meta.url), 'utf8'));
  assert.deepEqual(exceptionProblems(list, plan), []);
  const oses = new Set(['linux', 'windows']);
  for (const entry of list.exceptions)
    assert.ok(oses.has(entry.platform), `${idKey(entry.id)} names ${entry.platform}`);
  const root = fileURLToPath(new URL('../../../', import.meta.url));
  for (const entry of list.exceptions.filter((tuple) => tuple.id[0] === 'node'))
    assert.ok(existsSync(join(root, entry.id[1])), `${idKey(entry.id)} names a file that is not there`);
});

test('a package with no test target shares its name without an error; two with test targets do not', () => {
  const files = {
    'core/crates/tool/Cargo.toml':
      '[package]\nname = "tool"\n\n[lib]\npath = "../../../tool/src/lib.rs"\ntest = false\n',
    'tool/Cargo.toml': '[package]\nname = "tool"\n',
    'tool/src/lib.rs': '',
  };
  const of = (given) => packagesByName(Object.keys(given).sort(), (path) => given[path]);
  const mirrored = of(files);
  assert.deepEqual([mirrored.errors, mirrored.byName.get('tool').manifest], [[], 'tool/Cargo.toml']);
  const twice = of({
    ...files,
    'core/crates/tool/Cargo.toml': '[package]\nname = "tool"\n',
    'core/crates/tool/src/lib.rs': '',
  });
  assert.deepEqual(
    twice.errors.map((error) => error.code),
    ['duplicate-package']
  );
});

test('Rust ignore dispositions come from the invocation itself, and a deselection under --run-ignored is refused', () => {
  // nextest's own JUnit: a <skipped> testcase of a default run is an ignore disposition; under --run-ignored only it is a deselection
  const xml =
    '<testsuites><testsuite name="p"><testcase name="tests::manual" classname="p"><skipped/></testcase><testcase name="tests::one" classname="p"/></testsuite></testsuites>';
  const byName = new Map([['p', { manifest: 'crates/p/Cargo.toml', targets: [{ kind: 'lib', name: 'p' }] }]]);
  const ok = invocationRecords(xml, byName, ['--profile', 'ci', '--partition', 'slice:1/2']);
  assert.deepEqual([ok.problems, ok.records.map((record) => record.status)], [[], ['ignored', 'pass']]);
  assert.equal(invocationRecords(xml, byName, ['--profile', 'pg', '--run-ignored', 'only']).problems.length, 1);
  assert.equal(invocationRecords(xml, byName, ['--run-ignored=all']).problems.length, 1);
  assert.equal(runIgnoredMode(['--no-tests=fail']), 'default');
});

test("doctests are the records of libtest's own lines for the package's lib target", () => {
  const records = doctestRecords(
    [
      'running 3 tests',
      'test src/a.rs - a (line 3) ... ok',
      'test src/a.rs - b (line 9) ... FAILED',
      'test src/a.rs - c (line 12) ... ignored',
      'test result: FAILED',
    ],
    'c/Cargo.toml',
    'c'
  );
  assert.deepEqual(
    records.map((record) => [record.id.slice(2), record.status]),
    [
      [['doctest', 'c', 'src/a.rs - a (line 3)'], 'pass'],
      [['doctest', 'c', 'src/a.rs - b (line 9)'], 'fail'],
      [['doctest', 'c', 'src/a.rs - c (line 12)'], 'ignored'],
    ]
  );
});

test('adapters: a nextest JUnit report becomes identified terminal records; a retry is a failure; binaries map to targets', () => {
  const xml = `<?xml version="1.0"?><testsuites><testsuite name="p"><testcase name="tests::one" classname="p"/>
    <testcase name="tests::bad" classname="p"><failure message="boom &amp; more"/></testcase>
    <testcase name="tests::flaky" classname="p::it"><flakyFailure message="x"/></testcase>
    <testcase name="tests::skipped" classname="p::bin/tool"><skipped message="ignored"/></testcase></testsuite></testsuites>`;
  assert.deepEqual(
    parseJunit(xml).map((found) => [found.name, found.status]),
    [
      ['tests::one', 'pass'],
      ['tests::bad', 'fail'],
      ['tests::flaky', 'retried'],
      ['tests::skipped', 'ignored'],
    ]
  );
  const byName = new Map([['p', { manifest: 'crates/p/Cargo.toml', targets: [{ kind: 'lib', name: 'p_lib' }] }]]);
  const records = junitRecords(xml, byName);
  assert.deepEqual(records[0].id, ['rust', 'crates/p/Cargo.toml', 'lib', 'p_lib', 'tests::one']);
  assert.deepEqual(records[2].id.slice(2, 4), ['test', 'it']);
  assert.equal(records[2].status, 'fail');
  assert.deepEqual(records[3].id.slice(2, 4), ['bin', 'tool']);
  assert.throws(() => targetOfBinaryId('p::example/demo', byName), /example or bench/);
  assert.throws(() => targetOfBinaryId('unknown', byName), /no tracked package/);
});

test('toml-lite reads the manifest subset and refuses the rest', () => {
  const toml = parseToml(
    '[package]\nname = "x"\nversion = "1.0.0" # comment\n[lib]\ntest = false\n[[bin]]\nname = "a"\n[[bin]]\nname = "b"\n[features]\ndefault = ["a", "b"]\n'
  );
  assert.equal(toml.package.name, 'x');
  assert.equal(toml.lib.test, false);
  assert.deepEqual(
    toml.bin.map((bin) => bin.name),
    ['a', 'b']
  );
  assert.deepEqual(toml.features.default, ['a', 'b']);
  assert.throws(() => parseToml('x = 2024-01-01T00:00:00Z'), /unsupported value/);
});

test('the node reporter records suites and cases with full ancestry, drops the synthetic file event, and expands to nothing without a trailer lie', () => {
  const dir = mkdtempSync(join(tmpdir(), 'reporter-'));
  try {
    mkdirSync(join(dir, 'x'));
    writeFileSync(
      join(dir, 'x', 'a.test.mjs'),
      `${NODE_FILE}describe.skip('gone', () => { it('hidden', () => {}); });\n`
    );
    writeFileSync(join(dir, 'x', 'empty.test.mjs'), 'export {};\n');
    const receipt = join(dir, 'r.json');
    const { head } = gitRepo(dir);
    const result = spawnSync(
      process.execPath,
      [
        fileURLToPath(new URL('../node-runner.mjs', import.meta.url)),
        join(dir, 'x', 'a.test.mjs'),
        join(dir, 'x', 'empty.test.mjs'),
      ],
      {
        cwd: dir,
        encoding: 'utf8',
        env: {
          ...CLEAN_ENV(),
          MIXDOG_RECEIPT: receipt,
          MIXDOG_LEG: 'linux/node/1of1',
          GITHUB_REPOSITORY: RUN.repository,
          GITHUB_WORKFLOW_REF: RUN.workflow,
          GITHUB_RUN_ID: '7',
          GITHUB_RUN_ATTEMPT: '1',
        },
      }
    );
    assert.equal(result.status, 0, result.stdout + result.stderr);
    const { records, envelope, trailer } = JSON.parse(readFileSync(receipt, 'utf8'));
    const summary = records.map((record) => `${record.kind}:${record.status}:${record.id.slice(2).join('/')}`).sort();
    assert.deepEqual(summary, [
      'case:pass:outer/a',
      'case:pass:outer/b',
      'case:pass:top',
      'suite:pass:outer',
      'suite:skip:gone',
    ]);
    assert.equal(
      records.every((record) => record.id[1].endsWith('a.test.mjs')),
      true,
      'the empty file leaves no record'
    );
    assert.deepEqual(
      [envelope.leg, envelope.sha, envelope.slot, trailer.recordCount],
      ['linux/node/1of1', head, 'root', records.length]
    );
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
