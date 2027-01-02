import assert from 'node:assert/strict';
import { cpSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, relative, sep } from 'node:path';
import test from 'node:test';
import { execFileSync, spawnSync } from 'node:child_process';

import { parse } from 'yaml'; // throws on duplicate mapping keys
import { PROTOCOL_CLIENT_TEST_PATH, discoverTestFiles, parseArgs, selectTestFiles } from '../test.mjs';
import { fileURLToPath } from 'node:url';
import { buildScriptReads, inputProblems, isCoreInput, outsideReads } from './core-inputs.mjs';
import { DEV_BUILD, readWorkspace, selectCore, storeInputs } from './core-select.mjs';
import { programProblems, readerProblems } from './input-readers.mjs';
import { familyOfKey } from './prune-predecessor-cache.mjs';
import { ships } from './release-plan.mjs';

const ROOT = new URL('../../', import.meta.url);
const read = (path) => readFileSync(new URL(path, ROOT), 'utf8');
const gateText = read('.github/workflows/ci.yml');
const gate = parse(gateText);
const release = parse(read('.github/workflows/release.yml'));
// `cargo metadata` runs on the toolchain a runner brings: rustup would install the pinned one, and two test files that made it do
// so at once would break each other's.
process.env.RUSTUP_TOOLCHAIN ??= 'stable';
const bashPath = () =>
  process.platform === 'win32' ? `${process.env.ProgramFiles || 'C:/Program Files'}/Git/bin/bash.exe` : 'bash';
const needsOf = (job) => [job.needs ?? []].flat();
const stepsOf = (job) => job.steps ?? [];
// The step outputs a script of the gate writes (stdout and $GITHUB_OUTPUT), from a run of it at the repository root; `args`
// takes a scratch folder for the files it is given.
const scriptOutputs = (script, { args = () => [], env = {} } = {}) => {
  const dir = mkdtempSync(join(tmpdir(), 'gate-outputs-'));
  const output = join(dir, 'github-output');
  writeFileSync(output, '');
  try {
    const stdout = execFileSync(process.execPath, [script, ...args(dir)], {
      cwd: fileURLToPath(ROOT),
      encoding: 'utf8',
      stdio: ['ignore', 'pipe', 'pipe'],
      env: { ...process.env, ...env, GITHUB_OUTPUT: output },
    });
    return `${stdout}\n${readFileSync(output, 'utf8')}`.split('\n').flatMap((line) => /^(\w+)=/.exec(line)?.[1] ?? []);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
};
// The selector's answer when it selects every crate of `names`, each read as an empty folder.
let emptyCrate;
test.after(() => emptyCrate && rmSync(emptyCrate, { recursive: true, force: true }));
const selectAll = (names = []) => {
  emptyCrate ??= mkdtempSync(join(tmpdir(), 'gate-crate-'));
  const packages = names.map((name) => ({ name, manifest_path: join(emptyCrate, 'Cargo.toml'), dependencies: [] }));
  return selectCore({ root: fileURLToPath(ROOT), changed: [], all: true, metadata: { packages }, stage: [] });
};
// Each Postgres nextest profile the selector hands out, with the workspace crate whose selection brings it.
let pgProfileList;
const pgProfiles = () => {
  pgProfileList ??= readWorkspace({ root: fileURLToPath(ROOT) }).flatMap(({ name }) =>
    JSON.parse(selectAll([name]).core_pg_matrix).include.map(({ profile }) => ({ profile, name }))
  );
  return pgProfileList;
};

function ancestors(jobs, name, seen = new Set()) {
  for (const dep of needsOf(jobs[name])) {
    if (!seen.has(dep)) {
      seen.add(dep);
      ancestors(jobs, dep, seen);
    }
  }
  return seen;
}

for (const [label, workflow] of Object.entries({ 'ci.yml': gate, 'release.yml': release })) {
  test(`${label}: every needs names an existing job, no job needs itself or a cycle, every job has a timeout`, () => {
    for (const [name, job] of Object.entries(workflow.jobs)) {
      for (const dep of needsOf(job)) assert.ok(workflow.jobs[dep], `${name} needs ${dep}, which does not exist`);
      assert.ok(!ancestors(workflow.jobs, name).has(name), `${name} is in a needs cycle`);
      if (job.uses) {
        assert.equal(job.uses, './.github/workflows/ci.yml');
        continue;
      }
      const timeout = job['timeout-minutes'];
      const conditional =
        typeof timeout === 'string' && /^\$\{\{\s*.+\s+&&\s+([1-9]\d*)\s+\|\|\s+([1-9]\d*)\s*\}\}$/.test(timeout);
      assert.ok((Number.isFinite(timeout) && timeout > 0) || conditional, `${name} has no timeout-minutes`);
    }
  });

  test(`${label}: every third-party action is pinned by a commit hash, and every local action exists with the inputs it is given`, () => {
    for (const [name, job] of Object.entries(workflow.jobs)) {
      for (const step of stepsOf(job)) {
        if (!step.uses) continue;
        if (step.uses.startsWith('./')) {
          const action = parse(read(`${step.uses.slice(2)}/action.yml`));
          for (const input of Object.keys(step.with ?? {}))
            assert.ok(action.inputs?.[input], `${name}: ${step.uses} has no input ${input}`);
        } else {
          assert.match(step.uses, /@[0-9a-f]{40}\b/, `${name}: ${step.uses} is not pinned by a commit hash`);
        }
      }
    }
  });

  test(`${label}: every artifact a job downloads is uploaded by a job it needs, directly or through the jobs it needs`, () => {
    const uploads = new Map();
    for (const [name, job] of Object.entries(workflow.jobs)) {
      for (const step of stepsOf(job)) {
        // A job of a matrix uploads one for each of its legs, which another job may name whole.
        const keys = (job.strategy?.matrix?.include ?? []).flatMap(({ key }) => key ?? []);
        const legs = keys.map((key) => step.with?.name?.replaceAll('${{ matrix.key }}', key));
        if (step.uses?.startsWith('actions/upload-artifact@'))
          uploads.set(name, [...(uploads.get(name) ?? []), step.with.name, ...legs]);
      }
    }
    for (const [name, job] of Object.entries(workflow.jobs)) {
      for (const step of stepsOf(job)) {
        if (!step.uses?.startsWith('actions/download-artifact@')) continue;
        const names = [...ancestors(workflow.jobs, name)].flatMap((up) => uploads.get(up) ?? []);
        if (step.with.pattern) {
          assert.equal(step.with.pattern, 'pre-release-*');
          assert.ok(names.includes('pre-release-${{ matrix.key }}'));
        } else assert.ok(names.includes(step.with.name), `${name} needs a producer for ${step.with.name}`);
      }
    }
  });
}

test('the release gates the exact build commit and only publishes after the build, desktop, engine, setup, bundle, phone-lab and phone-app jobs pass', () => {
  const {
    main_gate: wait,
    gate: call,
    build,
    desktop,
    engine,
    setup,
    bundle,
    publish,
    'phone-lab': lab,
  } = release.jobs;
  assert.equal(call.uses, './.github/workflows/ci.yml');
  assert.equal(call.with.ref, '${{ needs.plan.outputs.sha }}');
  for (const job of [build, desktop, engine, setup, bundle, lab]) {
    assert.equal(stepsOf(job).find((step) => step.uses?.startsWith('actions/checkout@')).with.ref, call.with.ref);
  }
  // A push to main has a run of ci.yml of its own, which is waited for. A run by hand gets one here: main's tip may be a merge of
  // documents, for which there is none.
  const publishes = "needs.plan.outputs.publish == 'true'";
  assert.equal(wait.if, `${publishes} && github.event_name == 'push'`);
  assert.equal(call.if, `${publishes} && github.event_name != 'push'`);
  const waiting = stepsOf(wait).find((step) => step.id === 'wait');
  assert.equal(waiting.env.SHA, call.with.ref);
  assert.deepEqual(gate.on.push.branches, ['main']);
  for (const job of [build, desktop, engine, setup]) assert.equal(job.if, "needs.plan.outputs.build == 'true'");
  assert.deepEqual(needsOf(publish).sort(), [
    'build',
    'bundle',
    'desktop',
    'engine',
    'gate',
    'main_gate',
    'phone-app',
    'phone-lab',
    'plan',
    'setup',
  ]);
  assert.equal(
    publish.if,
    [
      '!cancelled()',
      "github.event_name != 'pull_request'",
      publishes,
      "(needs.main_gate.outputs.passed == 'true' || needs.gate.result == 'success')",
      ...['build', 'desktop', 'engine', 'setup', 'bundle', 'phone-lab', 'phone-app'].map(
        (job) => `needs.${job}.result == 'success'`
      ),
    ].join(' && ')
  );
  // The app for phones is of the same commit. The owner's key is seen by one job alone, which checks nothing out and may do nothing, and only when
  // something is published.
  const { phone, 'phone-app': app } = release.jobs;
  assert.equal(stepsOf(phone).find((step) => step.uses?.startsWith('actions/checkout@')).with.ref, call.with.ref);
  assert.deepEqual(needsOf(app).sort(), ['phone', 'plan']);
  assert.deepEqual(app.permissions, {});
  assert.ok(!stepsOf(app).some((step) => step.uses?.startsWith('actions/checkout@')));
  for (const [name, job] of Object.entries(release.jobs)) {
    const secrets = JSON.stringify(job).match(/[^"]*secrets\.[^"]*/g) ?? [];
    assert.equal(secrets.length, name === 'phone-app' ? 2 : 0, name);
    for (const secret of secrets)
      assert.match(
        secret,
        /github\.event_name != 'pull_request' && needs\.plan\.outputs\.publish == 'true' && secrets\./
      );
  }
  // A phone is paired with the bundle that is published, not with a build of its own.
  assert.ok(needsOf(lab).includes('bundle'));
  // The bundle packs what the build jobs made. The app and the core come from checkouts stamped with one version; the engine learns the
  // core's from the core.
  assert.deepEqual(needsOf(bundle).sort(), ['build', 'desktop', 'engine', 'plan', 'setup', 'windows-shell']);
  for (const job of [build, desktop, setup]) {
    const stamp = stepsOf(job).find((step) => step.name === 'Stamp the version');
    assert.equal(stamp?.run, 'node scripts/set-core-version.mjs "$VERSION"');
    assert.equal(stamp.env.VERSION, '${{ needs.plan.outputs.version }}');
  }
});

test('cache pruning recognizes the cache writers in CI and dependency audit', () => {
  const audit = parse(read('.github/workflows/dependency-audit.yml'));
  for (const workflow of [gate, audit]) {
    for (const [name, job] of Object.entries(workflow.jobs)) {
      const steps = stepsOf(job);
      for (const save of steps.filter((step) => step.uses?.startsWith('actions/cache/save@'))) {
        const id = /steps\.([\w-]+)\.outputs\.cache-primary-key/.exec(save.with.key)?.[1];
        const restore = steps.find((step) => step.id === id && step.uses?.startsWith('actions/cache/restore@'));
        assert.ok(restore && steps.indexOf(restore) < steps.indexOf(save), `${name}: missing cache restore`);
        assert.equal(save.with.path, restore.with.path);
        const onlyRunner = /matrix\.runner == '([^']+)'/.exec(save.if)?.[1];
        const systems =
          (onlyRunner && [onlyRunner]) ??
          job.strategy?.matrix?.runner ??
          job.strategy?.matrix?.include?.map((row) => row.runner ?? row.os) ??
          (name === 'core-lint' ? ['linux', 'windows'] : [job['runs-on']]);
        for (const system of systems) {
          const os = system.startsWith('windows') ? 'windows' : 'linux';
          const key = restore.with.key
            .replaceAll('${{ runner.os }}', os)
            .replaceAll('${{ matrix.os }}', os)
            .replaceAll('${{ runner.arch }}', 'X64');
          assert.ok(familyOfKey(key), `${name}: unrecognized cache key ${key}`);
        }
      }
    }
  }
});

