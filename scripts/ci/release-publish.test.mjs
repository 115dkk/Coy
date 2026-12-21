import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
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

// What a rehearsal of release.yml never runs: the choice of the commit a publication takes, and the publication itself.
// Both steps run here as the workflow has them, against scratch repositories and a stand-in for gh.
const ROOT = new URL('../../', import.meta.url);
const release = parse(readFileSync(new URL('.github/workflows/release.yml', ROOT), 'utf8'));
const scriptOf = (job, name) => release.jobs[job].steps.find((step) => step.name === name).run;
const bash =
  process.platform === 'win32' ? `${process.env.ProgramFiles || 'C:/Program Files'}/Git/bin/bash.exe` : 'bash';

const base = mkdtempSync(join(tmpdir(), 'coy-release-'));
test.after(() => rmSync(base, { recursive: true, force: true }));
const git = (cwd, ...args) =>
  execFileSync(
    'git',
    [
      '-c',
      'user.name=t',
      '-c',
      'user.email=t@example.com',
      '-c',
      'commit.gpgsign=false',
      '-c',
      'tag.gpgsign=false',
      ...args,
    ],
    { cwd, encoding: 'utf8' }
  ).trim();

// gh writes its arguments down, one a line, and knows one published release: $PUBLISHED.
const bin = join(base, 'bin');
mkdirSync(bin);
writeFileSync(
  join(bin, 'gh'),
  `#!/bin/sh
printf '%s\\n' "$@" >> "$GH_LOG"
if [ "$1" = api ]; then case "$*" in *"/releases/tags/$PUBLISHED") exit 0 ;; *) exit 1 ;; esac; fi
`
);
chmodSync(join(bin, 'gh'), 0o755);

// main has two commits; a plain and an annotated tag are on the first.
const repo = join(base, 'repo');
for (const file of ['scripts/check-release-version.mjs', 'native/core/Cargo.toml']) {
  mkdirSync(dirname(join(repo, file)), { recursive: true });
  copyFileSync(fileURLToPath(new URL(file, ROOT)), join(repo, file));
}
git(repo, 'init', '-q', '-b', 'main');
git(repo, 'add', '.');
git(repo, 'commit', '-q', '-m', 'first');
git(repo, 'tag', 'v0.1.0-pre.1');
git(repo, 'tag', '-a', 'v0.1.0-pre.2', '-m', 'second');
git(repo, 'commit', '-q', '--allow-empty', '-m', 'second');
const tagged = git(repo, 'rev-parse', 'HEAD~1');
const tip = git(repo, 'rev-parse', 'HEAD');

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
      ...env,
      GH_LOG: log,
      GITHUB_OUTPUT: output,
      PATH: `${bin}${delimiter}${process.env.PATH}`,
    },
  });
  const lines = (file) => (existsSync(file) ? readFileSync(file, 'utf8').trimEnd().split('\n') : []);
  const outputs = Object.fromEntries(lines(output).map((line) => line.split(/=(.*)/s).slice(0, 2)));
  return { status, said: stdout + stderr, outputs, gh: lines(log) };
};

