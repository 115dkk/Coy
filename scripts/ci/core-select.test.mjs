import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync, realpathSync, lstatSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname, relative } from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';

import { parse } from 'yaml';

import { DEV_BUILD, devTestSources, readWorkspace, SYSTEMS, selectCore, TESTS_PER_LEG } from './core-select.mjs';
import { INPUT_READERS, TEST_PROGRAMS } from './core-inputs.mjs';
import { devStoreProblem } from './dev-store.mjs';

const REPOSITORY = fileURLToPath(new URL('../..', import.meta.url));
const root = realpathSync(mkdtempSync(join(tmpdir(), 'core-select-')));
test.after(() => {
  assert.equal(realpathSync(dirname(root)), realpathSync(tmpdir()));
  assert.equal(lstatSync(root).isSymbolicLink(), false);
  rmSync(root, { recursive: true, force: true });
});

function file(path, text) {
  const full = join(root, path);
  assert.ok(!relative(root, full).startsWith('..'));
  mkdirSync(join(full, '..'), { recursive: true });
  writeFileSync(full, text);
}
const tests = (n) => Array.from({ length: n }, (_, i) => `#[test]\nfn t${i}() {}\n`).join('');
const crate = (name, deps = []) => ({
  name,
  manifest_path: join(root, 'native/core/crates', name, 'Cargo.toml'),
  dependencies: deps.map((dep) => ({ name: dep })),
  targets: name === 'fixture' ? [{ kind: ['test'], 'required-features': ['test-support'] }] : [],
});
const metadata = {
  packages: [
    crate('alpha'),
    crate('beta', ['alpha']),
    crate('gamma', ['beta', 'serde']),
    crate('delta'),
    crate('mixdog-workspace-hack'),
  ],
};
file('native/core/crates/alpha/src/lib.rs', tests(3));
file('native/core/crates/alpha/tests/it.rs', tests(2));
file('native/core/crates/beta/src/lib.rs', tests(1));
file('native/core/crates/beta/tests/wire.rs', 'let p = root.join("benchmarks").join("recorded").join("wire.json");\n');
file(
  'native/core/crates/gamma/src/lib.rs',
  'const RULES: &str = include_str!("../../../../../src/defaults/rules.json");\n'
);
file('native/core/crates/delta/src/lib.rs', '#[tokio::test]\nasync fn d() {}\n');
file(
  'native/core/crates/delta/src/fixtures_tests.rs',
  'let dir = base.join("fixtures/delta-set");\n#[test]\nfn f() {}\n'
);
file('native/core/crates/mixdog-workspace-hack/src/lib.rs', '');

const select = (changed, extra = {}) => selectCore({ root, changed, metadata, ...extra });
const packages = (result) => result.core_packages.split(' ').filter(Boolean);

test('a changed library selects its crate and every crate that depends on it, through the chain', () => {
  const result = select(['native/core/crates/alpha/src/lib.rs']);
  assert.equal(result.core_scope, 'packages');
  assert.deepEqual(packages(result), ['alpha', 'beta', 'gamma']);
  assert.equal(result.core_archive_args, '-p alpha -p beta -p gamma');
  assert.equal(result.core_filter, 'package(=alpha) | package(=beta) | package(=gamma)');
});

test('a changed leaf crate selects only itself', () => {
  assert.deepEqual(packages(select(['native/core/crates/gamma/src/lib.rs'])), ['gamma']);
});

test("a change to a crate's own test target tests that crate alone: no dependent compiles it", () => {
  assert.deepEqual(packages(select(['native/core/crates/alpha/tests/it.rs'])), ['alpha']);
  assert.deepEqual(packages(select(['native/core/crates/delta/src/fixtures_tests.rs'])), ['delta']);
});

test("a crate's manifest is not a test-only file: it reaches the crates above", () => {
  assert.deepEqual(packages(select(['native/core/crates/beta/Cargo.toml'])), ['beta', 'gamma']);
});

test('shared fixtures and product inputs select all even when a literal reader is known', () => {
  for (const path of [`native/core/${'fixtures'}/delta-set/golden.json`, 'src/defaults/rules.json'])
    assert.equal(select([path]).core_scope, 'all');
});

test('a core input selects the whole workspace, never nothing, while a listed reader of it is no crate of the workspace', () => {
  for (const path of [
    `native/core/${'fixtures'}/orphan/x.json`,
    'src/unread/file.mjs',
    'packages/protocol/src/index.ts',
  ]) {
    const result = select([path]);
    assert.equal(result.core_scope, 'all', path);
    assert.equal(result.core_archive_args, '--workspace');
    assert.equal(result.core_filter, 'all()');
    assert.equal(result.core_packages, '');
  }
});

