import assert from 'node:assert/strict';
import test from 'node:test';

import { changesFor, lost, toOpen } from './compare.mjs';

test('what is gone or another is found, and what is new is not', () => {
  const was = { a: 1, list: [1, 2], none: null, deep: { b: 'x', c: true } };
  assert.deepEqual(lost(was, { ...was, more: 1, none: undefined, deep: { ...was.deep, d: 1 } }), []);
  assert.deepEqual(lost(was, { a: 2, list: [1], none: null, deep: { b: 'x' } }), [
    { path: '/a', was: 1, is: 2 },
    { path: '/list', was: [1, 2], is: [1] },
    { path: '/deep/c', was: true, is: undefined },
  ]);
  assert.deepEqual(
    lost({ a: { b: 1 } }, { a: [1] }).map(({ path }) => path),
    ['/a'],
    'another kind of value'
  );
  assert.deepEqual(lost({ a: { b: 1 } }, undefined).length, 1);
});

test('things with an id are compared by it, and what moves with the use of a home is left alone', () => {
  const [one, two] = ['one', 'two'].map((id) => ({ id, title: id, activityAt: 1 }));
  assert.deepEqual(lost({ data: [one, two] }, { data: [two, { ...one, activityAt: 2 }] }), []);
  // It is there once the core has worked it out, a moment after its first answer.
  assert.deepEqual(lost({ data: [{ ...one, ledgerToken: '0.1.4.1' }, two] }, { data: [one, two] }), []);
  const renamed = lost({ data: [one, two] }, { data: [two, { ...one, title: 'other' }] });
  assert.deepEqual(renamed, [{ path: '/data/one/title', was: 'one', is: 'other' }]);
  assert.deepEqual(
    lost({ data: [one, two] }, { data: [two, { ...one, id: 'three' }] }).map(({ path }) => path),
    ['/data/one']
  );
});

test('a tool that comes with a new version moves none, and one that goes is named', () => {
  const [ask, goal, media] = ['ask', 'goal', 'media'].map((name) => ({ name, on: true }));
  assert.deepEqual(lost({ tools: [ask, media] }, { tools: [ask, goal, media] }), []);
  assert.deepEqual(
    lost({ tools: [ask, goal, media] }, { tools: [ask, { ...media, on: false }] }).map(({ path }) => path),
    ['/tools/goal', '/tools/media/on']
  );
  const same = [{ name: 'a' }, { name: 'a' }];
  assert.deepEqual(
    lost({ list: same }, { list: [same[0]] }).map(({ path }) => path),
    ['/list'],
    'no name of its own'
  );
});

test('a skill that comes with a new version moves the ones behind it, and changes none of them', () => {
  const [pdf, web, xlsx] = ['pdf', 'web', 'xlsx'].map((key) => ({ key, enabled: true }));
  assert.deepEqual(lost({ count: 2, skills: [pdf, xlsx] }, { count: 3, skills: [pdf, web, xlsx] }), []);
  assert.equal(lost({ count: 2 }, { count: 1 }).length, 1);
  assert.deepEqual(
    lost({ skills: [pdf, xlsx] }, { skills: [web, { ...xlsx, enabled: false }] }).map(({ path }) => path),
    ['/skills/pdf', '/skills/xlsx/enabled']
  );
});

test('whether there is a newer version is no part of a home, and whether Coy takes it by itself is', () => {
  const was = { currentVersion: '0.1.0', latestVersion: '0.2.0', updateAvailable: true, autoUpdate: false };
  const is = { ...was, currentVersion: '0.3.0', updateAvailable: false };
  assert.deepEqual(lost({ '/config/getUpdateSettings': was }, { '/config/getUpdateSettings': is }), []);
  assert.equal(lost(was, { ...is, autoUpdate: true }).length, 1);
});

test('the room on the disk is measured anew, and what is kept there is compared where it is told', () => {
  const was = { 'storage/getStorageSummary': { measuredAt: 1, logs: 20 }, 'storage/getSettings': { days: 30 } };
  const is = { ...was, 'storage/getStorageSummary': { measuredAt: 2, logs: 10 } };
  assert.deepEqual(lost(was, is), []);
  assert.equal(lost(was, { ...is, 'storage/getSettings': { days: 7 } }).length, 1);
});