const plan = ({ event = 'workflow_dispatch', ref = 'refs/heads/main', input = '', published = '' }) =>
  run(scriptOf('plan', 'Decide the tag, the version and whether to publish'), repo, {
    EVENT_NAME: event,
    REF_NAME: ref.replace(/^refs\/(heads|tags)\//, ''),
    INPUT_TAG: input,
    PUBLISHED: published,
    GITHUB_REF: ref,
    GITHUB_REPOSITORY: 'owner/repo',
    GITHUB_RUN_NUMBER: '7',
  });

test('a publication takes the commit of an existing tag, and main tip for a new tag of a run on main', () => {
  const existing = { tag: 'v0.1.0-pre.1', new_tag: 'false', version: '0.1.0-pre.1', publish: 'true', sha: tagged };
  assert.deepEqual(plan({ event: 'push', ref: 'refs/tags/v0.1.0-pre.1' }).outputs, existing);
  assert.deepEqual(plan({ input: 'v0.1.0-pre.1' }).outputs, existing);
  assert.deepEqual(plan({ input: 'v0.1.0-pre.1', ref: 'refs/heads/work' }).outputs, existing);
  assert.equal(plan({ input: 'v0.1.0-pre.2' }).outputs.sha, tagged, 'an annotated tag names its commit');

  const made = { tag: 'v0.1.0-pre.3', new_tag: 'true', version: '0.1.0-pre.3', publish: 'true', sha: tip };
  assert.deepEqual(plan({ input: 'v0.1.0-pre.3' }).outputs, made);
  const elsewhere = plan({ input: 'v0.1.0-pre.3', ref: 'refs/heads/work' });
  assert.equal(elsewhere.status, 1);
  assert.match(elsewhere.said, /only a run on main makes a new one/);
});

test('a publication refuses what is no pre-release version, and a tag that is published already', () => {
  for (const input of [
    'v0.1.0',
    '0.1.0-pre.1',
    'v0.1.0-pre.01',
    'v0.1-pre.1',
    'voice-runtime-v1.10.2',
    'v0.1.0-pre.1 ',
  ]) {
    const refused = plan({ input });
    assert.equal(refused.status, 1, input);
    assert.match(refused.said, /is not a pre-release tag/, input);
  }
  const published = plan({ input: 'v0.1.0-pre.1', published: 'v0.1.0-pre.1' });
  assert.equal(published.status, 1);
  assert.match(published.said, /published already/);
  assert.equal(plan({ input: 'v0.1.0-pre.1', published: 'v0.1.0-pre.2' }).status, 0);
});

test('a pull request and a run without a tag rehearse the checked-out commit and publish nothing', () => {
  for (const { outputs } of [plan({ event: 'pull_request', ref: 'refs/pull/9/merge' }), plan({})]) {
    assert.match(outputs.version, /^\d+\.\d+\.\d+-rehearsal\.7$/);
    assert.deepEqual(
      { ...outputs, version: '' },
      { tag: '', new_tag: 'false', version: '', publish: 'false', sha: tip }
    );
  }
});

test('a pushed version tag starts a run; the tags of the runtime releases do not', () => {
  const [pattern, ...others] = release.on.push.tags;
  assert.deepEqual(others, []);
  const matches = new RegExp(`^${pattern.replaceAll('.', '\\.').replaceAll('*', '[^/]*')}$`);
  for (const tag of ['v0.1.0-pre.1', 'v10.2.3-rc.1']) assert.match(tag, matches);
  for (const tag of ['v0.1.0', 'runtime-v0.4.2', 'voice-runtime-v1.10.2']) assert.doesNotMatch(tag, matches);
});

test('publishing makes a new tag at the built commit, and never publishes under a tag that changed meanwhile', () => {
  // The repository on GitHub, as the publish job sees it: $GITHUB_SERVER_URL/$GITHUB_REPOSITORY.
  const remote = join(base, 'owner', 'repo');
  mkdirSync(dirname(remote));
  git(base, 'clone', '-q', '--bare', repo, remote);
  const work = join(base, 'work');
  mkdirSync(join(work, 'dist'), { recursive: true });
  for (const file of ['notes.md', 'dist/a.tar.gz', 'dist/b.zip', 'dist/SHA256SUMS'])
    writeFileSync(join(work, file), '');
  const publish = (tag, isNew, sha) =>
    run(scriptOf('publish', 'Publish the pre-release'), work, {
      TAG: tag,
      NEW_TAG: String(isNew),
      SHA: sha,
      GITHUB_SERVER_URL: pathToFileURL(base).href,
      GITHUB_REPOSITORY: 'owner/repo',
    });
  for (const [tag, isNew, sha, at] of [
    ['v0.1.0-pre.3', true, tip, `--target ${tip}`],
    ['v0.1.0-pre.1', false, tagged, '--verify-tag'],
    ['v0.1.0-pre.2', false, tagged, '--verify-tag'],
  ]) {
    const { status, said, gh } = publish(tag, isNew, sha);
    assert.equal(status, 0, said);
    assert.equal(
      gh.join(' '),
      `release create ${tag} --repo owner/repo ${at} --prerelease --latest=false --title Coy ${tag} ` +
        '--notes-file notes.md dist/a.tar.gz dist/b.zip dist/SHA256SUMS'
    );
  }

  const changed = [
    publish('v0.1.0-pre.1', true, tip), // made by someone else while this run was building
    publish('v0.1.0-pre.1', false, tip), // moved
    publish('v0.1.0-pre.3', false, tip), // deleted
  ];
  for (const { status, said, gh } of changed) {
    assert.equal(status, 1);
    assert.match(said, /changed during this run/);
    assert.deepEqual(gh, []);
  }
});

test('the release builds neither restore nor save a cache', () => {
  for (const [name, job] of Object.entries(release.jobs)) {
    for (const step of job.steps ?? []) assert.doesNotMatch(step.uses ?? '', /cache/i, name);
  }
});