test('an input with listed readers selects those crates, and the dependents of a crate whose build reads it', () => {
  const listed = [...new Set(INPUT_READERS.flatMap((entry) => [...(entry.product ?? []), ...(entry.tests ?? [])]))];
  const graph = {
    packages: [
      ...listed.map((name) => crate(name)),
      crate('above-services', ['mixdog-services']),
      crate('above-tui', ['mixdog-tui']),
    ],
  };
  for (const name of [...listed, 'above-services', 'above-tui']) file(`native/core/crates/${name}/src/lib.rs`, '');
  const pick = (changed) => select(changed, { metadata: graph });
  assert.deepEqual(packages(pick(['packages/protocol/src/index.ts'])), [
    'mixdog-app-protocol',
    'mixdog-cli',
    'mixdog-entry',
    'mixdog-office',
    'mixdog-tui',
  ]);
  const manifest = packages(pick(['src/runtime/memory/data/runtime-manifest.json']));
  assert.ok(manifest.includes('mixdog-services') && manifest.includes('above-services'), manifest.join(' '));
  assert.ok(!packages(pick(['src/runtime/shared/config.mjs'])).includes('mixdog-services'));
  assert.deepEqual(packages(pick(['package-lock.json'])), [
    'mixdog-cli',
    'mixdog-entry',
    'mixdog-office',
    'mixdog-tui',
  ]);
  // an input no entry names, beside one that is listed, still selects every crate
  assert.equal(pick(['packages/protocol/src/index.ts', 'scripts/rust-crates-notice.mjs']).core_scope, 'all');
});

test("the build's own inputs and the gate itself reach every crate", () => {
  for (const path of [
    'native/core/Cargo.lock',
    'native/core/Cargo.toml',
    'native/core/.config/nextest.toml',
    'native/core/.cargo/config.toml',
    'native/core/build-support/dev_only.rs',
    'native/core/crates/mixdog-workspace-hack/Cargo.toml',
    'rust-toolchain.toml',
    '.github/workflows/ci.yml',
    '.github/actions/install-nextest/action.yml',
    'scripts/ci/core-select.mjs',
  ]) {
    assert.equal(select([path]).core_scope, 'all', path);
  }
});

test('a Node test or benchmark file outside the crates selects no archive build', () => {
  for (const path of [
    'scripts/ci/core-select.test.mjs',
    'scripts/rust-core/example.test.mjs',
    'src/runtime/x.test.mjs',
    'benchmarks/token-lang/suite.json',
    'benchmarks/terminal-bench-2.1/harness/run.ps1',
    'benchmarks/token-lang/measure-exec.test.mjs',
    'benchmarks/terminal-bench-2.1/harness/tests/test_x.py',
  ])
    assert.equal(select([path]).core_build, false, path);
});

test('the standalone nextest config does not select workspace builds or tests', () => {
  const config = 'native/.config/nextest-standalone.toml';
  assert.equal(select([config]).core_build, false);
  assert.deepEqual(packages(select([config, 'native/core/crates/delta/src/lib.rs'])), ['delta']);
});

test('a path outside the core inputs selects no core job, on a partial run', () => {
  for (const path of [
    'docs/internal/plan.md',
    'apps/sample/src/app.tsx',
    'apps/sample/server.mjs',
    '.github/workflows/cache-prune.yml',
    '.github/workflows/release.yml',
    'scripts/ci/release-plan.mjs',
    'scripts/ci/release-publish.test.mjs',
    'CHANGELOG.md',
    'removed-shared-input.json',
  ]) {
    const result = select([path]);
    assert.equal(result.core_scope, 'none', path);
    assert.equal(result.core_build, false);
    assert.deepEqual(JSON.parse(result.core_systems), []);
  }
});

test('outside the full gate the core runs on Linux and Windows: the crates a change can affect, every crate for an input outside them', () => {
  for (const [path, scope] of [
    ['native/core/crates/delta/src/lib.rs', 'packages'],
    ['src/defaults/rules.json', 'all'],
    ['rust-toolchain.toml', 'all'],
  ]) {
    const result = select([path]);
    assert.equal(result.core_scope, scope, path);
    assert.deepEqual(JSON.parse(result.core_systems), ['linux', 'windows']);
    assert.equal(result.core_windows, true);
    assert.deepEqual(JSON.parse(result.lint_matrix).include, SYSTEMS);
    assert.deepEqual(JSON.parse(result.build_matrix_linux).include, [{ os: 'linux', runner: 'ubuntu-22.04' }]);
  }
  assert.deepEqual(packages(select(['native/core/crates/delta/src/lib.rs'])), ['delta']);
});