test('a shipped file is the same one in the folder of the next version', () => {
  const at = (digit, file) => ({ path: `/home/.coy/data/shipped/${digit.repeat(64)}/src/defaults/skills/${file}` });
  assert.deepEqual(lost(at('a', 'pdf/SKILL.md'), at('b', 'pdf/SKILL.md')), []);
  assert.equal(lost(at('a', 'pdf/SKILL.md'), at('b', 'docx/SKILL.md')).length, 1);
});

test("Coy's own words may be others in the next version, and a person's may not", () => {
  const text = (body, defaultBody = body) => ({ id: 'plan', body, defaultBody, revision: `r-${body}`, enabled: true });
  const files = (...of) => ({ files: of });
  assert.deepEqual(lost(files(text('old')), files(text('new'))), []);
  assert.deepEqual(lost(files(text('mine', 'old')), files(text('mine', 'new'))), []);
  const found = (was, is) => lost(was, is).map(({ path }) => path);
  assert.deepEqual(found(files(text('mine', 'old')), files(text('new'))), ['/files/plan/body', '/files/plan/revision']);
  assert.deepEqual(found(files(text('old')), files({ ...text('new'), enabled: false })), ['/files/plan/enabled']);
  assert.deepEqual(found(files(text('old')), files()), ['/files'], 'a text that is gone');
  const skill = (key, description, enabled = true) => ({
    skills: [{ key, description, whenToUse: description, enabled }],
  });
  assert.deepEqual(lost(skill('builtin:pdf', 'old'), skill('builtin:pdf', 'new')), []);
  assert.deepEqual(found(skill('builtin:pdf', 'old'), skill('builtin:pdf', 'new', false)), [
    '/skills/builtin:pdf/enabled',
  ]);
  assert.equal(found(skill('global:notes', 'old'), skill('global:notes', 'new')).length, 2);
});

test('instructions have an id within their group, and may be read in another order', () => {
  const text = (group, id, body = id) => ({ group, id, body, defaultBody: id, revision: `r-${body}` });
  const [lead, agent, edit] = [text('lead', 'plan'), text('agent', 'plan'), text('shared', 'edit', 'mine')];
  assert.deepEqual(lost({ files: [lead, agent, edit] }, { files: [edit, lead, agent] }), []);
  assert.deepEqual(
    lost({ files: [lead, agent, edit] }, { files: [text('shared', 'edit'), lead, agent] }).map(({ path }) => path),
    ['/files/shared/edit/body', '/files/shared/edit/revision'],
    "a person's own text that is gone"
  );
});

test('a change that is meant holds for homes from before it', () => {
  const changes = [{ after: '0.3.1', path: '/config/read/*/theme', why: 'The theme has moved.' }];
  const meant = (version, path) => changesFor(changes, version).some((change) => change.test(path));
  for (const version of ['0.1.0', '0.3.1', '0.3.1-pre.2'])
    assert(meant(version, '/config/read/desktop/theme/name'), version);
  assert(!meant('0.3.2', '/config/read/desktop/theme'), 'a home of the version that brought it');
  assert(!meant('0.3.1', '/config/read/desktop/themes') && !meant('0.3.1', '/config/read/theme'));
  assert.throws(() => changesFor([{ after: 'x', path: '/a', why: 'b' }], '0.1.0'), /no version/);
  assert.throws(() => changesFor([{ after: '0.1.0', path: '/a' }], '0.1.0'), /needs/);
});

test('the homes of the newest release and of the first one are opened', () => {
  assert.deepEqual(toOpen(['voice-runtime-v1.10.2', 'v0.1.0-pre.28', 'v0.1.0-pre.9']), ['v0.1.0-pre.28']);
  assert.deepEqual(toOpen(['v0.2.0', 'v0.10.0', 'v0.1.0', 'v0.1.0-pre.28']), ['v0.10.0', 'v0.1.0']);
  assert.deepEqual(toOpen(['v0.1.0']), ['v0.1.0']);
});
