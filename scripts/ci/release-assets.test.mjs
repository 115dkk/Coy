import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import test from 'node:test';
import { fileURLToPath, pathToFileURL } from 'node:url';

import { verifyAssets } from './release-assets.mjs';
import { releaseState, stageDraft } from './release-state.mjs';

const hex = (text) => createHash('sha256').update(text).digest('hex');

test('a draft release is staged by its listing: a release of another commit is not resumed, a public one of this commit is (a re-run after publication), a listing that lacks the tag creates one', () => {
  const draft = { id: 7, tag_name: 'v1.2.3', draft: true, target_commitish: 'a'.repeat(40) };
  assert.deepEqual(releaseState([], 'v1.2.3'), { state: 'none' });
  assert.equal(releaseState([draft], 'v1.2.3').state, 'draft');
  assert.equal(releaseState([{ ...draft, draft: false }], 'v1.2.3').state, 'public');
  assert.throws(() => releaseState([draft, { ...draft, id: 8 }], 'v1.2.3'), /refusing to pick one/);
  assert.deepEqual(stageDraft([{ ...draft, tag_name: 'v1.2.2' }], 'v1.2.3', draft.target_commitish), {
    action: 'create',
  });
  assert.deepEqual(stageDraft([draft], 'v1.2.3', draft.target_commitish), { action: 'resume', id: 7 });
  // what a deploy that did not publish left does not stop the next one
  assert.deepEqual(stageDraft([draft], 'v1.2.3', 'b'.repeat(40)), { action: 'replace', id: 7 });
  assert.deepEqual(stageDraft([{ ...draft, draft: false }], 'v1.2.3', draft.target_commitish), {
    action: 'resume',
    id: 7,
  });
  assert.throws(
    () => stageDraft([{ ...draft, draft: false }], 'v1.2.3', 'b'.repeat(40)),
    /public release 7 .* not resumed/
  );
});

test('a completed draft asset with the same name and size must still match the verified bytes', () => {
  const expected = [{ name: 'package.zip', size: 27, digest: `sha256:${'a'.repeat(64)}` }];
  const uploaded = { ...expected[0], state: 'uploaded' };
  verifyAssets([uploaded], expected, ['package.zip']);
  assert.throws(
    () => verifyAssets([{ ...uploaded, digest: `sha256:${'b'.repeat(64)}` }], expected, ['package.zip']),
    /differs from the verified bytes/
  );
});

// GitHub as `gh` answers this script, from a state file: the release, its assets and every command run. curl, which uploads,
// fails unless the state accepts uploads (`uploads`): nothing may be uploaded to a public release.
const FAKE_GITHUB = `
import { createHash } from 'node:crypto';
import { readFileSync, writeFileSync } from 'node:fs';
const load = () => JSON.parse(readFileSync(process.env.FAKE_GITHUB_STATE, 'utf8'));
const save = (state) => writeFileSync(process.env.FAKE_GITHUB_STATE, JSON.stringify(state));
export function execFileSync(command, args) {
  const state = load();
  state.calls.push([command, ...args].join(' '));
  save(state);
  const path = args.find((arg) => arg.startsWith('repos/'));
  const method = args.includes('--method') ? args[args.indexOf('--method') + 1] : 'GET';
  const release = 'repos/' + state.repo + '/releases/' + state.release.id;
  if (method === 'GET' && path === release) return JSON.stringify(state.release);
  if (method === 'GET' && path === release + '/assets?per_page=100') return JSON.stringify([state.assets]);
  const asset = /^repos\\/[^/]+\\/[^/]+\\/releases\\/assets\\/(\\d+)$/.exec(path);
  if (method === 'GET' && asset) return state.assets.find(({ id }) => String(id) === asset[1]).content;
  if (method === 'DELETE' && asset) {
    state.assets = state.assets.filter(({ id }) => String(id) !== asset[1]);
    save(state);
    return '';
  }
  if (method === 'PATCH' && asset) {
    const renamed = state.assets.find(({ id }) => String(id) === asset[1]);
    renamed.name = args[args.indexOf('-f') + 1].replace(/^name=/, '');
    save(state);
    return JSON.stringify(renamed);
  }
  if (method === 'PATCH' && path === release) {
    state.release.draft = false;
    save(state);
    return JSON.stringify(state.release);
  }
  throw new Error('unexpected gh ' + args.join(' '));
}
export function execFile(command, args, callback) {
  const state = load();
  state.calls.push([command, ...args].join(' '));
  if (!state.uploads) {
    save(state);
    return callback(new Error(command + ' must not run'));
  }
  const bytes = readFileSync(args[args.indexOf('--data-binary') + 1].slice(1));
  const uploaded = {
    id: Math.max(0, ...state.assets.map(({ id }) => id)) + 1,
    name: new URL(args.at(-1)).searchParams.get('name'),
    state: 'uploaded',
    size: bytes.length,
    digest: 'sha256:' + createHash('sha256').update(bytes).digest('hex'),
  };
  state.assets.push(uploaded);
  save(state);
  callback(null, { stdout: JSON.stringify(uploaded) });
}
`;