test('clippy and the plain compile run on both systems; doctests only for the doctest packages the selection holds', () => {
  file('native/core/crates/mixdog-core-api/src/lib.rs', '/// ```\n/// assert!(true);\n/// ```\npub fn f() {}\n');
  const withDoc = { packages: [...metadata.packages, crate('mixdog-core-api', ['alpha'])] };
  const lint = (result) => JSON.parse(result.lint_matrix).include.map((entry) => entry.os);
  assert.deepEqual(lint(select(['native/core/crates/delta/src/lib.rs'], { metadata: withDoc })), ['linux', 'windows']);
  assert.deepEqual(lint(select([], { all: true, metadata: withDoc })), ['linux', 'windows']);
  assert.deepEqual(lint(select(['docs/notes.md'], { metadata: withDoc })), []);
  assert.deepEqual(
    JSON.parse(select(['native/core/crates/delta/src/lib.rs'], { metadata: withDoc }).core_doctests),
    []
  );
  assert.deepEqual(JSON.parse(select(['native/core/crates/alpha/src/lib.rs'], { metadata: withDoc }).core_doctests), [
    'mixdog-core-api',
  ]);
  assert.deepEqual(JSON.parse(select([], { all: true, metadata: withDoc }).core_doctests), ['mixdog-core-api']);
  rmSync(join(root, 'native/core/crates/mixdog-core-api'), { recursive: true });
});