test('ci.yml: complete requires every other job, and checks the result of each it lists', () => {
  const others = Object.keys(gate.jobs).filter((name) => name !== 'complete');
  assert.deepEqual([...needsOf(gate.jobs.complete)].sort(), [...others].sort());
  const script = stepsOf(gate.jobs.complete)[0].run;
  const results = Object.values(stepsOf(gate.jobs.complete)[0].env).filter((value) =>
    /needs\.[\w-]+\.result/.test(value)
  );
  assert.equal(results.length, others.length);
  for (const name of others)
    assert.match(JSON.stringify(stepsOf(gate.jobs.complete)[0].env), new RegExp(`needs\\.${name}\\.result`));
  for (const variable of Object.keys(stepsOf(gate.jobs.complete)[0].env))
    assert.match(script, new RegExp(`\\$${variable}\\b`), `${variable} is never checked`);
  assert.equal(gate.jobs.complete.if, 'always()');
  const { env } = stepsOf(gate.jobs.complete)[0];
  const passing = { CHANGES: 'success', FULL: 'false' };
  for (const name of others.filter((job) => job !== 'changes')) {
    const key = name.replaceAll('-', '_').toUpperCase();
    assert.equal(env[key], `\${{ needs.${name}.result }}`);
    assert.equal(env[`SEL_${key}`], `\${{ ${gate.jobs[name].if} }}`);
    assert.ok(script.includes(`gate ${name} "$SEL_${key}" "$${key}"`));
    passing[key] = 'success';
    passing[`SEL_${key}`] = 'false';
  }
  const run = (overrides) =>
    spawnSync(bashPath(), ['-e'], {
      input: script,
      env: { ...process.env, ...passing, ...overrides },
    }).status;
  assert.equal(run({}), 0);
  assert.equal(run({ CHANGES: 'failure' }), 1);
  for (const key of Object.keys(passing).filter((name) => name.startsWith('SEL_'))) {
    const job = key.slice(4);
    assert.equal(run({ [job]: 'skipped' }), 0, job);
    assert.equal(run({ [job]: 'skipped', [key]: 'true' }), 1, job);
    assert.equal(run({ [job]: 'skipped', FULL: 'true' }), 1, job);
    for (const failed of ['failure', 'cancelled']) assert.equal(run({ [job]: failed }), 1, job);
  }
});

test('ci.yml: every output a job reads from `changes` is declared, and written by the selection or by the script of its step', () => {
  const declared = Object.keys(gate.jobs.changes.outputs);
  const used = new Set([...gateText.matchAll(/needs\.changes\.outputs\.(\w+)/g)].map((match) => match[1]));
  for (const name of used) assert.ok(declared.includes(name), `needs.changes.outputs.${name} is not declared`);
  const scripts = {
    paths: Object.keys(pathFlags(['docs/note.md'])),
    core: scriptOutputs('scripts/ci/core-select.mjs', {
      args: (dir) => {
        writeFileSync(join(dir, 'members.json'), '{"packages":[]}');
        writeFileSync(join(dir, 'changed'), '');
        return ['--metadata', join(dir, 'members.json'), '--changed', join(dir, 'changed')];
      },
    }),
    align: scriptOutputs('scripts/ci/core-align.mjs', {
      args: (dir) => {
        writeFileSync(join(dir, 'whole'), '');
        writeFileSync(join(dir, 'members.json'), '{"packages":[]}');
        return ['args', '--packages', '', '--metadata', join(dir, 'members.json'), '--whole', join(dir, 'whole')];
      },
    }),
    shards: scriptOutputs('scripts/ci/node-shards.mjs'),
  };
  const steps = stepsOf(gate.jobs.changes);
  for (const [step, script] of Object.entries({ core: 'core-select', align: 'core-align', shards: 'node-shards' })) {
    assert.ok(steps.find((entry) => entry.id === step)?.run.includes(`scripts/ci/${script}.mjs`));
  }
  for (const [, step, output] of JSON.stringify(gate.jobs.changes).matchAll(/steps\.([\w-]+)\.outputs\.([\w-]+)/g)) {
    if (step === 'rust-pin') continue;
    assert.ok(scripts[step]?.includes(output), `step ${step} never writes ${output}`);
  }
});

const runOf = (job) =>
  stepsOf(job)
    .map((step) => step.run ?? '')
    .join('\n');

test('CI uses the full gate on main, explicit full runs and release calls', () => {
  const steps = stepsOf(gate.jobs.changes);
  const paths = steps.find((step) => step.id === 'paths');
  assert.deepEqual(gate.on.push.branches, ['main']);
  assert.equal(
    paths.env.FULL_GATE,
    "${{ github.event_name == 'push' || inputs.ref != '' || (github.event_name == 'workflow_dispatch' && inputs.full) }}"
  );
  const core = steps.find((step) => step.id === 'core');
  assert.equal(core.env.FULL, '${{ steps.paths.outputs.full }}');
  assert.doesNotMatch(core.run, /--mixdogd-/);
  assert.match(core.run, /if \[\[ "\$FULL" == true \]\]; then args\+=\(--all\); fi/);
  assert.equal(
    gate.jobs['core-tests-windows'].if,
    "needs.changes.outputs.core == 'true' && needs.changes.outputs.core_windows == 'true'"
  );
  assert.equal(gate.jobs['core-lint'].if, "needs.changes.outputs.core == 'true'");
  assert.match(gate.jobs['core-lint'].strategy.matrix, /needs.changes.outputs.lint_matrix/);
  for (const job of Object.values(gate.jobs)) {
    for (const step of stepsOf(job).filter((step) => step.uses?.startsWith('actions/checkout@')))
      assert.equal(step.with.ref, '${{ inputs.ref || github.sha }}');
  }
});

