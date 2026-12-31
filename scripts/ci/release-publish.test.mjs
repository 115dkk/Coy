import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import {
  chmodSync,
  copyFileSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { delimiter, dirname, join } from 'node:path';
import test from 'node:test';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { parse } from 'yaml';

import { INPUT_READERS } from './core-inputs.mjs';
import { compareVersions, describeChange, describeMerges, nextTag, parseTag, raise, ships } from './release-plan.mjs';

// What a rehearsal of release.yml never runs: the choice of the version and the commit a publication takes, the wait for main's
// gate, and the publication itself. The steps run here as the workflow has them, against scratch repositories and a stand-in
// for gh.
const ROOT = new URL('../../', import.meta.url);
const release = parse(readFileSync(new URL('.github/workflows/release.yml', ROOT), 'utf8'));
const scriptOf = (job, name) => release.jobs[job].steps.find((step) => step.name === name).run;
const bash =
  process.platform === 'win32' ? `${process.env.ProgramFiles || 'C:/Program Files'}/Git/bin/bash.exe` : 'bash';

const base = mkdtempSync(join(tmpdir(), 'coy-release-'));
test.after(() => rmSync(base, { recursive: true, force: true }));
const SETTINGS = ['user.name=t', 'user.email=t@example.com', 'commit.gpgsign=false', 'tag.gpgsign=false'];
const git = (cwd, ...args) =>
  execFileSync('git', [...SETTINGS.flatMap((setting) => ['-c', setting]), ...args], { cwd, encoding: 'utf8' }).trim();

// gh writes its arguments down, one a line. It knows the published releases ($PUBLISHED), the commit of the newest run of the
// gate on main ($NEWEST) and the states the gate of one commit goes through ($GATE_STATES). The last two are lists, one an
// answer, and a "-" among them is an answer that fails. sleep takes no time.
const bin = join(base, 'bin');
mkdirSync(bin);
writeFileSync(
  join(bin, 'gh'),
  `#!/bin/sh
printf '%s\\n' "$@" >> "$GH_LOG"
[ "$1" = api ] || exit 0
answer() {
  said=$(echo "$2" | cut -d, -f"$(grep -c "$1" "$GH_LOG")")
  [ "$said" = - ] && exit 1
  echo "$said"
}
case "$*" in
  *"/releases?"*) for tag in $PUBLISHED; do echo "$tag"; done ;;
  *"/ci.yml/runs?event="*) answer '/ci.yml/runs?event=' "$NEWEST" ;;
  *"/ci.yml/runs?head_sha="*) answer '/ci.yml/runs?head_sha=' "$GATE_STATES" ;;
  *) exit 1 ;;
esac
`
);
writeFileSync(join(bin, 'sleep'), '#!/bin/sh\n');
for (const program of ['gh', 'sleep']) chmodSync(join(bin, program), 0o755);

let runs = 0;
const run = (script, cwd, env) => {
  runs += 1;
  const log = join(base, `gh-${runs}`);
  const output = join(base, `output-${runs}`);
  const { status, stdout, stderr } = spawnSync(bash, ['--noprofile', '--norc', '-eo', 'pipefail'], {
    cwd,
    encoding: 'utf8',
    input: script,
    env: {
      ...process.env,
      PUBLISHED: '',
      GITHUB_REPOSITORY: 'owner/repo',
      ...env,
      GH_LOG: log,
      GITHUB_OUTPUT: output,
      PATH: `${bin}${delimiter}${process.env.PATH}`,
    },
  });
  const text = (file) => (existsSync(file) ? readFileSync(file, 'utf8') : '');
  const outputs = {};
  const rest = text(output).split('\n');
  while (rest.length) {
    const line = rest.shift();
    const [, name, end] = /^(\w+)<<(.+)$/.exec(line) ?? [];
    if (name)
      outputs[name] = rest
        .splice(0, rest.indexOf(end) + 1)
        .slice(0, -1)
        .join('\n');
    else if (line) [outputs[line.split('=')[0]]] = line.split(/=(.*)/s).slice(1);
  }
  return { status, said: stdout + stderr, outputs, gh: text(log).trimEnd().split('\n').filter(Boolean) };
};

const SCRIPTS = ['scripts/check-release-version.mjs', 'scripts/ci/release-plan.mjs'];
const copyTo = (folder, files) => {
  for (const file of files) {
    mkdirSync(dirname(join(folder, file)), { recursive: true });
    copyFileSync(fileURLToPath(new URL(file, ROOT)), join(folder, file));
  }
};

/** A scratch repository with what the plan step runs and reads, on main. */
function scratch(name, line = { stage: 'pre', version: '0.1.0' }) {
  const repo = join(base, name);
  copyTo(repo, [...SCRIPTS, 'native/core/Cargo.toml', '.github/workflows/release.yml']);
  const write = (path, content) => {
    mkdirSync(dirname(join(repo, path)), { recursive: true });
    writeFileSync(join(repo, path), content);
  };
  let changes = 0;
  const commit = (message, path) => {
    changes += 1;
    if (path) write(path, `${changes}`);
    git(repo, 'add', '.');
    git(repo, 'commit', '-q', '--allow-empty', '-m', message);
    return git(repo, 'rev-parse', 'HEAD');
  };
  /** Merges a pull request whose one commit changes `path`, as GitHub does it: the title is the merge commit's body. */
  const merge = (number, title, path) => {
    git(repo, 'switch', '-q', '-c', `work-${number}`);
    commit('feat(desktop)!: a commit of the branch, which decides nothing', path);
    git(repo, 'switch', '-q', 'main');
    git(
      repo,
      'merge',
      '-q',
      '--no-ff',
      `work-${number}`,
      '-m',
      `Merge pull request #${number} from owner/work`,
      '-m',
      title
    );
    return git(repo, 'rev-parse', 'HEAD');
  };
  const stage = (next) => write('.github/release.json', JSON.stringify(next));
  git(base, 'init', '-q', '-b', 'main', repo);
  stage(line);
  commit('first');
  return { repo, commit, merge, stage };
}

const plan = (repo, { event = 'push', ref = 'refs/heads/main', input = '', published = '' } = {}) =>
  run(scriptOf('plan', 'Decide the version and whether to publish'), repo, {
    EVENT_NAME: event,
    REF_NAME: ref.replace(/^refs\/(heads|tags)\//, ''),
    INPUT_TAG: input,
    PUBLISHED: published,
    GITHUB_REF: ref,
    GITHUB_RUN_NUMBER: '7',
  });
const manual = (repo, input, options = {}) => plan(repo, { event: 'workflow_dispatch', input, ...options });

test('a push to main publishes the next pre-release when something that ships has changed since the last one', () => {
  const { repo, merge } = scratch('pushes');
  git(repo, 'tag', 'v0.1.0-pre.1');
  const published = 'voice-runtime-v1.10.2 v0.1.0-pre.1';
  const nothing = { build: 'false', publish: 'false' };
  assert.deepEqual(plan(repo, { published }).outputs, nothing, 'the commit of the last release');

  merge(5, 'docs: say more', 'docs/guide.md');
  merge(6, 'test(core): cover a case', 'native/core/crates/a/src/session/tests/steer.rs');
  const quiet = plan(repo, { published });
  assert.deepEqual(quiet.outputs, nothing);
  assert.match(quiet.said, /Nothing that goes into a release has changed since v0\.1\.0-pre\.1/);

  merge(7, 'fix(core): keep the time of a finished tool', 'native/core/crates/a/src/lib.rs');
  merge(8, "Merge upstream Mixdog's 126 commits", 'src/rules/shared/a.md');
  const sha = merge(9, 'docs: update @types/node words', 'NOTICE.md');
  const due = plan(repo, { published });
  assert.doesNotMatch(due.said, /finished tool/, 'a title, which anyone writes, stays out of the log');
  assert.deepEqual(due.outputs, {
    build: 'true',
    publish: 'true',
    tag: 'v0.1.0-pre.2',
    new_tag: 'true',
    prerelease: 'true',
    version: '0.1.0-pre.2',
    sha,
    previous: 'v0.1.0-pre.1',
    changes: [
      '### Fixed',
      '',
      '- Keep the time of a finished tool (#7)',
      '',
      '### Also changed',
      '',
      "- Merge upstream Mixdog's 126 commits (#8)",
      '- Update @\u200btypes/node words (#9)',
    ].join('\n'),
  });

  // A tag whose release never came out keeps its number taken, and its changes stay due.
  git(repo, 'tag', 'v0.1.0-pre.2');
  const { tag, previous } = plan(repo, { published }).outputs;
  assert.deepEqual([tag, previous], ['v0.1.0-pre.3', 'v0.1.0-pre.1']);
});

test('the first preview is the last pre-release under its own name, and titles raise the ones after it', () => {
  const { repo, merge, stage, commit } = scratch('previews');
  git(repo, 'tag', 'v0.1.0-pre.4');
  stage({ stage: 'preview', version: '0.1.0' });
  const sha = commit('chore: Coy does its job');
  const first = plan(repo, { published: 'v0.1.0-pre.4' }).outputs;
  assert.deepEqual([first.tag, first.prerelease, first.sha], ['v0.1.0', 'true', sha], 'still a pre-release on GitHub');

  git(repo, 'tag', 'v0.1.0');
  const published = 'v0.1.0-pre.4 v0.1.0';
  assert.equal(plan(repo, { published }).outputs.publish, 'false', 'nothing merged since');
  merge(1, 'fix: a', 'native/core/a.rs');
  assert.equal(plan(repo, { published }).outputs.tag, 'v0.1.1');
  merge(2, 'feat: a page about it', 'docs/b.md');
  assert.equal(plan(repo, { published }).outputs.tag, 'v0.1.1', 'a feature that ships nothing raises nothing');
  merge(3, 'feat(desktop): b', 'native/desktop/b.rs');
  assert.equal(plan(repo, { published }).outputs.tag, 'v0.2.0');

  // Back to pre-releases, for the version the changes lead to.
  stage({ stage: 'pre', version: '0.1.0' });
  commit('chore: a pre-release first');
  assert.equal(plan(repo, { published }).outputs.tag, 'v0.2.0-pre.1');
  stage({ stage: 'stable', version: '0.1.0' });
  commit('chore: too early');
  const early = plan(repo, { published });
  assert.equal(early.status, 1);
  assert.match(early.said, /the next version is 0\.2\.0, and the stage "stable" .* is for those from 1\.0\.0 on/);
  stage({ stage: 'stable', version: '1.0.0' });
  commit('chore: 1.0');
  const { tag, prerelease } = plan(repo, { published }).outputs;
  assert.deepEqual([tag, prerelease], ['v1.0.0', 'false']);
});

test('the first stable release may change nothing but the stage', () => {
  const { repo, stage, commit } = scratch('stable', { stage: 'preview', version: '0.1.0' });
  git(repo, 'tag', 'v0.9.0');
  stage({ stage: 'stable', version: '1.0.0' });
  commit('chore: Coy is stable');
  const { tag, prerelease } = plan(repo, { published: 'v0.9.0' }).outputs;
  assert.deepEqual([tag, prerelease], ['v1.0.0', 'false']);
  git(repo, 'tag', 'v1.0.0');
  assert.equal(plan(repo, { published: 'v0.9.0 v1.0.0' }).outputs.publish, 'false');
});

test('a run that names a tag publishes the commit of an existing one, and main tip for a new one on main', () => {
  const { repo, commit } = scratch('named');
  const tagged = git(repo, 'rev-parse', 'HEAD');
  git(repo, 'tag', 'v0.1.0-pre.1');
  git(repo, 'tag', '-a', 'v0.1.0-pre.2', '-m', 'second');
  const tip = commit('second', 'native/core/a.rs');
  const of = ({ tag, new_tag, version, publish, sha }) => ({ tag, new_tag, version, publish, sha });
  const existing = { tag: 'v0.1.0-pre.1', new_tag: 'false', version: '0.1.0-pre.1', publish: 'true', sha: tagged };
  assert.deepEqual(of(manual(repo, 'v0.1.0-pre.1').outputs), existing);
  assert.equal(manual(repo, 'v0.1.0-pre.2').outputs.sha, tagged, 'an annotated tag names its commit');

  const made = { tag: 'v0.1.0-pre.3', new_tag: 'true', version: '0.1.0-pre.3', publish: 'true', sha: tip };
  assert.deepEqual(of(manual(repo, 'v0.1.0-pre.3').outputs), made);
  // The proof of a release names the branch of its run, and an installed Coy asks for main's.
  for (const elsewhere of [
    manual(repo, 'v0.1.0-pre.3', { ref: 'refs/heads/work' }),
    manual(repo, 'v0.1.0-pre.1', { ref: 'refs/heads/work' }),
    plan(repo, { ref: 'refs/tags/v0.1.0-pre.1' }),
  ]) {
    assert.equal(elsewhere.status, 1);
    assert.match(elsewhere.said, /only a run on main publishes: .* with v0\.1\.0-pre\.[13] as its tag/);
  }

  for (const input of ['0.1.0-pre.1', 'v0.1.0-pre.01', 'v0.1-pre.1', 'voice-runtime-v1.10.2', 'v0.1.0-pre.1 ']) {
    const refused = manual(repo, input);
    assert.equal(refused.status, 1, input);
    assert.match(refused.said, /is not a version tag/, input);
  }
  const early = manual(repo, 'v0.1.0');
  assert.equal(early.status, 1, 'a version without -pre while the stage is "pre"');
  assert.match(early.said, /Coy publishes pre-releases/);
  const previews = scratch('named-previews', { stage: 'preview', version: '0.1.0' }).repo;
  assert.deepEqual(
    [manual(previews, 'v0.3.0').outputs.prerelease, manual(previews, 'v0.3.1-pre.1').outputs.prerelease],
    ['true', 'true']
  );
  assert.match(manual(previews, 'v1.0.0').said, /Coy publishes previews below 1\.0\.0/);
  const published = manual(repo, 'v0.1.0-pre.1', { published: 'v0.1.0-pre.1' });
  assert.equal(published.status, 1);
  assert.match(published.said, /published already/);
  const older = manual(repo, 'v0.1.0-pre.1', { published: 'v0.1.0-pre.2' });
  assert.equal(older.status, 1);
  assert.match(older.said, /v0\.1\.0-pre\.2 is published, and v0\.1\.0-pre\.1 comes before it/);
  assert.equal(manual(repo, 'v0.1.0-pre.2', { published: 'v0.1.0-pre.1' }).status, 0);
});

test('a pull request and a run without a tag rehearse the checked-out commit and publish nothing', () => {
  const { repo } = scratch('rehearsals');
  const sha = git(repo, 'rev-parse', 'HEAD');
  for (const { outputs } of [plan(repo, { event: 'pull_request', ref: 'refs/pull/9/merge' }), manual(repo, '')]) {
    assert.match(outputs.version, /^\d+\.\d+\.\d+-rehearsal\.7$/);
    assert.deepEqual({ ...outputs, version: '' }, { build: 'true', publish: 'false', version: '', sha });
  }
});

test('the version chosen always comes after every published one', () => {
  // A long history of releases in all stages, with every kind of change between them.
  const kinds = ['other', 'fix', 'feat', 'breaking'];
  const published = [];
  const since = new Map();
  for (let i = 0; i < 400; i += 1) {
    const version = i < 200 ? '0.1.0' : i < 300 ? '1.0.0' : '3.0.0';
    const stage = (i >> 4) % 3 === 0 ? 'pre' : i < 200 ? 'preview' : 'stable';
    for (const list of since.values()) list.push(kinds[((i * 7) % 11) % 4]);
    const tag = nextTag({ stage, version }, { published, tags: published, kindsSince: (last) => since.get(last) });
    for (const before of published)
      assert.ok(compareVersions(parseTag(tag), parseTag(before)) > 0, `${tag} after ${before}`);
    assert.equal(Boolean(parseTag(tag).pre), stage === 'pre');
    published.push(tag);
    since.set(tag, []);
  }
  assert.ok(published.length === 400 && published.includes('v3.0.0'));

  const [line, preview] = ['pre', 'preview'].map((stage) => ({ stage, version: '0.1.0' }));
  const history = (tags, published = tags, kinds = []) => ({ tags, published, kindsSince: () => kinds });
  // A version published by name goes on from there, in either stage.
  assert.equal(nextTag(line, history(['v0.9.0-pre.1'])), 'v0.9.0-pre.2');
  assert.equal(nextTag(preview, history(['v0.9.0-pre.1'])), 'v0.9.0');
  assert.equal(nextTag(preview, history(['v0.1.0', 'v0.1.1-pre.1'], undefined, ['fix'])), 'v0.1.1');
  assert.equal(nextTag(preview, history(['v0.1.0', 'v0.1.1-pre.1'], undefined, ['feat'])), 'v0.2.0');
  // A tag whose release never came out keeps its number taken.
  assert.equal(nextTag(preview, history(['v0.1.0', 'v0.1.1', 'v0.1.2'], [])), 'v0.1.3');
  assert.equal(nextTag(preview, history(['v0.1.0', 'v0.1.1'], ['v0.1.0'])), 'v0.1.2');
  assert.throws(() => nextTag(line, history(['v0.1.0-rc.1'])), /raise "version"/);
  assert.throws(() => nextTag(preview, history(['v1.0.0'])), /the stage "preview" .* is for those below 1\.0\.0/);
  assert.throws(() => nextTag(line, history([], ['v0.1.0-pre.1'])), /raise "version"/, 'the published version itself');
  for (const wrong of [{ stage: 'beta', version: '0.1.0' }, { stage: 'pre', version: '0.1.0-pre.1' }, { stage: 'pre' }])
    assert.throws(() => nextTag(wrong, history([])), /release\.json needs/);
});

test('versions compare as Semantic Versioning orders them, and changes raise them', () => {
  const order = [
    'v0.1.0-alpha',
    'v0.1.0-pre.2',
    'v0.1.0-pre.10',
    'v0.1.0-pre.10.1',
    'v0.1.0',
    'v0.1.1-pre.1',
    'v0.10.0',
    'v1.0.0',
  ];
  assert.deepEqual(
    [...order].reverse().sort((a, b) => compareVersions(parseTag(a), parseTag(b))),
    order
  );
  assert.deepEqual(raise([0, 1, 2], ['other', 'fix']), [0, 1, 3]);
  assert.deepEqual(raise([0, 1, 2], ['fix', 'feat']), [0, 2, 0]);
  assert.deepEqual(raise([0, 1, 2], ['breaking']), [0, 2, 0]);
  assert.deepEqual(raise([1, 4, 2], ['breaking', 'feat']), [2, 0, 0]);
  const kind = (title, message) => describeChange({ title, message }).kind;
  assert.deepEqual(
    ['feat(core): a', 'fix: a', 'perf: a', 'feat!: a', 'docs: a', 'Merge upstream', 'Note: a'].map((title) =>
      kind(title)
    ),
    ['feat', 'fix', 'fix', 'breaking', 'other', 'other', 'other']
  );
  assert.equal(kind('fix: a', 'fix: a\n\nBREAKING CHANGE: b'), 'breaking');
  assert.equal(kind('docs: say what a BREAKING CHANGE: is', 'docs: say what a BREAKING CHANGE: is'), 'other');
  assert.equal(describeMerges([{ title: 'Note: a' }]), '### Also changed\n\n- Note: a');

  // The publish job gets the list in one environment variable, which holds 128 KiB: the longest titles GitHub takes, 256
  // characters of up to 3 bytes, stay well inside it, and what is left out is the least.
  const long = Array.from({ length: 150 }, (_, i) => ({
    title: `${i < 140 ? 'docs' : 'feat'}: ${'가'.repeat(250)}`,
    number: i,
  }));
  const list = describeMerges(long);
  assert.ok(Buffer.byteLength(list) < 100_000);
  assert.match(list, /^### New\n/);
  assert.equal(list.match(/^- /gm).length, 100);
  assert.match(list, /\n\nAnd 50 more\.$/);
});

test('what an archive holds, and what decides it, makes a release due; tests, tools and texts do not', () => {
  for (const path of [
    'native/core/crates/a/src/lib.rs',
    'native/core/Cargo.lock',
    'native/desktop/assets/i18n/locales/ko.json',
    'native/mixdog-graph/src/main.rs',
    'native/coy-engine/crates/coy-engine/src/main.rs',
    'native/mixdog-secure-desktop/src/inject.rs',
    'native/gnome-extension/coy-windows@115dkk.github.io/extension.js',
    'src/rules/shared/05-tool-calls.md',
    'NOTICE.md',
    'LICENSES/rust-crates-NOTICE.txt',
    'rust-toolchain.toml',
    'scripts/npm-runtime-assets.mjs',
    'scripts/shell/tools.mjs',
    'native/coy-shell/patches/unabashed.patch',
  ])
    assert.ok(ships(path), path);
  for (const path of [
    '.github/workflows/ci.yml',
    '.gitignore',
    'README.md',
    'docs/testing.md',
    'package.json',
    'packages/protocol-client/src/index.ts',
    'scripts/ci/core-select.mjs',
    'scripts/shell/suite.mjs',
    'scripts/set-core-version.test.mjs',
    'src/lib/a.test.mjs',
    'native/.config/nextest.toml',
    'native/core/crates/a/tests/it/main.rs',
    'native/core/crates/a/src/session/tests.rs',
    'native/core/crates/a/src/session/undo_tests.rs',
    'native/core/crates/a/src/turn_ops_tests/stops.rs',
    'native/core/crates/a/benches/b.rs',
    'native/coy-engine/crates/coy-engine-host/examples/stand-in/main.rs',
    'native/core/crates/mixdog-testkit/src/lib.rs',
  ])
    assert.ok(!ships(path), path);
});

test('every file beyond the crates that the core is built from makes a release due', () => {
  const tracked = git(fileURLToPath(ROOT), 'ls-files').split('\n');
  const built = INPUT_READERS.filter(({ product }) => product?.length);
  assert.ok(built.length > 3);
  for (const { inputs } of built)
    for (const path of tracked) if (inputs.test(path) && !path.endsWith('.test.mjs')) assert.ok(ships(path), path);
});

test('a push to main and a version tag start a run; the tags of the runtime releases do not', () => {
  assert.deepEqual(release.on.push.branches, ['main']);
  const [pattern, ...others] = release.on.push.tags;
  assert.deepEqual(others, []);
  const matches = new RegExp(`^${pattern.replaceAll('.', '\\.').replaceAll('*', '[^/]*')}$`);
  for (const tag of ['v0.1.0-pre.1', 'v10.2.3-rc.1', 'v0.1.0']) assert.match(tag, matches);
  for (const tag of ['runtime-v0.4.2', 'voice-runtime-v1.10.2']) assert.doesNotMatch(tag, matches);
});

test('the pushes to main stand in one line, and no other run takes a place in it', () => {
  // GitHub's expression is JavaScript too.
  const [, expression] = /^release-\$\{\{(.+)\}\}$/.exec(release.concurrency.group);
  const line = (event_name, run_id, ref, number) =>
    new Function('github', `return ${expression}`)({ event_name, run_id, ref, event: { pull_request: { number } } });
  const main = 'refs/heads/main';
  assert.equal(line('push', 1, main), line('push', 2, main));
  const others = [
    line('workflow_dispatch', 3, main),
    line('workflow_dispatch', 4, main),
    line('push', 5, 'refs/tags/v0.1.0-pre.1'),
    line('pull_request', 6, 'refs/pull/9/merge', 9),
    line('pull_request', 7, 'refs/pull/8/merge', 8),
  ];
  assert.equal(new Set([line('push', 1, main), ...others]).size, 6);
  assert.equal(line('pull_request', 6, 'refs/pull/9/merge', 9), line('pull_request', 8, 'refs/pull/9/merge', 9));
});

test('a release of main waits for the gate of its own commit, and gives way to a newer push', () => {
  const wait = (states, newest = 'built') =>
    run(scriptOf('main_gate', "Wait for main's own run of the gate"), base, {
      SHA: 'built',
      GATE_STATES: states.join(','),
      NEWEST: newest,
    });
  const going = ['null null null', '-', 'queued null u', 'in_progress null u'];
  const passed = wait([...going, 'completed success u']);
  assert.equal(passed.status, 0, passed.said);
  assert.deepEqual(passed.outputs, { passed: 'true' });
  assert.ok(passed.gh.some((argument) => /ci\.yml\/runs\?head_sha=built&event=push&branch=main/.test(argument)));

  const replaced = wait([...going, 'completed cancelled u'], 'newer');
  assert.deepEqual([replaced.status, replaced.outputs], [0, { passed: 'false' }]);
  assert.match(replaced.said, /::notice::A newer push/);
  // Only a newer run of the gate says that a newer push came: a merge of documents moves main's tip and has no run. A question
  // without an answer is asked again.
  assert.ok(replaced.gh.some((argument) => argument.endsWith('ci.yml/runs?event=push&branch=main&per_page=1')));
  assert.ok(!replaced.gh.some((argument) => argument.includes('/commits/main')));
  const cancelled = ['completed cancelled u', 'completed cancelled u'];
  assert.deepEqual(wait(cancelled, '-,newer').outputs, { passed: 'false' });
  assert.equal(wait(cancelled, '-,built').status, 1);

  for (const states of [['completed failure u'], ['completed cancelled u'], ['completed timed_out u']]) {
    const failed = wait([...going, ...states]);
    assert.equal(failed.status, 1, states[0]);
    assert.deepEqual(failed.outputs, {});
    assert.match(failed.said, /::error::main's gate for built ended as/);
  }
  const forever = wait(Array.from({ length: 170 }, () => 'in_progress null u'));
  assert.equal(forever.status, 1);
  assert.match(forever.said, /did not end within/);
});

test('publishing makes a new tag at the built commit, and never publishes under a tag that changed meanwhile', () => {
  const { repo, commit } = scratch('published');
  const tagged = git(repo, 'rev-parse', 'HEAD');
  git(repo, 'tag', 'v0.1.0-pre.1');
  git(repo, 'tag', '-a', 'v0.1.0-pre.2', '-m', 'second');
  const built = commit('second', 'native/core/a.rs');
  // The repository on GitHub, as the publish job sees it: $GITHUB_SERVER_URL/$GITHUB_REPOSITORY.
  const remote = join(base, 'owner', 'repo');
  mkdirSync(dirname(remote));
  git(base, 'clone', '-q', '--bare', repo, remote);
  const publish = (tag, isNew, sha, { prerelease = true, published = '', signer = '' } = {}) => {
    const work = mkdtempSync(join(base, 'work-'));
    copyTo(work, SCRIPTS);
    mkdirSync(join(work, 'dist'));
    for (const file of ['notes.md', 'dist/a.tar.gz', 'dist/b.zip', 'dist/coy-setup-c', 'dist/SHA256SUMS'])
      writeFileSync(join(work, file), '');
    if (signer) writeFileSync(join(work, 'dist', `coy-phone-${tag.slice(1)}.apk`), '');
    const env = {
      TAG: tag,
      NEW_TAG: String(isNew),
      PRERELEASE: String(prerelease),
      SHA: sha,
      PUBLISHED: published,
      GITHUB_SERVER_URL: pathToFileURL(base).href,
      GITHUB_SHA: 'the-runs-own',
    };
    const may = run(scriptOf('publish', 'See whether it may be published'), work, env);
    assert.ok(!may.gh.includes('release'), 'looking publishes nothing');
    if (may.outputs.publish !== 'true') return { ...may, made: '', proved: [] };
    writeFileSync(join(work, 'attestation.json'), 'proof');
    const { gh, ...result } = run(scriptOf('publish', 'Publish the release'), work, {
      ...env,
      PROOF: 'attestation.json',
      SIGNER: signer,
    });
    const at = gh.indexOf('release');
    return {
      ...result,
      made: gh.slice(at).join(' '),
      proved: gh.slice(0, at).join(' ').split('attestation ').slice(1),
    };
  };
  const created = (tag, at, kind) =>
    `release create ${tag} --repo owner/repo ${at} ${kind} --title Coy ${tag} ` +
    `--notes-file notes.md dist/a.tar.gz dist/b.zip dist/coy-setup-c dist/SHA256SUMS dist/coy-${tag.slice(1)}.sigstore.json`;
  const pre = '--prerelease --latest=false';
  // A later merge that leaves the workflows alone changes nothing for this release.
  commit('third', 'native/core/b.rs');
  git(repo, 'push', '-q', remote, 'main');
  for (const [tag, isNew, sha, at, kind] of [
    ['v0.1.0-pre.3', true, built, `--target ${built}`, pre],
    ['v0.1.0-pre.1', false, tagged, '--verify-tag', pre],
    ['v0.1.0-pre.2', false, tagged, '--verify-tag', pre],
    ['v0.1.0', true, built, `--target ${built}`, '--latest'],
  ]) {
    const { status, said, made, proved } = publish(tag, isNew, sha, { prerelease: kind === pre });
    assert.equal(status, 0, said);
    assert.equal(made, created(tag, at, kind));
    // Each archive is held against the proof for what an installed Coy asks of it, before anything is published.
    assert.deepEqual(
      proved.map((line) => line.split(' ')[1]),
      ['dist/a.tar.gz', 'dist/b.zip', 'dist/coy-setup-c']
    );
    // The run's own commit: for an existing tag that is main's tip, and not the commit that was built.
    for (const line of proved) assert.match(line, / --source-digest the-runs-own .*release\.yml@refs\/heads\/main/);
  }
  // Signed by the owner's key, the app for phones is one of the files, and proved like them.
  const { status, said, made, proved } = publish('v0.1.0', true, built, { prerelease: false, signer: 'ab12' });
  assert.equal(status, 0, said);
  assert.match(made, / dist\/coy-setup-c dist\/coy-phone-0\.1\.0\.apk dist\/SHA256SUMS /);
  assert.equal(proved.at(-1).split(' ')[1], 'dist/coy-phone-0.1.0.apk');

  for (const [{ status, said, made }, why] of [
    [publish('v0.1.0-pre.1', true, built), /changed during this run/], // made by someone else while this run was building
    [publish('v0.1.0-pre.1', false, built), /changed during this run/], // moved
    [publish('v0.1.0-pre.3', false, built), /changed during this run/], // deleted
    // An old run, rerun after a newer version came out.
    [
      publish('v0.1.0-pre.3', true, built, { published: 'v0.1.0-pre.2 v0.1.0-pre.10' }),
      /v0\.1\.0-pre\.10 is published/,
    ],
    [publish('v0.1.0-pre.1', false, tagged, { published: 'v0.1.0-pre.1' }), /published already/],
  ]) {
    assert.equal(status, 1);
    assert.match(said, why);
    assert.equal(made, '');
  }

  // Once a merge has changed the workflows, GitHub refuses a new tag on the built commit; the release of that merge follows.
  commit('fourth', '.github/workflows/ci.yml');
  git(repo, 'push', '-q', remote, 'main');
  const late = publish('v0.1.0-pre.3', true, built);
  assert.equal(late.status, 0, late.said);
  assert.match(late.said, /::notice::The workflows on main changed/);
  assert.equal(late.made, '');
  assert.notEqual(publish('v0.1.0-pre.1', false, tagged).made, '', 'an existing tag needs no such permission');
});

test('the notes name the version, what changed since the last one and the files', () => {
  const work = join(base, 'notes');
  mkdirSync(join(work, 'dist'), { recursive: true });
  for (const file of ['a.tar.gz', 'b.zip', 'coy-setup-c']) writeFileSync(join(work, 'dist', file), file);
  const notes = (env) => {
    const { status, said } = run(scriptOf('publish', 'Write the checksums and the notes'), work, {
      TAG: 'v0.1.0-pre.2',
      SHA: 'abc',
      PRERELEASE: 'true',
      PREVIOUS: 'v0.1.0-pre.1',
      CHANGES: '### Fixed\n\n- A `b` $(c) (#1)',
      GITHUB_SERVER_URL: 'https://github.com',
      SIGNER: '',
      ...env,
    });
    assert.equal(status, 0, said);
    return readFileSync(join(work, 'notes.md'), 'utf8');
  };
  const text = notes({});
  assert.match(
    text,
    /^Coy v0\.1\.0-pre\.2, a pre-release built from abc\.\n\n## Changes since v0\.1\.0-pre\.1\n\n### Fixed\n\n- A `b` \$\(c\) \(#1\)\n\n/
  );
  assert.match(
    text,
    /\(https:\/\/github\.com\/owner\/repo\/compare\/v0\.1\.0-pre\.1\.\.\.v0\.1\.0-pre\.2\)\n\n## Files\n\n- \*\*Start here:\*\* `coy-setup-win32-x64\.exe` .*\n- `coy-0\.1\.0-pre\.2-\*`/
  );
  assert.match(
    readFileSync(join(work, 'dist/SHA256SUMS'), 'utf8'),
    /^[0-9a-f]{64} {2}a\.tar\.gz\n[0-9a-f]{64} {2}b\.zip\n[0-9a-f]{64} {2}coy-setup-c\n$/
  );
  assert.match(
    notes({ TAG: 'v0.1.0', PRERELEASE: 'false', CHANGES: '' }),
    /^Coy v0\.1\.0, built from abc\.\n\n## Changes since v0\.1\.0-pre\.1\n\n\[Every commit\]/
  );
  assert.match(
    notes({ PREVIOUS: '', CHANGES: '' }),
    /^Coy v0\.1\.0-pre\.2, a pre-release built from abc\.\n\n## Files\n/
  );
  assert.doesNotMatch(text, /Android/, "without the owner's key there is no app");
  writeFileSync(join(work, 'dist/coy-phone-0.2.0.apk'), 'app');
  assert.match(
    notes({ TAG: 'v0.2.0', SIGNER: 'ab12' }),
    /\n- `coy-phone-0\.2\.0\.apk` is the app for Android 12 and newer\. .* The SHA-256 of its signer is `ab12`\.\n- `coy-0\.2\.0-\*`/
  );
  assert.match(
    readFileSync(join(work, 'dist/SHA256SUMS'), 'utf8'),
    / {2}coy-setup-c\n[0-9a-f]{64} {2}coy-phone-0\.2\.0\.apk\n$/
  );
});

// Two stand-ins of the Android SDK and of Java. A key is a file that says "key of <name>", and an app that it signs has the digest of its name.
test('the app of a release is signed by the key of the ones before it, or stays out', () => {
  const digest = (name) => createHash('sha256').update(name).digest('hex');
  const sdk = join(base, 'sdk');
  const tools = join(sdk, 'build-tools', '37.0.0');
  mkdirSync(tools, { recursive: true });
  writeFileSync(
    join(tools, 'apksigner'),
    `#!/bin/sh
if [ "$1" = sign ]; then
  while [ $# -gt 1 ]; do case "$1" in --ks) store=$2 ;; --out) app=$2 ;; esac; shift; done
  grep -q '^key of ' "$store" && [ "$PASSWORD" = "$(sed 1d "$store")" ] || exit 1
  sed -n '1s/^key of //p' "$store" | tr -d '\\n' > "$app"
else
  for app; do :; done
  echo "Signer #1 certificate SHA-256 digest: $(sha256sum < "$app" | cut -d' ' -f1)"
fi
`
  );
  writeFileSync(join(bin, 'keytool'), `#!/bin/sh\nprintf 'key of the run\\nof-this-run' > "$3"\n`);
  for (const program of [join(tools, 'apksigner'), join(bin, 'keytool')]) chmodSync(program, 0o755);

  const signed = (before, key, password = 'secret') => {
    const cwd = mkdtempSync(join(base, 'signed-'));
    writeFileSync(join(cwd, 'unsigned.apk'), '');
    const ran = run(scriptOf('phone-app', 'Sign the app'), cwd, {
      ANDROID_HOME: sdk,
      RUNNER_TEMP: cwd,
      VERSION: '0.3.0',
      SIGNER_BEFORE: before,
      KEYSTORE: key && Buffer.from(key).toString('base64'),
      KEYSTORE_PASSWORD: key && password,
    });
    assert.equal(ran.status, 0, ran.said);
    assert.ok(!existsSync(join(cwd, 'key.p12')), 'the key is gone with the step');
    return { signer: ran.outputs.signer ?? '', error: /^::error::(.*)$/m.exec(ran.said)?.[1] ?? '', said: ran.said };
  };
  const mine = 'key of the owner\nsecret';
  assert.deepEqual([signed('', mine).signer, signed('', mine).error], [digest('the owner'), '']);
  assert.equal(signed(digest('the owner'), mine).signer, digest('the owner'));
  assert.equal(
    signed(digest('the owner'), mine, '\ufeffsecret\r\n').signer,
    digest('the owner'),
    'as Windows writes it'
  );

  const other = signed(digest('the owner'), 'key of somebody else\nsecret');
  assert.equal(other.signer, '');
  assert.match(
    other.error,
    new RegExp(`signed by ${digest('somebody else')}, and the releases before by ${digest('the owner')}`)
  );
  const wrong = signed(digest('the owner'), mine, 'another word');
  assert.equal(wrong.signer, '');
  assert.match(wrong.error, /key could not sign/);
  const none = signed(digest('the owner'), '');
  assert.deepEqual([none.signer, none.error], ['', '']);
  assert.match(none.said, /::notice::The app is not signed by the owner's key/);
});

test('the key that signed the app is written down as Android tells it', () => {
  const read = scriptOf('phone', 'Read whose key signs the app');
  const cwd = mkdtempSync(join(base, 'signer-'));
  mkdirSync(join(cwd, '.github'));
  const of = (line) => {
    writeFileSync(join(cwd, '.github', 'release.json'), JSON.stringify(line));
    return run(read, cwd, {}).outputs.signer;
  };
  assert.equal(of({ stage: 'preview' }), '');
  assert.equal(of({ stage: 'preview', androidSigner: 'ab12' }), 'ab12');
  const { androidSigner } = JSON.parse(readFileSync(new URL('.github/release.json', ROOT), 'utf8'));
  if (androidSigner !== undefined) assert.match(androidSigner, /^[0-9a-f]{64}$/);
  assert.equal(release.jobs['phone-app'].steps.at(1).env.SIGNER_BEFORE, '${{ needs.phone.outputs.signer }}');
  assert.equal(release.jobs.phone.outputs.signer, '${{ steps.signer.outputs.signer }}');
});

test('the release builds neither restore nor save a cache', () => {
  for (const [name, job] of Object.entries(release.jobs)) {
    for (const step of job.steps ?? []) assert.doesNotMatch(step.uses ?? '', /cache/i, name);
  }
});

// Whether the page tab opens the web is a setting of the person's (ADR 0030). The feature of that name is the engine's alone, for its own trial.
test('no release has the feature for the trial of the web in its engine', () => {
  const read = (path) => readFileSync(new URL(path, ROOT), 'utf8');
  assert.doesNotMatch(read('.github/workflows/release.yml'), /the-web|the_web/);
  assert.match(read('.github/workflows/servo-spike.yml'), /inputs\.the_web && 'the-web' \|\| ''/);
  const steps = Object.values(release.jobs).flatMap((job) => job.steps ?? []);
  const engines = steps.filter((step) => step.uses === './.github/actions/build-engine');
  assert.ok(engines.length > 0);
  for (const step of engines) assert.equal(step.with.features, undefined);
  for (const crate of ['native/desktop/crates/coy-page-link', 'native/desktop/crates/coy-desktop']) {
    assert.doesNotMatch(read(`${crate}/Cargo.toml`), /the-web|^default = /m, crate);
  }
  // The core tells an engine what it shows (ADR 0030). What it is built with has no say in that: the feature brings `--trial` to the programs,
  // which they share, and nobody but they themselves can ask for it.
  for (const crate of ['coy-engine', 'coy-gecko']) {
    const manifest = read(`native/coy-engine/crates/${crate}/Cargo.toml`);
    assert.doesNotMatch(manifest, /^default = /m, crate);
    assert.match(manifest, /^the-web = \["coy-engine-host\/the-web"\]$/m, crate);
    assert.match(manifest, /^coy-engine-host = \{ path = "\.\.\/coy-engine-host" \}$/m, crate);
  }
  const host = read('native/coy-engine/crates/coy-engine-host/Cargo.toml');
  assert.doesNotMatch(host, /^default = /m);
  assert.match(host, /^the-web = \[\]$/m);
});

// Behind the engine's fence no program can be started (ADR 0029). The feature that lets one through is for trying the rules by hand.
test('no release has an engine whose fence lets a program through', () => {
  const read = (path) => readFileSync(new URL(path, ROOT), 'utf8');
  // Nor has a program of a release one that writes down what pages say.
  assert.match(read('native/coy-engine/crates/coy-gecko/Cargo.toml'), /^trace = \[\]$/m);
  assert.doesNotMatch(read('native/coy-engine/crates/coy-gecko/Cargo.toml'), /^default = /m);
  assert.match(read('native/coy-engine/crates/coy-engine-fence/Cargo.toml'), /^around = \[\]/m);
  assert.doesNotMatch(read('native/coy-engine/crates/coy-engine-fence/Cargo.toml'), /^default = /m);
  for (const crate of ['coy-engine-host', 'coy-engine'])
    assert.doesNotMatch(read(`native/coy-engine/crates/${crate}/Cargo.toml`), /\baround\b/, crate);
  assert.match(
    read('native/coy-engine/crates/coy-engine-host/Cargo.toml'),
    /^coy-engine-fence = \{ path = "\.\.\/coy-engine-fence" \}$/m
  );
});

test('only what is published is proved, by an action of a fixed version, and both steps wait for the look', () => {
  const steps = release.jobs.publish.steps;
  const [look, proof, publish] = [
    'See whether it may be published',
    'Prove where the archives come from',
    'Publish the release',
  ].map((name) => steps.findIndex((step) => step.name === name));
  assert.ok(look >= 0 && look < proof && proof < publish);
  for (const at of [proof, publish]) assert.equal(steps[at].if, "steps.may.outputs.publish == 'true'");
  assert.match(steps[proof].uses, /^actions\/attest@[0-9a-f]{40}$/);
  // Nobody else gets the run's identity: with it any step could make such a proof.
  const others = Object.entries(release.jobs).filter(
    ([, job]) => job.permissions?.['id-token'] || job.permissions?.attestations
  );
  assert.deepEqual(
    others.map(([name]) => name),
    ['publish']
  );
});