test("a stored program's key moves with the inputs its build compiles, and with no other crate", () => {
  const where = realpathSync(mkdtempSync(join(tmpdir(), 'core-store-')));
  try {
    const member = (name, deps = []) => ({
      name,
      manifest_path: join(where, 'native/core/crates', name, 'Cargo.toml'),
      dependencies: deps.map(([dep, kind = null]) => ({ name: dep, kind })),
    });
    const meta = {
      packages: [
        member('mixdog-cli', [['alpha'], ['mixdog-mcp'], ['codegen', 'build'], ['probe', 'dev']]),
        member('alpha'),
        member('mixdog-mcp'),
        member('codegen'),
        member('probe'),
        member('named'),
        member('zeta'),
      ],
    };
    for (const crate of meta.packages) {
      const dir = join(where, 'native/core/crates', crate.name, 'src');
      mkdirSync(dir, { recursive: true });
      // a real reach into `named`; `zeta` only named in a comment and a string
      const cli =
        '// like native/core/crates/zeta\nconst PAGE: &str = include_str!("../../named/page.html");\nconst NAME: &str = "crates/zeta";\n' +
        'const MANIFEST: &str = include_str!("../../../../../src/runtime/manifest.json");\n';
      writeFileSync(join(dir, 'lib.rs'), crate.name === 'mixdog-cli' ? cli : '');
    }
    // a reach from a test file the program's build does not compile
    mkdirSync(join(where, 'native/core/crates/alpha/tests'), { recursive: true });
    writeFileSync(join(where, 'native/core/crates/alpha/tests/it.rs'), '#[path = "../../zeta/src/lib.rs"] mod zeta;\n');
    // a crate outside the workspace (not in `cargo metadata`), built from a standalone tool's sources
    const write = (path, text) => {
      mkdirSync(join(where, path, '..'), { recursive: true });
      writeFileSync(join(where, path), text);
    };
    write('native/core/Cargo.toml', '[workspace.dependencies]\nshim = { path = "crates/shim" }\n');
    write('native/core/crates/mixdog-cli/Cargo.toml', '[dependencies]\nshim.workspace = true\n');
    write('native/core/crates/shim/Cargo.toml', '[lib]\npath = "../../../mixdog-tool/src/lib.rs"\n');
    write('native/core/crates/shim/build.rs', '');
    write('native/mixdog-tool/src/lib.rs', 'mod inner;\n');
    write('native/mixdog-tool/src/inner.rs', '');
    write('native/core/crates/alpha/src/exec/tests.rs', '#[test] fn local() {}');
    // a support module its crate's tests alone compile (#[cfg(test)]), and one the product compiles
    write('native/core/crates/alpha/src/lib.rs', 'mod voice;\n');
    write(
      'native/core/crates/alpha/src/voice/mod.rs',
      '#[cfg(test)]\nmod whisper_test_support;\nmod plain_test_support;\n'
    );
    write('native/core/crates/alpha/src/voice/whisper_test_support.rs', '');
    write('native/core/crates/alpha/src/voice/plain_test_support.rs', '');
    // an OUT_DIR include resolves to the crate root, so included() matches every file of mixdog-mcp
    write(
      'native/core/crates/mixdog-mcp/src/lib.rs',
      'include!(concat!(env!("OUT_DIR"), "/google_client.rs"));\n#[cfg(test)]\nmod client_test_support;\n'
    );
    write('native/core/crates/mixdog-mcp/src/client_test_support.rs', '');
    write('native/core/crates/mixdog-mcp/tests/it/main.rs', 'mod flow;\n');
    write('native/core/crates/mixdog-mcp/tests/it/flow.rs', '#[test] fn flow() {}');
    const files = [
      'native/core/Cargo.toml',
      'native/core/crates/mixdog-cli/Cargo.toml',
      'native/core/crates/shim/Cargo.toml',
      'native/core/crates/shim/build.rs',
      'native/mixdog-tool/src/lib.rs',
      'native/mixdog-tool/src/inner.rs',
      ...meta.packages.map((crate) => `native/core/crates/${crate.name}/src/lib.rs`),
      'native/core/crates/alpha/tests/it.rs',
      'native/core/crates/alpha/src/exec/tests.rs',
      'native/core/crates/alpha/src/voice/mod.rs',
      'native/core/crates/alpha/src/voice/whisper_test_support.rs',
      'native/core/crates/alpha/src/voice/plain_test_support.rs',
      'native/core/crates/mixdog-mcp/src/client_test_support.rs',
      'native/core/crates/mixdog-mcp/tests/it/main.rs',
      'native/core/crates/mixdog-mcp/tests/it/flow.rs',
      'native/core/Cargo.lock',
      'src/runtime/manifest.json',
      'src/runtime/unread.json',
      'scripts/ci/gate.mjs',
      'docs/notes.md',
    ];
    const stage = (changed = '') =>
      files.map((path, i) => `100644 ${(path === changed ? 'f' : String(i % 10)).repeat(40)} 0\t${path}`);
    const keys = (changed) => selectCore({ root: where, changed: [], metadata: meta, stage: stage(changed) });
    const base = keys();
    assert.match(base.store_key_mixdogd_dev, /^[a-f0-9]{40}$/);
    for (const path of [
      'native/core/crates/alpha/tests/it.rs',
      'native/core/crates/alpha/src/exec/tests.rs',
      'native/core/crates/alpha/src/voice/whisper_test_support.rs',
      'native/core/crates/mixdog-mcp/tests/it/main.rs',
      'native/core/crates/mixdog-mcp/tests/it/flow.rs',
    ]) {
      const edited = keys(path);
      assert.equal(edited.store_key_mixdogd_dev, base.store_key_mixdogd_dev, `dev controls rebuild for ${path}`);
    }
    for (const [path, why] of [
      [
        'native/core/crates/alpha/src/voice/plain_test_support.rs',
        'a test-named module outside #[cfg(test)] is product',
      ],
      [
        'native/core/crates/mixdog-mcp/src/client_test_support.rs',
        'an include!() that may read any file proves nothing',
      ],
    ])
      assert.notEqual(keys(path).store_key_mixdogd_dev, base.store_key_mixdogd_dev, why);
    // and a build that compiles the left-out module is not kept under the key
    const depInfo = (file) => () =>
      `coyd: ${['mixdog-cli/src/main.rs', file].map((path) => join(where, 'native/core/crates', path)).join(' ')}`;
    const left = devTestSources({ root: where, metadata: meta });
    assert.match(
      devStoreProblem(where, ['coyd'], depInfo('alpha/src/voice/whisper_test_support.rs'), left),
      /reads native\/core\/crates\/alpha\/src\/voice\/whisper_test_support\.rs/
    );
    assert.equal(devStoreProblem(where, ['coyd'], depInfo('alpha/src/voice/plain_test_support.rs'), left), null);
    for (const path of [
      'native/core/crates/alpha/src/lib.rs',
      'native/core/crates/codegen/src/lib.rs',
      'native/core/crates/named/src/lib.rs',
      'native/core/Cargo.lock',
      'src/runtime/manifest.json',
      'native/core/crates/shim/build.rs',
      'native/mixdog-tool/src/lib.rs',
      'native/mixdog-tool/src/inner.rs',
    ])
      assert.notEqual(keys(path).store_key_mixdogd_dev, base.store_key_mixdogd_dev, path);
    // a dev-dependency, a crate the build does not reach, a core input no compiled source reads, this gate's scripts
    for (const path of [
      'native/core/crates/probe/src/lib.rs',
      'native/core/crates/zeta/src/lib.rs',
      'src/runtime/unread.json',
      'scripts/ci/gate.mjs',
      'docs/notes.md',
    ])
      assert.equal(keys(path).store_key_mixdogd_dev, base.store_key_mixdogd_dev, path);
    assert.equal(select([]).store_key_mixdogd_dev, undefined, 'no key without the tracked files');
    // the build spec is in the key: a build given another profile, other features or another wrapper is another program
    for (const [field, value] of [
      ['profile', 'release'],
      ['features', ['extra']],
      ['wrapper', 'none'],
    ]) {
      const kept = DEV_BUILD[field];
      DEV_BUILD[field] = value;
      try {
        assert.notEqual(keys().store_key_mixdogd_dev, base.store_key_mixdogd_dev, field);
      } finally {
        DEV_BUILD[field] = kept;
      }
    }
  } finally {
    rmSync(where, { recursive: true, force: true });
  }
});

