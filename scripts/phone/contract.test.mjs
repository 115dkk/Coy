import assert from 'node:assert/strict';
import { cpSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';
import { compareSchema } from './compare.mjs';
import { compare, run } from './contract.mjs';

const string = { type: 'string' };
const object = (properties, required = []) => ({ type: 'object', properties, required });
const array = (items) => ({ type: 'array', items });
const tagged = (kind) => object({ kind: { enum: [kind] }, text: string }, ['kind', 'text']);
const choice = (...names) => ({ oneOf: names.map(tagged) });
const ref = (name) => ({ $ref: `#/definitions/${name}` });
const path = 'sample';
const empty = object({});
const optional = object({ text: string });
const required = object({ text: string }, ['text']);
const nullable = (schema) => ({ anyOf: [schema, { type: 'null' }] });
for (const [what, old, now, send, receive] of [
  ['optional field added', empty, optional, true, true],
  ['required field added', empty, required, false, true],
  ['optional field removed', optional, empty, false, false],
  ['required field removed', required, empty, false, false],
  ['field made required', optional, required, false, true],
  ['field made optional', required, optional, true, false],
  ['enum widened', { enum: ['a'] }, { enum: ['b', 'a'] }, true, false],
  ['enum narrowed', { enum: ['a', 'b'] }, { enum: ['a'] }, false, true],
  ['variant added', choice('a'), choice('b', 'a'), true, false],
  ['variant removed', choice('a', 'b'), choice('a'), false, true],
  ['wider number', { type: 'integer' }, { type: 'number' }, true, false],
  ['different type', string, { type: 'boolean' }, false, false],
  ['unconstrained result', string, true, true, false],
  ['non-null', nullable(string), string, false, true],
  ['nullable arrays', array(array(string)), array(array(nullable(string))), true, false],
  ['nullable primitive', string, { type: ['null', 'string'] }, true, false],
  ['lower minimum', { type: 'number', minimum: 5 }, { type: 'number', minimum: 4 }, true, false],
  ['upper bound added', string, { ...string, maxLength: 5 }, false, true],
  ['upper bound removed', { ...array(string), maxItems: 5 }, array(string), true, false],
  [
    'tighter exclusive bound',
    { type: 'number', exclusiveMaximum: 9 },
    { type: 'number', exclusiveMaximum: 8 },
    false,
    true,
  ],
  ['narrower dictionary', { additionalProperties: string }, { additionalProperties: false }, false, true],
  ['unfamiliar constraint', string, { ...string, pattern: '^a' }, false, false],
])
  test(what, () => {
    for (const [out, expected] of [
      [true, send],
      [false, receive],
    ]) {
      const changes = compareSchema(old, now, { send: out, path });
      assert.ok(changes.length);
      assert.equal(
        changes.every((c) => c.ok),
        expected,
        JSON.stringify(changes)
      );
    }
  });

test('union order does not matter and a new variant cannot conceal a change in an old one', () => {
  const before = choice('a', 'b');
  assert.deepEqual(compareSchema(before, choice('b', 'a'), { path }), []);
  const now = choice('c', 'b', 'a');
  now.oneOf[1].properties.text = nullable(string);
  const changes = compareSchema(before, now, { path, send: false, open: () => true });
  assert.deepEqual(
    changes.map((c) => c.ok),
    [false, true]
  );
  assert.match(changes[0].message, /kind b → text: now permits null/);
});

test('references are compared at each use, including through a recursive nullable array', () => {
  const oldDefs = { Node: object({ next: nullable(array(ref('Node'))), label: ref('Label') }), Label: { enum: ['a'] } };
  const newDefs = { ...oldDefs, Label: { enum: ['a', 'b'] } };
  const both = object({ first: ref('Node'), second: ref('Node') });
  const changes = compareSchema(both, both, { path, send: false, oldDefs, newDefs, open: (name) => name === 'Label' });
  assert.deepEqual(
    changes.map((c) => c.ok),
    [true, true]
  );
  assert.match(changes[1].message, /second → label/);
  assert.throws(() => compareSchema(ref('Missing'), string, { path }), /missing definition/);
});

function sample() {
  return {
    send: { 'params call': optional, 'answer ask': optional },
    receive: { 'result call': required, 'request ask': required },
    definitions: {},
    sent: { call: [] },
    relay: ['call'],
    use: { methods: ['call'], optional: [] },
  };
}

test('both halves of server requests point the other way', () => {
  const now = sample();
  now.send['answer ask'] = required;
  now.receive['request ask'] = optional;
  assert.deepEqual(
    compare(sample(), now).map((c) => c.ok),
    [false, false]
  );
});

test('removed calls and Relay closure both break an installed app', () => {
  const now = sample();
  delete now.send['params call'];
  now.relay = [];
  assert.deepEqual(
    compare(sample(), now).map((c) => c.ok),
    [false, false]
  );
});

test('the same number needs a refusal fallback for newly sent fields and calls', () => {
  const app = sample();
  app.sent.call.push('text');
  app.sent.extra = [];
  assert.deepEqual(
    compare(sample(), sample(), app).map((c) => c.ok),
    [false, false]
  );
  app.use.optional.push('extra');
  assert.deepEqual(
    compare(sample(), sample(), app, {}, { call: ['text'] }).map((c) => c.ok),
    [true, true]
  );
});

const root = fileURLToPath(new URL('../../', import.meta.url));
test('a real host change is checked against every served record; --write never updates an existing number', (t) => {
  const tmp = mkdtempSync(join(root, '.tmp-phone-contract-'));
  t.after(() => rmSync(tmp, { recursive: true, force: true }));
  const wire = 'native/core/crates/mixdog-reach-wire/src/contract.rs';
  const schema = 'native/core/crates/mixdog-app-protocol/schema';
  for (const file of [
    wire,
    schema,
    'native/phone/crates/coy-phone-core/src/connection.rs',
    'scripts/phone/readers.json',
  ])
    cpSync(join(root, file), join(tmp, file), { recursive: true });
  const record = join(tmp, 'native/phone/contract/v1.json');
  const check = (mode = '--check') => run(mode, tmp, () => {});
  writeFileSync(join(tmp, wire), 'pub const CONTRACT: u32 = 1;\npub const OLDEST_SERVED: u32 = 1;');
  check('--write');
  const original = readFileSync(record, 'utf8');
  const v1 = JSON.parse(original);
  assert.equal(v1.definitions.AccountAuthenticateProviderParams, undefined);
  assert.ok(v1.definitions.ThreadItem);
  assert.ok(v1.definitions.ThreadSummary.properties.title);
  const file = join(tmp, schema, 'client_methods.json');
  const host = JSON.parse(readFileSync(file, 'utf8'));
  host.definitions.TurnStartParams.properties.priority = string;
  writeFileSync(file, JSON.stringify(host));
  check();
  assert.throws(() => check('--write'), /do not overwrite/);
  host.definitions.TurnStartParams.required.push('priority');
  writeFileSync(file, JSON.stringify(host));
  assert.throws(
    () => check(),
    /v1 broken: params turn\/start: required field priority added\nKeep the protocol compatible.*v2.json/
  );
  const numbers = (oldest) =>
    writeFileSync(join(tmp, wire), `pub const CONTRACT: u32 = 2;\npub const OLDEST_SERVED: u32 = ${oldest};`);
  numbers(2);
  assert.throws(() => check(), /missing v2.json/);
  check('--write');
  check();
  numbers(1);
  assert.throws(() => check(), /v1 broken/);
  assert.equal(readFileSync(record, 'utf8'), original);
});