const releaseAssets = new URL('./release-assets.mjs', import.meta.url);

/** Runs `script` (release-assets.mjs) `args` against a fake GitHub holding `release` and `assets`; the outcome, the calls and the state. */
function againstGithub(dir, { release, assets, env, uploads = false }, args, script = fileURLToPath(releaseAssets)) {
  const fake = join(dir, 'fake-github.mjs');
  const hooks = join(dir, 'hooks.mjs');
  const register = join(dir, 'register.mjs');
  const state = join(dir, 'state.json');
  writeFileSync(fake, FAKE_GITHUB);
  writeFileSync(
    hooks,
    `export async function resolve(specifier, context, next) {
      if (specifier === 'node:child_process' && context.parentURL?.endsWith('/scripts/ci/release-assets.mjs'))
        return { url: ${JSON.stringify(pathToFileURL(fake).href)}, shortCircuit: true };
      return next(specifier, context);
    }\n`
  );
  writeFileSync(
    register,
    `import { register } from 'node:module';\nregister(${JSON.stringify(pathToFileURL(hooks).href)});\n`
  );
  writeFileSync(state, JSON.stringify({ repo: 'o/r', release, assets, uploads, calls: [] }));
  const output = join(dir, 'output');
  writeFileSync(output, '');
  const run = spawnSync(process.execPath, ['--import', pathToFileURL(register).href, script, ...args], {
    encoding: 'utf8',
    env: { ...process.env, ...env, FAKE_GITHUB_STATE: state, GITHUB_OUTPUT: output },
  });
  return { ...run, output: readFileSync(output, 'utf8'), ...JSON.parse(readFileSync(state, 'utf8')) };
}

test('a runtime release (scripts/generate-runtime-manifest.mjs) is still published through publishDraft', (t) => {
  const dir = mkdtempSync(join(tmpdir(), 'release-assets-runtime-'));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const ref = 'c'.repeat(40);
  const tag = 'runtime-v0.4.2';
  const expected = ['mixdog-runtime-linux-x64-pg16.4-pgvector0.8.2.tar.gz', 'runtime-manifest.json'].map((name) => ({
    name,
    size: name.length,
    digest: `sha256:${hex(name)}`,
  }));
  const driver = join(dir, 'publish-runtime.mjs');
  writeFileSync(
    driver,
    `import { publishDraft } from ${JSON.stringify(releaseAssets.href)};\n` +
      `publishDraft(${JSON.stringify({ expected, names: expected.map(({ name }) => name), latest: false })});\n`
  );
  const run = againstGithub(
    dir,
    {
      release: { id: 9, tag_name: tag, target_commitish: ref, draft: true, prerelease: false },
      assets: expected.map((record, id) => ({ ...record, id, state: 'uploaded' })),
      env: { GH_TOKEN: 'token', GITHUB_REPOSITORY: 'o/r', RELEASE_TAG: tag, RELEASE_REF: ref, RELEASE_ID: '9' },
    },
    [],
    driver
  );
  assert.equal(run.status, 0, run.stderr);
  assert.equal(run.release.draft, false);
  assert.ok(
    run.calls.some((call) => call.includes('--method PATCH') && call.includes('make_latest=false')),
    run.calls.join('\n')
  );
});