test('a dev key may omit test edits only when every cached program excludes those sources', () => {
  const rule = (...files) =>
    `program: ${files.map((file) => join(root, 'native/core/crates', file).replaceAll(' ', '\\ ')).join(' ')}`;
  const devTestSource = devTestSources({ root, metadata });
  const check = (extra) =>
    devStoreProblem(
      root,
      ['coyd', 'coy'],
      (name) => (name === 'coyd' ? rule('mixdog-cli/src/main.rs') : rule('mixdog-entry/src/main.rs', extra)),
      devTestSource
    );
  assert.equal(check('mixdog-core-session/src/session/tests.rs'), null);
  // session::tests' submodules are linked too: their contents stay keyed
  const linked = 'mixdog-core-session/src/session/tests/approvals.rs';
  assert.equal(check(linked), null);
  assert.equal(devTestSource(`native/core/crates/${linked}`), false);
  assert.equal(devTestSource('native/core/crates/alpha/tests/it.rs'), true);
  assert.equal(devTestSource('native/core/crates/unowned/tests/it.rs'), false, 'a file no crate owns stays keyed');
  assert.match(check('alpha/src/exec/tests.rs'), /coy reads native\/core\/crates\/alpha\/src\/exec\/tests\.rs/);
  assert.match(
    devStoreProblem(root, ['coyd'], () => '', devTestSource),
    /missing main source/
  );
});

test('the full gate tests every crate on Linux and Windows, and every lint leg uses a hosted runner', () => {
  const result = select([], { all: true });
  assert.equal(result.core_scope, 'all');
  assert.equal(result.core_tests, 3 + 2 + 1 + 1 + 1 + 0);
  assert.deepEqual(JSON.parse(result.core_systems), ['linux', 'windows']);
  assert.equal(result.core_windows, true);
  assert.deepEqual(JSON.parse(result.lint_matrix).include, [
    { os: 'linux', runner: 'ubuntu-22.04' },
    { os: 'windows', runner: 'windows-2022' },
  ]);
  assert.deepEqual(JSON.parse(result.build_matrix_linux).include, [SYSTEMS[0]]);
  for (const output of [result, select([]), select(['rust-toolchain.toml'])]) {
    assert.doesNotMatch(JSON.stringify(output), /macos|core_real_matrix|windows_build|mixdogd_\w*windows/i);
  }
});

test('ci.yml restores the dev programs with the key selected for this checkout', () => {
  const gate = parse(readFileSync(new URL('../../.github/workflows/ci.yml', import.meta.url), 'utf8'));
  const store = gate.jobs['mixdogd-linux'].steps.find((step) => step.id === 'store');
  assert.equal(
    store.with.key,
    'mixdogd-dev-${{ matrix.os }}-${{ runner.arch }}-dev-controls-${{ needs.changes.outputs.store_key_mixdogd_dev }}'
  );
});