test('Linux test legs reuse one archive; Windows tests use their in-place build', () => {
  const build = gate.jobs['core-build-linux'];
  assert.equal(runOf(build).match(/cargo nextest archive /g)?.length, 1);
  for (const name of ['core-tests-linux', 'core-pg', 'core-entry']) {
    const job = gate.jobs[name];
    assert.ok(needsOf(job).includes('core-build-linux'));
    assert.match(runOf(job), /--archive-file core-tests\.tar\.zst/);
    assert.doesNotMatch(runOf(job), /cargo (build|test|nextest archive)/);
  }
  assert.ok(needsOf(gate.jobs['core-entry']).includes('mixdogd-linux'));
  assert.deepEqual(needsOf(gate.jobs['runtime-slow']), ['changes']);
  assert.equal(
    stepsOf(gate.jobs.runtime).find((step) => step.uses?.startsWith('actions/checkout@')).with['fetch-depth'],
    undefined
  );
  const win = gate.jobs['core-tests-windows'];
  assert.equal(win['runs-on'], 'windows-2022');
  // a pull request's selection may not hold mixdog-cli, whose coyd the Windows hand-off runs against
  assert.match(stepsOf(win).find((step) => step.id === 'handoff').if, /needs\.changes\.outputs\.core_scope == 'all'/);
  assert.match(runOf(win), /cargo nextest list .*--list-type binaries-only/);
  assert.match(runOf(win), /--binaries-metadata/);
  for (const job of [win, build, gate.jobs['core-lint']]) {
    const compile = stepsOf(job).find((step) => step.env?.ARCHIVE_ARGS);
    assert.equal(compile.env.ARCHIVE_ARGS, '${{ needs.changes.outputs.core_build_args }}');
    assert.equal(compile.env.FEATURES, '${{ needs.changes.outputs.core_build_features }}');
    assert.match(runOf(job), /check-clean-checkout\.mjs --build/);
  }
});

test('standalone tests record their listing and check the receipt before upload', () => {
  for (const name of ['patch', 'graph', 'spawn', 'secure-desktop', 'computer-backend']) {
    const steps = stepsOf(gate.jobs[name]);
    const run = steps.findIndex((step) => /run-nextest\.mjs .* --list /.test(step.run));
    const check = steps.findIndex((step) => /check-skips\.mjs receipts/.test(step.run));
    assert.ok(run >= 0 && check > run, name);
    assert.equal(steps[run].env.MIXDOG_RECEIPT, steps[check].env.MIXDOG_RECEIPT);
    assert.ok(steps.findIndex((step) => step.uses === './.github/actions/upload-evidence') > check, name);
  }
});

test('ci.yml: core-tests install only the packages the tests read, without scripts; the machine-path check runs in changes', () => {
  const tests = stepsOf(gate.jobs['core-tests-linux'])
    .map((step) => step.run ?? '')
    .join('\n');
  assert.match(tests, /node scripts\/ci\/lock-subset\.mjs ci-node-subset pptxgenjs jszip @napi-rs\/canvas/);
  assert.match(tests, /npm ci --prefix ci-node-subset --ignore-scripts /);
  // mixdog-office tests/pptx_script.rs passes by returning early without the package, so the leg proves it is there
  assert.match(tests, /test -f node_modules\/pptxgenjs\/package\.json/);
  assert.match(tests, /test -f node_modules\/@napi-rs\/canvas\/package\.json/);
  assert.doesNotMatch(
    JSON.stringify(gate.jobs['core-tests-linux']),
    /setup-node-ci/,
    'no npm download cache restore for a two-package install'
  );
  assert.ok(stepsOf(gate.jobs.changes).some((step) => step.run === 'node scripts/check-machine-paths.mjs'));
  assert.ok(existsSync(new URL('scripts/check-machine-paths.mjs', ROOT)));
});

test('ci.yml: every bash step parses after expression placeholders are replaced', () => {
  const bash = bashPath();
  const parsed = new Set();
  for (const [name, job] of Object.entries(gate.jobs))
    for (const step of stepsOf(job)) {
      if (!step.run || (step.shell && !step.shell.startsWith('bash'))) continue;
      const script = step.run.replace(/\$\{\{[\s\S]*?\}\}/g, 'placeholder');
      if (parsed.has(script)) continue;
      assert.doesNotThrow(
        () => execFileSync(bash, ['-n'], { input: script, encoding: 'utf8', timeout: 5000 }),
        `${name}: ${step.name}`
      );
      parsed.add(script);
    }
});

test('ci.yml: the Postgres-backed tests run from the core-build archive under the profile that selects them, with the shipped runtime', () => {
  const job = gate.jobs['core-pg'];
  assert.deepEqual(needsOf(job), ['changes', 'core-build-linux']);
  assert.match(job.strategy.matrix, /needs\.changes\.outputs\.core_pg_matrix/);
  const run = stepsOf(job)
    .map((step) => step.run ?? '')
    .join('\n');
  assert.doesNotMatch(run, /cargo (build|test|nextest archive)/, 'the job compiles nothing');
  assert.match(run, /--archive-file core-tests\.tar\.zst --workspace-remap native\/core/);
  assert.match(run, /--profile "\$\{\{ matrix\.profile \}\}"/);
  assert.match(run, /--run-ignored only/);
  assert.match(run, /--no-tests=fail/);
  assert.match(run, /node scripts\/ci\/provision-pg-runtime\.mjs "\$RUNNER_TEMP\/pg-runtime" \| tee -a "\$GITHUB_ENV"/);
  assert.equal(stepsOf(job).filter((step) => step.uses?.startsWith('actions/cache')).length, 0, 'no cache of its own');
  // every profile the selector hands out exists in nextest.toml, with the filter that names the crate that brings it
  const nextest = read('native/core/.config/nextest.toml');
  for (const { profile, name: pkg } of pgProfiles()) {
    const body = nextest.slice(nextest.indexOf(`[profile.${profile}]`));
    assert.ok(nextest.includes(`[profile.${profile}]`), profile);
    assert.match(body.slice(0, body.indexOf('\n]')), new RegExp(`package\\(${pkg}\\)`), `${profile} selects ${pkg}`);
  }
  // the tests the issue named: the daemon's session-project and ssh-origin modules are in the profile's filter and its time budget
  assert.match(nextest, /\[profile\.pg\][\s\S]*session_project_flow_tests[\s\S]*\^ssh_origin_tests::/);
  assert.match(
    nextest,
    /\[\[profile\.default\.overrides\]\]\nfilter = '''package\(mixdog-app-server-daemon\)[\s\S]*\^ssh_origin_tests::[\s\S]*terminate-after = 6/
  );
  // priority-50 ordering override starts isolated_workers early without adding it to a serial test-group
  const priority50 = nextest.match(/\[\[profile\.default\.overrides\]\]\nfilter = '''([\s\S]*?)'''\npriority = 50/);
  assert.ok(priority50, 'nextest.toml has the priority = 50 override');
  assert.match(priority50[1], /package\(mixdog-core-session\) & test\(\/\^session::isolated_workers::tests::\/\)/);
});

test('ci.yml: a failed shard discovery fails changes, and no one-shard matrix stands in for it', () => {
  const output = gate.jobs.changes.outputs.runtime_matrix;
  assert.doesNotMatch(output, /"shard":1/);
  const step = stepsOf(gate.jobs.changes).find((s) => s.id === 'shards');
  assert.match(step.run, /\| tee/);
  assert.equal(step.shell, 'bash', 'an explicit bash shell runs with pipefail');
  // every step that pipes into tee has pipefail: an explicit bash shell, a bash default, or set -o pipefail
  for (const [name, job] of Object.entries(gate.jobs)) {
    for (const s of stepsOf(job)) {
      if (!/\|\s*tee\b/.test(s.run ?? '')) continue;
      const shell = s.shell ?? job.defaults?.run?.shell;
      assert.ok(
        shell === 'bash' || /set -\w*o pipefail|set -\w*u?o? ?pipefail/.test(s.run),
        `${name}: ${s.name} pipes into tee without pipefail`
      );
    }
  }
});
const gitIn =
  (dir) =>
  (...args) =>
    execFileSync(
      'git',
      ['-c', 'user.name=t', '-c', 'user.email=t@example.invalid', '-c', 'commit.gpgsign=false', ...args],
      { cwd: dir, encoding: 'utf8' }
    );
/** Initialises `dir` as the base commit: base.txt and the sources of `renames`; answers its sha. */
function baseCommit(dir, renames = []) {
  const git = gitIn(dir);
  git('init', '-q');
  writeFileSync(join(dir, 'base.txt'), 'x');
  for (const [from] of renames) {
    mkdirSync(dirname(join(dir, from)), { recursive: true });
    writeFileSync(join(dir, from), 'a module of several lines\n'.repeat(20));
  }
  git('add', '.');
  git('commit', '-q', '-m', 'base');
  return git('rev-parse', 'HEAD').trim();
}
// The base commit without renames, made once and copied into each selection's repository.
let plainBase;
test.after(() => plainBase && rmSync(plainBase.dir, { recursive: true, force: true }));
function pathFlags(changedPaths, { renames = [], changedOut, full = false } = {}) {
  const script = stepsOf(gate.jobs.changes).find((step) => step.id === 'paths').run;
  const dir = mkdtempSync(join(tmpdir(), 'gate-select-'));
  const slash = (path) => path.replaceAll('\\', '/');
  const git = gitIn(dir);
  try {
    let base;
    if (renames.length) base = baseCommit(dir, renames);
    else {
      if (!plainBase) {
        const template = mkdtempSync(join(tmpdir(), 'gate-select-base-'));
        plainBase = { dir: template, sha: baseCommit(template) };
      }
      cpSync(plainBase.dir, dir, { recursive: true });
      base = plainBase.sha;
    }
    for (const [from, to] of renames) {
      mkdirSync(dirname(join(dir, to)), { recursive: true });
      git('mv', from, to);
    }
    for (const path of changedPaths) {
      mkdirSync(dirname(join(dir, path)), { recursive: true });
      writeFileSync(join(dir, path), 'changed');
    }
    git('add', '.');
    git('commit', '-q', '-m', 'change');
    const sha = git('rev-parse', 'HEAD').trim();
    const output = join(dir, 'github-output');
    writeFileSync(output, '');
    // the script's /tmp is the runner's; the test points it at the scratch directory
    const local = script.replaceAll('/tmp/', `${slash(dir)}/`);
    // From a file: the script is longer than a Windows command line takes.
    writeFileSync(join(dir, 'paths.sh'), local);
    execFileSync(bashPath(), [slash(join(dir, 'paths.sh'))], {
      cwd: dir,
      encoding: 'utf8',
      stdio: 'pipe',
      env: {
        ...process.env,
        EVENT_NAME: 'pull_request',
        FULL_GATE: String(full),
        PR_BASE: base,
        GITHUB_SHA: sha,
        GITHUB_OUTPUT: slash(output),
      },
    });
    if (changedOut) changedOut.push(...readFileSync(join(dir, 'changed'), 'utf8').split('\n').filter(Boolean));
    const flags = Object.fromEntries(
      readFileSync(output, 'utf8')
        .split('\n')
        .filter(Boolean)
        .map((line) => line.split('='))
    );
    return flags;
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

const selected = (paths, options) =>
  Object.entries(pathFlags(paths, options))
    .filter(([, value]) => value === 'true')
    .map(([key]) => key)
    .sort();

test('a merge of documents alone starts no run on main, and no other merge goes without one', () => {
  const ignored = gate.on.push['paths-ignore'];
  // With two lists a push could take the place of the gate that runs and publish nothing, or wait for a gate that never comes.
  assert.deepEqual(release.on.push['paths-ignore'], ignored);
  // Every pull request reaches the selector and reports `complete`, which a merge needs. For a push nothing but the list stands
  // before the full gate.
  assert.equal(gate.on.pull_request, null);
  assert.deepEqual(Object.keys(gate.on.push), ['branches', 'paths-ignore']);
  // Only names and whole folders: a `*` would leave open how far it reaches, and src/ has Markdown that ships.
  for (const pattern of ignored) assert.match(pattern, /^[\w.-]+(\/\*\*)?$/);
  const skips = (path) =>
    ignored.some((pattern) => (pattern.endsWith('/**') ? path.startsWith(pattern.slice(0, -2)) : path === pattern));
  const tracked = execFileSync('git', ['ls-files', '-z'], { cwd: fileURLToPath(ROOT), encoding: 'utf8' })
    .split('\0')
    .filter(Boolean);
  const documents = tracked.filter(skips);
  for (const pattern of ignored)
    if (!pattern.endsWith('/**')) assert.ok(tracked.includes(pattern), `${pattern} is no file of the repository`);
  assert.ok(documents.includes('docs/adr/0014-ci-and-pre-releases.md'));
  for (const path of ['NOTICE.md', 'LICENSE', 'src/rules/shared/05-tool-calls.md', '.github/release.json'])
    assert.ok(!skips(path), path);
  // Nothing of a release, nothing that a job reads, and nothing that a rehearsal is for.
  assert.deepEqual(selected(documents), []);
  for (const path of documents) {
    assert.ok(!ships(path), path);
    assert.ok(!isCoreInput(path), path);
  }
  assert.ok(!release.on.pull_request.paths.some((pattern) => skips(pattern.replace(/^!/, ''))));
  // A test that says it reads one of them runs in `changes`, for every pull request.
  const always = stepsOf(gate.jobs.changes)
    .map((step) => step.run ?? '')
    .join('\n');
  assert.match(always, /^node scripts\/check-documents\.mjs$/m);
  for (const path of tracked.filter((name) => /^(scripts|src|packages)\/.*\.test\.m?[jt]s$/.test(name)))
    for (const [, input] of read(path).matchAll(/^\/\/ @test-input (\S+)$/gm))
      if (skips(join(dirname(path), input).split(sep).join('/')))
        assert.ok(always.includes(`node --test ${path}`), `${path} reads ${input}`);
});

test('CI path filters select consumers of shared inputs and both sides of a rename', () => {
  const lanes = [
    'computer',
    'desktop',
    'engine',
    'graph',
    'install',
    'packages',
    'patch',
    'phone',
    'runtime',
    'rustfmt',
    'secure_desktop',
    'spawn',
  ];
  assert.deepEqual(selected(['docs/note.md'], { full: true }), ['full', ...lanes].sort());
  assert.deepEqual(selected(['docs/note.md']), []);
  assert.deepEqual(
    selected(['.github/workflows/ci.yml']),
    lanes.filter((name) => name !== 'packages')
  );
  assert.deepEqual(
    selected(['rust-toolchain.toml']),
    lanes.filter((name) => !['engine', 'install', 'packages', 'runtime'].includes(name))
  );
  // The desktop workspace pins its own toolchain; its sources select its lane and nothing of the core's.
  assert.deepEqual(selected(['native/desktop/crates/coy-spike-ime/src/main.rs']), ['desktop', 'rustfmt']);
  // The engine host builds two of its crates by path.
  assert.deepEqual(selected(['native/desktop/crates/coy-page-link/src/link.rs']), ['desktop', 'engine', 'rustfmt']);
  assert.deepEqual(selected(['native/coy-engine/crates/coy-engine-host/src/host.rs']), ['engine', 'rustfmt']);
  // The desktop brings itself up to date with two crates of the installing folder, and has its icon. The setup and the starter are their own.
  assert.deepEqual(selected(['native/install/crates/coy-release/src/lib.rs']), ['desktop', 'install', 'rustfmt']);
  assert.deepEqual(selected(['native/install/icon/coy.ico']), ['desktop', 'install']);
  assert.deepEqual(selected(['native/install/crates/coy-setup/src/lib.rs']), ['install', 'rustfmt']);
  // The desktop job checks the desktop crates notice, so the notice and its generator select it.
  assert.ok(selected(['LICENSES/rust-crates-desktop-NOTICE.txt']).includes('desktop'));
  assert.ok(selected(['scripts/rust-crates-notice.mjs']).includes('desktop'));
  assert.deepEqual(selected(['LICENSES/rust-crates-engine-NOTICE.txt']), ['engine']);
  const standalone = ['computer', 'graph', 'patch', 'secure_desktop', 'spawn'];
  assert.deepEqual(selected(['.github/actions/install-nextest/action.yml']), [...standalone, 'runtime'].sort());
  assert.deepEqual(selected(['native/.config/nextest-standalone.toml']), standalone);
  assert.deepEqual(selected(['scripts/computer-backend-smoke.mjs']), ['computer', 'runtime']);
  assert.deepEqual(selected(['src/runtime/computer-bridge/actions.mjs']), ['computer', 'runtime']);
  assert.deepEqual(selected(['packages/protocol-client/src/index.ts']), ['packages', 'runtime']);
  // The core crates the desktop builds by path inherit from the core manifest, so it selects the desktop too.
  assert.deepEqual(selected(['native/core/Cargo.toml']), ['desktop', 'phone', 'runtime', 'rustfmt', 'spawn']);
  // The phone, what it shares with the core and the desktop, and both ends of the pairing; its lab runs the desktop's app.
  for (const path of [
    'native/phone/crates/coy-phone-core/src/connection.rs',
    'native/phone/android/app/src/main/kotlin/dev/dkk115/coy/MainActivity.kt',
    'native/phone/contract/v1.json',
    'scripts/phone/contract.mjs',
    '.github/actions/phone-lab-app/action.yml',
    'native/core/crates/mixdog-reach/src/gateway.rs',
    'native/core/crates/mixdog-app-server-transport/src/websocket.rs',
    'native/desktop/crates/coy-presentation/src/lib.rs',
    'native/desktop/crates/coy-desktop/src/pairing_screen/pages.rs',
    'native/desktop/assets/i18n/coy/ko.json',
  ])
    assert.deepEqual(
      selected([path]).filter((name) => ['desktop', 'phone'].includes(name)),
      ['desktop', 'phone'],
      path
    );
  assert.ok(!selected(['native/desktop/crates/coy-desktop/src/shell.rs']).includes('phone'));
  // A core crate the desktop builds selects its lane; one it does not build leaves the lane alone.
  assert.ok(selected(['native/core/crates/mixdog-app-server-client/src/engine.rs']).includes('desktop'));
  assert.ok(!selected(['native/core/crates/mixdog-core/src/lib.rs']).includes('desktop'));
  const changedOut = [];
  const move = ['native/mixdog-graph/src/lib.rs', 'native/mixdog-patch/src/lib.rs'];
  assert.deepEqual(selected([], { renames: [move], changedOut }), ['graph', 'patch', 'runtime', 'rustfmt']);
  assert.deepEqual(changedOut.sort(), move);
});

test('only the client, its loader and the root manifests select packages on a pull request', () => {
  for (const path of ['scripts/test-tsx.mjs', 'package.json', 'package-lock.json', 'packages/protocol/src/index.ts'])
    assert.ok(selected([path]).includes('packages'), path);
  assert.deepEqual(selected(['.github/dependabot.yml']), ['runtime']);
});

test('Node follows native inputs, not unrelated Rust, benchmark or retired product files', () => {
  for (const path of [
    'native/core/.config/nextest.toml',
    'native/core/.cargo/config.toml',
    'native/core/crates/example/Cargo.toml',
    'native/core/crates/example/src/lib.rs',
    'native/core/build-support/dev_only.rs',
    'native/core/crates/mixdog-testkit/parity/sample.json',
    'native/core/crates/mixdog-office-author/assets/page/pptx-html-measure.js',
    'native/core/crates/mixdog-office-author/assets/page/pdf-print.js',
    'native/core/crates/mixdog-office-author/assets/page/pdf-margins.js',
    'native/core/crates/mixdog-office-author/assets/page/pptx-cell-runs.test.mjs',
    'native/core/vendor/fancy-regex-differential/Cargo.lock',
    'native/desktop/Cargo.lock',
    'native/desktop/rust-toolchain.toml',
    'native/mixdog-computer/Cargo.toml',
  ])
    assert.ok(selected([path]).includes('runtime'), path);
  assert.ok(
    !selected([
      'native/core/vendor/regress/src/lib.rs',
      'native/core/crates/example/tests/sample.json',
      'native/core/crates/mixdog-office-author/assets/page/pdf-html-charts.js',
      'native/desktop/Cargo.toml',
      'native/rustfmt.toml',
      'benchmarks/terminal-bench-2.1/analysis/run-report.mjs',
      'bin/launcher.mjs',
    ]).includes('runtime')
  );
});

test('only the packages job selects the protocol-client suite', async () => {
  const client = stepsOf(gate.jobs.packages).find((step) => step.name === "Run the client's suite");
  assert.equal(client.run, `npm test -- ${PROTOCOL_CLIENT_TEST_PATH}/`);
  const options = parseArgs([`${PROTOCOL_CLIENT_TEST_PATH}/`]);
  const root = fileURLToPath(ROOT);
  const files = selectTestFiles(await discoverTestFiles(root, options.filters), options);
  assert.ok(files.length > 0);
  assert.ok(!(await discoverTestFiles(root)).some((file) => file.startsWith(`${PROTOCOL_CLIENT_TEST_PATH}/`)));
});

// A local move can still be unstaged. Scan the same sources Cargo reads, including the new side of the move.
function sourcePaths() {
  const files = (...flags) =>
    execFileSync('git', ['ls-files', '-z', ...flags], { cwd: ROOT, encoding: 'utf8', maxBuffer: 1 << 28 })
      .split('\0')
      .filter(Boolean);
  const deleted = new Set(files('--deleted'));
  return files('--cached', '--others', '--exclude-standard').filter((file) => !deleted.has(file));
}

test('the store keys hold every path outside the crates that a compiled source, include or build script reads', () => {
  const rootPath = fileURLToPath(ROOT);
  const paths = sourcePaths();
  process.env.RUSTUP_TOOLCHAIN ??= 'stable';
  const crates = readWorkspace({ root: rootPath });
  const owner = (path) =>
    crates.filter((crate) => path.startsWith(`${crate.dir}/`)).sort((a, b) => b.dir.length - a.dir.length)[0];
  const sites = outsideReads(paths, read).filter((site) => site.path !== undefined);
  const underTest = (path, crate) => /^(tests|benches|examples)\//.test(path.slice(crate.dir.length + 1));
  const store = 'mixdogd_dev';
  const { built, inputs } = storeInputs({ root: rootPath, crates, paths, packages: DEV_BUILD.packages });
  const keyed = new Set(inputs.map((index) => paths[index]));
  const under = (read) => paths.filter((path) => path === read || path.startsWith(`${read}/`));
  for (const site of sites) {
    const crate = owner(site.file);
    if (!crate || !built.has(crate.name) || underTest(site.file, crate)) continue;
    if (owner(site.path)) continue;
    for (const path of under(site.path))
      assert.ok(keyed.has(path), `${store}: ${site.file}:${site.line} reads ${path}, missing from its key`);
  }
  for (const name of built) {
    const crate = crates.find((candidate) => candidate.name === name);
    const script = `${crate.dir}/build.rs`;
    if (!paths.includes(script)) continue;
    assert.ok(keyed.has(script), `${store}: ${script} is missing from its key`);
    for (const path of buildScriptReads(read(script), crate.dir))
      for (const file of paths.filter((tracked) => tracked === path || tracked.startsWith(`${path}/`)))
        assert.ok(keyed.has(file), `${store}: ${script} reads ${file}, missing from its key`);
  }
  // the four tools the core builds from outside its workspace (crates/mixdog-<tool>, `cargo metadata` does not list them)
  for (const tool of ['spawn', 'patch', 'graph', 'secure-desktop'])
    for (const path of paths.filter((file) => file.startsWith(`native/mixdog-${tool}/`)))
      assert.ok(keyed.has(path), `${store}: ${path} is linked into coyd and missing from its key`);
  assert.ok(
    ['native/core/Cargo.lock', 'rust-toolchain.toml'].every((path) => keyed.has(path)),
    store
  );
  assert.ok(
    !paths.some((path) => /^scripts\/ci\//.test(path) && keyed.has(path)),
    `${store}: no CI script is a key input`
  );
});

test("the stored dev programs are built as their key's spec says", () => {
  // The flags that decide what the build is belong to the spec (core-select.mjs DEV_BUILD); the rest change no program.
  const built = { packages: [], bins: [], profile: 'dev', features: [], target: 'host' };
  const job = gate.jobs['mixdogd-linux'];
  const steps = stepsOf(job);
  const at = steps.findIndex((step) => step.name === 'Build the development programs for core-entry');
  assert.ok(at >= 0, 'the build step');
  const lines = steps[at].run.split('\n').filter((line) => /\bcargo build\b/.test(line));
  assert.equal(lines.length, 1);
  const tokens = lines[0]
    .slice(lines[0].indexOf('cargo build') + 'cargo build'.length)
    .trim()
    .split(/\s+/);
  for (let index = 0; index < tokens.length; index += 1) {
    const token = tokens[index];
    if (token === '-p') built.packages.push(tokens[++index]);
    else if (token === '--bin') built.bins.push(tokens[++index]);
    else if (token === '--release') built.profile = 'release';
    else if (token === '--profile') built.profile = tokens[++index];
    else if (token === '--target') built.target = tokens[++index];
    else if (token === '--features') built.features = tokens[++index].split(',');
    else if (token === '--manifest-path') index += 1;
    else assert.equal(token, '--locked', `cargo build flag ${token} is not modelled in DEV_BUILD`);
  }
  const { rustflags, wrapper, ...spec } = DEV_BUILD;
  assert.deepEqual(built, spec);
  // no build flags reach the step: from the workflow, the job, the step, or what an earlier step leaves in $GITHUB_ENV
  assert.equal(rustflags, '');
  const BUILD_ENV = /RUSTFLAGS|RUSTC_WRAPPER|CARGO_PROFILE_/;
  for (const value of [gate.env, job.env, steps[at].env, steps[at].run])
    assert.doesNotMatch(JSON.stringify(value ?? ''), BUILD_ENV);
  for (const step of steps.slice(0, at).filter((earlier) => /GITHUB_ENV/.test(earlier.run ?? '')))
    assert.doesNotMatch(step.run, BUILD_ENV, step.name);
  const threads = steps.findIndex((step) => step.uses === './.github/actions/rustc-threads');
  assert.equal(threads >= 0 && threads < at ? 'rustc-threads' : 'none', wrapper);
});

test('the core inputs cover every path outside native/core that a tracked core source reads', () => {
  assert.deepEqual(inputProblems(sourcePaths(), read), []);
  // a crate that starts reading a file outside the declared set fails here, by each way the scan resolves a path
  const crate = 'native/core/crates/mixdog-new';
  const sources = {
    [`${crate}/Cargo.toml`]: '',
    [`${crate}/src/lib.rs`]: 'const A: &str = include_str!("../../../../../apps/web/a.txt");',
    [`${crate}/tests/b.rs`]:
      'fn b() { std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../docs/b.md"); }\n' +
      'fn c() { std::path::Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(4).unwrap().join("design"); }\n' +
      '#[path = "../../../../../vendor/d.rs"] mod d;\nconst E: &[u8] = mixdog_testkit::fixture_bytes!("../../../../LICENSE");\n' +
      'fn f() { let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(4).unwrap(); }',
    // every form an include path takes: concat! of the manifest directory, across lines, cfg_attr(path), a run-time concat!
    [`${crate}/src/catalog.rs`]:
      'const C: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../../apps/web/catalog.json"));\n' +
      'const D: &str = include_str!(\n    concat!(\n        env!("CARGO_MANIFEST_DIR"),\n        "/../../../../apps/web/split.json",\n    )\n);\n' +
      '#[cfg_attr(windows, path = "../../../../../apps/web/win.rs")]\nmod w;\n' +
      'fn r() { std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../../apps/web/run.bin")).unwrap(); }\n' +
      // an include the scan cannot name is a reach all the same, never none
      'const P: &str = "x";\nconst U: &str = include_str!(P);\n' +
      // a comment and a string name nothing
      '// include_str!("../../../../../apps/web/comment.txt")\nconst S: &str = "include_str!(\\"../../../../../apps/web/string.txt\\")";\n' +
      // every delimiter a macro call takes, and an attribute spread over lines
      'const B: &str = include_str!["../../../../../apps/web/bracket.txt"];\n' +
      'const R: &str = include_str!{ concat![env!("CARGO_MANIFEST_DIR"), "/../../../../apps/web/brace.txt"] };\n' +
      '#[cfg_attr(\n    windows,\n    path = "../../../../../apps/web/spread.rs"\n)]\nmod spread;\n' +
      'const Q: &str = include_bytes![P];\n',
  };
  const problems = inputProblems(Object.keys(sources), (path) => sources[path]);
  for (const wanted of [
    /reads apps\/web\/a\.txt/,
    /reads docs\/b\.md/,
    /tests\/b\.rs:2 reads design,/,
    /reads vendor\/d\.rs/,
    /reads LICENSE/,
    /tests\/b\.rs:5 reaches the repository root/,
    /catalog\.rs:1 reads apps\/web\/catalog\.json/,
    /catalog\.rs:2 reads apps\/web\/split\.json/,
    /catalog\.rs:8 reads apps\/web\/win\.rs/,
    /catalog\.rs:10 reads apps\/web\/run\.bin/,
    /catalog\.rs:12 reaches an include path the scan cannot resolve/,
    /catalog\.rs:15 reads apps\/web\/bracket\.txt/,
    /catalog\.rs:16 reads apps\/web\/brace\.txt/,
    /catalog\.rs:17 reads apps\/web\/spread\.rs/,
    /catalog\.rs:22 reaches an include path the scan cannot resolve/,
  ])
    assert.ok(
      problems.some((problem) => wanted.test(problem)),
      `${wanted} in ${problems.join('; ')}`
    );
  assert.ok(!problems.some((problem) => /comment\.txt|string\.txt/.test(problem)), problems.join('; '));
  // the daemon's embedded catalogs and browser-engine's approval classification corpus are core inputs
  assert.ok(isCoreInput('native/core/crates/mixdog-app-server-daemon/src/native-ui-catalogs.json'));
  assert.ok(isCoreInput('native/core/crates/mixdog-browser-engine/src/approval/approval-classification.json'));
  // and a reach to the repository root is accepted only with what it reads reviewed, inside the declared set
  assert.ok(
    isCoreInput('src/runtime/agent/x.json') &&
      isCoreInput('native/core/Cargo.lock') &&
      !isCoreInput('apps/sample/src/x.ts')
  );
});

test('every crate that reads an input INPUT_READERS names is listed for it', () => {
  assert.deepEqual(readerProblems(sourcePaths(), read), []);
  const dir = (name) => `native/core/crates/${name}`;
  const sources = {
    'src/data/a.json': '',
    'src/run.mjs': "import { b } from '../lib/b.mjs';\n",
    'lib/b.mjs': '',
    ...Object.fromEntries(
      ['embeds', 'tests-it', 'starts', 'shares', 'walks'].map((name) => [
        `${dir(name)}/Cargo.toml`,
        `[package]\nname = "${name}"\n`,
      ])
    ),
    [`${dir('embeds')}/src/lib.rs`]: 'const A: &str = include_str!("../../../../../src/data/a.json");\n',
    [`${dir('tests-it')}/src/lib.rs`]:
      '#[cfg(test)]\nmod tests {\n    const A: &str = include_str!("../../../../../src/data/a.json");\n}\n',
    [`${dir('starts')}/tests/it.rs`]:
      'fn m() { std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../src/run.mjs"); }\n',
    // compiles a test source of another crate, which reads the file from there
    [`${dir('shares')}/tests/it.rs`]: '#[path = "../../starts/tests/it.rs"]\nmod it;\n',
    [`${dir('walks')}/tests/it.rs`]:
      'fn w() { std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../src/data"); }\n',
  };
  const problems = (entries) => readerProblems(Object.keys(sources), (path) => sources[path], entries).sort();
  const complete = [
    { inputs: /^src\/data\//, product: ['embeds'], tests: ['tests-it', 'walks'] },
    { inputs: /^lib\//, tests: ['shares', 'starts'] },
  ];
  assert.deepEqual(problems(complete), []);
  assert.deepEqual(
    problems([
      { inputs: /^src\/data\//, tests: ['embeds'] },
      { inputs: /^lib\//, tests: ['walks'] },
    ]),
    [
      'INPUT_READERS /^lib\\// lists walks, which reads none of it: remove it',
      `${dir('embeds')}/src/lib.rs: the build of embeds reads src/data/a.json: list it as a product reader`,
      `${dir('starts')}/tests/it.rs: shares reads lib/b.mjs: list it as a reader`,
      `${dir('starts')}/tests/it.rs: starts reads lib/b.mjs: list it as a reader`,
      `${dir('tests-it')}/src/lib.rs: tests-it reads src/data/a.json: list it as a reader`,
      `${dir('walks')}/tests/it.rs: walks reads src/data/a.json: list it as a reader`,
    ]
  );
});

test('every test that starts a program of another package is listed with it, and every lane builds the package list of the selection', () => {
  assert.deepEqual(programProblems(sourcePaths(), read), []);
  for (const job of ['core-build-linux', 'core-tests-windows']) {
    const builds = stepsOf(gate.jobs[job]).filter((step) =>
      /cargo nextest (archive|list) --manifest-path/.test(step.run ?? '')
    );
    assert.ok(builds.length, `${job}: its build`);
    for (const step of builds) {
      assert.equal(step.env.ARCHIVE_ARGS, '${{ needs.changes.outputs.core_build_args }}', job);
      assert.match(step.run, /--tests \$ARCHIVE_ARGS/, job);
    }
  }
  const dir = (name) => `native/core/crates/${name}`;
  const manifest = (name, more = '') => `[package]\nname = "${name}"\n${more}`;
  const beside = (name) =>
    `fn p() { let exe = std::env::current_exe().unwrap(); exe.parent().and_then(Path::parent).unwrap().join("${name}"); }\n`;
  const sources = {
    [`${dir('server')}/Cargo.toml`]: manifest('server', '[[bin]]\nname = "serverd"\n[[test]]\nname = "it"\n'),
    [`${dir('server')}/tests/it.rs`]: 'fn own() { bin_exe!("serverd"); }\n',
    [`${dir('bare')}/Cargo.toml`]: manifest('bare'),
    [`${dir('bare')}/src/main.rs`]: 'fn main() {}\n',
    [`${dir('ui')}/Cargo.toml`]: manifest('ui'),
    [`${dir('ui')}/tests/it.rs`]: beside('serverd.exe'),
    [`${dir('ui')}/src/lib.rs`]: '#[cfg(test)]\nmod tests {\n    fn s() { Command::new("bare"); }\n}\n',
    [`${dir('ui')}/src/find.rs`]: beside('serverd'),
    [`${dir('any')}/Cargo.toml`]: manifest('any'),
    [`${dir('any')}/tests/it.rs`]: beside('unnamed'),
  };
  const source = (path) => {
    assert.ok(path in sources, path);
    return sources[path];
  };
  const problems = (listed) => programProblems(Object.keys(sources), source, listed).sort();
  assert.deepEqual(problems({}), [
    `${dir('any')}/tests/it.rs looks for a program beside the test: list it in TEST_PROGRAMS with the packages that build it`,
    `${dir('ui')}/src/lib.rs looks for a program of bare: list it in TEST_PROGRAMS with the packages that build it`,
    `${dir('ui')}/tests/it.rs looks for a program of server: list it in TEST_PROGRAMS with the packages that build it`,
  ]);
  assert.deepEqual(
    problems({
      [`${dir('any')}/tests/it.rs`]: { packages: [] },
      [`${dir('ui')}/src/lib.rs`]: { packages: ['bare'] },
      [`${dir('ui')}/tests/it.rs`]: { packages: [] },
      [`${dir('server')}/tests/it.rs`]: { packages: [] },
    }),
    [
      `TEST_PROGRAMS names ${dir('server')}/tests/it.rs, which looks for no program: remove it`,
      `TEST_PROGRAMS ${dir('ui')}/src/lib.rs: bare has no [[test]], so no build of it holds its program`,
    ]
  );
});

test('ci.yml: the format check runs in changes before downstream fan-out, follows its files on PRs, and fails on format drift', () => {
  for (const path of [
    'native/mixdog-computer/src/main.rs',
    'native/mixdog-spawn/src/lib.rs',
    'native/rustfmt.toml',
    'scripts/rust-core/tree-helper/src/main.rs',
  ])
    assert.ok(selected([path]).includes('rustfmt'), path);
  assert.ok(!selected(['docs/notes.md']).includes('rustfmt'));

  // Structural early-stop: rustfmt runs inside `changes` before downstream fan-out, and every other job depends on `changes`
  // (directly or transitively) so a format failure stops the gate early.
  const changeSteps = stepsOf(gate.jobs.changes);
  const fmtStep = changeSteps.find((step) => /cargo fmt --manifest-path/.test(step.run));
  assert.ok(fmtStep, 'changes has a rustfmt step');
  assert.ok(
    changeSteps.findIndex((step) => step.id === 'paths') < changeSteps.indexOf(fmtStep) &&
      changeSteps.indexOf(fmtStep) < changeSteps.findIndex((step) => step.id === 'core'),
    'rustfmt runs after path selection and before core selection/fan-out'
  );
  for (const name of Object.keys(gate.jobs)) {
    if (name === 'changes') continue;
    assert.ok(ancestors(gate.jobs, name).has('changes'), `${name} is gated behind changes (and its rustfmt step)`);
  }

  // Execution behaviour: execute the step's script against a temp repo with stub cargo and rustfmt binaries.
  const dir = mkdtempSync(join(tmpdir(), 'rustfmt-step-'));
  const slash = (p) => p.replaceAll('\\', '/');
  try {
    const bin = join(dir, 'bin');
    const callsLog = join(dir, 'calls.log');
    mkdirSync(bin, { recursive: true });
    for (const file of [
      'native/core/Cargo.lock',
      'native/mixdog-spawn/Cargo.lock',
      'scripts/rust-core/tree-helper/Cargo.toml',
    ]) {
      mkdirSync(dirname(join(dir, file)), { recursive: true });
      writeFileSync(join(dir, file), '');
    }
    writeFileSync(
      join(bin, 'cargo'),
      `#!/bin/sh
if [ "$1" = "metadata" ]; then
  manifest=""
  prev=""
  for arg in "$@"; do
    if [ "$prev" = "--manifest-path" ]; then manifest="$arg"; fi
    prev="$arg"
  done
  case "$manifest" in
    native/core/Cargo.toml)
      printf '{"workspace_members":["a#0.1.0","b#0.1.0","c#0.1.0"],"packages":[{"id":"a#0.1.0","name":"crate-a","manifest_path":"${slash(dir)}/native/core/crates/crate-a/Cargo.toml","dependencies":[{"name":"regress","path":"${slash(dir)}/native/core/vendor/regress"}]},{"id":"b#0.1.0","name":"crate-b","manifest_path":"${slash(dir)}/native/core/crates/crate-b/Cargo.toml","dependencies":[]},{"id":"c#0.1.0","name":"crate-c","manifest_path":"${slash(dir)}/native/core/crates/crate-c/Cargo.toml","dependencies":[]}]}\\n'
      ;;
    native/mixdog-spawn/Cargo.toml)
      printf '{"workspace_members":["s#0.1.0"],"packages":[{"id":"s#0.1.0","name":"mixdog-spawn"}]}\\n'
      ;;
    scripts/rust-core/tree-helper/Cargo.toml)
      printf '{"workspace_members":["t#0.1.0"],"packages":[{"id":"t#0.1.0","name":"tree-helper"}]}\\n'
      ;;
    *)
      exit 1
      ;;
  esac
  exit 0
fi
echo "cargo $*" >> "${slash(callsLog)}"
if [ "$FAIL_CARGO" = 1 ]; then exit 1; fi
`,
      { mode: 0o755 }
    );
    writeFileSync(join(bin, 'rustfmt'), `#!/bin/sh\necho "rustfmt $*" >> "${slash(callsLog)}"\n`, { mode: 0o755 });
    const scriptPath = join(dir, 'fmt.sh');
    writeFileSync(scriptPath, fmtStep.run);
    const runFmt = (extraEnv = {}) => {
      rmSync(callsLog, { force: true });
      const res = spawnSync(bashPath(), [slash(scriptPath)], {
        cwd: dir,
        encoding: 'utf8',
        env: {
          ...process.env,
          PATH: `${bin}${process.platform === 'win32' ? ';' : ':'}${process.env.PATH}`,
          FAIL_CARGO: '0',
          ...extraEnv,
        },
      });
      const calls = existsSync(callsLog) ? readFileSync(callsLog, 'utf8').trim().split(/\r?\n/).filter(Boolean) : [];
      return { status: res.status, calls };
    };

    const ok = runFmt();
    assert.equal(ok.status, 0, 'clean workspace passes rustfmt step');
    const coreFmtCalls = ok.calls.filter((line) =>
      line.startsWith('cargo fmt --manifest-path native/core/Cargo.toml ')
    );
    assert.ok(coreFmtCalls.length >= 1, 'native/core workspace members are formatted');
    for (const member of ['crate-a', 'crate-b', 'crate-c']) {
      assert.ok(
        coreFmtCalls.some((line) => line.includes(`-p ${member}`) && line.endsWith('-- --check')),
        `native/core member ${member} is checked`
      );
    }
    assert.ok(
      ok.calls.some(
        (line) =>
          line.startsWith('cargo fmt --manifest-path ') &&
          line.replaceAll('\\', '/').includes('/native/core/vendor/regress/Cargo.toml -- --check')
      ),
      'non-member local path dependencies are also formatted'
    );
    assert.ok(ok.calls.includes('cargo fmt --manifest-path native/mixdog-spawn/Cargo.toml -p mixdog-spawn -- --check'));
    assert.ok(
      ok.calls.includes('cargo fmt --manifest-path scripts/rust-core/tree-helper/Cargo.toml -p tree-helper -- --check')
    );

    assert.notEqual(runFmt({ FAIL_CARGO: '1' }).status, 0, 'cargo fmt mismatch fails changes');
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
  assert.doesNotMatch(runOf(gate.jobs['core-lint']), /cargo fmt|rustfmt --check/);
});

test('ci.yml: the doctests are a leg of their own beside the build, not a step of a test partition', () => {
  const doc = gate.jobs['core-doctests'];
  assert.deepEqual(needsOf(doc), ['changes']);
  assert.equal(doc.if, "needs.changes.outputs.core_doctests != '[]'");
  for (const pkg of ['mixdog-core-api', 'mixdog-image-egress'])
    assert.ok(
      stepsOf(doc).some((step) => step.if === `contains(fromJSON(needs.changes.outputs.core_doctests), '${pkg}')`),
      `${pkg} runs when the selection holds it`
    );
  assert.equal(doc.env.MIXDOG_LEG, 'linux/core-doctests/1of1');
  const runs = stepsOf(doc)
    .map((step) => step.run ?? '')
    .join('\n');
  for (const pkg of ['mixdog-core-api', 'mixdog-image-egress'])
    assert.match(runs, new RegExp(`run-doctest\\.mjs -p ${pkg} `));
  assert.doesNotMatch(JSON.stringify(gate.jobs['core-tests-linux']), /run-doctest/);
  assert.match(stepsOf(gate.jobs.complete)[0].run, /gate core-doctests "\$SEL_CORE_DOCTESTS" "\$CORE_DOCTESTS"/);
});

test('ci.yml: `changes` resolves a partial selection against the whole build once, with core-align.mjs', () => {
  const steps = stepsOf(gate.jobs.changes);
  const align = steps.find((step) => step.id === 'align');
  assert.ok(steps.indexOf(align) > steps.findIndex((step) => step.id === 'core'));
  // a whole selection passes; a partial one is widened
  assert.match(
    align.run,
    /if \[\[ "\$SCOPE" != packages \]\]; then\s+printf 'packages=%s\\nfeatures=%s\\n' "\$SELECTION" "\$FEATURES"/
  );
  // the indented tree, uncoloured so its marks parse, which tells host builds from target builds, and rounds to a
  // fixed point rather than a count
  assert.match(align.run, /cargo tree --locked --color never --charset utf8 -f '\{p\} \{f\}' --workspace/);
  assert.equal(
    align.run.match(/cargo tree /g)?.length,
    align.run.match(/cargo tree --locked --color never /g)?.length,
    'every tree the step parses is uncoloured'
  );
  assert.doesNotMatch(align.run, /--prefix none|\$round/);
  assert.match(align.run, /while true; do/);
  assert.match(align.run, /if \[\[ "\$packages\|\$selection_features" == "\$last" \]\]; then[\s\S]*?exit 1/);
  assert.match(
    align.run,
    /if node \.\.\/\.\.\/scripts\/ci\/core-align\.mjs check --whole "\$RUNNER_TEMP\/tree-whole\.txt" --tree "\$RUNNER_TEMP\/tree-selection\.txt"; then break; fi/
  );
  assert.equal(gate.jobs.changes.outputs.core_build_args, '${{ steps.align.outputs.packages }}');
  assert.equal(gate.jobs.changes.outputs.core_build_features, '${{ steps.align.outputs.features }}');
  // no job builds part of an archive or merges one
  for (const name of Object.keys(gate.jobs)) assert.doesNotMatch(name, /merge|half/, name);
});

test('ci.yml: DESKTOP_CORE_CRATES matches the core crates native/desktop builds by path', () => {
  const pathsRun = stepsOf(gate.jobs.changes).find((step) => step.id === 'paths').run;
  const match = /DESKTOP_CORE_CRATES='mixdog-\(([^)]+)\)'/.exec(pathsRun);
  assert.ok(match, 'DESKTOP_CORE_CRATES pattern present in changes.paths');
  const listed = match[1]
    .split('|')
    .map((suffix) => `mixdog-${suffix}`)
    .sort();
  // Every mixdog- package in the desktop's lockfile is a core crate it builds by path (none comes from a registry).
  const lock = read('native/desktop/Cargo.lock');
  const actual = [...lock.matchAll(/^name = "(mixdog-[^"]+)"$/gm)].map(([, name]) => name).sort();
  assert.deepEqual(listed, actual);
  assert.match(pathsRun, /flag desktop "\^\(native\/desktop\/\|native\/core\/crates\/\$\{DESKTOP_CORE_CRATES\}\//);
  // The other crates by path come from the desktop's own folder, bring it up to date, or know which addresses are of the web.
  const own = readdirSync(new URL('native/desktop/crates/', ROOT));
  const others = [...lock.matchAll(/^name = "(coy-[^"]+)"$/gm)]
    .map(([, name]) => name)
    .filter((name) => !own.includes(name));
  assert.ok(others.length > 0);
  for (const name of others) {
    const path = ['native/install', 'native/coy-engine']
      .map((workspace) => `${workspace}/crates/${name}/src/lib.rs`)
      .find((file) => existsSync(new URL(file, ROOT)));
    assert.ok(path && selected([path]).includes('desktop'), `${name}: ${path}`);
  }
});

test('ci.yml: PHONE_CORE_CRATES matches the core crates native/phone builds by path', () => {
  const pathsRun = stepsOf(gate.jobs.changes).find((step) => step.id === 'paths').run;
  const match = /PHONE_CORE_CRATES='mixdog-\(([^)]+)\)'/.exec(pathsRun);
  assert.ok(match, 'PHONE_CORE_CRATES pattern present in changes.paths');
  const listed = match[1]
    .split('|')
    .map((suffix) => `mixdog-${suffix}`)
    .sort();
  const lock = read('native/phone/Cargo.lock');
  const actual = [...lock.matchAll(/^name = "(mixdog-[^"]+)"$/gm)].map(([, name]) => name).sort();
  assert.deepEqual(listed, actual);
});

test('ci.yml: the phone job installs the parts of the Android SDK that the app is built with', () => {
  const install = stepsOf(gate.jobs.phone).find(({ name }) => name === 'Install the parts of the Android SDK').run;
  const build = read('native/phone/android/app/build.gradle.kts');
  const [, major, minor] = /release\((\d+)\) \{ minorApiLevel = (\d+) \}/.exec(build);
  const [, tools] = /buildToolsVersion = "([^"]+)"/.exec(build);
  assert.ok(install.includes(`"platforms;android-${major}.${minor}"`), install);
  assert.ok(install.includes(`"build-tools;${tools}"`), install);
  assert.match(install, /import\('\.\/scripts\/phone\/build-android\.mjs'\)/);
  const sign = stepsOf(gate.jobs.phone).find(({ name }) => name === 'Sign the app with a key of this run').run;
  assert.ok(sign.includes(`build-tools/${tools}/apksigner`), sign);
});

test('ci.yml: SPAWN_CORE_CRATES matches native/mixdog-spawn core path-dependency closure', () => {
  const pathsRun = stepsOf(gate.jobs.changes).find((step) => step.id === 'paths').run;
  const match = /SPAWN_CORE_CRATES='mixdog-\(([^)]+)\)'/.exec(pathsRun);
  assert.ok(match, 'SPAWN_CORE_CRATES pattern present in changes.paths');
  const listed = match[1]
    .split('|')
    .map((suffix) => `mixdog-${suffix}`)
    .sort();

  // The locked standalone build lists every path dependency without requiring a registry download.
  const lock = read('native/mixdog-spawn/Cargo.lock');
  const actual = [...lock.matchAll(/^name = "(mixdog-[^"]+)"$/gm)]
    .map(([, name]) => name)
    .filter((name) => name !== 'mixdog-spawn')
    .sort();
  assert.deepEqual(listed, actual);
});

test('every crate the released programs link makes a release due', () => {
  const root = fileURLToPath(ROOT);
  for (const [job, workspace] of [
    ['build', 'native/core'],
    ['desktop', 'native/desktop'],
    ['engine', 'native/coy-engine'],
  ]) {
    // The engine's steps are an action's, which a run by hand uses too.
    const steps = release.jobs[job].steps
      .flatMap(({ uses = '', run = '' }) =>
        uses.startsWith('./')
          ? parse(read(`${uses.slice(2)}/action.yml`)).runs.steps.map((step) => step.run ?? '')
          : run
      )
      .join('\n');
    const args = ['metadata', '--locked', '--no-deps', '--format-version', '1'];
    const metadata = execFileSync('cargo', args, { cwd: join(root, workspace), encoding: 'utf8', maxBuffer: 1 << 28 });
    const crates = new Map(JSON.parse(metadata).packages.map((crate) => [crate.name, crate]));
    const linked = new Set();
    const sources = new Set();
    const link = (name) => {
      if (linked.has(name)) return;
      linked.add(name);
      for (const { name: needed, kind, optional, path } of crates.get(name).dependencies) {
        // The test helpers are a dependency only of the feature that tests turn on.
        if (!path || kind === 'dev' || (optional && needed === 'mixdog-testkit')) continue;
        if (crates.has(needed)) link(needed);
        else {
          // A package outside the workspace may build the library of another folder (mixdog-secure-desktop).
          const manifest = readFileSync(join(path, 'Cargo.toml'), 'utf8');
          sources.add(join(path, /^\[lib\]\n(?:(?!\[).*\n)*?path = "(.+)"$/m.exec(manifest)?.[1] ?? 'src/lib.rs'));
        }
      }
    };
    const programs = [...steps.matchAll(/ -p ([a-z-]+)/g)].map(([, name]) => name).filter((name) => crates.has(name));
    assert.ok(
      programs.length >= { build: 3, desktop: 3, engine: 1 }[job],
      `the programs that ${job} builds: ${programs}`
    );
    programs.forEach(link);
    assert.ok(linked.size > programs.length);
    for (const name of linked) {
      const built = programs.includes(name) ? ['bin', 'lib', 'custom-build'] : ['lib', 'proc-macro', 'custom-build'];
      for (const { kind, src_path } of crates.get(name).targets) if (built.includes(kind[0])) sources.add(src_path);
    }
    for (const source of sources) {
      const path = relative(root, source).split(sep).join('/');
      assert.ok(ships(path), path);
    }
  }
});