test("the standalone native tools are the core's crates of the same name", () => {
  const withSpawn = {
    packages: [...metadata.packages, crate('mixdog-spawn'), crate('user', ['mixdog-spawn'])],
  };
  file('native/core/crates/mixdog-spawn/src/lib.rs', '');
  file('native/core/crates/user/src/lib.rs', '');
  const result = selectCore({ root, changed: ['native/mixdog-spawn/src/lib.rs'], metadata: withSpawn });
  assert.deepEqual(packages(result), ['mixdog-spawn', 'user']);
  assert.equal(
    selectCore({ root, changed: ['native/mixdog-spawn/tests/atomic_job.rs'], metadata: withSpawn }).core_scope,
    'all'
  );
});

test('required test features are named only when their crate is built', () => {
  const withFixture = { packages: [...metadata.packages, crate('fixture')] };
  file('native/core/crates/fixture/src/lib.rs', '');
  assert.equal(
    selectCore({ root, changed: ['native/core/crates/fixture/src/lib.rs'], metadata: withFixture }).core_features,
    'fixture/test-support'
  );
  assert.equal(
    selectCore({ root, changed: ['native/core/crates/delta/src/lib.rs'], metadata: withFixture }).core_features,
    ''
  );
  assert.equal(
    selectCore({ root, changed: [], all: true, metadata: withFixture }).core_features,
    'fixture/test-support'
  );
});

test('a package-only archive gets the selected crate’s own test features on the first resolution', () => {
  const local = { ...crate('delta'), metadata: { mixdog: { 'test-features': ['probe', 'test-support'] } } };
  const metadata = { packages: [local, crate('fixture')] };
  const result = select(['native/core/crates/delta/tests/it.rs'], { metadata });
  assert.equal(result.core_archive_args, '-p delta');
  assert.equal(result.core_features, 'delta/probe,delta/test-support');
  assert.equal(select(['native/core/crates/fixture/src/lib.rs'], { metadata }).core_features, 'fixture/test-support');
});

const legsOf = (result) =>
  JSON.parse(result.test_matrix_linux).include.map((leg) => {
    assert.equal(leg.runner, 'ubuntu-22.04');
    return `${leg.os}:${leg.part}/${leg.of}`;
  });

test('Linux gets a test matrix with as many legs as the tests need', () => {
  const small = select(['native/core/crates/delta/src/lib.rs']);
  assert.equal(small.core_build, true);
  assert.deepEqual(legsOf(small), ['linux:1/1']);
  assert.deepEqual(legsOf(select([], { all: true })), ['linux:1/1']);

  // Enough tests for three legs (Linux takes 3,000 a leg), and for more than the most a run has (Linux stops at six).
  file('native/core/crates/delta/src/many.rs', tests(TESTS_PER_LEG * 2 + 1));
  const three = legsOf(select([], { all: true }));
  assert.equal(three.length, 3);
  file('native/core/crates/delta/src/more.rs', tests(TESTS_PER_LEG * 5));
  const big = legsOf(select([], { all: true }));
  assert.deepEqual(big, ['linux:1/6', 'linux:2/6', 'linux:3/6', 'linux:4/6', 'linux:5/6', 'linux:6/6']);
  rmSync(join(root, 'native/core/crates/delta/src/many.rs'));
  rmSync(join(root, 'native/core/crates/delta/src/more.rs'));
});

test('an empty diff or a Node-only change builds neither the dev daemon nor the archive', () => {
  for (const paths of [[], ['scripts/test.mjs'], ['src/runtime/office/example.test.mjs']]) {
    const result = select(paths);
    assert.equal(result.core_build, false);
    assert.equal(result.mixdogd_linux, false);
    assert.deepEqual(JSON.parse(result.mixdogd_matrix_linux).include, []);
    assert.deepEqual(legsOf(result), []);
  }
});

test('an archive with the entry tests selects core-entry and the Linux dev daemon', () => {
  file('native/core/crates/mixdog-entry/tests/node_free.rs', '#[test]\n#[ignore]\nfn entry() {}\n');
  const withEntry = { packages: [...metadata.packages, crate('mixdog-entry')] };
  const nextest = select(['.github/actions/install-nextest/action.yml', 'native/.config/nextest-standalone.toml'], {
    metadata: withEntry,
  });
  assert.deepEqual([nextest.core_entry, nextest.mixdogd_linux], [true, true]);
  assert.deepEqual(JSON.parse(nextest.mixdogd_matrix_linux).include, [
    { os: 'linux', runner: 'ubuntu-22.04', exe: '' },
  ]);
  // test legs alone need no daemon: the partitions depend on the archives only
  const other = select(['native/core/crates/delta/src/lib.rs'], { metadata: withEntry });
  assert.deepEqual([other.core, other.core_entry, other.mixdogd_linux], [true, false, false]);
});

test('the dev daemon is built for whoever asks for it, without the archive and the tests', () => {
  const asked = select(['native/phone/crates/coy-phone/src/lib.rs'], { daemon: true });
  assert.deepEqual([asked.core, asked.core_entry, asked.mixdogd_linux], [false, false, true]);
  assert.deepEqual(JSON.parse(asked.mixdogd_matrix_linux).include, [{ os: 'linux', runner: 'ubuntu-22.04', exe: '' }]);
  assert.deepEqual(legsOf(asked), []);
});

test('a crate that includes another crate test module is selected without a Cargo dependency', () => {
  file('native/core/crates/delta/src/shared.rs', '#[path = "../../alpha/tests/it.rs"] mod shared;');
  assert.deepEqual(packages(select(['native/core/crates/alpha/tests/it.rs'])), ['alpha', 'delta']);
  assert.deepEqual(packages(select(['native/core/crates/alpha/tests/deleted.rs'])), ['alpha', 'delta']);
});

test("a test module's change tests its crate and its readers; a product change still reaches every dependent", () => {
  // kern <- kuser (normal); kread names kern's test file only in its #[cfg(test)] module; kprod names it in product code,
  // and kabove depends on kprod; kern's product #[path]-includes one file of its tests folder.
  const graph = { packages: [crate('kern'), crate('kuser', ['kern']), crate('kread'), crate('kreadtop', ['kread'])] };
  const withProduct = { packages: [...graph.packages, crate('kprod'), crate('kabove', ['kprod'])] };
  file(
    'native/core/crates/kern/src/lib.rs',
    'pub fn f() {}\nmod run;\n#[path = "run/tests/linked.rs"]\nmod linked;\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn t() { let s = "}"; }\n}\n'
  );
  // run.rs declares its tests folder under #[cfg(test)], the folder its case: proved test-only; its feature module is not
  file(
    'native/core/crates/kern/src/run.rs',
    '#[cfg(test)]\nmod tests;\n#[cfg(any(test, feature = "x"))]\nmod feature_tests;\n// mod commented_tests;\n'
  );
  file('native/core/crates/kern/src/run/tests.rs', 'mod case;\n');
  file('native/core/crates/kern/src/run/tests/case.rs', tests(1));
  file('native/core/crates/kern/src/run/tests/linked.rs', '');
  file('native/core/crates/kern/src/run/feature_tests.rs', tests(1));
  file('native/core/crates/kern/src/run/commented_tests.rs', tests(1));
  file('native/core/crates/kern/src/run/undeclared_tests.rs', tests(1));
  for (const name of ['kuser', 'kreadtop', 'kabove']) file(`native/core/crates/${name}/src/lib.rs`, '');
  file(
    'native/core/crates/kread/src/lib.rs',
    'pub fn r() {}\n#[cfg(test)]\nmod tests {\n    const DIR: &str = "native/core/crates/kern/src/run/tests/case.rs";\n}\n'
  );
  file(
    'native/core/crates/kprod/src/lib.rs',
    'pub const P: &str = "native/core/crates/kern/src/run/tests/other.rs";\n'
  );
  const pick = (path) => select([path], { metadata: graph });
  assert.deepEqual(packages(pick('native/core/crates/kern/src/run/tests/case.rs')), ['kern', 'kread']);
  // a product reader of the test file still carries it to its dependents
  assert.deepEqual(packages(select(['native/core/crates/kern/src/run/tests/case.rs'], { metadata: withProduct })), [
    'kabove',
    'kern',
    'kprod',
    'kread',
  ]);
  // a test-named module not proved test-only (feature-gated, declared only in a comment, not declared) is product
  for (const name of ['feature_tests', 'commented_tests', 'undeclared_tests'])
    assert.deepEqual(packages(pick(`native/core/crates/kern/src/run/${name}.rs`)), ['kern', 'kread', 'kuser'], name);
  // a test file the crate's product includes is product
  const linked = pick('native/core/crates/kern/src/run/tests/linked.rs');
  assert.deepEqual(packages(linked), ['kern', 'kread', 'kuser']);
  // the reader in kread's #[cfg(test)] module is no product reader: kreadtop is never selected
  assert.deepEqual(packages(pick('native/core/crates/kern/src/lib.rs')), ['kern', 'kread', 'kuser']);
});

test('a dev dependency, a test-only reader and a prose mention do not carry a change to further crates', () => {
  const dev = (name, deps, devDeps) => ({
    ...crate(name, deps),
    dependencies: [...deps.map((dep) => ({ name: dep })), ...devDeps.map((dep) => ({ name: dep, kind: 'dev' }))],
  });
  // base <- user (normal); base <- probe (dev only) <- above (normal); walker's tests walk base's folder; walker <- top
  const graph = {
    packages: [
      crate('base'),
      crate('user', ['base']),
      dev('probe', [], ['base']),
      crate('above', ['probe']),
      crate('walker'),
      crate('top', ['walker']),
      crate('prose'),
    ],
  };
  for (const name of ['base', 'user', 'probe', 'above', 'walker', 'top'])
    file(`native/core/crates/${name}/src/lib.rs`, '');
  file('native/core/crates/walker/tests/guard.rs', 'const LIBRARIES: &[&str] = &["base"];\n');
  file('native/core/crates/prose/src/lib.rs', '// see base/src/lib.rs\n/// (`base` owns it)\nfn f() {}\n');
  assert.deepEqual(packages(select(['native/core/crates/base/src/lib.rs'], { metadata: graph })), [
    'base',
    'probe',
    'user',
    'walker',
  ]);
});

test('a selection whose tests start a program of another package takes that package too, whatever selected them', () => {
  const real = readWorkspace({ root: REPOSITORY });
  const chosen = (path) => packages(selectCore({ root: REPOSITORY, changed: [path] }));
  for (const [source, { packages: needed }] of Object.entries(TEST_PROGRAMS)) {
    const owner = real.find((entry) => source.startsWith(`${entry.dir}/`));
    const selected = chosen(source);
    assert.ok(selected.includes(owner.name), source);
    for (const name of needed) assert.ok(selected.includes(name), `${source}: ${name} in ${selected.join(' ')}`);
  }
  // an input that selects the terminal UI's tests alone, no crate coyd is built from
  for (const input of ['packages/protocol/src/index.ts', 'packages/protocol-client/src/rows.ts']) {
    const selected = chosen(input);
    assert.ok(selected.includes('mixdog-tui') && selected.includes('mixdog-cli'), `${input}: ${selected.join(' ')}`);
  }
});

test('gated target features and the real worker binary travel with the archive', () => {
  const worker = crate('mixdog-exthost-worker');
  worker.targets = [{ kind: ['bin'], 'required-features': ['test-support'] }];
  file('native/core/crates/mixdog-exthost-worker/src/lib.rs', '');
  const result = selectCore({
    root,
    changed: ['native/core/crates/gamma/src/lib.rs'],
    metadata: { packages: [...metadata.packages, worker] },
  });
  assert.ok(packages(result).includes('mixdog-exthost-worker'));
  assert.match(result.core_features, /mixdog-exthost-worker\/test-support/);
});

test('the Postgres-backed tests get a Linux leg per profile whose crate the archive holds', () => {
  const withPg = (...names) => {
    for (const name of names) file(`native/core/crates/${name}/src/lib.rs`, tests(1));
    return { packages: [...metadata.packages, ...names.map((name) => crate(name))] };
  };
  const legs = (result) => JSON.parse(result.core_pg_matrix).include.map((leg) => `${leg.os}:${leg.profile}`);
  const both = withPg('mixdog-services', 'mixdog-app-server-daemon');
  const all = selectCore({ root, changed: [], all: true, metadata: both });
  assert.equal(all.core_pg, true);
  assert.deepEqual(legs(all), ['linux:services-pg', 'linux:pg']);
  assert.equal(all.core_daemon, true);
  // a pull request that changes the services crate: its profile on Linux; the daemon is not in the archive
  const services = selectCore({ root, changed: ['native/core/crates/mixdog-services/src/lib.rs'], metadata: both });
  assert.deepEqual(legs(services), ['linux:services-pg']);
  assert.equal(services.core_daemon, false);
  // a change elsewhere in the workspace selects neither crate: no Postgres job
  const other = select(['native/core/crates/delta/src/lib.rs']);
  assert.deepEqual([other.core_pg, other.core_pg_matrix], [false, '{"include":[]}']);
  assert.equal(selectCore({ root, changed: [], metadata: both }).core_pg, false);
});
